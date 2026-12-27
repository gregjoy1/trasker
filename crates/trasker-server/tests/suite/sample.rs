//! The contents of the sample workspaces. The test of `make sample` is in
//! `trasker`, because it needs both programs.

use std::{collections::BTreeSet, fmt::Write, path::Path};

use rusqlite::{Connection, types::Value};
use serde_json::{from_value, json};
use tempfile::TempDir;
use trasker_domain::Timestamp;
use trasker_operations::{
    Context, RandomIdentifiers, Sender, SystemClock,
    access::{ListGrants, SecretHash, list_grants},
    artifact_store::LocalArtifactStore,
    fields::Fields,
    flow::{ListLanes, list_lanes},
    store::sqlite::{SqliteStore, StoreLock},
    work::{ListTasks, list_relations, list_tasks, show_task},
};
use trasker_protocol::{
    Choice, GrantScope, Lane, Level, LinkType, MentionLinkType, Origin, StatusType, Task, TaskLink,
    time_from_text,
};

use contents::{Sample, Secrets};

#[path = "../../examples/sample/contents/mod.rs"]
mod contents;

const BASE: Timestamp = Timestamp::from_unix_millis(1_800_000_000_000);
const MILLIS_PER_DAY: i64 = 24 * 60 * 60 * 1_000;

/// A sample in a directory that goes when the test ends.
struct MadeSample {
    directory: TempDir,
    secrets: Secrets,
}

impl MadeSample {
    fn new(sample: Sample, base: Timestamp) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let secrets = sample.make(lock(directory.path()), base).unwrap();

        Self { directory, secrets }
    }

    /// The token of an actor that the sample adds.
    fn token_of(&self, handle: &str) -> SecretHash {
        let mut added = self.secrets.added.iter();
        let (_, secret) = added.find(|(name, _)| *name == handle).unwrap();

        SecretHash::of(secret.expose())
    }

    /// The level and the lane of each grant of an actor. A grant for the whole
    /// workspace has no lane.
    fn grants_of(&self, handle: &str) -> Vec<(Level, Option<String>)> {
        let store = SqliteStore::open(lock(self.directory.path())).unwrap();
        let artifacts =
            LocalArtifactStore::open(&self.directory.path().join("store.sqlite3")).unwrap();
        let context = Context {
            store: &store,
            clock: &SystemClock,
            ids: &RandomIdentifiers,
            artifacts: &artifacts,
        };
        let human = Sender::of_query(self.secrets.human.hash());
        let page = list_grants(context, &human, ListGrants::default());

        page.result
            .unwrap()
            .items
            .into_iter()
            .filter(|grant| grant.actor.handle == handle)
            .map(|grant| match grant.scope {
                GrantScope::Workspace => (grant.level, None),
                GrantScope::Lane(lane) => (grant.level, Some(lane.key)),
                GrantScope::Project(project) => (grant.level, Some(project.name)),
            })
            .collect()
    }

    /// The lanes and all tasks that the first agent can read, with their links.
    fn read(&self) -> (Vec<Lane>, Vec<(Task, Vec<TaskLink>)>) {
        self.read_as(self.secrets.agent.hash())
    }

    fn read_as(&self, token: SecretHash) -> (Vec<Lane>, Vec<(Task, Vec<TaskLink>)>) {
        let store = SqliteStore::open(lock(self.directory.path())).unwrap();
        let artifacts =
            LocalArtifactStore::open(&self.directory.path().join("store.sqlite3")).unwrap();
        let context = Context {
            store: &store,
            clock: &SystemClock,
            ids: &RandomIdentifiers,
            artifacts: &artifacts,
        };
        let reader = Sender::of_query(token);
        let all_tasks = ListTasks {
            closed: true,
            ..ListTasks::default()
        };
        let lanes = list_lanes(context, &reader, ListLanes::default());
        let rows = list_tasks(context, &reader, all_tasks).result.unwrap();

        assert_eq!(rows.next_cursor, None, "the test reads only one page");

        let tasks = rows.items.iter().map(|row| {
            let request = || Fields::new(from_value(json!({ "task": row.key })).unwrap());
            let task = show_task(context, &reader, request().read().unwrap());
            let links = list_relations(context, &reader, request().read().unwrap());

            (task.result.unwrap(), links.result.unwrap().items)
        });

        (lanes.result.unwrap().items, tasks.collect())
    }

    /// Every value in the store, except the hashes of the secrets.
    fn contents(&self) -> String {
        let store = Connection::open(self.directory.path().join("store.sqlite3")).unwrap();
        let mut contents = String::new();

        for table in texts(
            &store,
            "SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name",
        ) {
            let columns = texts(
                &store,
                &format!(
                    "SELECT name FROM pragma_table_info('{table}') WHERE name <> 'secret_hash'"
                ),
            );
            let mut rows = store
                .prepare(&format!("SELECT {} FROM {table}", columns.join(", ")))
                .unwrap();
            let mut rows = rows.query([]).unwrap();

            while let Some(row) = rows.next().unwrap() {
                for (index, column) in columns.iter().enumerate() {
                    let value: Value = row.get(index).unwrap();

                    writeln!(contents, "{table}.{column}: {value:?}").unwrap();
                }
            }
        }

        contents
    }
}

fn lock(directory: &Path) -> StoreLock {
    StoreLock::acquire(&directory.join("store.sqlite3")).unwrap()
}

fn texts(store: &Connection, query: &str) -> Vec<String> {
    let mut query = store.prepare(query).unwrap();

    query
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn two_runs_with_one_base_time_make_the_same_contents() {
    // `large` is slow, and has a test of its own in `trasker-operations`.
    for sample in Sample::ALL
        .into_iter()
        .filter(|sample| *sample != Sample::Large)
    {
        let first = MadeSample::new(sample, BASE);
        let second = MadeSample::new(sample, BASE);

        assert!(first.contents().contains("tasks.") || sample == Sample::New);
        assert_eq!(first.contents(), second.contents(), "{}", sample.name());
        assert_ne!(first.secrets.human.hash(), second.secrets.human.hash());
    }
}

#[test]
fn new_has_one_empty_lane() {
    let (lanes, tasks) = MadeSample::new(Sample::New, BASE).read();

    assert_eq!(lanes.len(), 1);
    assert_eq!(tasks, []);
}

#[test]
fn busy_has_old_tasks_of_each_status_type_in_three_lanes() {
    let (lanes, tasks) = MadeSample::new(Sample::Busy, BASE).read();
    let lanes_with_tasks: BTreeSet<_> = tasks.iter().map(|(task, _)| &task.lane.key).collect();

    assert_eq!(lanes.len(), 3);
    assert_eq!(lanes_with_tasks.len(), 3);
    assert!((37..=43).contains(&tasks.len()), "{}", tasks.len());

    for status_type in StatusType::ALL {
        assert!(
            tasks
                .iter()
                .any(|(task, _)| task.status.status_type == *status_type),
            "{}",
            status_type.name()
        );
    }

    for (task, _) in &tasks {
        assert!(time_from_text(&task.created_at).unwrap() < BASE, "{task:?}");
    }
}

#[test]
fn busy_has_each_state_of_shared_work() {
    let (_, tasks) = MadeSample::new(Sample::Busy, BASE).read();
    let assert_has = |state: &str, is_in: &dyn Fn(&Task) -> bool| {
        assert!(tasks.iter().any(|(task, _)| is_in(task)), "{state}");
    };
    let held_for = |task: &Task| {
        let taken_at = time_from_text(task.taken_at.as_ref()?).unwrap();

        Some(BASE.unix_millis() - taken_at.unix_millis())
    };

    assert_has("a new hold", &|task| {
        held_for(task).is_some_and(|time| time < MILLIS_PER_DAY)
    });
    assert_has("a hold that is three days old", &|task| {
        held_for(task) == Some(3 * MILLIS_PER_DAY)
    });
    assert_has("a reserved task", &|task| {
        task.assignee.is_some() && task.taken_at.is_none()
    });
    assert_has("a blocked task", &|task| task.calculated.is_blocked);
    assert_has("a ready task", &|task| {
        task.calculated.is_ready && task.assignee.is_none()
    });
    assert_has("a sub-task in a different lane", &|task| {
        task.parent
            .as_ref()
            .is_some_and(|parent| !parent.key.starts_with(&format!("{}-", task.lane.key)))
    });
    assert_has("labels", &|task| task.labels.len() > 1);
    assert_has("metadata", &|task| !task.metadata.is_empty());
    assert_has("external text", &|task| {
        task.origin == Origin::External && task.description.is_some()
    });
    assert!(
        tasks
            .iter()
            .flat_map(|(_, links)| links)
            .any(|link| link.link_type == LinkType::Mention(MentionLinkType::Mentions)),
        "a task mention"
    );
}

#[test]
fn busy_has_actors_with_different_access() {
    let sample = MadeSample::new(Sample::Busy, BASE);
    let (lanes, tasks) = sample.read_as(sample.token_of("translator"));

    assert_eq!(
        sample.grants_of("translator"),
        [(Level::Read, Some("DOCS".to_owned()))]
    );
    assert_eq!(
        lanes.iter().map(|lane| &lane.key).collect::<Vec<_>>(),
        ["DOCS"]
    );
    assert_ne!(tasks.len(), 0);
    assert!(tasks.iter().all(|(task, _)| task.lane.key == "DOCS"));

    assert_eq!(
        sample.grants_of("mail-importer"),
        [(Level::Submit, Some("SHOP".to_owned()))]
    );

    let (_, all) = sample.read();
    let imported: Vec<_> = all
        .iter()
        .filter(|(task, _)| task.created_by.handle == "mail-importer")
        .collect();

    assert_ne!(imported.len(), 0);
    assert!(
        imported
            .iter()
            .all(|(task, _)| task.origin == Origin::External)
    );
}

#[test]
fn busy_has_a_task_that_moved_and_a_lane_with_its_own_statuses() {
    let sample = MadeSample::new(Sample::Busy, BASE);
    let (lanes, tasks) = sample.read();
    let docs = lanes.iter().find(|lane| lane.key == "DOCS").unwrap();
    let statuses: Vec<_> = docs
        .statuses
        .iter()
        .map(|status| (status.name.as_str(), status.archived))
        .collect();

    assert!(sample.contents().contains("old_task_keys.task_id"));
    assert_eq!(
        statuses,
        [
            ("Triage", false),
            ("Backlog", false),
            ("Todo", false),
            ("Writing", false),
            ("Legal Check", false),
            ("Done", false),
            ("Canceled", false),
            ("In Review", true),
        ]
    );
    assert!(
        tasks
            .iter()
            .any(|(task, _)| task.status.name == "Legal Check")
    );
}

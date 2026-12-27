//! The contents of the sample workspaces. The test of `make sample` is in
//! `trasker`, because it needs both programs.

use std::{collections::BTreeSet, fmt::Write, path::Path};

use rusqlite::{Connection, types::Value};
use serde_json::{from_value, json};
use tempfile::TempDir;
use trasker_domain::Timestamp;
use trasker_operations::{
    Context, Credentials, RandomIdentifiers, SystemClock,
    access::Initialized,
    fields::Fields,
    flow::{ListLanes, list_lanes},
    store::sqlite::{SqliteStore, StoreLock},
    work::{ListTasks, list_relations, list_tasks, show_task},
};
use trasker_protocol::{
    Choice, Lane, LinkType, MentionLinkType, Origin, StatusType, Task, TaskLink, time_from_text,
};

use contents::Sample;

#[path = "../../examples/sample/contents/mod.rs"]
mod contents;

const BASE: Timestamp = Timestamp::from_unix_millis(1_800_000_000_000);
const MILLIS_PER_DAY: i64 = 24 * 60 * 60 * 1_000;

/// A sample in a directory that goes when the test ends.
struct MadeSample {
    directory: TempDir,
    secrets: Initialized,
}

impl MadeSample {
    fn new(sample: Sample, base: Timestamp) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let secrets = sample.make(lock(directory.path()), base).unwrap();

        Self { directory, secrets }
    }

    /// The lanes and all tasks that the first agent can read, with their links.
    fn read(&self) -> (Vec<Lane>, Vec<(Task, Vec<TaskLink>)>) {
        let store = SqliteStore::open(lock(self.directory.path())).unwrap();
        let context = Context {
            store: &store,
            clock: &SystemClock,
            ids: &RandomIdentifiers,
        };
        let agent = Credentials::of_query(self.secrets.agent.hash());
        let all_tasks = ListTasks {
            closed: true,
            ..ListTasks::default()
        };
        let lanes = list_lanes(context, &agent, ListLanes::default());
        let rows = list_tasks(context, &agent, all_tasks).result.unwrap();

        assert_eq!(rows.next_cursor, None, "the test reads only one page");

        let tasks = rows.items.iter().map(|row| {
            let request = || Fields::new(from_value(json!({ "task": row.key })).unwrap());
            let task = show_task(context, &agent, request().read().unwrap());
            let links = list_relations(context, &agent, request().read().unwrap());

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

//! The contents of the sample workspaces. The test of `make sample` is in
//! `trasker`, because it needs both programs.

use std::{collections::BTreeSet, fmt::Write, path::Path};

use rusqlite::{Connection, types::Value};
use tempfile::TempDir;
use trasker_domain::Timestamp;
use trasker_operations::{
    Context, Credentials, RandomIdentifiers, SystemClock,
    access::Initialized,
    flow::{ListLanes, list_lanes},
    store::sqlite::{SqliteStore, StoreLock},
    work::{ListTasks, list_tasks},
};
use trasker_protocol::{Choice, Lane, StatusType, TaskRow, time_from_text};

use contents::Sample;

#[path = "../../examples/sample/contents/mod.rs"]
mod contents;

const BASE: Timestamp = Timestamp::from_unix_millis(1_800_000_000_000);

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

    /// The lanes and all tasks that the first agent can read.
    fn lists(&self) -> (Vec<Lane>, Vec<TaskRow>) {
        let store = SqliteStore::open(lock(self.directory.path())).unwrap();
        let context = Context {
            store: &store,
            clock: &SystemClock,
            ids: &RandomIdentifiers,
        };
        let agent = Credentials {
            token: self.secrets.agent.hash(),
            session: None,
        };
        let all_tasks = ListTasks {
            closed: true,
            ..ListTasks::default()
        };
        let lanes = list_lanes(context, &agent, ListLanes::default());
        let tasks = list_tasks(context, &agent, all_tasks).result.unwrap();

        assert_eq!(tasks.next_cursor, None, "the test reads only one page");

        (lanes.result.unwrap().items, tasks.items)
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
    for sample in Sample::ALL {
        let first = MadeSample::new(sample, BASE);
        let second = MadeSample::new(sample, BASE);

        assert!(first.contents().contains("tasks.") || sample == Sample::New);
        assert_eq!(first.contents(), second.contents(), "{}", sample.name());
        assert_ne!(first.secrets.human.hash(), second.secrets.human.hash());
    }
}

#[test]
fn new_has_one_empty_lane() {
    let (lanes, tasks) = MadeSample::new(Sample::New, BASE).lists();

    assert_eq!(lanes.len(), 1);
    assert_eq!(tasks, []);
}

#[test]
fn busy_has_old_tasks_of_each_status_type_in_three_lanes() {
    let (lanes, tasks) = MadeSample::new(Sample::Busy, BASE).lists();
    let lanes_with_tasks: BTreeSet<_> = tasks.iter().map(|task| &task.lane.key).collect();

    assert_eq!(lanes.len(), 3);
    assert_eq!(lanes_with_tasks.len(), 3);

    for status_type in StatusType::ALL {
        assert!(
            tasks
                .iter()
                .any(|task| task.status.status_type == *status_type),
            "{}",
            status_type.name()
        );
    }

    for task in &tasks {
        assert!(time_from_text(&task.created_at).unwrap() < BASE, "{task:?}");
    }
}

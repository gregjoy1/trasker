//! The checks after many workers took tasks at the same time:
//! `docs/design/testing.md`, "Parallel work". The tests of `trasker` include
//! this file by its path.

use std::collections::BTreeSet;

use rusqlite::Connection;
use trasker_protocol::Task;
use uuid::Uuid;

/// A task that a worker got.
#[derive(Debug)]
pub(crate) struct Given {
    pub(crate) session: String,
    /// The reply to the worker.
    pub(crate) task: Task,
}

/// Makes the three checks. `ready` has all tasks that were ready before.
pub(crate) fn assert_each_was_given_once(
    store: &Connection,
    ready: &BTreeSet<Uuid>,
    given: &[Given],
) {
    let tasks: BTreeSet<_> = given.iter().map(|given| given.task.id).collect();

    assert_eq!(tasks.len(), given.len(), "a task was given two times");
    assert_eq!(tasks, *ready, "each ready task, and no other one");

    for Given { session, task } in given {
        assert_eq!(task.assignee_session.as_ref(), Some(session));
        assert_eq!(
            holder_in_store(store, task.id),
            (
                task.assignee.as_ref().unwrap().id.to_string(),
                session.clone(),
                task.taken_at.clone().unwrap(),
            ),
            "the holder of {}",
            task.key
        );
        assert_eq!(
            sessions_that_took(store, task.id),
            [session.as_str()],
            "the events of {}",
            task.key
        );
    }
}

/// The assignee, its session and the start of the hold, in the form of a reply.
fn holder_in_store(store: &Connection, task: Uuid) -> (String, String, String) {
    store
        .query_row(
            "SELECT assignee_id, assignee_session,
                strftime('%Y-%m-%dT%H:%M:%fZ', taken_at / 1000.0, 'unixepoch')
             FROM tasks WHERE id = ?1",
            [task.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
}

fn sessions_that_took(store: &Connection, task: Uuid) -> Vec<String> {
    store
        .prepare("SELECT session FROM events WHERE subject_id = ?1 AND type = 'task.taken'")
        .unwrap()
        .query_map([task.to_string()], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

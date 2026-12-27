//! A kill of the server while many clients write.

use std::{sync::mpsc, thread};

use rusqlite::Connection;
use serde_json::Value;

use crate::{
    client_home::{ClientHome, Finished},
    home::request,
};

/// The processes that write at the same time.
const WRITERS: usize = 8;

#[test]
fn after_a_kill_each_confirmed_change_exists_and_none_is_half_saved() {
    kill_during_writes(3);
}

#[test]
#[ignore = "slow: 60 kills"]
fn after_many_kills_each_confirmed_change_exists_and_none_is_half_saved() {
    kill_during_writes(60);
}

/// Kills the server in each round, and starts it again on the same store.
fn kill_during_writes(rounds: usize) {
    let client = ClientHome::new();
    let mut server = client.serve();
    let mut confirmed = Vec::new();

    as_human(&client, &["lane", "create", "A lane", "--key", "ENG"]).success();
    write_task(&client, "FIRST", &[]).success();

    for round in 1..=rounds {
        thread::scope(|scope| {
            let (confirm, confirmations) = mpsc::channel();

            for writer in 0..WRITERS {
                let confirm = confirm.clone();
                let client = &client;

                scope.spawn(move || {
                    for number in 1.. {
                        let name = format!("R{round}W{writer}N{number}");
                        let written = write(client, &name, number % 4 == 0);

                        if written.code != Some(0) {
                            assert_stopped_by_the_kill(&written);

                            break;
                        }

                        confirm.send(written.json()).unwrap();
                    }
                });
            }

            drop(confirm);

            // A different number in each round, so that the kill comes at a
            // different moment.
            let before_kill = 20 + 7 * (round % 5);

            let first: Vec<_> = confirmations.iter().take(before_kill).collect();

            // Fewer say that all writers stopped, so the kill would prove nothing.
            assert_eq!(first.len(), before_kill, "{}", server.log());
            confirmed.extend(first);
            server.kill();
            confirmed.extend(confirmations);
        });

        server = client.serve();

        let store =
            Connection::open(client.home.path("data/trasker/personal/data/store.sqlite3")).unwrap();

        for object in &confirmed {
            assert_exists(&client, &store, object);
        }

        assert_nothing_is_half_saved(&store);
    }
}

fn as_human(client: &ClientHome, arguments: &[&str]) -> Finished {
    client.run(&[arguments, &["--as", "human", "--json"]].concat())
}

/// A lane has many rows and many events, and a task has metadata and a
/// relation, so a half-saved one is easy to see.
fn write(client: &ClientHome, name: &str, is_lane: bool) -> Finished {
    if is_lane {
        as_human(client, &["lane", "create", name, "--key", name])
    } else {
        write_task(client, name, &["--blocked-by", "ENG-1"])
    }
}

fn write_task(client: &ClientHome, name: &str, relation: &[&str]) -> Finished {
    let metadata = format!("test.name={name}");
    let task = [
        "task",
        "create",
        name,
        "--lane",
        "ENG",
        "--label",
        "ready-for-agent",
        "--external-ref",
        name,
        "--metadata",
        &metadata,
    ];

    as_human(client, &[&task, relation].concat())
}

fn assert_stopped_by_the_kill(finished: &Finished) {
    let error: Value = serde_json::from_str(&finished.stderr).unwrap();
    let code = error["error"]["code"].as_str().unwrap();

    assert!(
        ["server_unreachable", "outcome_unknown"].contains(&code),
        "{finished:?}"
    );
}

/// `object` is the reply that confirmed the change.
fn assert_exists(client: &ClientHome, store: &Connection, object: &Value) {
    let id = object["id"].as_str().unwrap();

    if object.get("statuses").is_some() {
        let name: String = store
            .query_row("SELECT name FROM lanes WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .unwrap();

        assert_eq!(object["name"], name);

        return;
    }

    let authorization = format!("Bearer {}", client.home.secret("personal", "human"));
    let shown = request(
        &client.home.socket("personal"),
        "GET",
        &format!("/v1/tasks/{id}"),
        &[("Authorization", &authorization)],
        "",
    )
    .unwrap();

    assert_eq!(shown.body, *object);
}

/// Also finds the changes that no reply confirmed.
fn assert_nothing_is_half_saved(store: &Connection) {
    for (problem, query) in [
        (
            "an object without its one event",
            "SELECT id FROM (
                 SELECT id, 'task.created' AS type FROM tasks
                 UNION ALL SELECT id, 'lane.created' FROM lanes
                 UNION ALL SELECT id, 'status.created' FROM statuses
                 UNION ALL SELECT id, 'relation.added' FROM relations
                 UNION ALL SELECT target_id, 'task.blocked' FROM relations
             ) AS object
             WHERE (SELECT count(*) FROM events
                    WHERE subject_id = object.id AND type = object.type) <> 1",
        ),
        (
            "an event without its object",
            "SELECT subject_id FROM events
             WHERE type IN ('task.created', 'lane.created', 'status.created', 'relation.added')
             AND subject_id NOT IN (
                 SELECT id FROM tasks UNION ALL SELECT id FROM lanes
                 UNION ALL SELECT id FROM statuses UNION ALL SELECT id FROM relations
             )",
        ),
        (
            "a task whose version is not its event",
            "SELECT tasks.id FROM tasks JOIN events ON events.number = tasks.version
             WHERE events.subject_id <> tasks.id",
        ),
        (
            "a task without its one label",
            "SELECT id FROM tasks
             WHERE (SELECT count(*) FROM task_labels WHERE task_id = tasks.id) <> 1",
        ),
        (
            "a task without its metadata",
            "SELECT id FROM tasks WHERE title <> (
                 SELECT value ->> '$' FROM task_metadata
                 WHERE task_id = tasks.id AND key = 'test.name'
             ) OR id NOT IN (SELECT task_id FROM task_metadata)",
        ),
        (
            "a task without its blocker",
            "SELECT id FROM tasks
             WHERE title <> 'FIRST' AND id NOT IN (SELECT target_id FROM relations)",
        ),
        (
            "a lane without its seven statuses",
            "SELECT id FROM lanes
             WHERE (SELECT count(*) FROM statuses WHERE lane_id = lanes.id) <> 7",
        ),
        (
            "a lane that can give a number again",
            "SELECT lanes.id FROM lanes JOIN tasks ON tasks.lane_id = lanes.id
             WHERE tasks.number >= lanes.next_task_number",
        ),
        (
            "a command that was saved two times",
            "SELECT title FROM tasks GROUP BY title HAVING count(*) > 1",
        ),
        (
            "a missing row",
            "SELECT \"table\" FROM pragma_foreign_key_check",
        ),
        (
            "a damaged file",
            "SELECT integrity_check FROM pragma_integrity_check WHERE integrity_check <> 'ok'",
        ),
    ] {
        let found: Vec<String> = store
            .prepare(query)
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();

        assert!(found.is_empty(), "{problem}: {found:?}");
    }
}

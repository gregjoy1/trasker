//! A kill of the server while many clients write.

use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Write,
    os::unix::net::UnixStream,
    path::Path,
    sync::mpsc::{self, Sender},
    thread,
    time::{Duration, SystemTime},
};

use rusqlite::Connection;
use serde_json::Value;
use sha2::{Digest, Sha256};
use trasker_domain::collaboration::FileHash;

use crate::{
    client_home::{ClientHome, Finished},
    home::{request, wait_until},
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

#[test]
fn after_a_kill_during_uploads_each_confirmed_artifact_has_its_file() {
    kill_during_uploads(3);
}

#[test]
#[ignore = "slow: 40 kills"]
fn after_many_kills_during_uploads_each_confirmed_artifact_has_its_file() {
    kill_during_uploads(40);
}

/// Kills the server in each round, and starts it again on the same store.
fn kill_during_writes(rounds: usize) {
    let client = ClientHome::new();
    let mut server = client.serve();
    let mut confirmed = Vec::new();

    for lane in ["ENG", MOVED] {
        as_human(&client, &["lane", "create", "A lane", "--key", lane]).success();
    }

    write_task(&client, "FIRST", &[]).success();
    // Otherwise no one can ask it a question there.
    as_human(
        &client,
        &["grant", "give", "agent", "comment", "--lane", MOVED],
    )
    .success();

    for round in 1..=rounds {
        thread::scope(|scope| {
            let (confirm, confirmations) = mpsc::channel();

            for writer in 0..WRITERS {
                let confirm = confirm.clone();
                let client = &client;

                scope.spawn(move || {
                    let stopped = (1..).find_map(|number| {
                        let name = format!("R{round}W{writer}N{number}");

                        write(client, &name, &confirm).err()
                    });

                    assert_stopped_by_the_kill(&stopped.unwrap());
                });
            }

            drop(confirm);

            // A different number in each round, so that the kill comes at a
            // different moment. Each writer first repeats all its commands at
            // least one time.
            let before_kill = 60 + 7 * (round % 5);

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

    let has = |is_in: fn(&Value) -> bool| confirmed.iter().any(is_in);

    assert!(has(|object| object["lane"]["key"] == MOVED), "no move");
    assert!(has(|object| object.get("scope").is_some()), "no grant");
    assert!(has(|object| object.get("question").is_some()), "no comment");
    assert!(has(|object| object["state"] == "answered"), "no answer");
}

/// Kills the server in each round while many clients send files. The clean-up of the
/// next server then removes what stayed.
fn kill_during_uploads(rounds: usize) {
    let client = ClientHome::new();
    let mut server = client.serve();
    let data = client.home.path("data/trasker/personal/data");
    let [uploads, files] = ["uploads", "files"].map(|name| data.join("artifacts").join(name));
    let mut confirmed = Vec::new();

    as_human(&client, &["lane", "create", "A lane", "--key", "ENG"]).success();
    write_task(&client, "FIRST", &[]).success();

    for round in 1..=rounds {
        // This one can never end, so the kill always leaves at least one file.
        let _open = start_upload(&client);

        wait_until("an upload is in progress", || !names(&uploads).is_empty());

        thread::scope(|scope| {
            let (confirm, confirmations) = mpsc::channel();

            for writer in 0..WRITERS {
                let confirm = confirm.clone();
                let client = &client;

                scope.spawn(move || {
                    let stopped = (1..).find_map(|number| {
                        // Two writers always send the same contents.
                        let contents = format!("{round} {} {number} ", writer / 2).repeat(20_000);
                        let path = client.home.path(&format!("report-{writer}"));

                        fs::write(&path, &contents).unwrap();

                        let finished = add_file(client, &path);

                        if finished.code != Some(0) {
                            return Some(finished);
                        }

                        confirm.send((finished.json(), contents)).unwrap();

                        None
                    });

                    assert_stopped_by_the_kill(&stopped.unwrap());
                });
            }

            drop(confirm);

            let before_kill = 20 + 7 * (round % 5);
            let first: Vec<_> = confirmations.iter().take(before_kill).collect();

            assert_eq!(first.len(), before_kill, "{}", server.log());
            confirmed.extend(first);
            server.kill();
            confirmed.extend(confirmations);
        });

        let left = names(&uploads);

        assert!(
            left.iter()
                .any(|name| name.split('.').next_back() == Some("part")),
            "{left:?}"
        );

        // Otherwise the finished ones stay for one day.
        for name in left {
            File::open(uploads.join(name))
                .unwrap()
                .set_modified(SystemTime::now() - Duration::from_hours(48))
                .unwrap();
        }

        server = client.serve();

        let used: BTreeSet<String> = Connection::open(data.join("store.sqlite3"))
            .unwrap()
            .prepare("SELECT content_hash FROM artifacts")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();

        wait_until("the clean-up removed all unused files", || {
            names(&uploads).is_empty() && names(&files).len() <= used.len()
        });
        assert_eq!(names(&files), used);

        for (artifact, contents) in &confirmed {
            let hash = artifact["content_hash"].as_str().unwrap();

            assert_eq!(hash, hash_of(contents.as_bytes()));
            assert!(used.contains(hash));
        }

        // Also those that no reply confirmed.
        for hash in &used {
            assert_eq!(&hash_of(&fs::read(files.join(hash)).unwrap()), hash);
        }
    }
}

/// Sends a part of a file, and keeps the connection open.
fn start_upload(client: &ClientHome) -> UnixStream {
    let mut stream = UnixStream::connect(client.home.socket("personal")).unwrap();
    let secret = client.home.secret("personal", "human");

    write!(
        stream,
        "POST /v1/uploads HTTP/1.1\r\nHost: test\r\nAuthorization: Bearer {secret}\r\n\
         Content-Length: 100\r\n\r\nstart"
    )
    .unwrap();

    stream
}

fn add_file(client: &ClientHome, path: &Path) -> Finished {
    let path = path.to_str().unwrap();

    as_human(
        client,
        &[
            "artifact", "add", "Report", "--task", "ENG-1", "--file", path, "--usage", "output",
        ],
    )
}

fn names(directory: &Path) -> BTreeSet<String> {
    fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

fn hash_of(contents: &[u8]) -> String {
    FileHash::new(Sha256::digest(contents).into()).to_string()
}

fn as_human(client: &ClientHome, arguments: &[&str]) -> Finished {
    client.run(&[arguments, &["--as", "human", "--json"]].concat())
}

/// The lane of the tasks that moved.
const MOVED: &str = "MOVED";

/// Makes a lane, a grant and a task, moves the task, and writes a comment, a
/// question and its answer. Most of them have many rows or many events, so a
/// half-saved one is easy to see. It gives the command that did not succeed.
fn write(client: &ClientHome, name: &str, confirm: &Sender<Value>) -> Result<(), Finished> {
    let send = |finished: Finished| {
        if finished.code != Some(0) {
            return Err(finished);
        }

        let object = finished.json();

        confirm.send(object.clone()).unwrap();

        Ok(object)
    };

    send(as_human(client, &["lane", "create", name, "--key", name]))?;
    send(as_human(
        client,
        &["grant", "give", "agent", "submit", "--lane", name],
    ))?;

    let task = send(write_task(client, name, &["--blocked-by", "ENG-1"]))?;
    let key = task["key"].as_str().unwrap();

    send(as_human(
        client,
        &["task", "move-lane", key, MOVED, "--yes"],
    ))?;

    let comment = format!("{name}: ask @agent");
    let question = format!("{name}: is it complete?");
    let answer = format!("{name}: yes, @agent did it in #ENG-1");

    send(as_human(client, &["comment", "add", key, &comment]))?;

    let asked = send(as_human(
        client,
        &["question", "ask", key, &question, "--to", "agent"],
    ))?;
    let id = asked["id"].as_str().unwrap();

    send(as_human(
        client,
        &["question", "reply", id, &answer, "--accept"],
    ))?;

    Ok(())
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
    // The preview of a move comes before the error.
    let error = finished.stderr.lines().last().unwrap();
    let error: Value = serde_json::from_str(error).unwrap();
    let code = error["error"]["code"].as_str().unwrap();

    assert!(
        ["server_unreachable", "outcome_unknown"].contains(&code),
        "{finished:?}"
    );
}

fn show(client: &ClientHome, path: &str) -> Value {
    let authorization = format!("Bearer {}", client.home.secret("personal", "human"));
    let headers = [("Authorization", authorization.as_str())];

    request(&client.home.socket("personal"), "GET", path, &headers, "")
        .unwrap()
        .body
}

/// `object` is the reply that confirmed the change.
fn assert_exists(client: &ClientHome, store: &Connection, object: &Value) {
    let id = object["id"].as_str().unwrap();
    let text = |query| -> String { store.query_row(query, [id], |row| row.get(0)).unwrap() };

    if object.get("statuses").is_some() {
        assert_eq!(object["name"], text("SELECT name FROM lanes WHERE id = ?1"));

        return;
    }

    if object.get("scope").is_some() {
        let lane = text("SELECT lane_id FROM grants WHERE id = ?1 AND NOT is_revoked");

        assert_eq!(object["scope"]["id"], lane);
        assert_eq!(
            object["level"],
            text("SELECT level FROM grants WHERE id = ?1")
        );

        return;
    }

    if object.get("question").is_some() {
        assert_eq!(
            object["body"],
            text("SELECT body FROM comments WHERE id = ?1")
        );

        return;
    }

    if let Some(replies) = object.get("replies") {
        let shown = show(client, &format!("/v1/questions/{id}"));

        if replies.as_array().unwrap().is_empty() {
            // The answer has its own reply.
            assert_eq!(object["body"], shown["body"]);
        } else {
            assert_eq!(*object, shown);
        }

        return;
    }

    let shown = show(client, &format!("/v1/tasks/{id}"));
    let mut expected = object.clone();

    // The comments and the question came after this reply.
    for field in ["comment_count", "open_questions"] {
        expected[field] = shown[field].clone();
    }

    // The task moved after this reply. The move has its own reply, or the kill
    // stopped it.
    if object["lane"]["key"] == "ENG" && shown["lane"]["key"] == MOVED {
        assert!(shown["version"].as_i64() > object["version"].as_i64());

        for field in ["key", "lane", "status", "version", "updated_at"] {
            expected[field] = shown[field].clone();
        }
    }

    assert_eq!(shown, expected);
}

/// Each query finds the objects with one problem.
const PROBLEMS: [(&str, &str); 15] = [
    (
        "an object without its one event",
        "SELECT id FROM (
                 SELECT id, 'task.created' AS type FROM tasks
                 UNION ALL SELECT id, 'lane.created' FROM lanes
                 UNION ALL SELECT id, 'status.created' FROM statuses
                 UNION ALL SELECT id, 'relation.added' FROM relations
                 UNION ALL SELECT id, 'grant.given' FROM grants
                 UNION ALL SELECT target_id, 'task.blocked' FROM relations WHERE type = 'blocks'
                 UNION ALL SELECT id, 'comment.added' FROM comments WHERE question_state IS NULL
                 UNION ALL SELECT id, 'comment.mentioned' FROM comments
                 WHERE question_state IS NULL
                 UNION ALL SELECT id, 'question.asked' FROM comments
                 WHERE question_state IS NOT NULL
             ) AS object
             WHERE (SELECT count(*) FROM events
                    WHERE subject_id = object.id AND type = object.type) <> 1",
    ),
    (
        "an event without its object",
        "SELECT subject_id FROM events
             WHERE type IN (
                 'task.created', 'lane.created', 'status.created', 'relation.added', 'grant.given',
                 'comment.added', 'comment.mentioned', 'question.asked', 'question.replied',
                 'question.answered'
             )
             AND subject_id NOT IN (
                 SELECT id FROM tasks UNION ALL SELECT id FROM lanes
                 UNION ALL SELECT id FROM statuses UNION ALL SELECT id FROM relations
                 UNION ALL SELECT id FROM grants UNION ALL SELECT id FROM comments
             )",
    ),
    (
        "an answer without its reply, its mention or its events",
        "SELECT id FROM (
                 SELECT id, question_state = 'answered' AS is_answered,
                     last_reply_id IS answer_id AS is_last_reply,
                     (SELECT count(*) FROM comments AS replies
                      WHERE parent_id = questions.id) AS replies,
                     (SELECT count(*) FROM comments AS replies
                      WHERE parent_id = questions.id AND id = questions.answer_id) AS answers,
                     (SELECT count(*) FROM relations
                      WHERE source_id = task_id AND type = 'mentions') AS mentions,
                     (SELECT count(*) FROM events
                      WHERE subject_id = questions.id AND type = 'question.replied') AS replied,
                     (SELECT count(*) FROM events
                      WHERE subject_id = questions.id AND type = 'question.answered') AS answered
                 FROM comments AS questions WHERE question_state IS NOT NULL
             )
             WHERE NOT is_last_reply OR is_answered <> replies OR is_answered <> answers
                 OR is_answered <> mentions OR is_answered <> replied OR is_answered <> answered",
    ),
    (
        "a text that search does not find",
        "SELECT id FROM (SELECT id FROM tasks UNION ALL SELECT id FROM comments)
             WHERE id NOT IN (SELECT object_id FROM search_entries)",
    ),
    (
        "a move without its new lane, its old key or its one event",
        "SELECT id FROM (
                 SELECT tasks.id, lanes.key = 'MOVED' AS has_lane,
                     (SELECT count(*) FROM old_task_keys WHERE task_id = tasks.id) AS old_keys,
                     (SELECT count(*) FROM events
                      WHERE subject_id = tasks.id AND type = 'task.lane_changed') AS moves
                 FROM tasks JOIN lanes ON lanes.id = lane_id
             )
             WHERE old_keys <> has_lane OR moves <> has_lane",
    ),
    (
        "a task with the status of a different lane",
        "SELECT tasks.id FROM tasks JOIN statuses ON statuses.id = status_id
             WHERE statuses.lane_id <> tasks.lane_id",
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
             WHERE title <> 'FIRST' AND id NOT IN (
                 SELECT target_id FROM relations WHERE type = 'blocks'
             )",
    ),
    (
        "a lane without its seven statuses",
        "SELECT id FROM lanes
             WHERE (SELECT count(*) FROM statuses WHERE lane_id = lanes.id) <> 7",
    ),
    (
        "a lane that can give a number again",
        "SELECT lanes.id FROM lanes JOIN task_keys ON task_keys.lane_id = lanes.id
             WHERE task_keys.number >= lanes.next_task_number",
    ),
    (
        "a command that was saved two times",
        "SELECT title FROM tasks GROUP BY title HAVING count(*) > 1
             UNION ALL SELECT body FROM comments GROUP BY body HAVING count(*) > 1
             UNION ALL SELECT lane_id FROM grants WHERE lane_id IS NOT NULL
             GROUP BY lane_id HAVING count(*) > 1",
    ),
    (
        "a missing row",
        "SELECT \"table\" FROM pragma_foreign_key_check",
    ),
    (
        "a damaged file",
        "SELECT integrity_check FROM pragma_integrity_check WHERE integrity_check <> 'ok'",
    ),
];

/// Also finds the changes that no reply confirmed.
fn assert_nothing_is_half_saved(store: &Connection) {
    for (problem, query) in PROBLEMS {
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

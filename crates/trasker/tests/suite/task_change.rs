//! The commands that change a task.

use std::{
    io::{Read, Write},
    os::unix::net::UnixListener,
    thread,
};

use serde_json::{Value, json};

use crate::{
    client::http_reply,
    client_home::{ClientHome, Finished, finish},
    task::{as_human, create, with_input, with_lane},
};

/// The version in the JSON of a task, as an argument.
fn version(task: &Value) -> String {
    task["version"].as_i64().unwrap().to_string()
}

fn update(client: &ClientHome, flags: &[&str]) -> Finished {
    as_human(client, &[&["task", "update", "eng-1"], flags].concat())
}

fn set_status(client: &ClientHome, flags: &[&str]) -> Finished {
    as_human(client, &[&["task", "set-status", "eng-1"], flags].concat())
}

fn show(client: &ClientHome) -> Value {
    as_human(client, &["task", "show", "ENG-1", "--json"]).json()
}

#[test]
fn an_update_with_the_version_changes_the_task_and_prints_the_new_version() {
    let (client, _server) = with_lane();
    let before = create(&client, &["--description", "It fails."]);
    let updated = update(
        &client,
        &[
            "--version",
            &version(&before),
            "--title",
            "Fix the login",
            "--description",
            "It fails\non a phone.",
            "--priority",
            "urgent",
            "--due-at",
            "2026-12-31T17:00:00+01:00",
        ],
    )
    .success();
    let after = show(&client);

    assert_eq!(after["title"], "Fix the login");
    assert_eq!(after["description"], "It fails\non a phone.");
    assert_eq!(after["priority"], "urgent");
    assert_eq!(after["due_at"], "2026-12-31T16:00:00.000Z");
    assert_ne!(after["version"], before["version"]);
    assert!(updated.starts_with("ENG-1  Fix the login\n"), "{updated}");
    assert!(
        updated.ends_with(&format!("\n  Version: {}\n", after["version"])),
        "{updated}"
    );
    assert!(!updated.contains("on a phone"), "{updated}");

    let from_input = with_input(
        &client,
        b"# Plan\n",
        &[
            "task",
            "update",
            "ENG-1",
            "--version",
            &version(&after),
            "--description",
            "-",
            "--json",
        ],
    );

    assert_eq!(from_input.json()["description"], "# Plan\n");
}

#[test]
fn a_new_title_or_description_needs_the_version() {
    let (client, _server) = with_lane();
    let before = create(&client, &["--description", "It fails."]);

    for flags in [
        &["--title", "Fix the login"][..],
        &["--description", "Now"],
        &["--clear", "description"],
        &["--priority", "low", "--title", "Fix the login"],
    ] {
        let refused = update(&client, flags);

        refused.assert_error(2, "version_required");
        assert!(refused.stderr.contains("trasker task show ENG-1"));
    }

    assert_eq!(show(&client), before);
}

#[test]
fn other_changes_read_the_version_if_the_caller_does_not_give_it() {
    let (client, _server) = with_lane();

    create(&client, &[]);
    update(&client, &["--priority", "high"]).success();
    update(&client, &["--due-at", "2026-12-31T16:00:00Z"]).success();

    let task = show(&client);

    assert_eq!(task["priority"], "high");
    assert_eq!(task["due_at"], "2026-12-31T16:00:00.000Z");

    update(&client, &["--clear", "due-at"]).success();
    assert_eq!(show(&client)["due_at"], Value::Null);
}

#[test]
fn an_empty_value_is_refused_and_changes_nothing() {
    let (client, _server) = with_lane();
    let before = create(&client, &["--due-at", "2026-12-31T16:00:00Z"]);
    let version = version(&before);

    for flags in [
        &["--due-at", ""][..],
        &["--title", ""],
        &["--description", ""],
        &["--clear", ""],
        &["--clear", "title"],
        &["--clear", "due-at", "--due-at", "2026-12-31"],
    ] {
        update(&client, &[&["--version", &version], flags].concat())
            .assert_error(2, "invalid_value");
    }

    // The help and the error name the fields that a caller can clear.
    let refused = update(&client, &["--clear", "title"]);

    assert!(refused.stderr.contains("description, due-at"));
    assert_eq!(show(&client), before);
}

#[test]
fn a_status_comes_from_its_name_in_any_case_or_its_type() {
    let (client, _server) = with_lane();
    let task = create(&client, &[]);
    let status = |finished: Finished| finished.json()["status"]["name"].clone();

    assert_eq!(
        status(set_status(&client, &["in progress", "--json"])),
        "In Progress"
    );
    assert_eq!(
        status(set_status(&client, &["--type", "done", "--json"])),
        "Done"
    );

    let done = show(&client);

    // The task has this status, so the version stays the same.
    assert_eq!(set_status(&client, &["DONE", "--json"]).json(), done);

    set_status(&client, &["Doing"]).assert_error(1, "not_found");
    set_status(&client, &[]).assert_error(2, "invalid_value");
    set_status(&client, &["Done", "--type", "done"]).assert_error(2, "invalid_value");

    let refused = set_status(&client, &["Todo", "--version", &version(&task)]);

    refused.assert_error(1, "version_conflict");
    assert!(
        refused
            .stderr
            .contains("\n  status, by greg-joy, less than a minute ago\n"),
        "{refused:?}"
    );
    assert_eq!(show(&client), done);
}

/// The other change can be a reason not to do this one. The false server closes
/// its socket after two requests, so a third one gives a different error.
#[test]
fn the_client_sends_the_version_that_it_read_and_never_repeats_after_a_conflict() {
    let client = ClientHome::new();
    let path = client.home.path("other-socket");
    let listener = UnixListener::bind(&path).unwrap();
    let conflict = json!({"error": {
        "class": "conflict",
        "code": "version_conflict",
        "message": "ENG-1 changed.",
        "details": {},
    }});
    let replies = [
        http_reply("200 OK", &json!({"version": 41}).to_string()),
        http_reply("409 Conflict", &conflict.to_string()),
    ];
    let requests = thread::spawn(move || {
        replies.map(|reply| {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = vec![0; 10_000];
            let size = stream.read(&mut request).unwrap();

            stream.write_all(reply.as_bytes()).unwrap();
            String::from_utf8(request[..size].to_vec()).unwrap()
        })
    });
    let refused = finish(
        client
            .command(&["task", "set-status", "ENG-1", "Done"])
            .env("TRASKER_CONNECTION", format!("unix://{}", path.display()))
            .env("TRASKER_TOKEN", "secret"),
    );
    let [read, write] = requests.join().unwrap();

    refused.assert_error(1, "version_conflict");
    assert!(read.starts_with("GET /v1/tasks/ENG-1 "), "{read}");
    assert!(
        write.starts_with("POST /v1/tasks/ENG-1/set-status "),
        "{write}"
    );
    assert!(write.contains("\"version\":41"), "{write}");
}

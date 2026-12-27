//! The commands that change the holder of a task.

use std::thread;

use serde_json::Value;

use crate::{
    client_home::{ClientHome, Finished, finish},
    task::{as_human, create, with_lane},
};

fn show(client: &ClientHome) -> Value {
    as_human(client, &["task", "show", "ENG-1", "--json"]).json()
}

/// Runs a command as the human in a session.
fn in_session(client: &ClientHome, session: &str, arguments: &[&str]) -> Finished {
    as_human(client, &[arguments, &["--session", session]].concat())
}

#[test]
fn a_take_prints_the_full_task_and_a_list_shows_the_holder() {
    let (client, _server) = with_lane();
    let before = create(&client, &["--description", "It fails."]);
    let taken = in_session(&client, "build 1", &["task", "take", "eng-1"]);

    assert_eq!(taken.stderr, "");

    let taken = taken.success();

    assert!(taken.starts_with("ENG-1  Fix login\n"), "{taken}");
    assert!(
        taken.contains(
            "\n  Assignee: greg-joy (held for less than a minute in the session build 1)\n"
        ),
        "{taken}"
    );
    assert!(
        taken.ends_with(&format!(
            "\n  Version: {}\n\nIt fails.\n",
            before["version"]
        )),
        "{taken}"
    );
    assert_eq!(
        as_human(&client, &["task", "list"]).success(),
        "ENG-1       medium  Fix login  (Todo, held by greg-joy for less than a minute in the \
         session build 1, has a description)\n"
    );

    as_human(&client, &["task", "assign", "ENG-1", "greg-joy"]).success();
    assert_eq!(
        as_human(&client, &["task", "list"]).success(),
        "ENG-1       medium  Fix login  (Todo, reserved for greg-joy, has a description)\n"
    );
    assert!(
        as_human(&client, &["task", "show", "ENG-1"])
            .success()
            .contains("\n  Assignee: greg-joy (reserved)\n")
    );
}

#[test]
fn two_sessions_take_one_task_and_only_one_succeeds() {
    let (client, _server) = with_lane();

    create(&client, &[]);

    let mut results = thread::scope(|scope| {
        ["one", "two"]
            .map(|session| {
                let client = &client;

                scope.spawn(move || in_session(client, session, &["task", "take", "ENG-1"]))
            })
            .map(|worker| worker.join().unwrap())
    });

    results.sort_by_key(|result| result.code);

    let [taken, refused] = results;
    let holder = show(&client)["assignee_session"]
        .as_str()
        .unwrap()
        .to_owned();

    assert!(taken.success().contains(&format!("the session {holder})")));
    refused.assert_error(1, "task_held");
    assert!(
        refused.stderr.contains(&format!(
            "ENG-1 is held by greg-joy for less than a minute in the session {holder}."
        )),
        "{refused:?}"
    );
}

#[test]
fn a_take_without_a_session_prints_a_warning_and_cannot_be_repeated() {
    let (client, _server) = with_lane();

    create(&client, &[]);

    let take = || as_human(&client, &["task", "take", "ENG-1"]);
    let taken = take();

    assert!(
        taken
            .stderr
            .starts_with("Notice: Without a session name, this hold belongs to no session"),
        "{taken:?}"
    );
    assert_eq!(taken.code, Some(0));

    let refused = take();

    refused.assert_error(1, "task_held");
    assert!(!refused.stderr.contains("Notice"), "{refused:?}");

    // The variable gives a session too, so there is no warning.
    let refused = finish(
        client
            .command(&["task", "take", "ENG-1", "--as", "human"])
            .env("TRASKER_WORKSPACE", "personal")
            .env("TRASKER_SESSION", "one"),
    );

    assert!(!refused.stderr.contains("Notice"), "{refused:?}");
}

#[test]
fn a_release_of_a_different_session_needs_the_holder_that_the_caller_read() {
    let (client, _server) = with_lane();

    create(&client, &[]);
    in_session(&client, "one", &["task", "take", "ENG-1"]).success();

    let held = show(&client);
    let taken_at = held["taken_at"].as_str().unwrap();

    let plain = ["task", "release", "ENG-1", "--reason", "The first stopped"];

    for refused in [
        in_session(&client, "two", &plain),
        as_human(&client, &plain),
    ] {
        refused.assert_error(2, "holder_required");
    }

    assert_eq!(show(&client), held);

    // A new session can still continue the work of an old one.
    let expected = [
        "--expected-assignee",
        "greg-joy",
        "--expected-session",
        "one",
        "--expected-taken-at",
        taken_at,
    ];

    in_session(&client, "two", &[&plain[..], &expected].concat()).success();
    assert_eq!(show(&client)["assignee"], Value::Null);
    in_session(&client, "two", &["task", "take", "ENG-1"]).success();

    let newer = show(&client);
    let late = [&plain[..3], &expected].concat();

    in_session(&client, "one", &late).assert_error(1, "holder_changed");
    in_session(&client, "one", &plain).assert_error(2, "holder_required");
    as_human(
        &client,
        &[
            "task",
            "assign",
            "ENG-1",
            "greg-joy",
            "--expected-unassigned",
        ],
    )
    .assert_error(1, "holder_changed");
    assert_eq!(show(&client), newer);

    // A part of the holder would be a mistake that the server cannot see.
    for flags in [
        &["--expected-session", "one"][..],
        &["--expected-taken-at", taken_at],
        &["--expected-assignee", "greg-joy", "--expected-unassigned"],
    ] {
        as_human(&client, &[&late[..3], flags].concat()).assert_error(2, "invalid_value");
    }

    in_session(&client, "two", &plain).success();
    assert_eq!(show(&client)["assignee"], Value::Null);
}

#[test]
fn a_release_without_the_expected_holder_ends_a_reservation() {
    let (client, _server) = with_lane();

    create(&client, &[]);
    as_human(&client, &["task", "assign", "ENG-1", "greg-joy"]).success();
    in_session(&client, "one", &["task", "release", "ENG-1"]).success();
    assert_eq!(show(&client)["assignee"], Value::Null);
}

#[test]
fn an_actor_without_work_cannot_get_a_task() {
    let (client, _server) = with_lane();

    create(&client, &[]);
    as_human(&client, &["task", "assign", "ENG-1", "agent"]).assert_error(1, "actor_lacks_access");
}

#[test]
fn a_status_change_can_also_release_the_task() {
    let (client, _server) = with_lane();

    create(&client, &[]);
    in_session(&client, "one", &["task", "take", "ENG-1"]).success();

    let set_status = |flags: &[&str]| {
        in_session(
            &client,
            "one",
            &[&["task", "set-status", "ENG-1"], flags, &["--json"]].concat(),
        )
    };
    let started = set_status(&["In Progress"]).json();

    assert_eq!(started["assignee_session"], "one");

    let refused = as_human(
        &client,
        &[
            "task",
            "set-status",
            "ENG-1",
            "Todo",
            "--expected-unassigned",
        ],
    );

    refused.assert_error(2, "invalid_value");
    assert_eq!(show(&client), started);

    in_session(
        &client,
        "two",
        &["task", "set-status", "ENG-1", "In Review", "--release"],
    )
    .assert_error(2, "holder_required");
    assert_eq!(show(&client), started);

    let reviewed = set_status(&["In Review", "--release"]).json();

    assert_eq!(reviewed["status"]["name"], "In Review");
    assert_eq!(reviewed["assignee"], Value::Null);

    in_session(&client, "one", &["task", "take", "ENG-1"]).success();
    assert_eq!(set_status(&["Done"]).json()["assignee"], Value::Null);
    in_session(&client, "one", &["task", "take", "ENG-1"]).assert_error(1, "task_closed");
}

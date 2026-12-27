//! `trasker task next`, with both real programs.

use std::{collections::BTreeSet, thread};

use rusqlite::Connection;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    client_home::{ClientHome, Finished},
    init::{AS_HUMAN, repository, run_in},
    takes::{Given, assert_each_was_given_once},
    task::{as_human, create, with_lane},
};

const SESSIONS: usize = 8;
const READY: usize = 20;

fn next(client: &ClientHome, flags: &[&str]) -> Finished {
    as_human(
        client,
        &[&["task", "next", "--session", "one"], flags].concat(),
    )
}

#[test]
fn next_prints_the_full_task_that_it_took() {
    let (client, _server) = with_lane();

    create(&client, &[]);
    create(
        &client,
        &[
            "--priority",
            "high",
            "--parent",
            "ENG-1",
            "--description",
            "It fails.",
        ],
    );

    let taken = next(&client, &[]);

    assert_eq!(taken.stderr, "");

    let taken = taken.success();

    assert!(taken.starts_with("ENG-2  Fix login\n"), "{taken}");
    assert!(taken.contains("\n  Parent: ENG-1 (Fix login)\n"), "{taken}");
    assert!(
        taken.contains("held for less than a minute in the session one"),
        "{taken}"
    );
    assert!(taken.contains("\n  Version: "), "{taken}");
    assert!(taken.ends_with("\n\nIt fails.\n"), "{taken}");

    let shown = as_human(&client, &["task", "show", "ENG-2", "--json"]).json();

    assert_eq!(shown["assignee_session"], "one");
}

/// `ENG-1` is not ready, because its sub-task is open.
#[test]
fn with_nothing_to_take_next_succeeds_with_the_exit_code_3() {
    let (client, _server) = with_lane();

    create(&client, &[]);
    create(&client, &["--parent", "ENG-1"]);

    assert_eq!(next(&client, &["--json"]).json()["task"]["key"], "ENG-2");

    let nothing = next(&client, &["--json"]);

    assert_eq!((nothing.code, nothing.stderr.as_str()), (Some(3), ""));
    assert_eq!(
        serde_json::from_str::<Value>(&nothing.stdout).unwrap(),
        json!({"task": null})
    );

    let nothing = next(&client, &[]);

    assert_eq!((nothing.code, nothing.stderr.as_str()), (Some(3), ""));
    assert_eq!(nothing.stdout, "No task is ready.\n");
}

#[test]
fn next_without_a_session_prints_a_warning() {
    let (client, _server) = with_lane();
    let nothing = as_human(&client, &["task", "next"]);

    // No hold started, so there is nothing to warn about.
    assert_eq!((nothing.code, nothing.stderr.as_str()), (Some(3), ""));

    create(&client, &[]);

    let taken = as_human(&client, &["task", "next"]);

    assert!(
        taken
            .stderr
            .starts_with("Notice: Without a session name, this hold belongs to no session"),
        "{taken:?}"
    );
    assert!(taken.success().starts_with("ENG-1"));
}

#[test]
fn next_uses_the_lane_of_the_directory_unless_a_flag_selects_others() {
    let client = ClientHome::new();
    let _server = client.serve();
    let shop = repository(&client, "Sites/shop");
    let elsewhere = repository(&client, "elsewhere");

    run_in(&client, &shop, &AS_HUMAN).success();
    as_human(&client, &["lane", "create", "A lane", "--key", "ENG"]).success();
    as_human(&client, &["lane", "create", "A lane", "--key", "OPS"]).success();

    for (lane, priority) in [
        ("SHOP", "low"),
        ("ENG", "urgent"),
        ("ENG", "high"),
        ("OPS", "medium"),
        ("OPS", "low"),
    ] {
        as_human(
            &client,
            &[
                "task",
                "create",
                "Work",
                "--lane",
                lane,
                "--priority",
                priority,
            ],
        )
        .success();
    }

    let next = |flags: &[&str]| {
        let command = ["task", "next", "--as", "human", "--session", "one"];

        run_in(&client, &shop, &[&command, flags].concat())
    };
    let assert_takes = |flags: &[&str], task: &str| {
        let taken = next(flags).success();

        assert!(taken.starts_with(task), "{flags:?}: {taken}");
    };

    assert_takes(&["--lane", "ops"], "OPS-1");
    assert_takes(&["--lane", "SHOP", "--lane", "OPS"], "SHOP-1");
    assert_eq!(next(&[]).code, Some(3));
    assert_takes(&["--all-lanes"], "ENG-1");
    next(&["--all-lanes", "--lane", "ENG"]).assert_error(2, "invalid_value");

    // Without a connected directory, all lanes.
    let outside = client
        .command(&["task", "next", "--as", "human", "--session", "one"])
        .current_dir(&elsewhere)
        .env("TRASKER_WORKSPACE", "personal")
        .output()
        .unwrap();

    assert!(Finished::new(&outside).success().starts_with("ENG-2"));
}

/// `docs/design/testing.md`, "Parallel work".
#[test]
fn many_processes_that_ask_at_the_same_time_each_get_different_tasks() {
    let (client, _server) = with_lane();
    let ready: BTreeSet<Uuid> = (0..READY)
        .map(|_| {
            let task = create(&client, &[]);

            task["id"].as_str().unwrap().parse().unwrap()
        })
        .collect();

    // Not ready: a blocked task, and one in a different status.
    create(&client, &["--priority", "urgent", "--blocked-by", "ENG-1"]);
    create(&client, &["--priority", "urgent", "--type", "backlog"]);

    let given: Vec<_> = thread::scope(|scope| {
        let workers: Vec<_> = (0..SESSIONS)
            .map(|number| {
                let client = &client;

                scope.spawn(move || take_until_none_is_ready(client, &format!("build {number}")))
            })
            .collect();

        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap())
            .collect()
    });
    let store =
        Connection::open(client.home.path("data/trasker/personal/data/store.sqlite3")).unwrap();

    assert_each_was_given_once(&store, &ready, &given);
}

fn take_until_none_is_ready(client: &ClientHome, session: &str) -> Vec<Given> {
    let mut given = Vec::new();

    loop {
        let taken = as_human(client, &["task", "next", "--session", session, "--json"]);

        if taken.code == Some(3) {
            return given;
        }

        given.push(Given {
            session: session.to_owned(),
            task: serde_json::from_value(taken.json()["task"].take()).unwrap(),
        });
    }
}

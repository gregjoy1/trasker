//! The move of a task to a different lane, with its warning.

use serde_json::Value;

use crate::{
    client_home::{ClientHome, Finished},
    home::run_in_terminal,
    task::{as_human, create, with_lane},
};

fn move_lane(client: &ClientHome, flags: &[&str]) -> Finished {
    as_human(client, &[&["task", "move-lane", "eng-1"], flags].concat())
}

fn show(client: &ClientHome) -> Value {
    as_human(client, &["task", "show", "ENG-1", "--json"]).json()
}

/// Adds the lane `OPS`.
fn add_ops(client: &ClientHome) {
    as_human(client, &["lane", "create", "Operations", "--key", "OPS"]).success();
}

fn assert_warns(finished: &Finished) {
    for text in [
        "Move ENG-1 to the lane OPS.",
        "All readers of OPS can then read the full history",
        "loses the labels of its old lane",
        "the task is released",
    ] {
        assert!(finished.stderr.contains(text), "{finished:?}");
    }
}

#[test]
fn with_yes_the_task_moves_and_its_old_key_still_finds_it() {
    let (client, _server) = with_lane();

    add_ops(&client);

    let before = create(&client, &[]);
    let version = before["version"].to_string();
    let moved = move_lane(
        &client,
        &["ops", "--type", "review", "--version", &version, "--yes"],
    );

    assert_warns(&moved);

    let text = moved.success();
    let after = show(&client);

    assert!(text.starts_with("OPS-1  Fix login\n"), "{text}");
    assert!(
        text.contains(&format!("Version: {}", after["version"])),
        "{text}"
    );
    assert_eq!(after["id"], before["id"]);
    assert_eq!(after["key"], "OPS-1");
    assert_eq!(after["status"]["name"], "In Review");

    // The version is an old one now.
    let refused = move_lane(&client, &["ENG", "--version", &version, "--yes"]);

    refused.assert_error(1, "version_conflict");
    assert!(
        refused.stderr.contains("  lane, by greg-joy"),
        "{refused:?}"
    );

    // Without a version, the client reads it.
    let back = move_lane(&client, &["ENG", "--status", "Backlog", "--yes", "--json"]);
    let back: Value = serde_json::from_str(&back.stdout).unwrap();

    assert_eq!(
        (&back["key"], &back["status"]["name"]),
        (&"ENG-2".into(), &"Backlog".into())
    );
}

#[test]
fn without_a_terminal_a_move_needs_yes() {
    let (client, _server) = with_lane();

    add_ops(&client);

    let before = create(&client, &[]);
    let refused = move_lane(&client, &["OPS"]);

    refused.assert_error(1, "confirmation_required");
    assert!(refused.stderr.contains("--yes"));
    assert_warns(&refused);
    assert_eq!(show(&client), before);
}

#[test]
fn in_a_terminal_a_move_asks_first() {
    let (client, _server) = with_lane();

    add_ops(&client);

    let before = create(&client, &[]);
    let answer = |answer: &str| {
        let arguments = ["task", "move-lane", "ENG-1", "OPS", "--as", "human"];
        let mut command = client.command(&arguments);

        command.env("TRASKER_WORKSPACE", "personal");

        Finished::new(&run_in_terminal(&mut command, answer))
    };

    for no in ["\n", "n\n"] {
        let declined = answer(no);

        assert_warns(&declined);
        assert!(declined.stderr.contains("Move the task? [y/N]"));
        assert!(declined.stderr.contains("confirmation_required: "));
        assert_eq!(declined.code, Some(1));
    }

    assert_eq!(show(&client), before);
    answer("y\n").success();
    assert_eq!(show(&client)["key"], "OPS-1");
}

#[test]
fn a_move_to_the_same_lane_asks_nothing_and_refuses_a_different_status() {
    let (client, _server) = with_lane();
    let before = create(&client, &[]);
    let version = before["version"].to_string();
    let lane = before["lane"]["id"].as_str().unwrap();

    for flags in [
        &["eng"][..],
        &[lane],
        &["ENG", "--status", "Todo"],
        &["ENG", "--type", "todo"],
        &["ENG", "--version", &version],
    ] {
        let moved = move_lane(&client, flags);

        assert_eq!(moved.stderr, "", "{flags:?}");
        assert!(moved.success().starts_with("ENG-1  Fix login\n"));
    }

    for flags in [["ENG", "--status", "Backlog"], ["ENG", "--type", "backlog"]] {
        let refused = move_lane(&client, &flags);

        refused.assert_error(1, "already_in_lane");
        assert_eq!(refused.stderr.lines().count(), 1, "{refused:?}");
        assert!(refused.stderr.contains("ENG-1 is already in the lane ENG"));
        assert!(refused.stderr.contains("trasker task set-status ENG-1"));
    }

    move_lane(&client, &["ENG", "--status", "Doing"]).assert_error(1, "not_found");
    move_lane(&client, &["ENG", "--version", "1"]).assert_error(1, "version_conflict");
    assert_eq!(show(&client), before);
}

#[test]
fn a_repeat_of_a_move_gives_the_first_result() {
    let (client, _server) = with_lane();

    add_ops(&client);

    let version = create(&client, &[])["version"].to_string();
    let request = ["OPS", "--version", &version, "--request-id", "one"];
    let first = move_lane(&client, &[&request[..], &["--yes"]].concat()).success();
    // The task is in `OPS` now, so there is nothing to ask.
    let repeat = move_lane(&client, &request);

    assert_eq!(repeat.stderr.lines().count(), 1, "{repeat:?}");
    assert!(
        repeat
            .stderr
            .starts_with("Notice: The server did this command before")
    );
    assert_eq!(repeat.success(), first);
}

#[test]
fn a_repeat_of_a_move_to_a_hidden_lane_gives_the_first_result() {
    let (client, _server) = with_lane();

    add_ops(&client);

    for (level, lane) in [("admin", "ENG"), ("submit", "OPS")] {
        as_human(&client, &["grant", "give", "agent", level, "--lane", lane]).success();
    }

    let version = create(&client, &[])["version"].to_string();
    let request = ["task", "move-lane", "ENG-1", "OPS", "--version", &version];
    let request = [&request[..], &["--request-id", "one", "--yes"]].concat();
    let first = client.run(&request).success();

    client
        .run(&["task", "show", "ENG-1"])
        .assert_error(1, "not_found");

    let repeat = client.run(&request);

    assert_warns(&repeat);
    assert_eq!(repeat.success(), first);
}

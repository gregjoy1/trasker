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

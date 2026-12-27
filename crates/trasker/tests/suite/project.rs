//! The commands for projects.

use serde_json::Value;

use crate::{
    client_home::{ClientHome, Finished},
    task::{as_human, with_input, with_lane},
};

fn project(client: &ClientHome, arguments: &[&str]) -> Finished {
    as_human(client, &[&["project"], arguments].concat())
}

#[test]
fn a_human_makes_a_project_changes_it_and_ends_it() {
    let client = ClientHome::new();
    let _server = client.serve();

    assert_eq!(project(&client, &["list"]).success(), "No projects.\n");
    assert_eq!(
        project(&client, &["create", "Launch"]).success(),
        "planned   Launch\n"
    );

    // Each command finds the project by its name, in any case.
    assert_eq!(
        project(&client, &["set-status", "launch", "active"]).success(),
        "active    Launch\n"
    );
    assert_eq!(
        project(&client, &["update", "LAUNCH", "--name", "Open the shop"]).success(),
        "active    Open the shop\n"
    );
    project(&client, &["set-status", "Open the shop", "done"]).success();
    assert_eq!(
        project(&client, &["archive", "Open the shop"]).success(),
        "done      Open the shop  (archived)\n"
    );
    assert_eq!(project(&client, &["list"]).success(), "No projects.\n");
    assert_eq!(
        project(&client, &["list", "--archived"]).success(),
        "done      Open the shop  (archived)\n"
    );
    assert_eq!(
        project(&client, &["restore", "open the shop"]).success(),
        "done      Open the shop\n"
    );

    project(&client, &["create", "OPEN THE SHOP"]).assert_error(1, "name_taken");
    project(&client, &["set-status", "Open the shop", "paused"]).assert_error(2, "invalid_value");
}

#[test]
fn show_prints_the_description_and_an_update_can_remove_the_values() {
    let client = ClientHome::new();
    let _server = client.serve();
    let text = b"# Outcome\n\nThe shop is open.\n";

    with_input(
        &client,
        text,
        &[
            "project",
            "create",
            "Launch",
            "--description",
            "-",
            "--target-at",
            "2026-12-31T17:00:00+01:00",
        ],
    )
    .success();

    let shown = project(&client, &["show", "launch", "--json"]).json();
    let id = shown["id"].as_str().unwrap();

    assert_eq!(shown["description"], "# Outcome\n\nThe shop is open.\n");
    assert_eq!(shown["target_at"], "2026-12-31T16:00:00.000Z");

    let shown = project(&client, &["show", id]).success();

    assert!(
        shown.starts_with("planned   Launch  (target 2026-12-31T"),
        "{shown}"
    );
    assert!(
        shown.contains(")\n\n# Outcome\n\nThe shop is open.\n"),
        "{shown}"
    );

    let clear = ["--clear", "description", "--clear", "target-at"];
    let updated = project(
        &client,
        &[&["update", id][..], &clear, &["--json"]].concat(),
    )
    .json();

    assert_eq!(updated["description"], Value::Null);
    assert_eq!(updated["target_at"], Value::Null);
    project(
        &client,
        &[
            "update",
            id,
            "--target-at",
            "2026-12-31",
            "--clear",
            "target-at",
        ],
    )
    .assert_error(2, "invalid_value");
}

#[test]
fn a_task_gets_a_project_and_an_update_can_remove_it() {
    let (client, _server) = with_lane();

    project(&client, &["create", "Launch"]).success();

    let create = [
        "task",
        "create",
        "Fix login",
        "--lane",
        "ENG",
        "--project",
        "launch",
    ];
    let created = as_human(&client, &create).success();

    assert!(created.contains("\n  Project: Launch\n"), "{created}");
    assert!(
        as_human(&client, &["task", "list"])
            .success()
            .contains("Fix login  (Todo, project Launch)"),
    );

    let update =
        |flags: &[&str]| as_human(&client, &[&["task", "update", "ENG-1"], flags].concat());
    let removed = update(&["--clear", "project"]).success();

    assert!(!removed.contains("Project:"), "{removed}");

    let added = update(&["--project", "LAUNCH"]).success();

    assert!(added.contains("\n  Project: Launch\n"), "{added}");
    update(&["--project", ""]).assert_error(2, "invalid_value");
    update(&["--project", "Launch", "--clear", "project"]).assert_error(2, "invalid_value");
    update(&["--project", "Nothing"]).assert_error(1, "not_found");
}

/// The agent finds the project through a list, so the client itself makes the
/// error for a name.
#[test]
fn a_project_that_the_caller_cannot_read_looks_missing() {
    let client = ClientHome::new();
    let _server = client.serve();

    project(&client, &["create", "Secret"]).success();

    let show = |name| client.run(&["project", "show", name]);
    let hidden = show("Secret");
    let missing = show("Nothing");

    hidden.assert_error(1, "not_found");
    assert_eq!(
        hidden.stderr.replace("Secret", "<name>"),
        missing.stderr.replace("Nothing", "<name>")
    );
    client
        .run(&["project", "create", "Other"])
        .assert_error(1, "access_denied");

    let give = ["grant", "give", "agent", "work", "--project", "secret"];

    as_human(&client, &give).success();
    assert_eq!(show("Secret").success(), "planned   Secret\n");
    client
        .run(&["project", "set-status", "Secret", "active"])
        .success();
}

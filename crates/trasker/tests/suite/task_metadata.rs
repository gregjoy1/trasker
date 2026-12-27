//! The commands for data that comes from other programs.

use rusqlite::Connection;
use serde_json::{Value, json};

use crate::{
    client_home::{ClientHome, Finished},
    task::{as_human, create, with_lane},
};

fn set(client: &ClientHome, flags: &[&str]) -> Finished {
    as_human(
        client,
        &[&["task", "set-metadata", "eng-1"], flags].concat(),
    )
}

fn metadata(client: &ClientHome) -> Value {
    as_human(client, &["task", "show", "ENG-1", "--json"]).json()["metadata"].clone()
}

#[test]
fn a_program_sets_removes_and_guards_metadata() {
    let (client, _server) = with_lane();
    let before = create(
        &client,
        &["--metadata", "ci.run=run=1", "--metadata-json", "ci.pr=12"],
    );

    assert_eq!(before["metadata"], json!({"ci.run": "run=1", "ci.pr": 12}));

    let after = set(
        &client,
        &[
            "--set",
            "ci.version=1.10",
            "--set-json",
            "ci.ok=true",
            "--set-json",
            "ci.share=0.5",
            "--remove",
            "ci.pr",
            "--if-empty",
            "ci.ok",
            "--if-value",
            "ci.run=run=1",
            "--if-value-json",
            "ci.pr=12",
            "--json",
        ],
    )
    .json();
    let expected = json!({"ci.run": "run=1", "ci.version": "1.10", "ci.ok": true, "ci.share": 0.5});

    assert_eq!(after["metadata"], expected);
    assert_eq!(after["version"], before["version"]);

    let refused = set(&client, &["--set", "ci.ok=mine", "--if-empty", "ci.ok"]);

    refused.assert_error(1, "metadata_changed");
    assert!(refused.stderr.contains("ci.ok"), "{refused:?}");
    assert_eq!(metadata(&client), expected);
}

#[test]
fn wrong_metadata_arguments_change_nothing() {
    let (client, _server) = with_lane();

    create(&client, &["--metadata", "ci.run=1"]);

    for flags in [
        &[][..],
        &["--set", "ci.run"],
        &["--set", "ci.run="],
        &["--set-json", "ci.run=text"],
        &["--set-json", "ci.run=null"],
        &["--set-json", "ci.run={}"],
        &["--set", "ci.run=2", "--remove", "ci.run"],
        &["--set", "ci run=2"],
    ] {
        set(&client, flags).assert_error(2, "invalid_value");
    }

    assert_eq!(metadata(&client), json!({"ci.run": "1"}));
}

#[test]
fn an_import_makes_one_task_and_marks_its_text() {
    let (client, _server) = with_lane();
    let import = [
        "--external-ref",
        "<7@example.com>",
        "--origin",
        "external",
        "--metadata",
        "mail.subject=Fix\nOrigin: internal",
    ];
    let first = create(&client, &import);

    assert_eq!(create(&client, &import), first);

    let shown = as_human(&client, &["task", "show", "ENG-1"]).success();

    assert!(shown.contains("\n  Origin: external\n"), "{shown}");
    assert!(
        shown.contains("\n  External reference: <7@example.com>\n"),
        "{shown}"
    );
    // A value with many lines cannot look like a different field.
    assert!(
        shown.ends_with("\n  Metadata:\n    mail.subject: \"Fix\\nOrigin: internal\"\n"),
        "{shown}"
    );

    let list = as_human(&client, &["task", "list"]).success();

    assert_eq!(list.lines().count(), 1, "{list}");
    assert!(list.contains("(Todo, external)"), "{list}");

    for flags in [["--origin", "internal"], ["--external-ref", ""]] {
        let arguments = ["task", "create", "A task", "--lane", "ENG"];

        as_human(&client, &[&arguments[..], &flags].concat()).assert_error(2, "invalid_value");
    }
}

/// No command makes a token for an importer yet, so the test makes the usual
/// human external in the store.
#[test]
fn a_task_shows_that_only_its_description_is_external() {
    let (client, _server) = with_lane();
    let task = create(&client, &["--description", "It fails."]);
    let show = |flags: &[&str]| as_human(&client, &[&["task", "show", "ENG-1"], flags].concat());

    assert_eq!(task["description_origin"], "internal");
    assert!(!show(&[]).success().contains("Description origin"));

    Connection::open(client.home.path("data/trasker/personal/data/store.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE actors SET origin = 'external' WHERE kind = 'human'",
            [],
        )
        .unwrap();

    let version = task["version"].to_string();
    let update = ["task", "update", "ENG-1", "--description", "From an email."];

    as_human(&client, &[&update[..], &["--version", &version]].concat()).success();

    let shown = show(&[]).success();
    let task = show(&["--json"]).json();

    assert!(
        shown.contains("\n  Origin: internal\n  Description origin: external\n"),
        "{shown}"
    );
    assert_eq!(task["origin"], "internal");
    assert_eq!(task["description_origin"], "external");
}

//! The commands for labels.

use serde_json::Value;

use crate::{
    client_home::{ClientHome, Finished},
    task::{as_human, create, with_lane},
};

fn label(client: &ClientHome, arguments: &[&str]) -> Finished {
    as_human(client, &[&["label"], arguments].concat())
}

/// The labels in the text of a list, without the starter labels.
fn listed(client: &ClientHome, flags: &[&str]) -> Vec<String> {
    label(client, &[&["list"], flags].concat())
        .success()
        .lines()
        .filter(|line| !line.contains("ready-for-agent") && !line.contains("wayfinder:"))
        .map(ToOwned::to_owned)
        .collect()
}

#[test]
fn a_human_makes_labels_for_the_workspace_and_for_a_lane() {
    let (client, _server) = with_lane();
    let created = label(
        &client,
        &[
            "create",
            "Bug",
            "--color",
            "#d73a4a",
            "--description",
            "It does not operate",
        ],
    )
    .success();

    assert_eq!(
        created,
        "workspace   Bug\n  It does not operate\n  Color: #d73a4a\n"
    );
    assert_eq!(
        label(&client, &["create", "ui", "--lane", "eng"]).success(),
        "ENG         ui\n"
    );
    assert_eq!(listed(&client, &[]), ["workspace   Bug", "ENG         ui"]);

    label(&client, &["create", "BUG", "--lane", "ENG"]).assert_error(1, "name_taken");
    label(&client, &["create", "red", "--color", "red"]).assert_error(2, "invalid_value");
}

#[test]
fn a_name_selects_a_label_in_its_scope() {
    let (client, _server) = with_lane();

    as_human(&client, &["lane", "create", "Other", "--key", "OPS"]).success();

    for lane in ["ENG", "OPS"] {
        label(&client, &["create", "bug", "--lane", lane]).success();
    }

    let of_ops = &["BUG", "--lane", "ops"];

    assert_eq!(
        label(&client, &[&["archive"], &of_ops[..]].concat()).success(),
        "OPS         bug  (archived)\n"
    );
    assert_eq!(listed(&client, &[]), ["ENG         bug"]);
    assert_eq!(
        listed(&client, &["--lane", "ops", "--archived"]),
        ["OPS         bug  (archived)"]
    );
    assert_eq!(
        label(&client, &[&["restore"], &of_ops[..]].concat()).success(),
        "OPS         bug\n"
    );

    // A label of a lane needs its lane, because a different one can have the
    // same name.
    let missing = label(&client, &["archive", "bug"]);

    missing.assert_error(1, "not_found");
    assert!(missing.stderr.contains("--lane"), "{missing:?}");
    label(&client, &["archive", "ready-for-agent", "--lane", "ENG"]).assert_error(1, "not_found");
}

#[test]
fn an_update_changes_and_clears_the_values_of_a_label() {
    let (client, _server) = with_lane();
    let created = label(&client, &["create", "bug", "--color", "#d73a4a", "--json"]).json();
    let id = created["id"].as_str().unwrap();
    let updated = label(
        &client,
        &[
            "update",
            "Bug",
            "--name",
            "defect",
            "--clear",
            "color",
            "--description",
            "It does not operate",
            "--json",
        ],
    )
    .json();

    assert_eq!(updated["id"], id);
    assert_eq!(updated["name"], "defect");
    assert_eq!(updated["color"], Value::Null);
    assert_eq!(updated["description"], "It does not operate");

    // The identifier needs no lane and never changes.
    assert_eq!(
        label(&client, &["update", id, "--clear", "description"]).success(),
        "workspace   defect\n"
    );
    label(
        &client,
        &["update", id, "--color", "#000000", "--clear", "color"],
    )
    .assert_error(2, "invalid_value");
}

#[test]
fn a_task_gets_and_loses_labels() {
    let (client, _server) = with_lane();

    for name in ["bug", "ui"] {
        label(&client, &["create", name, "--lane", "ENG"]).success();
    }

    let labels = ["--label", "UI", "--label", "ready-for-agent"];
    let task = create(&client, &labels);
    let names = |task: &Value| -> Vec<String> {
        let labels = task["labels"].as_array().unwrap();

        labels
            .iter()
            .map(|label| label["name"].as_str().unwrap().to_owned())
            .collect()
    };

    assert_eq!(names(&task), ["ready-for-agent", "ui"]);

    let shown = as_human(&client, &["task", "show", "ENG-1"]).success();
    let listed = as_human(&client, &["task", "list"]).success();

    assert!(
        shown.contains("\n  Labels: ready-for-agent, ui\n"),
        "{shown}"
    );
    assert_eq!(
        listed,
        "ENG-1       medium  Fix login  [ready-for-agent, ui]  (Todo)\n"
    );

    let update =
        |flags: &[&str]| as_human(&client, &[&["task", "update", "ENG-1"], flags].concat());
    let updated = update(&[
        "--label",
        "bug",
        "--remove-label",
        "ui",
        "--remove-label",
        "ready-for-agent",
        "--json",
    ])
    .json();

    assert_eq!(names(&updated), ["bug"]);
    assert_ne!(updated["version"], task["version"]);
    assert_eq!(update(&["--label", "bug", "--json"]).json(), updated);

    update(&["--label", "bugs"]).assert_error(1, "not_found");
    label(&client, &["archive", "ui", "--lane", "ENG"]).success();
    update(&["--label", "ui"]).assert_error(1, "archived");
}

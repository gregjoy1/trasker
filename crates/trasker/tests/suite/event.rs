use serde_json::{Value, json};

use crate::{
    client_home::{ClientHome, Finished},
    home::Server,
};

/// A client with the lanes `ENG` and `OPS`, and a task in each.
fn with_tasks() -> (ClientHome, Server) {
    let client = ClientHome::new();
    let server = client.serve();

    for key in ["ENG", "OPS"] {
        as_human(&client, &["lane", "create", "A lane", "--key", key]).success();
        as_human(&client, &["task", "create", "A task", "--lane", key]).success();
    }

    (client, server)
}

fn as_human(client: &ClientHome, arguments: &[&str]) -> Finished {
    client.run(&[arguments, &["--as", "human", "--session", "desk"]].concat())
}

fn list(client: &ClientHome, flags: &[&str]) -> Finished {
    as_human(client, &[&["event", "list"], flags].concat())
}

fn types(list: &Value) -> Vec<&str> {
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["type"].as_str().unwrap())
        .collect()
}

#[test]
fn each_filter_can_repeat() {
    let (client, _server) = with_tasks();
    let found = |flags: &[&str]| list(&client, &[flags, &["--json"]].concat()).json();

    assert_eq!(
        types(&found(&["--type", "task", "--type", "lane.*"])),
        [
            "lane.created",
            "task.created",
            "lane.created",
            "task.created"
        ]
    );
    assert_eq!(
        types(&found(&[
            "--type", "task", "--lane", "ops", "--lane", "ENG"
        ])),
        ["task.created"; 2]
    );
    assert_eq!(
        types(&found(&[
            "--subject",
            "ENG-1",
            "--subject",
            "OPS",
            "--newest-first"
        ])),
        ["lane.created", "task.created"]
    );
    assert_eq!(types(&found(&["--lane", "ENG"])).len(), 9);
}

#[test]
fn a_listener_can_find_each_task_that_closes() {
    let (client, _server) = with_tasks();
    let close = ["task", "set-status", "ENG-1", "Done"];

    as_human(&client, &close).success();

    let flags = ["--type", "task.status_changed:done"];
    let text = list(&client, &flags).success();

    assert!(text.contains("  task.status_changed  "));
    assert!(text.ends_with("  Changed: status, status_type\n"));
    assert_eq!(text.lines().count(), 3);
}

#[test]
fn a_row_says_what_changed_and_who_changed_it() {
    let (client, _server) = with_tasks();
    let reply = list(&client, &["--subject", "ENG-1", "--json"]).json();
    let event = &reply["items"][0];
    let text = list(&client, &["--subject", "ENG-1"]).success();
    let id = |object: &Value| object["id"].as_str().unwrap().to_owned();
    let lines: Vec<_> = text.lines().collect();

    assert!(lines[0].starts_with(&format!("{}  2", event["number"])));
    assert!(lines[0].ends_with(&format!("  task.created  {}", id(&event["subject"]))));
    assert_eq!(
        lines[1],
        format!("  By: {} in the session desk", id(&event["actor"]))
    );
    assert_eq!(
        lines[2],
        "  Changed: created_at, created_by, key, labels, lane, metadata, origin, priority, status, status_type, title"
    );
    assert_eq!(lines.len(), 3);
}

#[test]
fn a_page_says_how_to_continue() {
    let (client, _server) = with_tasks();
    let flags = ["--type", "task", "--newest-first", "--limit", "1"];
    let first = list(&client, &flags);
    let cursor = first
        .stderr
        .trim_end()
        .rsplit_once("--after ")
        .unwrap()
        .1
        .to_owned();
    let second = list(&client, &[&flags[..], &["--after", &cursor]].concat());

    assert_eq!(second.stderr, "");
    assert_ne!(first.success(), second.success());

    let all = list(&client, &[&flags[..], &["--all", "--json"]].concat()).json();

    assert_eq!(all["items"].as_array().unwrap().len(), 2);
}

#[test]
fn a_wrong_type_and_a_hidden_object_are_refused() {
    let (client, _server) = with_tasks();

    for wrong in ["task.unknown", "*.created", "comments"] {
        list(&client, &["--type", wrong]).assert_error(2, "invalid_value");
    }

    client
        .run(&["event", "list", "--subject", "ENG-1"])
        .assert_error(1, "not_found");
    assert_eq!(
        client.run(&["event", "list", "--type", "task"]).success(),
        "No events.\n"
    );
}

#[test]
fn a_row_says_that_a_lane_is_hidden() {
    let (client, _server) = with_tasks();

    as_human(&client, &["lane", "create", "People", "--key", "HR"]).success();

    for lane in ["HR", "OPS"] {
        as_human(&client, &["task", "move-lane", "ENG-1", lane, "--yes"]).success();
    }

    as_human(
        &client,
        &["grant", "give", "agent", "read", "--lane", "OPS"],
    )
    .success();

    let arguments = ["event", "list", "--subject", "OPS-2"];
    let text = client.run(&arguments).success();
    let ends: Vec<_> = text
        .lines()
        .filter(|line| line.starts_with("  Changed: key") || line.starts_with("  Hidden: "))
        .collect();

    assert_eq!(
        ends,
        [
            "  Hidden: 1 lane that you cannot read",
            "  Changed: key, lane, status",
            "  Hidden: 2 lanes that you cannot read",
            "  Changed: key, lane, status",
            "  Hidden: 1 lane that you cannot read",
        ]
    );

    let reply = client.run(&[&arguments[..], &["--json"]].concat()).json();
    let hidden = json!({"hidden": true});

    assert_eq!(
        reply["items"][2]["changes"]["key"],
        json!({"old": hidden, "new": "OPS-2"})
    );
    assert_eq!(reply["items"][1]["lanes"], json!([hidden, hidden]));
}

use serde_json::{Value, json};

use crate::{client_home::ClientHome, task::with_input};

#[test]
fn a_human_creates_a_lane_and_lists_it() {
    let client = ClientHome::new();
    let _server = client.serve();
    let created = client
        .run(&[
            "lane",
            "create",
            "Web shop",
            "--key",
            "shop",
            "--description",
            "The shop",
            "--as",
            "human",
        ])
        .success();

    assert_eq!(
        created,
        "SHOP        Web shop\n  The shop\n  Statuses: Triage, Backlog, Todo (default), \
         In Progress, In Review, Done, Canceled\n"
    );

    client
        .run(&[
            "lane",
            "create",
            "Engineering",
            "--key",
            "ENG",
            "--as",
            "human",
        ])
        .success();

    assert_eq!(
        client.run(&["lane", "list", "--as", "human"]).success(),
        "ENG         Engineering\nSHOP        Web shop\n"
    );
}

#[test]
fn an_admin_changes_archives_and_restores_a_lane() {
    let client = ClientHome::new();
    let _server = client.serve();
    let lane =
        |arguments: &[&str]| client.run(&[&["lane"], arguments, &["--as", "human"]].concat());
    let text = |name: &str, default: &str| {
        let statuses = [
            "Triage",
            "Backlog",
            "Todo",
            "In Progress",
            "In Review",
            "Done",
            "Canceled",
        ]
        .map(|status| {
            if status == default {
                format!("{status} (default)")
            } else {
                status.to_owned()
            }
        });

        format!("SHOP        {name}\n  Statuses: {}\n", statuses.join(", "))
    };

    lane(&["create", "Shop", "--key", "SHOP", "--description", "Old"]).success();

    let changed = [
        "update",
        "shop",
        "--name",
        "Web shop",
        "--default-status",
        "triage",
        "--clear",
        "description",
    ];

    assert_eq!(lane(&changed).success(), text("Web shop", "Triage"));
    assert_eq!(
        lane(&["show", "shop"]).success(),
        text("Web shop", "Triage")
    );

    let task = &[
        "task",
        "create",
        "Fix login",
        "--lane",
        "shop",
        "--as",
        "human",
    ];

    client.run(task).success();
    lane(&["archive", "SHOP"]).assert_error(1, "in_use");
    client
        .run(&["task", "set-status", "SHOP-1", "Done", "--as", "human"])
        .success();

    let archived = text("Web shop  (archived)", "Triage");

    assert_eq!(lane(&["archive", "SHOP"]).success(), archived);
    assert_eq!(lane(&["show", "SHOP"]).success(), archived);
    assert_eq!(lane(&["list"]).success(), "No lanes.\n");
    assert_eq!(
        lane(&["list", "--archived"]).success(),
        "SHOP        Web shop  (archived)\n"
    );

    let refused = client.run(task);

    refused.assert_error(1, "archived");
    assert!(refused.stderr.contains("The lane SHOP is archived"));
    assert_eq!(
        lane(&["restore", "SHOP"]).success(),
        text("Web shop", "Triage")
    );
    client.run(task).success();

    let both = [
        "update",
        "SHOP",
        "--description",
        "A",
        "--clear",
        "description",
    ];

    lane(&both).assert_error(2, "invalid_value");
    lane(&["update", "SHOP", "--default-status", "Done"]).assert_error(2, "invalid_value");
}

#[test]
fn json_gives_the_reply_of_the_server() {
    let client = ClientHome::new();
    let _server = client.serve();
    let as_human = |arguments: &[&str]| {
        client
            .run(&[arguments, &["--as", "human", "--json"]].concat())
            .json()
    };

    assert_eq!(
        as_human(&["lane", "list"]),
        json!({"items": [], "next_cursor": null})
    );

    let created = as_human(&["lane", "create", "Shop", "--key", "SHOP"]);

    assert_eq!(created["key"], "SHOP");
    assert_eq!(created["description"], Value::Null);
    assert_eq!(as_human(&["lane", "list"])["items"], json!([created]));
}

#[test]
fn an_error_of_the_server_has_the_exit_code_of_its_class() {
    let client = ClientHome::new();
    let _server = client.serve();
    let create = |key: &str, token: &str| {
        client.run(&["lane", "create", "Shop", "--key", key, "--as", token])
    };

    create("SHOP", "human").success();

    create("SHOP", "human").assert_error(1, "name_taken");
    create("MY-SHOP", "human").assert_error(2, "invalid_value");

    let denied = create("ENG", "agent");

    denied.assert_error(1, "access_denied");
    assert!(denied.stderr.contains("admin on the workspace"));
    assert!(!denied.stderr.contains("--as"));
    assert!(!denied.stderr.contains("human"));
}

#[test]
fn an_actor_without_grants_learns_it_beside_the_result() {
    let client = ClientHome::new();
    let _server = client.serve();
    let text = client.run(&["lane", "list"]);
    let json = client.run(&["lane", "list", "--json"]);
    let refused = client.run(&["lane", "create", "Shop", "--key", "SHOP"]);
    let human = client.run(&["lane", "list", "--as", "human"]);

    assert!(text.stderr.starts_with("Notice: This actor has no grants"));
    assert_eq!(text.success(), "No lanes.\n");

    let notice: Value = serde_json::from_str(&json.stderr).unwrap();

    assert_eq!(notice["notice"]["code"], "no_grants");
    assert_eq!(json.json()["items"], json!([]));

    assert!(refused.stderr.contains("has no grants"));
    refused.assert_error(1, "access_denied");
    assert_eq!(human.stderr, "");
}

#[test]
fn a_list_of_lanes_comes_in_pages() {
    let client = ClientHome::new();
    let _server = client.serve();

    for key in ["ENG", "OPS", "WEB"] {
        client
            .run(&["lane", "create", "A lane", "--key", key, "--as", "human"])
            .success();
    }

    let list = |flags: &[&str]| client.run(&[&["lane", "list", "--as", "human"], flags].concat());
    let first = list(&["--limit", "2"]);
    let cursor = list(&["--limit", "2", "--json"]).json()["next_cursor"]
        .as_str()
        .unwrap()
        .to_owned();

    assert!(first.stderr.contains(&format!("--after {cursor}\n")));
    assert_eq!(first.success(), "ENG         A lane\nOPS         A lane\n");
    assert_eq!(
        list(&["--after", &cursor]).success(),
        "WEB         A lane\n"
    );

    let all = list(&["--limit", "1", "--all"]);

    assert_eq!(all.stderr, "");
    assert_eq!(all.success().lines().count(), 3);
}

#[test]
fn a_text_of_a_lane_or_a_label_can_come_from_standard_input() {
    let client = ClientHome::new();
    let _server = client.serve();
    let send = |input: &str, arguments: &[&str]| {
        with_input(
            &client,
            input.as_bytes(),
            &[arguments, &["--json"]].concat(),
        )
        .json()
    };
    let text = "-- first and second";
    let lane = send(
        text,
        &[
            "lane",
            "create",
            "Shop",
            "--key",
            "SHOP",
            "--description",
            "-",
        ],
    );

    assert_eq!(lane["description"], text);

    for (arguments, field) in [
        (vec!["lane", "create", "-", "--key", "ENG"], "name"),
        (vec!["label", "create", "-"], "name"),
        (vec!["label", "update", "from input", "--name", "-"], "name"),
        (
            vec!["label", "create", "bug", "--description", "-"],
            "description",
        ),
        (
            vec!["label", "update", "from input", "--description", "-"],
            "description",
        ),
        (
            vec![
                "lane",
                "create",
                "Web",
                "--key",
                "WEB",
                "--description",
                "-",
            ],
            "description",
        ),
        (
            vec![
                "task",
                "create",
                "One",
                "--lane",
                "SHOP",
                "--external-ref",
                "-",
            ],
            "external_ref",
        ),
    ] {
        assert_eq!(send("from input\n", &arguments)[field], "from input");
    }

    // The reason is only in the event.
    send("", &["task", "take", "SHOP-1"]);
    send(
        "from input\n",
        &["task", "release", "SHOP-1", "--reason", "-"],
    );

    let events = send("", &["event", "list", "--type", "task.released"]);

    assert_eq!(events["items"][0]["changes"]["reason"]["new"], "from input");
}

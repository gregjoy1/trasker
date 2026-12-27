//! The commands for the statuses of a lane.

use serde_json::{Value, json};

use crate::{
    client_home::{ClientHome, Finished, finish},
    task::{as_human, with_input, with_lane},
};

fn status(client: &ClientHome, arguments: &[&str]) -> Finished {
    as_human(client, &[&["status"], arguments].concat())
}

/// The Email lane of `docs/design/walkthrough.md`, made from a new lane.
#[test]
fn an_admin_builds_the_email_lane_of_the_walkthrough() {
    let client = ClientHome::new();
    let _server = client.serve();
    let run = |arguments: &[&str]| as_human(&client, arguments).success();

    run(&["lane", "create", "Email", "--key", "EMAIL"]);
    run(&["lane", "update", "EMAIL", "--default-status", "Triage"]);

    let renamed = run(&[
        "status",
        "update",
        "in progress",
        "--lane",
        "email",
        "--name",
        "Planning",
        "--description",
        "Decide what to do",
        "--color",
        "#0052cc",
    ]);

    assert_eq!(
        renamed,
        "EMAIL       Planning  active\n  Decide what to do\n  Color: #0052cc\n"
    );
    assert_eq!(
        run(&[
            "status", "create", "Execute", "--lane", "EMAIL", "--type", "active"
        ]),
        "EMAIL       Execute  active\n"
    );

    for unused in ["Backlog", "Todo"] {
        run(&["status", "archive", unused, "--lane", "EMAIL"]);
    }

    assert_eq!(
        run(&["status", "archive", "In Review", "--lane", "EMAIL"]),
        "EMAIL       In Review  review  (archived)\n"
    );

    let order = [
        "status", "reorder", "--lane", "EMAIL", "--status", "Triage", "--status", "Planning",
        "--status", "Execute", "--status", "Done", "--status", "Canceled",
    ];
    let text = "EMAIL       Email\n  Statuses: Triage (default), Planning, Execute, Done, Canceled, \
                Backlog (archived), Todo (archived), In Review (archived)\n    \
                Planning: #0052cc  Decide what to do\n";

    assert_eq!(run(&order), text);
    assert_eq!(run(&["lane", "show", "EMAIL"]), text);

    let lane = as_human(&client, &["lane", "show", "EMAIL", "--json"]).json();
    let in_use: Vec<_> = lane["statuses"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|status| status["archived"] == false)
        .map(|status| json!([status["name"], status["type"], status["position"]]))
        .collect();

    assert_eq!(
        in_use,
        [
            json!(["Triage", "triage", 1]),
            json!(["Planning", "active", 2]),
            json!(["Execute", "active", 3]),
            json!(["Done", "done", 4]),
            json!(["Canceled", "canceled", 5]),
        ]
    );
    assert_eq!(lane["default_status"]["name"], "Triage");

    // An agent finds the status with its type, or with its name.
    run(&["task", "create", "Reply to Ann", "--lane", "EMAIL"]);

    let move_to = |arguments: &[&str]| {
        as_human(
            &client,
            &[&["task", "set-status", "EMAIL-1", "--json"], arguments].concat(),
        )
        .json()["status"]["name"]
            .clone()
    };

    assert_eq!(move_to(&["--type", "active"]), "Planning");
    assert_eq!(move_to(&["execute"]), "Execute");
}

#[test]
fn a_status_needs_its_lane_and_ignores_the_lane_of_the_directory() {
    let (client, _server) = with_lane();
    let lane_of_directory = |arguments: &[&str]| {
        finish(
            client
                .command(&[arguments, &["--as", "human"]].concat())
                .env("TRASKER_WORKSPACE", "personal")
                .env("TRASKER_LANE", "ENG"),
        )
    };

    for command in ["archive", "restore", "update"] {
        let refused = lane_of_directory(&["status", command, "Triage"]);

        refused.assert_error(2, "invalid_value");
        assert!(refused.stderr.contains("--lane"), "{refused:?}");
    }

    lane_of_directory(&["status", "create", "Shipped", "--type", "done"])
        .assert_error(2, "invalid_value");
    lane_of_directory(&["status", "reorder", "--status", "Todo"]).assert_error(2, "invalid_value");

    // The identifier needs no lane.
    let created = status(
        &client,
        &[
            "create", "Shipped", "--lane", "eng", "--type", "done", "--json",
        ],
    )
    .json();
    let id = created["id"].as_str().unwrap();

    assert_eq!(created["lane"]["key"], "ENG");
    assert_eq!(
        status(&client, &["archive", id]).success(),
        "ENG         Shipped  done  (archived)\n"
    );
    assert_eq!(
        status(&client, &["restore", "SHIPPED", "--lane", "ENG"]).success(),
        "ENG         Shipped  done\n"
    );
}

#[test]
fn a_refused_change_gives_the_code_of_the_server() {
    let (client, _server) = with_lane();
    let with_lane = |arguments: &[&str]| status(&client, &[arguments, &["--lane", "ENG"]].concat());

    with_lane(&["create", "DONE", "--type", "done"]).assert_error(1, "name_taken");
    with_lane(&["create", "Waiting", "--type", "waiting"]).assert_error(2, "invalid_value");
    with_lane(&["archive", "Todo"]).assert_error(1, "last_one");
    with_lane(&["archive", "Done"]).assert_error(1, "last_one");
    with_lane(&["reorder", "--status", "Todo"]).assert_error(2, "invalid_value");

    let missing = with_lane(&["archive", "Waiting"]);

    missing.assert_error(1, "not_found");
    assert!(missing.stderr.contains("trasker lane show ENG"));
    status(&client, &["archive", "Todo", "--lane", "NONE"]).assert_error(1, "not_found");

    let task = |flags: &[&str]| {
        as_human(
            &client,
            &[&["task", "create", "One", "--lane", "ENG"], flags].concat(),
        )
    };

    task(&["--status", "Triage"]).success();
    with_lane(&["archive", "Triage"]).assert_error(1, "in_use");
    with_lane(&["archive", "Backlog"]).success();
    task(&["--status", "Backlog"]).assert_error(1, "archived");
}

#[test]
fn an_update_changes_and_clears_the_values_of_a_status() {
    let (client, _server) = with_lane();
    let of_todo = |arguments: &[&str]| {
        status(
            &client,
            &[&["update", "Todo", "--lane", "ENG", "--json"], arguments].concat(),
        )
    };
    let from_input = with_input(
        &client,
        b"Planned\n",
        &[
            "status",
            "update",
            "Todo",
            "--lane",
            "ENG",
            "--description",
            "-",
            "--json",
        ],
    )
    .json();

    assert_eq!(from_input["description"], "Planned");
    assert_eq!(of_todo(&["--color", "#ffffff"]).json()["color"], "#ffffff");

    let cleared = of_todo(&["--clear", "color", "--clear", "description"]).json();

    assert_eq!(cleared["color"], Value::Null);
    assert_eq!(cleared["description"], Value::Null);

    let both = [
        "update", "Todo", "--lane", "ENG", "--color", "#ffffff", "--clear", "color",
    ];

    status(&client, &both).assert_error(2, "invalid_value");
}

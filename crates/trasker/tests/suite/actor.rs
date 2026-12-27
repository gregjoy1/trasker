//! The commands for actors.

use serde_json::{Value, json};

use crate::{
    client_home::{ClientHome, Finished},
    task::as_human,
};

fn actor(client: &ClientHome, arguments: &[&str]) -> Finished {
    as_human(client, &[&["actor"], arguments].concat())
}

#[test]
fn an_admin_adds_an_importer_and_changes_its_name() {
    let client = ClientHome::new();
    let _server = client.serve();
    let create = [
        "create",
        "importer",
        "--kind",
        "agent",
        "--display-name",
        "Mail",
        "--origin",
        "external",
    ];
    let created = actor(&client, &create);

    assert!(
        created.stderr.contains("The handle is permanent"),
        "{created:?}"
    );

    let shown = "importer          agent   Mail\n  Origin: external\n  State: active\n";

    assert_eq!(created.success(), shown);
    assert_eq!(actor(&client, &["show", "importer"]).success(), shown);
    actor(&client, &create).assert_error(1, "name_taken");

    let id = actor(&client, &["show", "importer", "--json"]).json()["id"].clone();
    let update = ["update", id.as_str().unwrap(), "--display-name", "Post"];
    let renamed = actor(&client, &[&update[..], &["--json"]].concat()).json();

    assert_eq!(renamed["display_name"], "Post");

    let listed = actor(&client, &["list"]).success();
    let others: Vec<_> = listed
        .lines()
        // The first human has the name of the user on this computer.
        .filter(|line| !line.contains("  human  "))
        .collect();

    assert_eq!(
        others,
        [
            "agent             agent   agent",
            "importer          agent   Post  (external)",
            "system            system  system",
        ]
    );

    // The agent has no grants, and still knows the names.
    let seen = client.run(&["actor", "show", "importer", "--json"]).json();

    assert_eq!(
        seen,
        json!({
            "id": id,
            "handle": "importer",
            "display_name": "Post",
            "kind": "agent",
            "origin": Value::Null,
            "state": Value::Null,
        })
    );
    client
        .run(&["actor", "create", "anna", "--kind", "human"])
        .assert_error(1, "access_denied");
}

#[test]
fn an_admin_stops_and_restores_all_access_of_an_actor() {
    let client = ClientHome::new();
    let _server = client.serve();
    let agent_row = |client: &ClientHome| {
        let listed = actor(client, &["list"]).success();

        listed.lines().next().unwrap().to_owned()
    };

    client
        .run(&["actor", "deactivate", "agent"])
        .assert_error(1, "access_denied");

    let stopped = actor(&client, &["deactivate", "agent"]).success();

    assert!(stopped.contains("State: deactivated"), "{stopped}");
    assert_eq!(
        agent_row(&client),
        "agent             agent   agent  (deactivated)"
    );
    client
        .run(&["lane", "list"])
        .assert_error(1, "token_invalid");

    let restored = actor(&client, &["reactivate", "agent", "--json"]).json();

    assert_eq!(restored["state"], "active");
    assert_eq!(agent_row(&client), "agent             agent   agent");
    client.run(&["lane", "list"]).success();

    let human = actor(&client, &["list", "--json"]).json()["items"][1]["handle"].clone();

    actor(&client, &["deactivate", human.as_str().unwrap()]).assert_error(1, "last_one");
    actor(&client, &["deactivate", "system"]).assert_error(2, "invalid_value");
}

#[test]
fn the_help_says_that_a_handle_is_permanent() {
    let client = ClientHome::new();
    let help = client.run(&["actor", "create", "--help"]).success();

    assert!(help.contains("The handle is permanent"), "{help}");
}

#[test]
fn a_deactivation_releases_the_tasks_and_the_help_says_so() {
    let client = ClientHome::new();
    let _server = client.serve();
    let help = client.run(&["actor", "deactivate", "--help"]).success();

    assert!(help.contains("release the tasks"), "{help}");

    let human = |arguments: &[&str]| as_human(&client, arguments);

    human(&["lane", "create", "Engineering", "--key", "ENG"]).success();
    human(&["grant", "give", "agent", "work", "--lane", "ENG"]).success();
    human(&["task", "create", "Fix login", "--lane", "ENG"]).success();
    human(&["task", "assign", "ENG-1", "agent"]).success();

    let assignee = || human(&["task", "show", "ENG-1", "--json"]).json()["assignee"].clone();

    assert_eq!(assignee()["handle"], "agent");
    actor(&client, &["deactivate", "agent"]).success();
    assert_eq!(assignee(), Value::Null);

    let released = [
        "event",
        "list",
        "--subject",
        "ENG-1",
        "--type",
        "task.released",
        "--json",
    ];
    let cause = human(&released).json()["items"][0]["caused_by"]["id"].clone();
    let deactivated = human(&["event", "list", "--type", "actor.deactivated", "--json"]).json();

    assert_eq!(cause, deactivated["items"][0]["id"]);
    assert!(cause.is_string());
}

#[test]
fn a_reader_of_a_task_sees_that_a_deactivation_released_it() {
    let client = ClientHome::new();
    let _server = client.serve();
    let human = |arguments: &[&str]| as_human(&client, arguments).success();

    human(&["lane", "create", "Engineering", "--key", "ENG"]);
    human(&["grant", "give", "agent", "read", "--lane", "ENG"]);
    human(&["actor", "create", "worker", "--kind", "agent"]);
    human(&["grant", "give", "worker", "work", "--lane", "ENG"]);
    human(&["task", "create", "Fix login", "--lane", "ENG"]);
    human(&["task", "assign", "ENG-1", "worker"]);
    human(&["actor", "deactivate", "worker"]);
    human(&["task", "assign", "ENG-1", "greg-joy"]);
    human(&["task", "release", "ENG-1", "--reason", "Needs a phone"]);
    human(&["task", "assign", "ENG-1", "greg-joy"]);
    human(&["task", "release", "ENG-1"]);

    let releases = ["event", "list", "--type", "task.released"];
    let text = client.run(&releases).success();
    let ends: Vec<_> = text
        .lines()
        .filter(|line| line.starts_with("  Changed: ") || line.starts_with("  Reason: "))
        .collect();

    assert_eq!(
        ends,
        [
            "  Changed: assignee, reason",
            "  Reason: assignee deactivated",
            "  Changed: assignee, reason",
            "  Reason: Needs a phone",
            "  Changed: assignee",
        ]
    );

    let reply = client.run(&[&releases[..], &["--json"]].concat()).json();
    let reasons = [0, 1, 2].map(|item| reply["items"][item]["changes"]["reason"]["new"].clone());

    assert_eq!(
        json!(reasons),
        json!(["assignee deactivated", "Needs a phone", null])
    );
}

#[test]
fn the_client_refuses_wrong_arguments() {
    let client = ClientHome::new();

    for arguments in [
        &["create", "anna"][..],
        &["create", "anna", "--kind", "system"],
        &["create", "anna", "--kind", "human", "--origin", "internal"],
        &["update", "greg"],
    ] {
        actor(&client, arguments).assert_error(2, "invalid_value");
    }
}

/// The route of `actor create` has the same path.
#[test]
fn an_actor_can_have_the_name_of_an_operation() {
    let client = ClientHome::new();
    let _server = client.serve();

    for handle in ["create", "update"] {
        actor(&client, &["create", handle, "--kind", "agent"]).success();

        let update = ["update", handle, "--display-name", "New", "--json"];

        assert_eq!(actor(&client, &update).json()["handle"], handle);
        assert_eq!(
            actor(&client, &["show", handle, "--json"]).json()["display_name"],
            "New"
        );
    }
}

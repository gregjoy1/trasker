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

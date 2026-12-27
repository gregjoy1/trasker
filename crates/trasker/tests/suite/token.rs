//! The commands for tokens.

use std::fs;

use serde_json::Value;

use crate::{
    client_home::{ClientHome, Finished, finish},
    task::as_human,
};

fn token(client: &ClientHome, arguments: &[&str]) -> Finished {
    as_human(client, &[&["token"], arguments].concat())
}

/// Lists the tokens of the actor whose secret this is.
fn list_with(client: &ClientHome, secret: &str) -> Finished {
    finish(
        client
            .command(&["token", "list", "--json"])
            .env("TRASKER_WORKSPACE", "personal")
            .env("TRASKER_TOKEN", secret),
    )
}

#[test]
fn an_admin_makes_lists_and_stops_a_token() {
    let client = ClientHome::new();
    let _server = client.serve();
    let created = token(
        &client,
        &[
            "create",
            "agent",
            "--name",
            "Mail",
            "--expires-at",
            "2099-12-31",
        ],
    );

    assert!(
        created.stderr.contains("No one can read this secret again"),
        "{created:?}"
    );

    let created = created.success();
    let lines: Vec<_> = created.lines().collect();
    let secret = lines[1].strip_prefix("  Secret: ").unwrap();
    let id = lines[0].split(' ').next().unwrap();
    let row = "agent             agent   Mail";
    let expires = "expires 2099-12-31T23:59:59+00:00";

    assert_eq!(lines[0], format!("{id}  {row}  ({expires})"));
    assert_eq!(lines.len(), 2);

    // The human sees all three tokens, and the agent its own two.
    let all = token(&client, &["list"]).success();

    assert_eq!(all.lines().count(), 3);
    assert_eq!(all.lines().last(), Some(lines[0]));
    assert!(!all.contains(secret));

    let own = list_with(&client, secret).json();

    assert_eq!(own["items"].as_array().unwrap().len(), 2);
    client
        .run(&["token", "revoke", id])
        .assert_error(1, "access_denied");

    let revoked = format!("{id}  {row}  (revoked, {expires})\n");

    for _ in 0..2 {
        assert_eq!(token(&client, &["revoke", id]).success(), revoked);
    }

    list_with(&client, secret).assert_error_json(1, "token_invalid");
}

#[test]
fn only_the_output_of_the_command_contains_the_secret() {
    let client = ClientHome::new();
    let server = client.serve();
    let created = token(&client, &["create", "agent", "--json"]);
    let notice: Value = serde_json::from_str(&created.stderr).unwrap();
    let created = created.json();
    let secret = created["secret"].as_str().unwrap();
    let id = created["id"].as_str().unwrap();

    assert_eq!(notice["notice"]["code"], "secret_shown_once");
    assert_eq!(created["is_usable"], true);

    let events = as_human(&client, &["event", "list", "--all", "--json"]).success();
    let revoked = token(&client, &["revoke", id, "--json"]).success();
    let refused = list_with(&client, secret);

    assert!(refused.stderr.contains("token_invalid"));

    for text in [events, revoked, refused.stderr, server.log()] {
        assert!(!text.contains(secret), "{text}");
    }

    for file in fs::read_dir(client.home.path("data/trasker/personal/data")).unwrap() {
        let contents = fs::read(file.unwrap().path()).unwrap();

        assert!(
            !contents
                .windows(secret.len())
                .any(|part| part == secret.as_bytes())
        );
    }
}

#[test]
fn the_last_token_of_the_admins_stays() {
    let client = ClientHome::new();
    let _server = client.serve();
    let all = token(&client, &["list", "--json"]).json();
    let id = all["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|token| token["kind"] == "human")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let refused = token(&client, &["revoke", id]);

    refused.assert_error(1, "last_one");
    assert!(refused.stderr.contains("First make a new token"));
}

#[test]
fn the_client_refuses_wrong_arguments() {
    let client = ClientHome::new();

    for arguments in [
        &["create"][..],
        &["create", "agent", "--kind", "system"],
        &["create", "agent", "--expires-at", "soon"],
        &["create", "agent", "--expires-at", "2027-01-01T10:00:00"],
        &["revoke"],
        &["create", "agent", "--request-id", "one"],
    ] {
        token(&client, arguments).assert_error(2, "invalid_value");
    }
}

//! The commands for grants.

use serde_json::json;

use crate::{
    client_home::{ClientHome, Finished, finish},
    task::as_human,
};

fn grant(client: &ClientHome, arguments: &[&str]) -> Finished {
    as_human(client, &[&["grant"], arguments].concat())
}

fn add_lane(client: &ClientHome, key: &str) {
    as_human(client, &["lane", "create", "A lane", "--key", key]).success();
}

#[test]
fn an_admin_gives_lists_and_revokes_each_level() {
    let client = ClientHome::new();
    let _server = client.serve();

    add_lane(&client, "ENG");
    as_human(&client, &["project", "create", "Launch"]).success();

    for level in ["submit", "read", "comment", "work", "admin"] {
        for (flags, scope) in [
            (&["--lane", "eng"][..], "ENG"),
            (&["--project", "LAUNCH"], "project Launch"),
            (&["--whole-workspace"], "workspace"),
        ] {
            let give = [&["give", "agent", level], flags].concat();
            let given = grant(&client, &give).success();
            let id = given.split_whitespace().next().unwrap();
            let row = format!("{id}  agent             {level:<7}  {scope}");

            assert_eq!(given, format!("{row}\n"));

            let listed = client.run(&["grant", "list"]);

            assert_eq!(listed.stderr, "");
            // A workspace admin also sees the grant of the human, which comes later.
            assert!(listed.success().starts_with(&given));
            assert_eq!(
                grant(&client, &["revoke", id]).success(),
                format!("{row}  (revoked)\n")
            );
            assert_eq!(client.run(&["grant", "list"]).success(), "No grants.\n");
        }
    }
}

#[test]
fn a_grant_needs_exactly_one_scope_and_ignores_the_selected_lane() {
    let client = ClientHome::new();
    let _server = client.serve();

    add_lane(&client, "ENG");

    let with_lane = |flags: &[&str]| {
        let give = ["grant", "give", "agent", "read", "--as", "human"];

        finish(
            client
                .command(&[&give[..], flags].concat())
                .env("TRASKER_WORKSPACE", "personal")
                .env("TRASKER_LANE", "ENG"),
        )
    };

    with_lane(&[]).assert_error(2, "invalid_value");
    for flags in [
        &["--lane", "ENG", "--whole-workspace"][..],
        &["--project", "Launch", "--whole-workspace"],
        &["--lane", "ENG", "--project", "Launch"],
    ] {
        with_lane(flags).assert_error(2, "invalid_value");
    }

    assert_eq!(client.run(&["grant", "list"]).success(), "No grants.\n");

    let given = with_lane(&["--whole-workspace", "--json"]).json();

    assert_eq!(given["scope"], json!({"type": "workspace"}));
}

#[test]
fn the_last_admin_stays_and_a_different_actor_can_replace_it() {
    let client = ClientHome::new();
    let _server = client.serve();
    let listed = grant(&client, &["list", "--json"]).json();
    let first = listed["items"][0]["id"].as_str().unwrap();

    grant(&client, &["revoke", first]).assert_error(1, "last_one");
    grant(&client, &["give", "agent", "admin", "--whole-workspace"]).success();
    grant(&client, &["revoke", first]).success();
    assert!(grant(&client, &["list"]).stderr.contains("has no grants"));
}

#[test]
fn an_actor_with_only_submit_gets_only_the_key_of_its_new_task() {
    let client = ClientHome::new();
    let _server = client.serve();

    add_lane(&client, "MAIL");
    grant(&client, &["give", "agent", "submit", "--lane", "MAIL"]).success();

    let create = ["task", "create", "A new email", "--lane", "MAIL"];

    assert_eq!(client.run(&create).success(), "MAIL-1\n");
    assert_eq!(
        client.run(&[&create[..], &["--json"]].concat()).json(),
        json!({"key": "MAIL-2"})
    );
    client
        .run(&["task", "show", "MAIL-1"])
        .assert_error(1, "not_found");
    client
        .run(&["task", "list", "--lane", "MAIL"])
        .assert_error(1, "access_denied");
    assert_eq!(client.run(&["task", "list"]).success(), "No tasks.\n");
    as_human(&client, &["task", "show", "MAIL-1"]).success();
}

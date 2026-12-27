//! The commands for tokens.

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
};

use serde_json::Value;

use crate::{
    client_home::{ClientHome, Finished, finish},
    lost_reply::LossySocket,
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
        let path = file.unwrap().path();

        // The files of artifacts, and there are none.
        if path.is_dir() {
            continue;
        }

        let contents = fs::read(path).unwrap();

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

const SAVE: [&str; 4] = ["create", "agent", "--save", "mail"];

fn configuration_file(client: &ClientHome) -> PathBuf {
    client.home.path("config/trasker/cli/config.toml")
}

fn token_file(client: &ClientHome, name: &str) -> PathBuf {
    client
        .home
        .path(&format!("data/trasker/personal/tokens/{name}"))
}

fn configuration(client: &ClientHome) -> String {
    fs::read_to_string(configuration_file(client)).unwrap()
}

/// The number of tokens on the server.
fn tokens(client: &ClientHome) -> usize {
    token(client, &["list"]).success().lines().count()
}

fn names_in(directory: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();

    names.sort();
    names
}

#[test]
fn a_saved_token_operates_by_its_name_and_the_command_does_not_print_it() {
    let client = ClientHome::new();
    let server = client.serve();
    let before = format!("# My tokens\n{}\n# The end\n", client.usual_configuration());

    client.configure(&before);

    let saved = token(&client, &SAVE);
    let path = token_file(&client, "mail");
    let secret = fs::read_to_string(&path).unwrap();

    assert_eq!(saved.stderr, "");
    assert!(!saved.stdout.contains(&secret));
    assert!(
        saved
            .stdout
            .ends_with(&format!("  mail\n  Saved as mail in {}\n", path.display())),
        "{saved:?}"
    );
    assert_eq!(saved.code, Some(0));
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(names_in(path.parent().unwrap()), ["agent", "human", "mail"]);

    // Only one line is new, so the comments and `default_as` stay.
    let after = configuration(&client);
    let line = format!("mail = \"{}\"", path.display());

    assert_eq!(after.replace(&format!("{line}\n"), ""), before);
    assert_eq!(after.matches(&line).count(), 1);

    client.run(&["token", "list", "--as", "mail"]).success();

    let json = token(
        &client,
        &[
            "create", "agent", "--save", "other", "--name", "Other", "--json",
        ],
    )
    .json();
    let other = fs::read_to_string(token_file(&client, "other")).unwrap();

    assert_eq!(json["saved_as"], "other");
    assert_eq!(json["name"], "Other");
    assert!(json.get("secret").is_none());
    assert!(!json.to_string().contains(&other));

    for secret in [secret, other] {
        assert!(!server.log().contains(&secret));
        assert!(!configuration(&client).contains(&secret));
    }
}

#[test]
fn a_save_refuses_each_problem_before_the_server_makes_a_token() {
    let client = ClientHome::new();
    let _server = client.serve();
    let before = configuration(&client);
    let directory = token_file(&client, "");
    let mode = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };

    token(&client, &["create", "agent", "--save", "agent"]).assert_error(2, "saved_token_exists");

    for name in ["", ".mail", "a/b", "../mail", "a b"] {
        token(&client, &["create", "agent", "--save", name]).assert_error(2, "invalid_value");
    }

    token(&client, &["create", "agent", "--replace"]).assert_error(2, "invalid_value");
    token(&client, &[&SAVE[..], &["--request-id", "one"]].concat())
        .assert_error(2, "invalid_value");

    // A different configuration can use this file.
    fs::write(token_file(&client, "mail"), "other").unwrap();

    for arguments in [&SAVE[..], &[&SAVE[..], &["--replace"]].concat()] {
        token(&client, arguments).assert_error(2, "config_invalid");
    }

    assert_eq!(
        fs::read_to_string(token_file(&client, "mail")).unwrap(),
        "other"
    );
    fs::remove_file(token_file(&client, "mail")).unwrap();

    mode(&directory, 0o500);
    token(&client, &SAVE).assert_error(2, "config_invalid");
    mode(&directory, 0o700);

    mode(&configuration_file(&client), 0o400);

    let refused = token(&client, &SAVE);

    refused.assert_error(2, "config_invalid");
    assert!(
        refused.stderr.contains("run trasker token create again"),
        "{refused:?}"
    );
    assert!(!refused.stderr.contains("init"), "{refused:?}");
    mode(&configuration_file(&client), 0o600);

    let replaced = finish(
        client
            .command(&[&["token"], &SAVE[..]].concat())
            .env("TRASKER_CONNECTION", "unix:///other")
            .env("TRASKER_TOKEN", client.home.secret("personal", "human")),
    );

    replaced.assert_error(2, "invalid_value");

    // The server refuses, so the client leaves nothing.
    token(&client, &["create", "nobody", "--save", "mail"]).assert_error(1, "not_found");

    assert_eq!(configuration(&client), before);
    assert_eq!(names_in(&directory), ["agent", "human"]);
    assert_eq!(tokens(&client), 2);
}

#[test]
fn a_replace_writes_the_new_secret_and_lists_the_tokens_that_still_operate() {
    let client = ClientHome::new();
    let _server = client.serve();
    // The person keeps the secret elsewhere.
    let kept = client.home.path("kept");
    let path = token_file(&client, "agent");
    let old = fs::read_to_string(&path).unwrap();

    fs::rename(&path, &kept).unwrap();
    symlink(&kept, &path).unwrap();

    let before = configuration(&client);
    let replace = ["create", "agent", "--save", "agent", "--replace", "--json"];

    // The server refuses the agent, so the old secret stays.
    client
        .run(&[&["token"], &replace[..5]].concat())
        .assert_error(1, "access_denied");
    assert_eq!(fs::read_to_string(&kept).unwrap(), old);

    let replaced = token(&client, &replace).json();
    let new = fs::read_to_string(&kept).unwrap();
    let others = replaced["other_tokens"].as_array().unwrap();

    assert_ne!(new, old);
    assert!(path.is_symlink());
    assert_eq!(configuration(&client), before);
    assert_eq!(others.len(), 1);
    assert_eq!(others[0]["name"], "agent");
    assert_eq!(others[0]["actor"]["handle"], "agent");
    list_with(&client, &old).success();
    list_with(&client, &new).success();

    let id = others[0]["id"].as_str().unwrap();

    token(&client, &["revoke", id]).success();

    // A revoked token is not in the list.
    let again = token(&client, &replace[..5]).success();

    assert!(again.contains("still operate"), "{again}");
    assert!(again.contains(replaced["id"].as_str().unwrap()), "{again}");
    assert!(!again.contains(id), "{again}");
}

/// The proxy changes a file after the server made the token.
#[test]
fn a_failed_save_names_the_token_to_revoke_and_not_its_secret() {
    let client = ClientHome::new();
    let _server = client.serve();
    let path = token_file(&client, "mail");
    let configured = configuration_file(&client);

    for (name, file, contents, left) in [
        ("first", path.clone(), "other", Some("other")),
        ("second", configured, "# An editor\n", None),
    ] {
        let changed = file.clone();
        let socket = LossySocket::with(&client, name, move |_| {
            fs::write(&changed, contents).unwrap();
            false
        });

        client.configure(&client.usual_configuration().replace(
            &format!("unix://{}", client.home.socket("personal").display()),
            &socket.address,
        ));

        let failed = token(&client, &SAVE);

        assert_eq!(fs::read_to_string(file).unwrap(), contents);
        assert_eq!(fs::read_to_string(&path).ok().as_deref(), left);
        fs::remove_file(&path).ok();
        client.configure(&client.usual_configuration());

        let all = token(&client, &["list", "--json"]).json();
        let made = all["items"].as_array().unwrap().last().unwrap().clone();
        let id = made["id"].as_str().unwrap();

        failed.assert_error(1, "secret_not_saved");
        assert_eq!(made["name"], "mail");
        assert!(
            failed
                .stderr
                .contains(&format!("trasker token revoke {id}")),
            "{failed:?}"
        );
        assert!(!failed.stderr.contains("trasker_"), "{failed:?}");
        token(&client, &["revoke", id]).success();
    }

    assert_eq!(names_in(path.parent().unwrap()), ["agent", "human"]);
}

#[test]
fn a_save_after_a_lost_reply_leaves_no_name_and_no_file() {
    let client = ClientHome::new();
    let _server = client.serve();
    let socket = LossySocket::with(&client, "lossy", |_| true);
    let before = client.usual_configuration().replace(
        &format!("unix://{}", client.home.socket("personal").display()),
        &socket.address,
    );

    client.configure(&before);
    token(&client, &SAVE).assert_error(4, "outcome_unknown");
    assert_eq!(configuration(&client), before);
    assert_eq!(names_in(&token_file(&client, "")), ["agent", "human"]);

    client.configure(&client.usual_configuration());
    assert_eq!(tokens(&client), 3);
}

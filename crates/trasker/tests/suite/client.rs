//! How the client finds its server and its identity, and what it says when it
//! cannot.

use std::{
    fs::{self, Permissions},
    io::{Read, Write},
    os::unix::{fs::PermissionsExt, net::UnixListener},
    thread,
};

use serde_json::Value;

use crate::client_home::{ClientHome, Finished, finish};

const LIST: [&str; 2] = ["lane", "list"];

/// Says which actor a command used. Only the human can make a lane.
fn is_human(finished: &Finished) -> bool {
    let is_human = finished.code == Some(0);

    assert!(
        is_human || finished.stderr.contains("access_denied"),
        "{finished:?}"
    );

    is_human
}

/// A full HTTP reply with a JSON body.
pub(crate) fn http_reply(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

/// Listens on a socket, and gives the first request that arrives there.
pub(crate) fn capture(client: &ClientHome, reply: String) -> (String, thread::JoinHandle<String>) {
    let path = client.home.path("other-socket");
    let listener = UnixListener::bind(&path).unwrap();
    let request = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = vec![0; 10_000];
        let size = stream.read(&mut request).unwrap();

        stream.write_all(reply.as_bytes()).unwrap();
        String::from_utf8(request[..size].to_vec()).unwrap()
    });

    (format!("unix://{}", path.display()), request)
}

#[test]
fn the_caller_acts_as_the_agent_unless_something_selects_another_token() {
    let client = ClientHome::new();
    let _server = client.serve();
    let secret = client.home.secret("personal", "human");
    let mut number = 10;
    let mut create = |flags: &[&str], variables: &[(&str, &str)]| {
        number += 1;

        let key = format!("L{number}");
        let arguments = [&["lane", "create", "Lane", "--key", &key], flags].concat();

        is_human(&finish(
            client
                .command(&arguments)
                .env("TRASKER_WORKSPACE", "personal")
                .envs(variables.iter().copied()),
        ))
    };

    assert!(!create(&[], &[]));
    assert!(create(&["--as", "human"], &[]));
    assert!(create(&[], &[("TRASKER_AS", "human")]));
    assert!(create(&[], &[("TRASKER_TOKEN", &secret)]));
    // The flag replaces both variables.
    assert!(!create(&["--as", "agent"], &[("TRASKER_AS", "human")]));
    assert!(!create(&["--as", "agent"], &[("TRASKER_TOKEN", &secret)]));

    client.configure(
        &client
            .usual_configuration()
            .replace("default_as = \"agent\"", "default_as = \"human\""),
    );
    assert!(create(&[], &[]));
}

#[test]
fn an_unknown_saved_token_is_refused_without_a_second_choice() {
    let client = ClientHome::new();
    // No server runs, so the refusal comes before a contact.
    let by_flag = client.run(&["lane", "list", "--as", "greg"]);
    let by_variable = finish(
        client
            .command(&LIST)
            .env("TRASKER_WORKSPACE", "personal")
            .env("TRASKER_AS", "greg"),
    );

    for refused in [by_flag, by_variable] {
        refused.assert_error(2, "saved_token_unknown");
        assert!(refused.stderr.contains("agent, human"));
    }

    fs::remove_file(client.home.path("data/trasker/personal/tokens/human")).unwrap();
    client
        .run(&["lane", "list", "--as", "human"])
        .assert_error(2, "config_invalid");
}

#[test]
fn a_token_that_is_not_valid_is_refused_without_a_second_choice() {
    let client = ClientHome::new();
    let _server = client.serve();
    let with = |variables: &[(&str, &str)]| {
        finish(
            client
                .command(&LIST)
                .env("TRASKER_WORKSPACE", "personal")
                .envs(variables.iter().copied()),
        )
    };

    with(&[("TRASKER_TOKEN", "wrong")]).assert_error(1, "token_invalid");

    for variables in [
        &[("TRASKER_TOKEN", "")][..],
        &[("TRASKER_AS", "")],
        &[("TRASKER_TOKEN", "a\nb")],
        &[("TRASKER_TOKEN", "a"), ("TRASKER_AS", "human")],
    ] {
        with(variables).assert_error(2, "invalid_value");
    }
}

#[test]
fn a_replaced_connection_never_receives_a_saved_token() {
    let client = ClientHome::new();
    let (address, request) = capture(
        &client,
        http_reply("200 OK", r#"{"items": [], "next_cursor": null}"#),
    );

    for arguments in [
        &["lane", "list", "--connection", &address][..],
        &["lane", "list", "--connection", &address, "--as", "human"],
    ] {
        client.run(arguments).assert_error(2, "token_required");
    }

    finish(
        client
            .command(&LIST)
            .env("TRASKER_WORKSPACE", "personal")
            .env("TRASKER_CONNECTION", &address),
    )
    .assert_error(2, "token_required");

    // The first request that arrives is this one, with its own secret. It needs
    // no workspace.
    finish(
        client
            .command(&["lane", "list", "--connection", &address])
            .env("TRASKER_TOKEN", "own-secret"),
    )
    .success();

    let request = request.join().unwrap();

    assert!(request.contains("Bearer own-secret"), "{request}");
}

#[test]
fn without_a_workspace_the_client_refuses() {
    let client = ClientHome::new();
    let _server = client.serve();
    let refused = finish(&mut client.command(&LIST));

    refused.assert_error(2, "workspace_not_selected");
    assert!(refused.stderr.contains("personal"));

    let unknown = finish(&mut client.command(&["lane", "list", "--workspace", "work"]));

    unknown.assert_error(2, "config_invalid");
    assert!(unknown.stderr.contains("personal"));

    finish(&mut client.command(&["lane", "list", "--workspace", "personal"])).success();

    client.configure("");

    let unknown = finish(&mut client.command(&["lane", "list", "--workspace", "work"]));

    unknown.assert_error(2, "config_invalid");
    assert!(unknown.stderr.contains("It has: none."), "{unknown:?}");
}

#[test]
fn a_configuration_that_the_caller_names_must_exist() {
    let client = ClientHome::new();
    let _server = client.serve();
    let other = client.home.path("other.toml");
    let other = other.to_str().unwrap();
    let by_flag = || client.run(&["lane", "list", "--config", other]);

    by_flag().assert_error(2, "config_invalid");
    finish(
        client
            .command(&LIST)
            .env("TRASKER_WORKSPACE", "personal")
            .env("TRASKER_CONFIG", other),
    )
    .assert_error(2, "config_invalid");

    fs::write(other, client.usual_configuration()).unwrap();
    client.configure("this is not TOML");

    by_flag().success();
    client.run(&LIST).assert_error(2, "config_invalid");
}

#[test]
fn without_a_server_the_client_stops_and_starts_nothing() {
    let client = ClientHome::new();
    let missing = client.run(&LIST);

    client.serve().kill();
    assert!(client.home.socket("personal").exists());

    let not_listening = client.run(&LIST);

    for refused in [missing, not_listening] {
        refused.assert_error(4, "server_unreachable");
        assert!(refused.stderr.contains("trasker-server start"));
    }

    client.run(&LIST).assert_error(4, "server_unreachable");
}

#[test]
fn a_blocked_socket_does_not_suggest_a_start() {
    let client = ClientHome::new();
    let _server = client.serve();
    let socket = client.home.socket("personal");

    fs::set_permissions(&socket, Permissions::from_mode(0o000)).unwrap();

    let blocked = client.run(&LIST);

    blocked.assert_error(4, "connection_blocked");
    assert!(blocked.stderr.contains("sandbox"));
    assert!(!blocked.stderr.contains("start"));
}

#[test]
fn a_lost_reply_to_a_command_does_not_look_like_a_refusal() {
    for (arguments, code) in [
        (
            &["lane", "create", "Shop", "--key", "SHOP"][..],
            "outcome_unknown",
        ),
        (&LIST, "server_unreachable"),
    ] {
        let client = ClientHome::new();
        let (address, request) = capture(&client, String::new());

        finish(
            client
                .command(arguments)
                .env("TRASKER_CONNECTION", address)
                .env("TRASKER_TOKEN", "secret"),
        )
        .assert_error(4, code);
        request.join().unwrap();
    }
}

#[test]
fn a_command_sends_its_session() {
    let client = ClientHome::new();
    let _server = client.serve();
    let refused = client.run(&[
        "lane",
        "create",
        "Shop",
        "--key",
        "SHOP",
        "--session",
        " worker",
    ]);

    refused.assert_error(2, "invalid_value");
    assert!(refused.stderr.contains("session must not start"));
}

#[test]
fn a_wrong_argument_is_an_error_like_all_others() {
    let client = ClientHome::new();
    let text = client.run(&["lane", "list", "--wrong"]);

    text.assert_error(2, "invalid_value");
    assert!(text.stderr.contains("--wrong"));

    for arguments in [
        &["lane", "list", "--wrong", "--json"][..],
        &["--json", "lane", "create"],
        &["lane", "--json"],
        &["unknown", "--json"],
    ] {
        let json = client.run(arguments);
        let error: Value = serde_json::from_str(&json.stderr).unwrap();

        assert_eq!(json.code, Some(2), "{arguments:?}");
        assert_eq!(json.stdout, "");
        assert_eq!(error["error"]["class"], "invalid");
        assert_eq!(error["error"]["code"], "invalid_value");
        assert!(error["error"]["details"].is_object());
    }

    // After `--`, the word is a value.
    let value = client.run(&["lane", "list", "--", "--json"]);

    value.assert_error(2, "invalid_value");
}

#[test]
fn an_error_of_the_server_is_json_on_request() {
    let client = ClientHome::new();
    let refused = client.run(&["lane", "list", "--json"]);
    let error: Value = serde_json::from_str(&refused.stderr).unwrap();

    assert_eq!(refused.code, Some(4));
    assert_eq!(error["error"]["code"], "server_unreachable");
}

#[test]
fn nothing_that_the_client_prints_has_a_terminal_control_character() {
    let hostile = concat!(
        r#"{"error": {"class": "invalid", "code": "a\u001b[2J", "message": "b\u009b31m\u0007","#,
        r#" "details": {"c": "\u007f"}}}"#
    );

    for flags in [&[][..], &["--json"]] {
        let client = ClientHome::new();
        let (address, request) = capture(&client, http_reply("400 Bad Request", hostile));
        let printed = finish(
            client
                .command(&[&LIST[..], flags].concat())
                .env("TRASKER_CONNECTION", address)
                .env("TRASKER_TOKEN", "secret"),
        );

        request.join().unwrap();
        assert_eq!(printed.code, Some(2), "{printed:?}");
        assert!(printed.stderr.contains("[2J"));
        assert!(!printed.stderr.trim_end().chars().any(char::is_control));
    }

    // The parser repeats a wrong argument in its message.
    let printed = ClientHome::new().run(&["lane", "\u{1b}[2J\u{9b}"]);

    assert!(printed.stderr.contains("unrecognized subcommand"));
    assert!(
        !printed
            .stderr
            .chars()
            .any(|character| character.is_control() && character != '\n')
    );
}

#[test]
fn help_and_version_need_no_configuration() {
    let client = ClientHome::new();

    client.configure("this is not TOML");

    assert!(client.run(&["--help"]).success().contains("lane"));
    assert!(client.run(&["--version"]).success().contains("trasker "));
}

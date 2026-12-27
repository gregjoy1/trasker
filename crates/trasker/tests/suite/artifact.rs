//! The commands for artifacts.

use std::{io::ErrorKind, net::TcpListener};

use serde_json::Value;

use crate::{
    client_home::{ClientHome, Finished},
    task::{as_human, create, with_input, with_lane},
};

fn artifact(client: &ClientHome, arguments: &[&str]) -> Finished {
    as_human(client, &[&["artifact"], arguments].concat())
}

fn id(object: &Value) -> &str {
    object["id"].as_str().unwrap()
}

/// The values that each new artifact needs, except its parent.
const REPORT: [&str; 6] = [
    "add",
    "Report",
    "--uri",
    "https://example.com/1",
    "--usage",
    "output",
];

fn add(client: &ClientHome, flags: &[&str]) -> Value {
    artifact(client, &[&REPORT[..], flags, &["--json"]].concat()).json()
}

/// The time as the text output shows it, because the tests use UTC.
fn shown_time(time: &Value) -> String {
    let (time, _) = time.as_str().unwrap().split_once('.').unwrap();

    format!("{time}+00:00")
}

#[test]
fn a_human_adds_replaces_archives_and_restores() {
    let (client, _server) = with_lane();

    create(&client, &[]);

    let of_task = ["list", "--task", "eng-1"];

    assert_eq!(artifact(&client, &of_task).success(), "No artifacts.\n");

    let first = add(&client, &["--task", "eng-1"]);
    let comment = as_human(&client, &["comment", "add", "ENG-1", "Better", "--json"]).json();
    let second = with_input(
        &client,
        b"Second report\n",
        &[
            "artifact",
            "add",
            "-",
            "--uri",
            "https://example.com/2",
            "--usage",
            "input",
            "--kind",
            "report",
            "--origin",
            "external",
            "--replaces",
            id(&first),
            "--comment",
            id(&comment),
            "--json",
        ],
    )
    .json();
    let author = first["created_by"]["handle"].as_str().unwrap();
    let first_text = |mark: &str| {
        format!(
            "{}  Report{mark}\n  Link: https://example.com/1\n  Usage: output\n  Task: ENG-1\n  \
             Created: {} by {author}\n",
            id(&first),
            shown_time(&first["created_at"])
        )
    };
    let second_text = format!(
        "{}  Second report\n  Link: https://example.com/2\n  Usage: input\n  Kind: report\n  \
         Comment: {} on ENG-1\n  Replaces: {}\n  Origin: external\n  Created: {} by {author}\n",
        id(&second),
        id(&comment),
        id(&first),
        shown_time(&second["created_at"])
    );

    assert_eq!(
        artifact(&client, &of_task).success(),
        format!("{}\n{second_text}", first_text(""))
    );
    assert!(
        as_human(&client, &["task", "show", "ENG-1"])
            .success()
            .contains("\n  Comments: 1\n  Artifacts: 2\n")
    );
    assert_eq!(
        artifact(&client, &["archive", id(&first)]).success(),
        first_text("  (archived)")
    );
    assert_eq!(artifact(&client, &of_task).success(), second_text);
    assert_eq!(
        artifact(&client, &["show", id(&first)]).success(),
        first_text("  (archived)")
    );
    assert_eq!(
        artifact(&client, &[&of_task[..], &["--archived"]].concat()).success(),
        format!("{}\n{second_text}", first_text("  (archived)"))
    );
    assert_eq!(
        artifact(&client, &["restore", id(&first)]).success(),
        first_text("")
    );

    let page = [&of_task[..], &["--limit", "1", "--json"]].concat();
    let page = artifact(&client, &page).json();
    let after = page["next_cursor"].as_str().unwrap();
    let next = artifact(&client, &["list", "--task", "ENG-1", "--after", after]).success();

    assert_eq!(id(&page["items"][0]), id(&first));
    assert_eq!(next, second_text);
}

#[test]
fn a_project_has_artifacts_and_a_command_needs_exactly_one_parent() {
    let (client, _server) = with_lane();

    create(&client, &[]);
    as_human(&client, &["project", "create", "Launch"]).success();

    let added = add(&client, &["--project", "launch"]);

    assert_eq!(added["parent"]["name"], "Launch");
    assert!(
        artifact(&client, &["list", "--project", "Launch"])
            .success()
            .contains("\n  Project: Launch\n")
    );

    let both = ["--project", "Launch", "--task", "ENG-1"];

    for flags in [&[][..], &both] {
        artifact(&client, &[&REPORT[..], flags].concat()).assert_error(2, "invalid_value");
        artifact(&client, &[&["list"], flags].concat()).assert_error(2, "invalid_value");
    }
}

/// The link points to a server that sees each connection.
#[test]
fn no_program_opens_a_link() {
    let (client, _server) = with_lane();
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    let uri = format!("http://{}/report", target.local_addr().unwrap());

    target.set_nonblocking(true).unwrap();
    create(&client, &[]);

    let new = [
        "add", "Report", "--task", "ENG-1", "--uri", &uri, "--usage", "output", "--json",
    ];
    let added = artifact(&client, &new).json();

    assert_eq!(added["uri"], uri);

    for operation in ["show", "archive", "restore"] {
        artifact(&client, &[operation, id(&added)]).success();
    }

    artifact(&client, &["list", "--task", "ENG-1"]).success();
    assert_eq!(target.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

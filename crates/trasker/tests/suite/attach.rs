//! Artifacts that come with a new task or a new question, through both programs.

use std::fs;

use serde_json::Value;

use crate::{
    client_home::ClientHome,
    home::Server,
    lost_reply::{self, LossySocket},
    task::{as_human, with_lane},
};

/// A server with the lane `ENG`, and the argument that attaches a file.
fn with_file() -> (ClientHome, Server, String) {
    let (client, server) = with_lane();
    let path = client.home.path("report.md");

    fs::write(&path, "# Report").unwrap();

    let attached = format!("Report={}", path.display());

    (client, server, attached)
}

fn create_arguments(file: &str) -> [&str; 12] {
    [
        "task",
        "create",
        "Fix login",
        "--lane",
        "ENG",
        "--artifact-file",
        file,
        "--artifact-uri",
        "Search=https://example.com?q=a",
        "--artifact-usage",
        "input",
        "--json",
    ]
}

fn artifacts(client: &ClientHome, task: &str) -> Vec<Value> {
    let list = as_human(client, &["artifact", "list", "--task", task, "--json"]).json();

    list["items"].as_array().unwrap().clone()
}

/// The number of files that the server received, and that no artifact uses.
fn uploads(client: &ClientHome) -> usize {
    let directory = "data/trasker/personal/data/artifacts/uploads";

    fs::read_dir(client.home.path(directory)).unwrap().count()
}

#[test]
fn a_new_task_and_a_new_question_come_with_files_and_links() {
    let (client, _server, file) = with_file();
    let task = as_human(&client, &create_arguments(&file)).json();
    let added = artifacts(&client, "ENG-1");

    assert_eq!(task["artifact_count"], 2);
    assert_eq!(added[0]["title"], "Report");
    assert_eq!(added[0]["file_name"], "report.md");
    assert_eq!(added[0]["media_type"], "text/markdown");
    assert_eq!(added[0]["size"], 8);
    assert_eq!(added[0]["usage"], "input");
    assert_eq!(added[1]["title"], "Search");
    // Only the first `=` is a separator.
    assert_eq!(added[1]["uri"], "https://example.com?q=a");

    as_human(
        &client,
        &["grant", "give", "agent", "comment", "--lane", "ENG"],
    )
    .success();

    let ask = [
        "question",
        "ask",
        "ENG-1",
        "Is it good?",
        "--to",
        "agent",
        "--artifact-file",
        &file,
        "--artifact-usage",
        "output",
        "--json",
    ];
    let question = as_human(&client, &ask).json();
    let added = artifacts(&client, "ENG-1");

    assert_eq!(added.len(), 3);
    assert_eq!(added[2]["parent"]["type"], "comment");
    assert_eq!(added[2]["parent"]["id"], question["id"]);
    assert_eq!(added[2]["usage"], "output");
}

#[test]
fn wrong_arguments_send_no_file() {
    let (client, _server, file) = with_file();
    let create = ["task", "create", "Fix login", "--lane", "ENG", "--json"];

    for wrong in [
        &["--artifact-file", &file][..],
        &["--artifact-usage", "input"],
        &["--artifact-uri", "no title", "--artifact-usage", "input"],
        &["--artifact-file", "Report=..", "--artifact-usage", "input"],
        // The same key two times.
        &[
            "--artifact-file",
            &file,
            "--artifact-usage",
            "input",
            "--metadata",
            "a=1",
            "--metadata-json",
            "a=2",
        ],
    ] {
        as_human(&client, &[&create, wrong].concat()).assert_error_json(2, "invalid_value");
    }

    assert_eq!(uploads(&client), 0);
}

/// The new command sends the file again, and the server knows that it is the same.
#[test]
fn after_two_lost_replies_a_repeat_makes_no_second_task_and_no_second_artifact() {
    let (client, _server, file) = with_file();
    let arguments = create_arguments(&file);
    // The upload succeeds. The replies to the command and to its repeat are lost.
    let socket = LossySocket::new(&client, "lossy", 1..3);
    let lost = lost_reply::as_human(&client, &socket.address, &arguments);
    let error: Value = serde_json::from_str(&lost.stderr).unwrap();
    let request_id = error["error"]["details"]["request_id"].as_str().unwrap();

    assert_eq!(error["error"]["code"], "outcome_unknown");

    let again = [&arguments[..], &["--request-id", request_id]].concat();
    let repeated = as_human(&client, &again).json();

    assert_eq!(repeated["repeated"], true);
    assert_eq!(repeated["key"], "ENG-1");
    assert_eq!(artifacts(&client, "ENG-1").len(), 2);
    as_human(&client, &["task", "show", "ENG-2"]).assert_error(1, "not_found");
}

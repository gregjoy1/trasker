//! The commands for comments.

use serde_json::Value;

use crate::{
    client_home::{ClientHome, Finished},
    task::{as_human, create, with_input, with_lane},
};

fn comment(client: &ClientHome, arguments: &[&str]) -> Finished {
    as_human(client, &[&["comment"], arguments].concat())
}

fn id(comment: &Value) -> &str {
    comment["id"].as_str().unwrap()
}

/// The time as the text output shows it, because the tests use UTC.
fn shown_time(time: &Value) -> String {
    let (time, _) = time.as_str().unwrap().split_once('.').unwrap();

    format!("{time}+00:00")
}

#[test]
fn a_human_adds_replies_edits_and_lists() {
    let (client, _server) = with_lane();

    create(&client, &[]);

    assert_eq!(
        comment(&client, &["list", "ENG-1"]).success(),
        "No comments.\n"
    );

    let added = with_input(
        &client,
        b"First line\n\n  Second\n",
        &["comment", "add", "eng-1", "-", "--json"],
    )
    .json();
    let reply = with_input(
        &client,
        b"Yes",
        &["comment", "reply", id(&added), "-", "--json"],
    )
    .json();
    let edited = with_input(
        &client,
        b"No",
        &["comment", "edit", id(&reply), "-", "--json"],
    )
    .json();

    assert_eq!(added["body"], "First line\n\n  Second\n");
    assert_eq!(reply["parent"]["id"], added["id"]);
    assert_eq!(edited["body"], "No");

    let author = added["author"]["handle"].as_str().unwrap();
    let first = format!(
        "{}  ENG-1  {} by {author}\n  First line\n\n    Second\n",
        id(&added),
        shown_time(&added["created_at"])
    );
    let second = format!(
        "{}  ENG-1  {} by {author}\n  Reply to: {}\n  Edited: {}\n  No\n",
        id(&reply),
        shown_time(&reply["created_at"]),
        id(&added),
        shown_time(&edited["edited_at"])
    );

    assert_eq!(
        comment(&client, &["list", "ENG-1"]).success(),
        format!("{first}\n{second}")
    );
    assert!(
        as_human(&client, &["task", "show", "ENG-1"])
            .success()
            .contains("\n  Comments: 2\n")
    );

    let page = comment(&client, &["list", "ENG-1", "--limit", "1", "--json"]).json();
    let after = page["next_cursor"].as_str().unwrap();
    let next = comment(&client, &["list", "ENG-1", "--after", after, "--json"]).json();

    assert_eq!(page["items"][0]["id"], added["id"]);
    assert_eq!(next["items"][0]["id"], reply["id"]);
}

#[test]
fn only_the_author_can_edit() {
    let (client, _server) = with_lane();

    create(&client, &[]);

    let grant = ["grant", "give", "agent", "admin", "--whole-workspace"];

    as_human(&client, &grant).success();

    let added = comment(&client, &["add", "ENG-1", "Text", "--json"]).json();

    client
        .run(&["comment", "edit", id(&added), "New"])
        .assert_error(1, "not_author");
}

#[test]
fn a_comment_from_outside_sends_nothing_to_the_terminal() {
    let (client, _server) = with_lane();

    create(&client, &[]);

    for arguments in [
        &[
            "actor", "create", "mail", "--kind", "agent", "--origin", "external",
        ][..],
        &["grant", "give", "mail", "comment", "--lane", "ENG"],
        &["token", "create", "mail", "--save", "mail"],
    ] {
        as_human(&client, arguments).success();
    }

    let hostile = "Red \u{1b}[31mtext\u{9b}2J\nNext\r line";
    let as_mail = |arguments: &[&str]| client.run(&[arguments, &["--as", "mail"]].concat());
    let added = as_mail(&["comment", "add", "ENG-1", hostile, "--json"]).json();

    assert_eq!(added["origin"], "external");
    // A program gets the exact text.
    assert_eq!(added["body"], hostile);

    let printed = comment(&client, &["list", "ENG-1"]).success();

    assert!(
        printed.contains(" by mail\n  Origin: external\n  Red "),
        "{printed}"
    );
    assert!(
        !printed.contains(|character: char| character.is_control() && character != '\n'),
        "{printed:?}"
    );

    let marked = ["add", "ENG-1", "A mail", "--origin", "external"];

    assert!(
        comment(&client, &marked)
            .success()
            .ends_with("\n  Origin: external\n")
    );
}

#[test]
fn a_comment_links_a_task_and_mentions_an_actor() {
    let (client, _server) = with_lane();

    create(&client, &[]);
    create(&client, &[]);
    comment(&client, &["add", "ENG-2", "@agent, look at #eng-1."]).success();

    assert_eq!(
        as_human(&client, &["relation", "list", "ENG-2"]).success(),
        "mentions       ENG-1       Fix login  (open, Todo)\n"
    );

    let events = ["event", "list", "--type", "comment.mentioned", "--json"];
    let events = as_human(&client, &events).json();
    let actor = as_human(&client, &["actor", "show", "agent", "--json"]).json();

    assert_eq!(events["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        events["items"][0]["changes"]["actor"]["new"]["id"],
        actor["id"]
    );
}

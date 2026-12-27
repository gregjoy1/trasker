//! The commands for questions.

use serde_json::Value;

use crate::{
    client_home::{ClientHome, Finished},
    home::Server,
    task::{as_human, create, with_input, with_lane},
};

/// The task `ENG-1`, and an agent that can work on it.
fn with_task() -> (ClientHome, Server) {
    let (client, server) = with_lane();

    create(&client, &[]);
    as_human(
        &client,
        &["grant", "give", "agent", "work", "--lane", "ENG"],
    )
    .success();

    (client, server)
}

fn human(client: &ClientHome) -> String {
    let workspace = as_human(client, &["actor", "list", "--json"]).json();

    workspace["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|actor| actor["kind"] == "human")
        .unwrap()["handle"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The agent asks the human in a session.
fn ask(client: &ClientHome, session: &str, body: &str) -> Value {
    let to = human(client);

    client
        .run(&[
            "question",
            "ask",
            "eng-1",
            body,
            "--to",
            &to,
            "--session",
            session,
            "--json",
        ])
        .json()
}

fn as_agent(client: &ClientHome, arguments: &[&str]) -> Finished {
    client.run(&[&["question"], arguments].concat())
}

fn id(question: &Value) -> &str {
    question["id"].as_str().unwrap()
}

/// The time as the text output shows it, because the tests use UTC.
fn shown_time(time: &Value) -> String {
    let (time, _) = time.as_str().unwrap().split_once('.').unwrap();

    format!("{time}+00:00")
}

#[test]
fn an_agent_asks_and_the_human_finds_the_question_and_replies() {
    let (client, _server) = with_task();
    let greg = human(&client);

    assert_eq!(
        as_human(&client, &["question", "list"]).success(),
        "No open questions.\n"
    );

    let asked = ask(&client, "build-1", "7 or 30 days?\nLine 2");
    let heading = format!(
        "{}  ENG-1  {} by agent\n  To: {greg} (open)\n  Session: build-1\n",
        id(&asked),
        shown_time(&asked["created_at"])
    );

    assert_eq!(
        as_human(&client, &["question", "list", "--my-turn"]).success(),
        format!("{heading}  Last reply: none\n  Your turn: yes\n  7 or 30 days?\n  Line 2\n")
    );

    let replied = with_input(
        &client,
        b"30\n",
        &["question", "reply", "eng-1", "-", "--json"],
    )
    .json();
    let answer = &replied["replies"][0];

    assert_eq!(answer["body"], "30\n");

    let last_reply = format!(
        "  Last reply: {} by {greg}\n",
        shown_time(&answer["created_at"])
    );

    // A different session finds the reply.
    assert_eq!(
        as_agent(&client, &["list", "--my-turn", "--session", "build-2"]).success(),
        format!("{heading}{last_reply}  Your turn: yes\n  7 or 30 days?\n  Line 2\n")
    );
    assert_eq!(
        as_human(&client, &["question", "list", "--my-turn"]).success(),
        "No open questions.\n"
    );
    assert_eq!(
        as_human(&client, &["question", "show", id(&asked)]).success(),
        format!(
            "{heading}{last_reply}  7 or 30 days?\n  Line 2\n\n\
             {}  ENG-1  {} by {greg}\n  Reply to: {}\n  30\n",
            id(answer),
            shown_time(&answer["created_at"]),
            id(&asked)
        )
    );
    assert!(
        as_human(&client, &["comment", "list", "ENG-1"])
            .success()
            .contains(&format!(
                "\n  Question to: {greg} (open)\n  7 or 30 days?\n"
            ))
    );
}

#[test]
fn a_task_key_is_sufficient_for_exactly_one_question() {
    let (client, _server) = with_task();
    let reply = |arguments: &[&str]| as_agent(&client, &[&["reply"], arguments].concat());

    let none = reply(&["ENG-1", "Text"]);

    none.assert_error(2, "question_ambiguous");
    assert!(none.stderr.contains("has no open question"), "{none:?}");

    let first = ask(&client, "build-1", "7 or 30 days?");

    // The asker can also reply again.
    assert!(
        reply(&["ENG-1", "Or 14?"])
            .success()
            .starts_with(&format!("{}  ENG-1  ", id(&first)))
    );

    let second = ask(&client, "build-1", "First line\nsecond line");
    let two = reply(&["ENG-1", "Text"]);

    two.assert_error(2, "question_ambiguous");
    assert!(
        two.stderr
            .contains(&format!("  {}  agent asks ", id(&second))),
        "{two:?}"
    );
    assert!(two.stderr.contains(": First line second line"), "{two:?}");

    let error = reply(&["ENG-1", "Text", "--json"]);

    error.assert_error_json(2, "question_ambiguous");

    let error: Value = serde_json::from_str(&error.stderr).unwrap();
    let questions = &error["error"]["details"]["questions"];

    assert_eq!(questions[0]["id"], first["id"]);
    assert_eq!(questions[1]["id"], second["id"]);

    let replied = reply(&[id(&second), "Text", "--json"]).json();

    assert_eq!(replied["id"], second["id"]);
    reply(&["ENG-9", "Text"]).assert_error(1, "not_found");
}

#[test]
fn mine_needs_a_session_and_shows_only_its_questions() {
    let (client, _server) = with_task();
    let first = ask(&client, "build-1", "One?");

    ask(&client, "build-2", "Two?");
    as_agent(&client, &["list", "--mine"]).assert_error(2, "session_required");

    let mine = as_agent(
        &client,
        &["list", "--mine", "--session", "build-1", "--json"],
    )
    .json();

    assert_eq!(mine["items"].as_array().unwrap().len(), 1);
    assert_eq!(mine["items"][0]["id"], first["id"]);
}

#[test]
fn the_full_task_shows_its_open_questions_before_the_description() {
    let (client, _server) = with_task();
    let asked = ask(&client, "build-1", "7 or 30 days?");
    let part = format!("\n  Open questions:\n    {}  ENG-1  ", id(&asked));

    create(&client, &["--description", "Text"]);

    let to = human(&client);

    as_agent(&client, &["ask", "ENG-2", "Why?", "--to", &to]).success();

    let second = as_human(&client, &["task", "show", "ENG-2"]).success();

    assert!(second.contains("\n      Why?\n\nText\n"), "{second}");

    // The question does not stop `next`.
    let taken = client.run(&["task", "next"]).success();

    assert!(taken.starts_with("ENG-1  "), "{taken}");
    assert!(taken.contains(&part), "{taken}");
    assert!(taken.contains("\n      7 or 30 days?\n"), "{taken}");
}

#[test]
fn an_actor_cannot_ask_itself() {
    let (client, _server) = with_task();

    as_agent(&client, &["ask", "ENG-1", "Why?", "--to", "agent"])
        .assert_error(1, "question_to_self");
}

#[test]
fn a_human_answers_with_one_command_and_corrects_the_answer() {
    let (client, _server) = with_task();
    let greg = human(&client);
    let asked = ask(&client, "build-1", "7 or 30 days?");
    let answered = as_human(
        &client,
        &["question", "reply", "ENG-1", "30", "--accept", "--json"],
    )
    .json();

    assert_eq!(answered["id"], asked["id"]);
    assert_eq!(answered["state"], "answered");
    assert_eq!(answered["answer"]["id"], answered["replies"][0]["id"]);

    let replied = as_agent(&client, &["reply", id(&asked), "Or 31?", "--json"]).json();
    let second = replied["replies"][1]["id"].as_str().unwrap();
    let accept = ["question", "accept", id(&asked), second];

    as_human(&client, &accept).assert_error(1, "question_closed");

    let replaced = as_human(&client, &[&accept[..], &["--replace"]].concat()).success();

    assert!(
        replaced.contains(&format!("\n  To: {greg} (answered)\n")),
        "{replaced}"
    );
    assert!(
        replaced.contains(&format!("\n  Answer: {second}")),
        "{replaced}"
    );
    as_agent(&client, &["reply", id(&asked), "32", "--replace"]).assert_error(2, "invalid_value");
    client
        .run(&["comment", "edit", second, "Or 32?"])
        .assert_error(1, "answer_accepted");
}

#[test]
fn an_agent_withdraws_its_question() {
    let (client, _server) = with_task();
    let asked = ask(&client, "build-1", "7 or 30 days?");
    let withdraw = ["withdraw", id(&asked)];
    let withdrawn = as_agent(&client, &withdraw).success();

    assert!(withdrawn.contains(" (withdrawn)\n"), "{withdrawn}");
    as_agent(&client, &withdraw).assert_error(1, "question_closed");
    as_human(&client, &["question", "reply", id(&asked), "30"]).assert_error(1, "question_closed");
}

//! The command `trasker summary`.

use serde_json::Value;

use crate::{
    client_home::{ClientHome, Finished, finish},
    home::Server,
    task::{as_human, create, with_lane},
};

/// The handle of the human.
fn human(client: &ClientHome) -> String {
    let actors = as_human(client, &["actor", "list", "--json"]).json();
    let actors = actors["items"].as_array().unwrap();
    let human = actors.iter().find(|actor| actor["kind"] == "human");

    human.unwrap()["handle"].as_str().unwrap().to_owned()
}

/// `ENG-1` with a question of the agent, `ENG-2` that is reserved for the human,
/// `ENG-3` that it must review, and `ENG-4` that the agent holds.
fn with_work() -> (ClientHome, Server, String) {
    let (client, server) = with_lane();
    let greg = human(&client);

    as_human(
        &client,
        &["grant", "give", "agent", "work", "--lane", "ENG"],
    )
    .success();

    for _ in 0..4 {
        create(&client, &[]);
    }

    client
        .run(&[
            "question",
            "ask",
            "ENG-1",
            "7 or\n30 days?",
            "--to",
            &greg,
            "--session",
            "one",
        ])
        .success();

    for task in ["ENG-2", "ENG-3"] {
        as_human(&client, &["task", "assign", task, &greg]).success();
    }

    as_human(
        &client,
        &["task", "set-status", "ENG-3", "--type", "review"],
    )
    .success();
    client
        .run(&["task", "take", "ENG-4", "--session", "one"])
        .success();

    (client, server, greg)
}

/// Runs a command of the summary as a shell does.
fn follow(client: &ClientHome, command: &Value, flags: &[&str]) -> Finished {
    let words = shlex::split(command.as_str().unwrap()).unwrap();
    let words: Vec<_> = words.iter().map(String::as_str).collect();

    assert_eq!(words[0], "trasker");
    client.run(&[&words[1..], flags].concat())
}

/// The rows of a command that lists the rest of a part.
fn list(client: &ClientHome, command: &Value) -> Value {
    follow(client, command, &["--as", "human", "--json"]).json()["items"].take()
}

#[test]
fn a_human_sees_what_waits_and_each_command_resolves_its_row() {
    let (client, _server, greg) = with_work();
    let json = as_human(&client, &["summary", "--json"]).json();
    let attention = &json["attention"];
    let question = &attention["questions"]["items"][0];
    let text = as_human(&client, &["summary"]).success();
    let newest = &json["recent_changes"]["items"][0];

    assert!(
        text.starts_with(&format!(
            "Questions that wait for you:\n  \
             {id}  ENG-1  7 or 30 days?\n    \
             Reason: agent asks you. Waits for less than a minute\n    \
             Command: trasker question reply {id} \"<your reply>\"\n\n\
             Tasks that are reserved for you:\n  \
             ENG-2       medium  Fix login  (Todo, reserved for {greg})\n    \
             Reason: it is ready, and reserved for you. Waits for less than a minute\n    \
             Command: trasker task take ENG-2\n\n\
             Tasks that wait for your review:\n  \
             ENG-3       medium  Fix login  (",
            id = question["id"].as_str().unwrap()
        )),
        "{text}"
    );
    assert!(
        text.contains(
            "\n\nHeld tasks:\n  ENG-4       medium  Fix login  (Todo, held by agent for less than \
             a minute in the session one)\n\nRecent changes:\n  "
        ),
        "{text}"
    );
    assert!(
        text.contains(&format!("{}  ", newest["number"]))
            && text.contains("  task.taken  ENG-4  by agent\n"),
        "{text}"
    );
    assert_eq!(newest["type"], "task.taken");

    for group in ["questions", "reserved_tasks", "reviews"] {
        follow(
            &client,
            &attention[group]["items"][0]["command"],
            &["--as", "human", "--session", "two"],
        )
        .success();
    }

    let json = as_human(&client, &["summary", "--json"]).json();

    for group in ["questions", "reserved_tasks", "reviews"] {
        assert_eq!(
            json["attention"][group]["items"].as_array().unwrap().len(),
            0,
            "{group}"
        );
    }

    // A new session of the agent finds the reply, and ends the question.
    let json = client
        .run(&["summary", "--session", "two", "--json"])
        .json();

    follow(
        &client,
        &json["attention"]["questions"]["items"][0]["command"],
        &[],
    )
    .success();

    let text = client.run(&["summary"]).success();

    assert!(
        text.starts_with(
            "Questions that wait for you: none\n\nTasks that are reserved for you: none\n\n\
             Tasks that wait for your review: none\n\nComments that mention you: none\n\n\
             Held tasks:\n"
        ),
        "{text}"
    );
}

#[test]
fn mine_needs_a_session_and_hides_the_work_of_the_others() {
    let (client, _server, _) = with_work();

    as_human(&client, &["question", "reply", "ENG-1", "30"]).success();
    client
        .run(&["summary", "--mine"])
        .assert_error(2, "session_required");

    let rows = |session: &str| {
        let json = client
            .run(&["summary", "--mine", "--session", session, "--json"])
            .json();
        let questions = &json["attention"]["questions"]["items"];

        [questions, &json["held_tasks"]["items"]].map(|rows| rows.as_array().unwrap().len())
    };

    assert_eq!(rows("one"), [1, 1]);
    assert_eq!(rows("two"), [0, 0]);
}

#[test]
fn each_part_with_more_rows_names_a_command_that_lists_them() {
    let (client, _server, greg) = with_work();
    let human = |arguments: &[&str]| {
        as_human(&client, &[arguments, &["--session", "one"]].concat()).success();
    };

    for number in 0..63 {
        let task = create(&client, &[]);
        let task = task["key"].as_str().unwrap();

        match number % 3 {
            0 => human(&["task", "take", task]),
            1 => human(&["task", "assign", task, &greg]),
            _ => {
                human(&["task", "assign", task, &greg]);
                human(&["task", "set-status", task, "--type", "review"]);
            }
        }
    }

    for _ in 0..21 {
        client
            .run(&["question", "ask", "ENG-1", "Why?", "--to", &greg])
            .success();
    }

    let text = as_human(&client, &["summary"]).success();

    assert!(
        text.ends_with("\n  There are more. List them with: trasker event list --newest-first\n"),
        "{text}"
    );

    for arguments in [
        &["summary", "--json"][..],
        &["summary", "--json", "--mine", "--session", "one"],
    ] {
        let json = as_human(&client, arguments).json();
        let attention = &json["attention"];

        for part in [
            &attention["questions"],
            &attention["reserved_tasks"],
            &attention["reviews"],
            &json["held_tasks"],
            &json["recent_changes"],
        ] {
            assert_eq!(part["items"].as_array().unwrap().len(), 20);

            let all = list(&client, &part["more"]);

            assert!(all.as_array().unwrap().len() > 20, "{}", part["more"]);
        }
    }
}

#[test]
fn a_mention_waits_until_its_command_runs() {
    let (client, _server) = with_lane();

    as_human(
        &client,
        &["grant", "give", "agent", "comment", "--lane", "ENG"],
    )
    .success();
    create(&client, &[]);
    as_human(
        &client,
        &["comment", "add", "ENG-1", "@agent,\nplease look"],
    )
    .success();

    let json = client.run(&["summary", "--json"]).json();
    let mention = &json["attention"]["mentions"]["items"][0];
    let id = mention["id"].as_str().unwrap();
    let text = client.run(&["summary"]).success();

    assert_eq!(mention["reason"], "mentioned_you");
    assert!(
        text.contains(&format!(
            "\n\nComments that mention you:\n  \
             {id}  ENG-1  @agent, please look\n    \
             Reason: {} mentions you. Waits for less than a minute\n    \
             Command: trasker comment reply {id} \"<your reply>\"\n\nHeld tasks",
            human(&client)
        )),
        "{text}"
    );

    follow(&client, &mention["command"], &["--session", "one"]).success();

    let text = client.run(&["summary", "--session", "two"]).success();

    assert!(text.contains("Comments that mention you: none"), "{text}");
}

#[test]
fn the_flag_then_the_variable_then_the_configuration_limit_the_mentions() {
    let (client, _server) = with_lane();
    let usual = client.usual_configuration();
    let configure = |mentions: &str| {
        client
            .configure(&usual.replace("default_as", &format!("mentions = {mentions}\ndefault_as")));
    };
    let run = |flags: &[&str], variable: Option<&str>| {
        let mut command = client.command(&[&["summary", "--json"], flags].concat());

        command.env("TRASKER_WORKSPACE", "personal");

        if let Some(mentions) = variable {
            command.env("TRASKER_MENTIONS", mentions);
        }

        finish(&mut command)
    };
    let rows = |flags: &[&str], variable: Option<&str>| {
        run(flags, variable).json()["attention"]["mentions"]["items"]
            .as_array()
            .unwrap()
            .len()
    };

    as_human(
        &client,
        &["grant", "give", "agent", "comment", "--lane", "ENG"],
    )
    .success();

    for _ in 0..21 {
        let task = create(&client, &[]);

        as_human(
            &client,
            &["comment", "add", task["key"].as_str().unwrap(), "@agent"],
        )
        .success();
    }

    assert_eq!(rows(&[], None), 20);
    configure("3");
    assert_eq!(rows(&[], None), 3);
    assert_eq!(rows(&[], Some("2")), 2);
    assert_eq!(rows(&["--mentions", "1"], Some("2")), 1);
    assert_eq!(rows(&["--mentions", "0"], Some("2")), 0);
    configure("200");
    assert_eq!(rows(&[], None), 21);

    for wrong in ["", "-1", "1.5", "201", "many"] {
        run(&[], Some(wrong)).assert_error_json(2, "invalid_value");
    }

    run(&["--mentions", "201"], None).assert_error_json(2, "invalid_value");

    for wrong in ["201", "-1", "\"20\""] {
        configure(wrong);
        run(&[], None).assert_error_json(2, "config_invalid");
    }
}

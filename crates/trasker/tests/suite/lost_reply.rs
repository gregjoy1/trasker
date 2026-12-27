//! Commands whose replies do not arrive.

use std::{
    io::{self, Read, Write},
    net::Shutdown,
    ops::Range,
    os::unix::net::{UnixListener, UnixStream},
    path::Path,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{
    client::http_reply,
    client_home::{ClientHome, Finished, finish},
    home::Server,
};

/// Stands between the client and a real server. It loses some of the replies.
pub(crate) struct LossySocket {
    pub(crate) address: String,
    /// Gives one value for each connection of a client.
    pub(crate) connections: mpsc::Receiver<()>,
}

impl LossySocket {
    pub(crate) fn new(client: &ClientHome, name: &str, replies_to_lose: Range<usize>) -> Self {
        Self::with(client, name, move |number| {
            replies_to_lose.contains(&number)
        })
    }

    /// `loses_reply` runs after the server did the command, and before the client
    /// knows it. It gets the number of the connection, from 0.
    pub(crate) fn with(
        client: &ClientHome,
        name: &str,
        loses_reply: impl Fn(usize) -> bool + Send + 'static,
    ) -> Self {
        let path = client.home.path(name);
        let listener = UnixListener::bind(&path).unwrap();
        let server = client.home.socket("personal");
        let (connected, connections) = mpsc::channel();

        // The thread ends with the test program.
        thread::spawn(move || {
            for (number, stream) in listener.incoming().enumerate() {
                connected.send(()).ok();
                forward(&stream.unwrap(), &server, || loses_reply(number));
            }
        });

        Self {
            address: format!("unix://{}", path.display()),
            connections,
        }
    }
}

/// Sends the request on. The first bytes of a reply prove that the server did
/// the command, so a lost reply ends there.
fn forward(client: &UnixStream, server: &Path, loses_reply: impl FnOnce() -> bool) {
    let server = UnixStream::connect(server).unwrap();
    let mut from_client = client.try_clone().unwrap();
    let mut to_server = server.try_clone().unwrap();
    // Until the client closes its side, the server keeps the connection.
    let requests = thread::spawn(move || {
        io::copy(&mut from_client, &mut to_server).ok();
        to_server.shutdown(Shutdown::Both).ok();
    });
    let mut start = [0; 1_024];
    let size = (&server).read(&mut start).unwrap();

    if !loses_reply() {
        (&*client).write_all(&start[..size]).unwrap();
        io::copy(&mut &server, &mut &*client).ok();
        requests.join().unwrap();
        return;
    }

    for stream in [client, &server] {
        stream.shutdown(Shutdown::Both).ok();
    }
}

fn with_lane() -> (ClientHome, Server) {
    let client = ClientHome::new();
    let server = client.serve();

    client
        .run(&["lane", "create", "A lane", "--key", "ENG", "--as", "human"])
        .success();

    (client, server)
}

pub(crate) fn as_human(client: &ClientHome, address: &str, arguments: &[&str]) -> Finished {
    finish(
        client
            .command(arguments)
            .env("TRASKER_CONNECTION", address)
            .env("TRASKER_TOKEN", client.home.secret("personal", "human")),
    )
}

/// The keys of all tasks.
fn tasks(client: &ClientHome) -> Vec<String> {
    let list = client
        .run(&["task", "list", "--json", "--as", "human"])
        .json();
    let tasks = list["items"].as_array().unwrap();

    tasks
        .iter()
        .map(|task| task["key"].as_str().unwrap().to_owned())
        .collect()
}

const CREATE: [&str; 6] = ["task", "create", "Fix login", "--lane", "ENG", "--json"];

#[test]
fn after_one_lost_reply_the_client_repeats_the_command_and_the_work_is_done_once() {
    let (client, _server) = with_lane();
    let socket = LossySocket::new(&client, "lossy", 0..1);
    let created = as_human(&client, &socket.address, &CREATE);

    assert!(
        created.stderr.contains(r#""code":"repeated""#),
        "{created:?}"
    );

    let created = created.json();

    assert_eq!(created["key"], "ENG-1");
    assert_eq!(created["repeated"], true);
    assert_eq!(socket.connections.try_iter().count(), 2);
    assert_eq!(tasks(&client), ["ENG-1"]);
}

#[test]
fn after_two_lost_replies_the_caller_can_repeat_the_command_with_its_request_id() {
    let (client, _server) = with_lane();
    let socket = LossySocket::new(&client, "lossy", 0..2);
    let lost = as_human(&client, &socket.address, &CREATE);
    let error: Value = serde_json::from_str(&lost.stderr).unwrap();
    let request_id = error["error"]["details"]["request_id"].as_str().unwrap();

    assert_eq!((lost.code, lost.stdout.as_str()), (Some(4), ""));
    assert_eq!(error["error"]["code"], "outcome_unknown");
    assert_eq!(error["error"]["class"], "unavailable");
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains(&format!("--request-id {request_id}"))
    );
    assert_eq!(socket.connections.try_iter().count(), 2);

    let again = [&CREATE[..], &["--request-id", request_id]].concat();
    let created = as_human(&client, &socket.address, &again).json();

    assert_eq!(created["key"], "ENG-1");
    assert_eq!(created["repeated"], true);
    assert_eq!(tasks(&client), ["ENG-1"]);
}

/// The false server loses the first reply, and answers the repeat with an error.
/// Only an error that comes after the search for the `request_id` proves that the
/// first command had no effect.
#[test]
fn an_error_for_the_repeat_shows_the_result_only_if_the_server_looked_for_the_command() {
    let client = ClientHome::new();

    for (class, code, is_known) in [
        ("unauthenticated", "token_invalid", false),
        ("internal", "internal_error", false),
        ("unavailable", "server_not_ready", false),
        ("denied", "access_denied", true),
        ("not_found", "not_found", true),
    ] {
        let path = client.home.path(code);
        let listener = UnixListener::bind(&path).unwrap();
        let body =
            json!({"error": {"class": class, "code": code, "message": "No.", "details": {}}});
        let reply = http_reply("400 Bad Request", &body.to_string());

        // The thread ends with the test program.
        thread::spawn(move || {
            for reply in ["", &reply] {
                let (mut stream, _) = listener.accept().unwrap();

                assert!(stream.read(&mut [0; 10_000]).unwrap() > 0);
                stream.write_all(reply.as_bytes()).unwrap();
            }
        });

        let failed = finish(
            client
                .command(&CREATE)
                .env("TRASKER_CONNECTION", format!("unix://{}", path.display()))
                .env("TRASKER_TOKEN", client.home.secret("personal", "human")),
        );
        let error: Value = serde_json::from_str(&failed.stderr).unwrap();
        let error = &error["error"];

        if is_known {
            assert_eq!(error["code"], code);
        } else {
            let message = error["message"].as_str().unwrap();

            assert_eq!(error["code"], "outcome_unknown", "{code}");
            assert_eq!(error["details"]["repeat_error"], code);
            assert!(message.contains(code), "{message}");
            assert!(message.contains("--request-id"), "{message}");
        }
    }
}

/// The version is a part of the content of the command, so a repeat with a
/// version that the client reads again would not be the same command.
#[test]
fn after_two_lost_replies_a_change_names_the_version_that_the_client_read() {
    let (client, _server) = with_lane();
    // The first reply gives the version of the task.
    let socket = LossySocket::new(&client, "lossy", 1..3);

    client
        .run(&[&CREATE[..], &["--as", "human"]].concat())
        .success();

    let change = ["task", "set-status", "ENG-1", "Done", "--json"];
    let lost = as_human(&client, &socket.address, &change);
    let error: Value = serde_json::from_str(&lost.stderr).unwrap();
    let request_id = error["error"]["details"]["request_id"].as_str().unwrap();
    let version = error["error"]["details"]["version"].to_string();
    let flags = ["--request-id", request_id, "--version", &version];

    assert_eq!(error["error"]["code"], "outcome_unknown");
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains(&flags.join(" "))
    );

    let without_version = [&change[..], &flags[..2]].concat();
    let refused = as_human(&client, &socket.address, &without_version);

    assert_eq!(refused.code, Some(2));
    assert!(refused.stderr.contains("version_required"), "{refused:?}");

    let again = [&change[..], &flags].concat();
    let done = as_human(&client, &socket.address, &again).json();

    assert_eq!(done["repeated"], true);
    assert_eq!(done["status"]["name"], "Done");
}

/// The client finds the project first, and its old name is gone.
#[test]
fn after_two_lost_replies_a_repeat_selects_a_project_with_its_new_name() {
    let (client, _server) = with_lane();
    // The first reply gives the identifier of the project.
    let socket = LossySocket::new(&client, "lossy", 1..3);

    client
        .run(&["project", "create", "Launch", "--as", "human"])
        .success();

    let rename = |project| ["project", "update", project, "--name", "Release", "--json"];
    let lost = as_human(&client, &socket.address, &rename("Launch"));
    let error: Value = serde_json::from_str(&lost.stderr).unwrap();
    let error = &error["error"];
    let request_id = [
        "--request-id",
        error["details"]["request_id"].as_str().unwrap(),
    ];

    assert_eq!(error["code"], "outcome_unknown");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("the new name or its identifier")
    );

    let repeat = |project| {
        as_human(
            &client,
            &socket.address,
            &[&rename(project)[..], &request_id].concat(),
        )
    };

    assert!(repeat("Launch").stderr.contains("not_found"));

    let repeated = repeat("Release").json();

    assert_eq!(repeated["repeated"], true);
    assert_eq!(repeated["name"], "Release");
}

/// The same for the expected holder. The session name needs quotes in a shell.
#[test]
fn after_two_lost_replies_a_release_names_the_holder_that_the_client_read() {
    let (client, _server) = with_lane();
    // The first reply gives the holder of the task.
    let socket = LossySocket::new(&client, "lossy", 1..3);
    let as_usual = |arguments: &[&str]| {
        client
            .run(&[arguments, &["--as", "human", "--json"]].concat())
            .json()
    };

    as_usual(&CREATE[..5]);

    let held = as_usual(&["task", "take", "ENG-1", "--session", "build 1"]);
    let release = ["task", "release", "ENG-1", "--session", "build 1", "--json"];
    let lost = as_human(&client, &socket.address, &release);
    let error: Value = serde_json::from_str(&lost.stderr).unwrap();
    let message = error["error"]["message"].as_str().unwrap();
    let details = &error["error"]["details"];
    let detail = |name: &str| details[name].as_str().unwrap();
    let request_id = ["--request-id", detail("request_id")];

    assert_eq!(error["error"]["code"], "outcome_unknown");
    assert_eq!(details["expected_assignee"], held["assignee"]["id"]);
    assert!(
        message.contains(&format!(
            "--request-id {} --expected-assignee={} --expected-session='build 1' \
             --expected-taken-at={}. ",
            request_id[1],
            detail("expected_assignee"),
            held["taken_at"].as_str().unwrap(),
        )),
        "{message}"
    );

    let refused = as_human(
        &client,
        &socket.address,
        &[&release[..], &request_id].concat(),
    );

    assert_eq!(refused.code, Some(2));
    assert!(refused.stderr.contains("holder_required"), "{refused:?}");

    let expected = [
        "--expected-assignee",
        detail("expected_assignee"),
        "--expected-session",
        detail("expected_assignee_session"),
        "--expected-taken-at",
        detail("expected_taken_at"),
    ];
    let again = [&release[..], &request_id, &expected].concat();
    let released = as_human(&client, &socket.address, &again).json();

    assert_eq!(released["repeated"], true);
    assert_eq!(released["assignee"], Value::Null);
}

/// Without a session, only the `request_id` shows that it is the same take.
#[test]
fn a_take_with_a_lost_reply_gives_the_hold_and_not_a_refusal() {
    let (client, _server) = with_lane();
    let socket = LossySocket::new(&client, "lossy", 1..2);

    as_human(&client, &socket.address, &CREATE).json();

    let taken = as_human(
        &client,
        &socket.address,
        &["task", "take", "ENG-1", "--json"],
    )
    .json();

    assert_eq!(taken["repeated"], true);
    assert_eq!(taken["assignee"]["handle"], "greg-joy");
}

/// A second task would stay held, and no one would know it.
#[test]
fn next_with_a_lost_reply_takes_only_one_task() {
    let (client, _server) = with_lane();
    // The replies to the two `create` commands arrive, and one of `next` does
    // not.
    let socket = LossySocket::new(&client, "lossy", 2..3);

    for _ in 0..2 {
        as_human(&client, &socket.address, &CREATE).json();
    }

    let next = ["task", "next", "--session", "one", "--json"];
    let taken = as_human(&client, &socket.address, &next).json();

    assert_eq!(taken["repeated"], true);
    assert_eq!(taken["task"]["key"], "ENG-1");
    assert_eq!(taken["task"]["assignee_session"], "one");
    assert_eq!(socket.connections.try_iter().count(), 4);

    let list = client
        .run(&["task", "list", "--json", "--as", "human"])
        .json();

    assert_eq!(list["items"][1]["key"], "ENG-2");
    assert_eq!(list["items"][1]["assignee"], Value::Null);
}

/// The server cannot give the secret again, so a repeat would make a second
/// token.
#[test]
fn after_a_lost_reply_the_client_does_not_make_a_second_token() {
    let (client, _server) = with_lane();
    let socket = LossySocket::new(&client, "lossy", 0..1);
    let lost = as_human(&client, &socket.address, &["token", "create", "agent"]);

    lost.assert_error(4, "outcome_unknown");
    assert!(lost.stderr.contains("trasker token list"), "{lost:?}");
    assert!(lost.stderr.contains("trasker token revoke"), "{lost:?}");
    assert!(!lost.stderr.contains("request-id"), "{lost:?}");
    assert_eq!(socket.connections.try_iter().count(), 1);

    let all = as_human(&client, &socket.address, &["token", "list"]).success();

    assert_eq!(all.lines().count(), 3);
}

#[test]
fn the_caller_can_name_a_command_from_the_start() {
    let (client, _server) = with_lane();
    let create = |title: &str| {
        client.run(&[
            "task",
            "create",
            title,
            "--lane",
            "ENG",
            "--as",
            "human",
            "--request-id",
            "login",
        ])
    };

    assert_eq!(create("Fix login").stderr, "");

    let repeat = create("Fix login");

    assert!(
        repeat
            .stderr
            .starts_with("Notice: The server did this command before")
    );
    assert!(repeat.success().starts_with("ENG-1"));
    create("Fix logout").assert_error(2, "request_id_reused");
    assert_eq!(tasks(&client), ["ENG-1"]);
}

#[test]
fn a_query_with_a_lost_reply_is_not_sent_again() {
    let (client, _server) = with_lane();
    let socket = LossySocket::new(&client, "lossy", 0..1);

    as_human(&client, &socket.address, &["lane", "list"]).assert_error(4, "server_unreachable");
    assert_eq!(socket.connections.try_iter().count(), 1);
}

/// The kernel accepts the connections, but no one ever reads the requests.
#[test]
fn the_time_limit_stops_a_command_whose_server_does_not_reply() {
    let client = ClientHome::new();
    let path = client.home.path("silent");
    let _listener = UnixListener::bind(&path).unwrap();
    let usual = client.usual_configuration();
    let configure = |timeout: &str| {
        client.configure(
            &usual
                .replace(
                    client.home.socket("personal").to_str().unwrap(),
                    path.to_str().unwrap(),
                )
                .replace("default_as", &format!("timeout = {timeout}\ndefault_as")),
        );
    };
    let run = |flags: &[&str], variable: Option<&str>| {
        let mut command = client.command(&[&CREATE[..5], flags].concat());

        command.env("TRASKER_WORKSPACE", "personal");

        if let Some(seconds) = variable {
            command.env("TRASKER_TIMEOUT", seconds);
        }

        let start = Instant::now();

        (finish(&mut command), start.elapsed())
    };

    // A wrong choice of the limit waits for minutes, and a correct one for two
    // times one second.
    for (configured, variable, flags) in [
        ("1", None, &["--request-id", "login"][..]),
        ("300", Some("1"), &["--request-id", "login"]),
        (
            "300",
            Some("300"),
            &["--request-id", "login", "--timeout", "1"],
        ),
    ] {
        configure(configured);

        let (stopped, time) = run(flags, variable);

        stopped.assert_error(4, "outcome_unknown");
        assert!(stopped.stderr.contains("--request-id login"));
        assert!(time >= Duration::from_secs(2), "{time:?}");
        assert!(time < Duration::from_secs(60), "{time:?}");
    }

    for wrong in ["", "0", "-1", "1.5", "soon"] {
        run(&[], Some(wrong)).0.assert_error(2, "invalid_value");
    }

    run(&["--timeout", "0"], None)
        .0
        .assert_error(2, "invalid_value");
    configure("0");
    run(&[], None).0.assert_error(2, "config_invalid");
}

/// The key of a task names a question only while exactly one is open, so the
/// server must look for the `request_id` before it looks for the question.
#[test]
fn a_repeated_reply_to_a_task_key_gives_the_saved_reply() {
    let (client, _server) = with_lane();
    let usual = |arguments: &[&str]| {
        client
            .run(&[arguments, &["--as", "human", "--json"]].concat())
            .json()
    };

    usual(&CREATE[..5]);
    usual(&["grant", "give", "agent", "work", "--lane", "ENG"]);

    let ask = ["question", "ask", "ENG-1", "7 or 30 days?", "--to", "agent"];
    let first = usual(&ask);
    let reply = ["question", "reply", "eng-1", "30", "--json"];
    // The client repeats the first command itself.
    let socket = LossySocket::new(&client, "lossy", 0..1);
    let replied = as_human(&client, &socket.address, &reply).json();

    assert_eq!(replied["repeated"], true);
    assert_eq!(replied["replies"].as_array().unwrap().len(), 1);

    let socket = LossySocket::new(&client, "very-lossy", 0..2);
    let lost = as_human(&client, &socket.address, &reply);

    lost.assert_error_json(4, "outcome_unknown");

    let error: Value = serde_json::from_str(&lost.stderr).unwrap();
    let request_id = error["error"]["details"]["request_id"].as_str().unwrap();

    usual(&ask);
    as_human(&client, &socket.address, &reply).assert_error_json(2, "question_ambiguous");

    let again = [&reply[..], &["--request-id", request_id]].concat();
    let replied = as_human(&client, &socket.address, &again).json();

    assert_eq!(replied["repeated"], true);
    assert_eq!(replied["id"], first["id"]);
    assert_eq!(replied["replies"].as_array().unwrap().len(), 2);
}

/// The answer closes the question, so the task then has no open one.
#[test]
fn a_repeated_answer_to_a_task_key_gives_the_saved_answer() {
    let (client, _server) = with_lane();
    let usual = |arguments: &[&str]| {
        client
            .run(&[arguments, &["--as", "human", "--json"]].concat())
            .json()
    };

    usual(&CREATE[..5]);
    usual(&["grant", "give", "agent", "work", "--lane", "ENG"]);
    usual(&["question", "ask", "ENG-1", "7 or 30 days?", "--to", "agent"]);

    let socket = LossySocket::new(&client, "lossy", 0..1);
    let answer = [
        "question",
        "reply",
        "ENG-1",
        "30",
        "--accept",
        "--json",
        "--request-id",
        "answer",
    ];

    // The client repeats the first command itself, and the caller repeats it again.
    for _ in 0..2 {
        let answered = as_human(&client, &socket.address, &answer).json();
        let replies = answered["replies"].as_array().unwrap();

        assert_eq!(answered["repeated"], true);
        assert_eq!(answered["state"], "answered");
        assert_eq!(replies.len(), 1);
        assert_eq!(answered["answer"]["id"], replies[0]["id"]);
    }
}

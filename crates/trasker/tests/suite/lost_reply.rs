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

use serde_json::Value;

use crate::{
    client_home::{ClientHome, Finished, finish},
    home::Server,
};

/// Stands between the client and a real server. It loses some of the replies.
struct LossySocket {
    address: String,
    /// Gives one value for each connection of a client.
    connections: mpsc::Receiver<()>,
}

impl LossySocket {
    fn new(client: &ClientHome, name: &str, replies_to_lose: Range<usize>) -> Self {
        let path = client.home.path(name);
        let listener = UnixListener::bind(&path).unwrap();
        let server = client.home.socket("personal");
        let (connected, connections) = mpsc::channel();

        // The thread ends with the test program.
        thread::spawn(move || {
            for (number, stream) in listener.incoming().enumerate() {
                connected.send(()).ok();
                forward(&stream.unwrap(), &server, replies_to_lose.contains(&number));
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
fn forward(client: &UnixStream, server: &Path, loses_reply: bool) {
    let server = UnixStream::connect(server).unwrap();
    let mut from_client = client.try_clone().unwrap();
    let mut to_server = server.try_clone().unwrap();
    let requests = thread::spawn(move || io::copy(&mut from_client, &mut to_server));
    let mut start = [0; 1_024];
    let size = (&server).read(&mut start).unwrap();

    if !loses_reply {
        (&*client).write_all(&start[..size]).unwrap();
        // Until the client closes its side, the server keeps the connection.
        requests.join().unwrap().ok();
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

fn as_human(client: &ClientHome, address: &str, arguments: &[&str]) -> Finished {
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

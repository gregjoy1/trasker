use std::{
    fs::{self, File},
    io::Write,
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::Path,
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

use rusqlite::Connection;

use crate::home::{Home, Server, StopAtEnd, is_ready, output, output_within, stderr, wait_until};

const CONFIGURATION: &str = "config/trasker/server/personal.toml";
const STORE: &str = "data/trasker/personal/data/store.sqlite3";
const START_LOG: &str = "data/trasker/personal/data/server.log";

fn initialized() -> Home {
    let home = Home::new();

    home.init("personal");

    home
}

/// Otherwise one program that hangs stops all tests without a message.
#[test]
fn the_helper_of_the_tests_kills_a_command_that_does_not_end() {
    let start = Instant::now();
    let mut command = Command::new("/bin/sh");

    command.args(["-c", "echo started; exec sleep 600"]);

    let killed = output_within(&mut command, Duration::from_secs(1)).unwrap_err();

    assert_eq!(killed.stdout, b"started\n");
    assert_eq!(killed.status.code(), None);
    assert!(start.elapsed() < Duration::from_secs(60));
}

fn signal(name: &str, process: u32) {
    let status = Command::new("/bin/kill")
        .args([name, &process.to_string()])
        .status()
        .unwrap();

    assert!(status.success());
}

fn refuses_the_socket(home: &Home, workspace: &str) {
    let expected = "listens on the socket";
    let server = home.spawn_server(workspace);

    assert_eq!(server.wait(), Some(1));
    assert!(server.log().contains(expected), "{}", server.log());

    let start = home.run(&["start", workspace]);

    assert_eq!(start.status.code(), Some(1));
    assert!(stderr(&start).contains(expected), "{}", stderr(&start));
}

#[test]
fn run_stays_in_the_foreground_until_a_signal() {
    let home = initialized();

    for name in ["-TERM", "-INT"] {
        let server = home.serve("personal");

        assert!(server.is_running());
        signal(name, server.id());

        assert_eq!(server.wait(), Some(0), "{}", server.log());
        assert!(!home.socket("personal").exists());
    }
}

#[test]
fn an_idle_connection_does_not_delay_a_stop() {
    let home = initialized();
    let server = home.serve("personal");
    let _idle = UnixStream::connect(home.socket("personal")).unwrap();

    signal("-TERM", server.id());

    assert_eq!(server.wait(), Some(0));
    assert!(!server.log().contains("before all connections"));
}

#[test]
fn start_returns_when_the_server_is_ready() {
    let home = initialized();
    let _stop = StopAtEnd(&home, "personal");
    let output = home.run(&["start", "personal"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(is_ready(&home.socket("personal")));

    // The server already runs, so the second command changes nothing.
    assert!(home.run(&["start", "personal"]).status.success());

    let log = fs::read_to_string(home.path(START_LOG)).unwrap();

    assert_eq!(log.matches("is ready").count(), 1, "{log}");
}

#[test]
fn parallel_starts_all_succeed_and_one_server_runs() {
    let home = initialized();
    let _stop = StopAtEnd(&home, "personal");

    // A server that was killed leaves its socket file.
    home.serve("personal").kill();
    assert!(home.socket("personal").exists());

    let commands: Vec<_> = (0..6)
        .map(|_| {
            home.command(["start", "personal"])
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();

    for command in commands {
        let output = command.wait_with_output().unwrap();

        assert!(output.status.success(), "{}", stderr(&output));
    }

    let log = fs::read_to_string(home.path(START_LOG)).unwrap();

    assert_eq!(log.matches("is ready").count(), 1, "{log}");
    assert!(is_ready(&home.socket("personal")));

    assert!(home.run(&["stop", "personal"]).status.success());
    assert!(!home.socket("personal").exists());
}

#[test]
fn a_second_server_does_not_touch_the_socket_of_the_first() {
    let home = initialized();
    let first = home.serve("personal");
    let output = home.run(&["run", "personal"]);

    assert_eq!(output.status.code(), Some(3));
    assert!(
        stderr(&output).contains("already uses the store"),
        "{}",
        stderr(&output)
    );
    assert!(first.is_ready());
}

#[test]
fn after_a_kill_the_server_starts_again() {
    let home = initialized();
    let server = home.serve("personal");

    server.kill();

    assert!(home.socket("personal").exists());
    assert!(home.serve("personal").is_ready());
}

#[test]
fn the_server_does_not_delete_a_file_that_is_not_a_socket() {
    let home = initialized();
    let path = home.socket("personal");

    fs::write(&path, "important").unwrap();

    let output = home.run(&["run", "personal"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("is not a socket"),
        "{}",
        stderr(&output)
    );
    assert_eq!(fs::read_to_string(path).unwrap(), "important");
}

#[test]
fn a_server_that_opens_its_store_answers_and_is_not_ready() {
    let home = initialized();
    let _stop = StopAtEnd(&home, "personal");
    let database = Connection::open(home.path(STORE)).unwrap();

    // A different program has the database, so the server waits for it.
    database
        .execute_batch("PRAGMA locking_mode = EXCLUSIVE; BEGIN EXCLUSIVE; SELECT * FROM store;")
        .unwrap();

    let server = home.spawn_server("personal");

    wait_until("the server answers", || {
        assert!(server.is_running(), "{}", server.log());
        UnixStream::connect(home.socket("personal")).is_ok()
    });
    assert_eq!(server.get("/v1/server").body["ready"], false);

    let mut start = home
        .command(["start", "personal"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();

    // `start` waits during all of these requests.
    for _ in 0..200 {
        assert_eq!(server.get("/v1/server").body["ready"], false);
        assert!(start.try_wait().unwrap().is_none());
    }

    drop(database);

    assert!(start.wait().unwrap().success());
    assert!(server.is_ready());
}

#[test]
fn stop_stops_the_server_and_then_changes_nothing() {
    let home = initialized();
    let server = home.serve("personal");
    let first = home.run(&["stop", "personal"]);

    assert!(first.status.success(), "{}", stderr(&first));
    assert_eq!(server.wait(), Some(0));

    let second = home.run(&["stop", "personal"]);

    assert!(second.status.success(), "{}", stderr(&second));
    assert!(String::from_utf8_lossy(&second.stdout).contains("No server runs"));
}

#[test]
fn a_server_of_a_different_workspace_on_the_same_socket_is_not_touched() {
    let home = initialized();

    home.init("work");

    let path = home.path("config/trasker/server/work.toml");
    let configuration = fs::read_to_string(&path).unwrap().replace(
        home.socket("work").to_str().unwrap(),
        home.socket("personal").to_str().unwrap(),
    );

    fs::write(&path, configuration).unwrap();

    let personal = home.serve("personal");
    let stop = home.run(&["stop", "work"]);

    // It can also be the server of this workspace with its old `data_dir`.
    assert_eq!(stop.status.code(), Some(1));
    assert_names_the_process(&stop, &personal);
    assert!(personal.is_running());

    refuses_the_socket(&home, "work");
    assert!(personal.is_ready());
}

fn assert_names_the_process(output: &Output, server: &Server) {
    let expected = format!("the process {} ", server.id());

    assert!(stderr(output).contains(&expected), "{}", stderr(output));
}

/// Gives a workspace a different value in its configuration.
fn edit_configuration(home: &Home, old: &Path, new: &Path) {
    let path = home.path(CONFIGURATION);
    let contents = fs::read_to_string(&path).unwrap();
    let edited = contents.replace(
        &format!("\"{}\"", old.display()),
        &format!("\"{}\"", new.display()),
    );

    assert_ne!(contents, edited);
    fs::write(path, edited).unwrap();
}

#[test]
fn after_an_edit_of_the_socket_stop_and_start_find_the_old_server() {
    let home = initialized();
    let _stop = StopAtEnd(&home, "personal");
    let old = home.serve("personal");
    let socket = home.path("data/trasker/personal/run/new");

    edit_configuration(&home, &home.socket("personal"), &socket);

    let start = home.run(&["start", "personal"]);

    assert_eq!(start.status.code(), Some(1));
    assert_names_the_process(&start, &old);
    assert!(stderr(&start).contains("changed"), "{}", stderr(&start));
    assert!(old.is_ready());

    let stop = home.run(&["stop", "personal"]);

    assert!(stop.status.success(), "{}", stderr(&stop));
    assert_eq!(old.wait(), Some(0));
    assert!(home.run(&["start", "personal"]).status.success());
    assert!(is_ready(&socket));
}

#[test]
fn after_an_edit_of_the_data_directory_stop_and_start_name_the_process() {
    let home = initialized();
    let old = home.serve("personal");

    fs::create_dir(home.path("other")).unwrap();
    edit_configuration(
        &home,
        &home.path("data/trasker/personal/data"),
        &home.path("other"),
    );

    for command in ["stop", "start"] {
        let output = home.run(&[command, "personal"]);

        assert_eq!(output.status.code(), Some(1), "{command}");
        assert_names_the_process(&output, &old);
        assert!(stderr(&output).contains("data_dir"), "{}", stderr(&output));
    }

    assert!(old.is_ready());
}

#[test]
fn a_foreign_listener_keeps_its_socket() {
    let home = initialized();
    // It accepts connections, but never answers.
    let _listener = UnixListener::bind(home.socket("personal")).unwrap();

    refuses_the_socket(&home, "personal");
    assert!(UnixStream::connect(home.socket("personal")).is_ok());
}

/// Two servers with the same socket path have different store locks. Only the
/// lock on the directory keeps the second one away from the new socket.
#[test]
fn a_server_waits_for_the_directory_of_its_socket_and_a_signal_ends_the_wait() {
    let home = initialized();
    let directory = File::open(home.socket("personal").parent().unwrap()).unwrap();
    let waits = |server: &Server| {
        wait_until("the server waits", || {
            assert!(server.is_running(), "{}", server.log());
            server.log().contains("keeps a lock on")
        });
        assert!(!home.socket("personal").exists());
    };

    directory.lock().unwrap();

    let stopped = home.spawn_server("personal");

    waits(&stopped);
    signal("-TERM", stopped.id());
    assert_eq!(stopped.wait(), Some(0), "{}", stopped.log());

    let server = home.spawn_server("personal");

    waits(&server);
    directory.unlock().unwrap();
    wait_until("the server is ready", || server.is_ready());
}

#[test]
fn list_shows_each_workspace_with_a_configuration() {
    let home = Home::new();
    let empty = home.run(&["list"]);

    assert!(empty.status.success());
    assert_eq!(String::from_utf8_lossy(&empty.stdout), "");

    home.init("work");
    home.init("personal");
    fs::write(home.path("config/trasker/server/notes.txt"), "").unwrap();

    let output = home.run(&["list"]);

    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "personal\nwork\n");
}

#[test]
fn the_server_refuses_a_wrong_configuration() {
    let home = initialized();
    let path = home.path(CONFIGURATION);
    let correct = fs::read_to_string(&path).unwrap();

    for (contents, expected) in [
        (format!("sockets = \"/tmp/x\"\n{correct}"), "sockets"),
        (format!("{correct}kep = 3\n"), "kep"),
        (format!("{correct}keep = 0\n"), "keep"),
        (correct.replace("data_dir = ", "# "), "data_dir"),
        (correct.replace("socket = \"/", "socket = \""), "socket"),
        (
            correct.replace("run/socket", &"s".repeat(100)),
            "socket path",
        ),
    ] {
        fs::write(&path, &contents).unwrap();

        for command in ["run", "start"] {
            let output = home.run(&[command, "personal"]);

            assert_eq!(output.status.code(), Some(1), "{contents}");
            assert!(
                stderr(&output).contains(expected),
                "{expected}: {}",
                stderr(&output)
            );
        }
    }

    fs::write(&path, format!("{correct}keep = 3\n")).unwrap();
    assert!(home.serve("personal").is_ready());
}

#[test]
fn an_error_gives_its_text_one_time() {
    let home = initialized();
    let path = home.path(CONFIGURATION);
    let correct = fs::read_to_string(&path).unwrap();
    let long = output(
        home.command(["init", "work", "--yes"])
            .env("XDG_DATA_HOME", home.path(&"d".repeat(100))),
    );

    fs::write(&path, correct.replace("run/socket", &"s".repeat(100))).unwrap();

    for (output, problem) in [
        (home.run(&["start", "personal"]), "the maximum is"),
        (home.run(&["start", "Personal"]), "must start with"),
        (long, "the maximum is"),
    ] {
        let error = stderr(&output);

        assert_eq!(error.matches(problem).count(), 1, "{error}");
    }
}

#[test]
fn the_server_ignores_the_variable_of_the_client() {
    let home = initialized();
    let _stop = StopAtEnd(&home, "personal");
    let output = output(
        home.command(["start", "personal"])
            .env("TRASKER_CONFIG", home.path("missing.toml")),
    );

    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn each_command_accepts_a_different_configuration_file() {
    let home = initialized();
    let _stop = StopAtEnd(&home, "personal");
    let other = home.path("other.toml");

    fs::rename(home.path(CONFIGURATION), &other).unwrap();

    let missing = home.run(&["start", "personal"]);

    assert_eq!(missing.status.code(), Some(1));
    assert!(stderr(&missing).contains("has no server configuration"));

    for command in ["start", "stop"] {
        let output = output(
            // A relative path belongs to the directory of the caller.
            home.command([command, "personal", "--config", "other.toml"])
                .current_dir(home.path("")),
        );

        assert!(output.status.success(), "{}", stderr(&output));
        assert_eq!(is_ready(&home.socket("personal")), command == "start");
    }
}

#[test]
fn start_shows_why_the_server_stopped() {
    let home = initialized();

    File::create(home.path(STORE))
        .unwrap()
        .write_all(b"not a database")
        .unwrap();

    let output = home.run(&["start", "personal"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("not a database"),
        "{}",
        stderr(&output)
    );
    assert!(!home.socket("personal").exists());
}

#[test]
fn only_the_user_can_use_the_socket_and_the_log() {
    let home = initialized();
    let _stop = StopAtEnd(&home, "personal");

    assert!(home.run(&["start", "personal"]).status.success());

    for path in [home.socket("personal"), home.path(START_LOG)] {
        let mode = fs::metadata(&path).unwrap().permissions().mode();

        assert_eq!(mode & 0o077, 0, "{}", path.display());
    }
}

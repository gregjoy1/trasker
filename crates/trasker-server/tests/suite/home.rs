//! A throwaway home for both programs, so no test touches a real workspace, and
//! the one helper that starts and kills servers.
//!
//! The tests of `trasker` include this file by its path. Thus it uses no crate
//! of the server, and the including crate supplies `server_program`.

use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{Read, Seek, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use rustix::{
    fs::{Mode, OFlags},
    pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt},
};
use serde_json::Value;
use tempfile::TempDir;

use crate::server_program;

/// Long, because a test must not fail only because the computer is busy.
const LIMIT: Duration = Duration::from_secs(30);

/// Longer than each limit of the programs, so that a program can print its own
/// error first. A command waits two times for 30 seconds.
pub(crate) const LIMIT_OF_COMMAND: Duration = Duration::from_secs(90);

pub(crate) struct Home(TempDir);

impl Home {
    pub(crate) fn new() -> Self {
        // The usual temporary directory of macOS is too long for a socket path.
        Self(TempDir::with_prefix_in("tsk", "/tmp").unwrap())
    }

    pub(crate) fn path(&self, below: &str) -> PathBuf {
        self.0.path().join(below)
    }

    /// `trasker-server` without the environment of the developer. `USER` is
    /// `Greg.Joy`.
    pub(crate) fn command<S: AsRef<OsStr>>(
        &self,
        arguments: impl IntoIterator<Item = S>,
    ) -> Command {
        self.command_of(&server_program(), arguments)
    }

    /// The same for either of the two programs.
    pub(crate) fn command_of<S: AsRef<OsStr>>(
        &self,
        program: &Path,
        arguments: impl IntoIterator<Item = S>,
    ) -> Command {
        let mut command = Command::new(program);

        command
            .args(arguments)
            .env_clear()
            .env("HOME", self.path("home"))
            .env("XDG_CONFIG_HOME", self.path("config"))
            .env("XDG_DATA_HOME", self.path("data"))
            .env("USER", "Greg.Joy")
            .env("TZ", "UTC")
            .stdin(Stdio::null());

        command
    }

    /// Runs `trasker-server` without a terminal.
    pub(crate) fn run(&self, arguments: &[&str]) -> Output {
        output(&mut self.command(arguments))
    }

    pub(crate) fn init(&self, workspace: &str) {
        let output = self.run(&["init", workspace, "--yes"]);

        assert!(output.status.success(), "{}", stderr(&output));
    }

    /// The secret of a token that `init` saved: `human` or `agent`.
    pub(crate) fn secret(&self, workspace: &str, token: &str) -> String {
        fs::read_to_string(self.path(&format!("data/trasker/{workspace}/tokens/{token}")))
            .unwrap()
            .trim()
            .to_owned()
    }

    pub(crate) fn socket(&self, workspace: &str) -> PathBuf {
        self.path(&format!("data/trasker/{workspace}/run/socket"))
    }

    /// Runs the server of a workspace in the foreground, and waits until it is
    /// ready.
    pub(crate) fn serve(&self, workspace: &str) -> Server {
        let server = self.spawn_server(workspace);

        wait_until("the server is ready", || {
            assert!(server.is_running(), "it stopped: {}", server.log());
            server.is_ready()
        });

        server
    }

    /// The same, but does not wait.
    pub(crate) fn spawn_server(&self, workspace: &str) -> Server {
        let log = self.path(&format!("{workspace}.log"));
        let process = self
            .command(["run", workspace])
            .stderr(File::create(&log).unwrap())
            .spawn()
            .unwrap();

        Server {
            process: process.into(),
            socket: self.socket(workspace),
            log,
        }
    }
}

/// A server in the foreground. It is killed at the end of the test.
pub(crate) struct Server {
    process: std::cell::RefCell<Child>,
    socket: PathBuf,
    log: PathBuf,
}

impl Server {
    pub(crate) fn id(&self) -> u32 {
        self.process.borrow().id()
    }

    pub(crate) fn is_running(&self) -> bool {
        self.process.borrow_mut().try_wait().unwrap().is_none()
    }

    pub(crate) fn is_ready(&self) -> bool {
        is_ready(&self.socket)
    }

    pub(crate) fn log(&self) -> String {
        fs::read_to_string(&self.log).unwrap()
    }

    /// Stops the server with `SIGKILL`, so it cannot do any last steps.
    pub(crate) fn kill(&self) {
        let mut process = self.process.borrow_mut();

        process.kill().unwrap();
        process.wait().unwrap();
    }

    /// Waits until the server ends itself, and gives its exit code.
    pub(crate) fn wait(&self) -> Option<i32> {
        wait_until("the server ends", || !self.is_running());

        self.process.borrow_mut().wait().unwrap().code()
    }

    pub(crate) fn get(&self, path: &str) -> Reply {
        self.request("GET", path, &[])
    }

    pub(crate) fn request(&self, method: &str, path: &str, headers: &[(&str, &str)]) -> Reply {
        request(&self.socket, method, path, headers, "").unwrap()
    }

    /// Sends a command with a body, and with the secret of a token.
    pub(crate) fn post(&self, path: &str, secret: &str, body: &str) -> Reply {
        let authorization = format!("Bearer {secret}");
        let headers = [("Authorization", authorization.as_str())];

        request(&self.socket, "POST", path, &headers, body).unwrap()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let process = self.process.get_mut();

        // Both fail if the server ended already.
        process.kill().ok();
        process.wait().ok();
    }
}

/// Stops a server that `trasker-server start` made, also after a failed test.
pub(crate) struct StopAtEnd<'home>(pub(crate) &'home Home, pub(crate) &'home str);

impl Drop for StopAtEnd<'_> {
    fn drop(&mut self) {
        // A panic after a failed test would end the whole test program.
        output_within(&mut self.0.command(["stop", self.1]), LIMIT_OF_COMMAND).ok();
    }
}

pub(crate) struct Reply {
    pub(crate) status: u16,
    headers: Vec<(String, String)>,
    pub(crate) body: Value,
}

impl Reply {
    /// The name of a header is in lowercase.
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header == name)
            .map(|(_, value)| value.as_str())
    }

    pub(crate) fn error_code(&self) -> Option<&str> {
        self.body["error"]["code"].as_str()
    }
}

pub(crate) fn is_ready(socket: &Path) -> bool {
    request(socket, "GET", "/v1/server", &[], "").is_some_and(|reply| reply.body["ready"] == true)
}

/// Sends one request and reads a reply with a JSON body. Gives nothing if no
/// server answers.
pub(crate) fn request(
    socket: &Path,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Option<Reply> {
    read_reply(send(socket, method, path, headers, body)?)
}

/// Sends one request, and does not wait for its reply.
pub(crate) fn send(
    socket: &Path,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Option<UnixStream> {
    let mut stream = UnixStream::connect(socket).ok()?;
    let mut message = format!("{method} {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n");

    for (name, value) in headers {
        message.extend([*name, ": ", *value, "\r\n"]);
    }

    let size = body.len().to_string();

    message.extend(["Content-Length: ", &size, "\r\n\r\n", body]);
    stream.set_read_timeout(Some(LIMIT)).unwrap();
    stream.write_all(message.as_bytes()).ok()?;

    Some(stream)
}

fn read_reply(mut stream: UnixStream) -> Option<Reply> {
    let mut reply = String::new();

    stream.read_to_string(&mut reply).ok()?;

    let (head, body) = reply.split_once("\r\n\r\n")?;
    let mut lines = head.lines();
    let status = lines.next()?.split(' ').nth(1)?.parse().unwrap();
    let headers = lines
        .filter_map(|line| line.split_once(": "))
        .map(|(name, value)| (name.to_lowercase(), value.to_owned()))
        .collect();

    Some(Reply {
        status,
        headers,
        body: serde_json::from_str(body).unwrap(),
    })
}

/// Runs a command until its end. The test fails after a long time limit.
pub(crate) fn output(command: &mut Command) -> Output {
    let output = output_within(command, LIMIT_OF_COMMAND);

    assert!(
        output.is_ok(),
        "{} {:?} did not end in {LIMIT_OF_COMMAND:?}",
        command.get_program().display(),
        command.get_args(),
    );

    output.unwrap()
}

/// Runs a command, and kills it after the limit. The error then has all that it
/// printed.
pub(crate) fn output_within(command: &mut Command, limit: Duration) -> Result<Output, Output> {
    // With pipes, a process that the command started could keep them open, and
    // the wait for their end would have no limit.
    let mut stdout = tempfile::tempfile().unwrap();
    let mut stderr = tempfile::tempfile().unwrap();
    let mut process = command
        .stdout(stdout.try_clone().unwrap())
        .stderr(stderr.try_clone().unwrap())
        .spawn()
        .unwrap();
    let start = Instant::now();

    while process.try_wait().unwrap().is_none() && start.elapsed() < limit {
        thread::sleep(Duration::from_millis(5));
    }

    let in_time = process.try_wait().unwrap().is_some();

    if !in_time {
        process.kill().unwrap();
    }

    let output = Output {
        status: process.wait().unwrap(),
        stdout: contents(&mut stdout),
        stderr: contents(&mut stderr),
    };

    if in_time { Ok(output) } else { Err(output) }
}

fn contents(file: &mut File) -> Vec<u8> {
    let mut contents = Vec::new();

    file.rewind().unwrap();
    file.read_to_end(&mut contents).unwrap();

    contents
}

/// Runs a program with a terminal as its input, and types the lines.
pub(crate) fn run_in_terminal(command: &mut Command, lines: &str) -> Output {
    let controller = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();

    grantpt(&controller).unwrap();
    unlockpt(&controller).unwrap();

    let name = ptsname(&controller, Vec::new()).unwrap();
    let terminal = rustix::fs::open(name, OFlags::RDWR | OFlags::NOCTTY, Mode::empty()).unwrap();

    File::from(controller.try_clone().unwrap())
        .write_all(lines.as_bytes())
        .unwrap();

    output(command.stdin(terminal))
}

/// Repeats a check until it is true. The test fails after a long time limit.
pub(crate) fn wait_until(expected: &str, mut is_true: impl FnMut() -> bool) {
    let start = Instant::now();

    while !is_true() {
        assert!(start.elapsed() < LIMIT, "not in time: {expected}");
        thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

//! The runner of the end-to-end stories.

use std::{
    any::Any,
    fmt::Write,
    fs, mem,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    process::Command,
    sync::Mutex,
    time::Duration,
};

use serde_json::Value;

use crate::{
    client_home::{ClientHome, Finished},
    home::{Home, LIMIT_OF_COMMAND, Server, output_within, wait_until},
};

const WORKSPACE: &str = "personal";
const LINES_OF_LOG: usize = 30;

/// Each secret of trasker has this prefix, and then only hexadecimal digits.
const SECRET_PREFIX: &str = "trasker_";
const SHORTEST_SECRET: usize = 16;

/// A long test in named steps, which uses only the two real programs. Threads
/// can share it.
pub(crate) struct Story {
    name: &'static str,
    /// Empty at the start: the story itself makes the workspace and the
    /// configuration.
    pub(crate) client: ClientHome,
    step: Mutex<Step>,
}

#[derive(Default)]
struct Step {
    number: usize,
    name: &'static str,
    /// Each command of this step, with its result.
    commands: Vec<String>,
}

/// Runs a story until its end or its first failure. A failure prints the step,
/// its commands and the end of the server log, and keeps the directory.
#[expect(clippy::panic, reason = "a failed story must fail its test")]
pub(crate) fn tell(name: &'static str, steps: impl FnOnce(&Story)) {
    let story = Story {
        name,
        client: ClientHome { home: Home::new() },
        step: Mutex::default(),
    };

    if let Err(problem) = catch_unwind(AssertUnwindSafe(|| steps(&story))) {
        let report = story.report(problem.as_ref());

        // Without its drop, the directory stays.
        mem::forget(story.client);

        panic!("{report}");
    }
}

impl Story {
    /// Starts the next step. All that follows belongs to it.
    pub(crate) fn step(&self, name: &'static str) {
        let mut step = self.step.lock().unwrap();

        *step = Step {
            number: step.number + 1,
            name,
            commands: Vec::new(),
        };
    }

    /// Runs `trasker` in a directory. It must succeed.
    pub(crate) fn trasker(&self, directory: &Path, arguments: &[&str]) -> Finished {
        self.succeed(self.client.command(arguments).current_dir(directory))
    }

    /// Runs `trasker` in a directory. It must find nothing yet, which has the
    /// exit code 3.
    pub(crate) fn trasker_finds_nothing(&self, directory: &Path, arguments: &[&str]) {
        self.end_with(3, self.client.command(arguments).current_dir(directory));
    }

    /// Runs `trasker` in a directory. The server must refuse the command with
    /// this code.
    pub(crate) fn trasker_refuses(&self, code: &str, directory: &Path, arguments: &[&str]) {
        self.end_with(1, self.client.command(arguments).current_dir(directory))
            .assert_error(1, code);
    }

    /// The only question that waits for the caller, from its summary.
    pub(crate) fn waiting_question(&self, directory: &Path, flags: &[&str]) -> Value {
        let mut summary = self
            .trasker(directory, &[&["summary", "--json"], flags].concat())
            .json();
        let questions = summary["attention"]["questions"]["items"]
            .as_array_mut()
            .unwrap();

        assert_eq!(questions.len(), 1);

        questions.remove(0)
    }

    /// Runs `trasker-server`. It must succeed.
    pub(crate) fn trasker_server(&self, arguments: &[&str]) -> Finished {
        self.succeed(&mut self.client.home.command(arguments))
    }

    /// Runs the server of the workspace in the foreground, and waits until it is
    /// ready.
    pub(crate) fn serve(&self) -> Server {
        let server = self.client.home.spawn_server(WORKSPACE);

        // `Home::serve` puts the log in its message, and the log can contain a
        // secret by mistake.
        wait_until("the server is ready", || {
            assert!(server.is_running(), "the server stopped");
            server.is_ready()
        });

        server
    }

    fn succeed(&self, command: &mut Command) -> Finished {
        self.end_with(0, command)
    }

    fn end_with(&self, code: i32, command: &mut Command) -> Finished {
        let finished = self.run(command, LIMIT_OF_COMMAND);

        assert_eq!(finished.code, Some(code), "the exit code is wrong");

        finished
    }

    /// Runs a command and records it for the report. The result contains no
    /// secret, so a failed check of it cannot print one. After the limit, it
    /// kills the command, and the story fails.
    fn run(&self, command: &mut Command, limit: Duration) -> Finished {
        let (output, in_time) = match output_within(command, limit) {
            Ok(output) => (output, true),
            Err(output) => (output, false),
        };
        let printed = |bytes: &[u8]| without_secrets(&String::from_utf8_lossy(bytes));
        let finished = Finished {
            code: output.status.code(),
            stdout: printed(&output.stdout),
            stderr: printed(&output.stderr),
        };

        self.step
            .lock()
            .unwrap()
            .commands
            .push(record(command, &finished));

        assert!(in_time, "the command did not end in {limit:?}");

        finished
    }

    fn report(&self, problem: &(dyn Any + Send)) -> String {
        let step = self.step.lock().unwrap();
        let problem = problem
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| problem.downcast_ref::<&str>().copied())
            .unwrap_or("a panic without a text");
        let log = fs::read_to_string(self.client.home.path(&format!("{WORKSPACE}.log")))
            .unwrap_or_else(|error| format!("no log: {error}"));
        let lines: Vec<_> = log.lines().collect();
        let end_of_log = &lines[lines.len().saturating_sub(LINES_OF_LOG)..];

        without_secrets(&format!(
            "{} {}: {}\n{problem}\n\n{}\nEnd of the server log:\n{}\n\nKept directory: {}",
            self.name,
            step.number,
            step.name,
            step.commands.join("\n"),
            end_of_log.join("\n"),
            self.client.home.path("").display(),
        ))
    }
}

fn record(command: &Command, finished: &Finished) -> String {
    let mut text = String::new();

    if let Some(directory) = command.get_current_dir() {
        writeln!(text, "In {}", directory.display()).unwrap();
    }

    write!(text, "$").unwrap();

    // The usual variables of `Home` are the same for each command.
    for (name, value) in command.get_envs() {
        if name.to_string_lossy().starts_with("TRASKER_") {
            let value = value.unwrap_or_default().to_string_lossy();

            write!(text, " {}={value:?}", name.display()).unwrap();
        }
    }

    write!(text, " {}", command.get_program().display()).unwrap();

    for argument in command.get_args() {
        write!(text, " {:?}", argument.to_string_lossy()).unwrap();
    }

    let code = finished
        .code
        .map_or("none, a signal ended it".to_owned(), |code| {
            code.to_string()
        });

    format!(
        "{text}\nExit code: {code}\nStandard output:\n{}\nStandard error:\n{}\n",
        finished.stdout, finished.stderr
    )
}

/// Replaces each secret, also one that a command printed by mistake or cut off.
fn without_secrets(text: &str) -> String {
    let mut parts = text.split(SECRET_PREFIX);
    let mut clean = parts.next().unwrap_or_default().to_owned();

    for part in parts {
        let rest = part.trim_start_matches(|character: char| character.is_ascii_hexdigit());

        clean.push_str(SECRET_PREFIX);

        if part.len() - rest.len() < SHORTEST_SECRET {
            clean.push_str(part);
        } else {
            clean.push_str("[secret]");
            clean.push_str(rest);
        }
    }

    clean
}

/// Tells a story that must fail, and gives what it prints.
fn failure(steps: impl FnOnce(&Story)) -> String {
    let problem = catch_unwind(AssertUnwindSafe(|| tell("Failure", steps))).unwrap_err();

    *problem.downcast::<String>().unwrap()
}

/// Checks that the report names a directory that still exists, and removes it.
fn remove_kept_directory(report: &str) {
    let (_, directory) = report.split_once("Kept directory: ").unwrap();

    assert!(Path::new(directory).join("data/trasker/personal").is_dir());
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_failed_command_ends_the_story_and_prints_all_that_explains_it() {
    let mut continued = false;
    let report = failure(|story| {
        story.step("the human makes a workspace");
        story.trasker_server(&["init", "personal", "--yes"]);

        let server = story.serve();

        story.step("the agent asks for a missing lane");
        assert!(server.is_running());
        story.trasker(
            &story.client.home.path(""),
            &["task", "list", "--workspace", "missing"],
        );
        continued = true;
    });

    assert!(!continued);

    for part in [
        "Failure 2: the agent asks for a missing lane\n",
        "trasker \"task\" \"list\" \"--workspace\" \"missing\"\nExit code: 2\n",
        "Standard error:\nconfig_invalid: ",
        "End of the server log:\n",
        " is ready on ",
    ] {
        assert!(report.contains(part), "{part:?} is not in: {report}");
    }

    // The commands of an earlier step passed.
    assert!(!report.contains("\"init\""), "{report}");
    remove_kept_directory(&report);
}

#[test]
fn a_command_that_does_not_end_fails_the_story() {
    let report = failure(|story| {
        story.step("the human makes a workspace");
        story.trasker_server(&["init", "personal", "--yes"]);

        story.step("a program hangs");
        story.run(
            &mut story
                .client
                .home
                .command_of(Path::new("/bin/sleep"), ["600"]),
            Duration::from_millis(50),
        );
    });

    for part in [
        "Failure 2: a program hangs\nthe command did not end in 50ms\n",
        "/bin/sleep \"600\"\nExit code: none, a signal ended it\n",
    ] {
        assert!(report.contains(part), "{part:?} is not in: {report}");
    }

    remove_kept_directory(&report);
}

#[test]
fn a_failure_prints_no_secret() {
    let mut secrets = Vec::new();
    let report = failure(|story| {
        story.step("the human makes a workspace");
        story.trasker_server(&["init", "personal", "--yes"]);

        let home = &story.client.home;

        secrets = vec![
            home.secret("personal", "human"),
            home.secret("personal", "agent"),
        ];
        fs::write(home.path("personal.log"), format!("log {}\n", secrets[0])).unwrap();

        story.step("a program prints secrets");

        let printed = story.succeed(
            home.command_of(
                Path::new("/bin/sh"),
                [
                    "-c",
                    "echo \"$0\"; echo \"$TRASKER_TOKEN\" >&2",
                    &secrets[0],
                ],
            )
            .env("TRASKER_TOKEN", &secrets[1]),
        );

        // Such a check prints the whole output.
        assert_eq!(printed.stdout + &printed.stderr, "");
    });

    // The argument, the variable, both outputs, the check and the log.
    assert_eq!(report.matches("trasker_[secret]").count(), 7, "{report}");

    for secret in secrets {
        let (_, digits) = secret.split_once('_').unwrap();

        assert!(!report.contains(&digits[..SHORTEST_SECRET]));
    }

    remove_kept_directory(&report);
}

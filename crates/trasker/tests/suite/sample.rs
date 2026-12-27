//! `make sample`, with a throwaway directory in the place of `target/samples`.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::Value;

use crate::{
    client_home::{Finished, finish},
    home::{Home, LIMIT_OF_COMMAND, output_within},
    server_program,
};

/// Wrong values of the developer. No step may use one of them.
const INHERITED: [(&str, &str); 4] = [
    ("TRASKER_WORKSPACE", "personal"),
    ("TRASKER_AS", "human"),
    ("TRASKER_TOKEN", "wrong"),
    ("TRASKER_CONFIG", "/wrong"),
];

/// The samples of one test. Their servers stop when it ends.
struct Samples {
    home: Home,
    directory: PathBuf,
}

impl Samples {
    fn new() -> Self {
        let home = Home::new();
        // The shell must not divide the path or read the quote.
        let directory = home.path("it's a dir");

        Self { home, directory }
    }

    fn command(&self, program: &Path, arguments: &[&str]) -> Command {
        let mut command = self.home.command_of(program, arguments);

        command
            .envs(INHERITED)
            .env("PATH", "/usr/bin:/bin")
            // Outside each repository, as a developer who tries the program.
            .current_dir("/");

        command
    }

    /// Makes a sample, and gives the command that it prints for the shell.
    fn make(&self, sample: &str) -> String {
        let printed = self.run_program(sample).success();
        let source = printed
            .lines()
            .find(|line| line.trim_start().starts_with("source "));

        source.unwrap().trim().to_owned()
    }

    fn run_program(&self, sample: &str) -> Finished {
        let program = server_program().with_file_name("examples/sample");

        assert!(
            program.is_file(),
            "{} is missing. Build it with: cargo test --workspace",
            program.display()
        );

        finish(&mut self.command(&program, &[self.directory.to_str().unwrap(), sample]))
    }

    /// Runs a script in a shell that loaded the sample.
    fn shell(&self, source: &str, script: &str) -> Finished {
        let script = format!("set -eu\n{source}\n{script}");

        finish(&mut self.command(Path::new("/bin/bash"), &["-c", &script]))
    }

    fn open_tasks(&self, source: &str) -> usize {
        let page: Value = self.shell(source, "trasker task list --json").json();

        page["items"].as_array().unwrap().len()
    }
}

impl Drop for Samples {
    fn drop(&mut self) {
        for sample in ["new", "busy"] {
            let directory = self.directory.join(sample);

            output_within(
                self.home
                    .command(["stop", sample])
                    .env("XDG_CONFIG_HOME", directory.join("config"))
                    .env("XDG_DATA_HOME", directory.join("data")),
                LIMIT_OF_COMMAND,
            )
            .ok();
        }
    }
}

#[test]
fn a_shell_that_loads_the_sample_uses_only_the_sample() {
    let samples = Samples::new();
    let source = samples.make("busy");

    let found = samples
        .shell(
            &source,
            "command -v trasker trasker-server\n\
             trasker-server list\n\
             env | grep ^TRASKER_ || echo no variable",
        )
        .success();
    let programs = server_program();

    assert!(found.contains(&programs.display().to_string()), "{found}");
    assert!(
        found.contains(&programs.with_file_name("trasker").display().to_string()),
        "{found}"
    );
    assert!(found.contains("busy"), "{found}");
    assert!(found.contains("no variable"), "{found}");
    assert!(samples.open_tasks(&source) > 5);

    // The agent is the usual actor, and the human is there too.
    samples
        .shell(&source, "trasker task create --lane OPS 'Clean the logs'")
        .success();
    samples
        .shell(&source, "trasker lane create --key TEAM Team --as human")
        .success();

    // It made nothing in the usual places of the developer.
    for directory in ["config", "data", "home"] {
        assert!(!samples.home.path(directory).exists(), "{directory}");
    }
}

#[test]
fn a_second_run_gives_a_fresh_sample_with_a_new_server() {
    let samples = Samples::new();
    let source = samples.make("new");

    assert_eq!(samples.open_tasks(&source), 0);

    samples
        .shell(&source, "trasker task create --lane SHOP 'Paint the door'")
        .success();
    assert_eq!(samples.open_tasks(&source), 1);

    let other = samples.directory.join("busy/note");

    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, "stays").unwrap();

    assert_eq!(samples.make("new"), source);
    assert_eq!(samples.open_tasks(&source), 0);
    assert!(other.exists(), "it deletes only the sample that it makes");
}

#[test]
fn an_unknown_sample_changes_nothing() {
    let samples = Samples::new();

    for name in ["", "../busy", "personal"] {
        let refused = samples.run_program(name);

        assert_eq!(refused.code, Some(2), "{refused:?}");
        assert!(refused.stderr.contains("new, busy"), "{refused:?}");
    }

    assert!(!samples.directory.exists());
}

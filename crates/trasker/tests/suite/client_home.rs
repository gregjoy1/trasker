//! A throwaway home with a server and a client configuration.

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::Value;

use crate::home::{Home, Server, output, stderr};

pub(crate) struct ClientHome {
    pub(crate) home: Home,
}

impl ClientHome {
    /// Makes the workspace `personal`, and the configuration of a client that
    /// acts as the agent.
    pub(crate) fn new() -> Self {
        let home = Home::new();

        home.init("personal");

        let client = Self { home };

        client.configure(&client.usual_configuration());

        client
    }

    pub(crate) fn usual_configuration(&self) -> String {
        let tokens = self.home.path("data/trasker/personal/tokens");

        format!(
            "[workspaces.personal]\n\
             connection = \"unix://{}\"\n\
             default_as = \"agent\"\n\
             [workspaces.personal.tokens]\n\
             human = \"{tokens}/human\"\n\
             agent = \"{tokens}/agent\"\n",
            self.home.socket("personal").display(),
            tokens = tokens.display(),
        )
    }

    /// Writes the client configuration in its usual place.
    pub(crate) fn configure(&self, contents: &str) {
        let path = self.home.path("config/trasker/cli/config.toml");

        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    pub(crate) fn serve(&self) -> Server {
        self.home.serve("personal")
    }

    /// `trasker` without a selected workspace.
    pub(crate) fn command(&self, arguments: &[&str]) -> Command {
        self.home
            .command_of(Path::new(env!("CARGO_BIN_EXE_trasker")), arguments)
    }

    /// Runs `trasker` in the workspace `personal`.
    pub(crate) fn run(&self, arguments: &[&str]) -> Finished {
        finish(self.command(arguments).env("TRASKER_WORKSPACE", "personal"))
    }
}

/// What a command printed, and its exit code.
#[derive(Debug)]
pub(crate) struct Finished {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

pub(crate) fn finish(command: &mut Command) -> Finished {
    Finished::new(&output(command))
}

impl Finished {
    pub(crate) fn new(output: &Output) -> Self {
        Self {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout.clone()).unwrap(),
            stderr: stderr(output),
        }
    }

    /// The output of a command that must succeed.
    pub(crate) fn success(self) -> String {
        assert_eq!(self.code, Some(0), "{}", self.stderr);

        self.stdout
    }

    /// The JSON output of a command that must succeed.
    pub(crate) fn json(self) -> Value {
        serde_json::from_str(&self.success()).unwrap()
    }

    /// Checks the text of an error, and that nothing went to standard output.
    pub(crate) fn assert_error(&self, exit_code: i32, code: &str) {
        assert_eq!(self.code, Some(exit_code), "{self:?}");
        assert_eq!(self.stdout, "", "{self:?}");
        assert!(
            self.stderr
                .lines()
                .any(|line| line.starts_with(&format!("{code}: "))),
            "{self:?}"
        );
    }

    /// The same for a command with `--json`.
    pub(crate) fn assert_error_json(&self, exit_code: i32, code: &str) {
        let error: Value = serde_json::from_str(&self.stderr).unwrap();

        assert_eq!(self.code, Some(exit_code), "{self:?}");
        assert_eq!(self.stdout, "", "{self:?}");
        assert_eq!(error["error"]["code"], code);
    }
}

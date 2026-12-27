//! Makes a sample workspace to try the program by hand. `make sample` runs it.
//! `docs/design/testing.md`, "Sample workspaces", gives the steps.

mod contents;

use std::{
    env,
    fs::{self, DirBuilder, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{self, Path, PathBuf},
    process::{Command, ExitCode, ExitStatus, Stdio},
};

use clap::{
    Parser,
    builder::{PossibleValuesParser, TypedValueParser},
};
use serde::Deserialize;
use serde_json::{Map, json};
use thiserror::Error;
use trasker_operations::{
    Clock, SystemClock,
    store::{StoreError, sqlite::StoreLock},
};

use contents::{Sample, SampleError};

/// Makes a sample workspace, starts its server and connects the client.
#[derive(Debug, Parser)]
struct Arguments {
    /// The directory of all samples
    directory: PathBuf,

    /// The sample
    #[arg(value_parser = samples())]
    sample: Sample,
}

fn samples() -> impl TypedValueParser<Value = Sample> {
    PossibleValuesParser::new(Sample::ALL.map(Sample::name)).try_map(|name| {
        Sample::ALL
            .into_iter()
            .find(|sample| sample.name() == name)
            .ok_or("is not a sample")
    })
}

fn main() -> ExitCode {
    let Arguments { directory, sample } = Arguments::parse();

    match make(&directory, sample) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // Nothing more is possible if standard error is closed.
            writeln!(io::stderr(), "error: {error}").ok();

            ExitCode::FAILURE
        }
    }
}

fn make(directory: &Path, sample: Sample) -> Result<(), Error> {
    let files = Files::new(directory, sample)?;

    files.stop_old_server().map_err(|error| Error::OldSample {
        root: files.root.clone(),
        source: Box::new(error),
    })?;

    match fs::remove_dir_all(&files.root) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return Err(file_error(&files.root)(error));
        }
        _ => {}
    }

    files.fill()?;
    files.run_server_command("start")?;

    writeln!(
        io::stdout(),
        "\nThe sample {} is ready. Load it into this shell:\n\n  source {}\n",
        sample.name(),
        quoted(files.text(&files.environment)?),
    )
    .map_err(Error::Terminal)
}

/// The only value of an old server configuration that says whose server it is.
#[derive(Deserialize)]
struct OldConfiguration {
    socket: PathBuf,
}

/// The files of one sample. All of them are in its directory.
struct Files {
    sample: Sample,
    root: PathBuf,
    /// The directory of `trasker` and `trasker-server`.
    programs: PathBuf,
    configuration_home: PathBuf,
    data_home: PathBuf,
    workspace: PathBuf,
    /// Not in its usual place below the data. A path in a worktree is then too
    /// long for a socket.
    socket: PathBuf,
    server_configuration: PathBuf,
    client_configuration: PathBuf,
    environment: PathBuf,
}

impl Files {
    fn new(directory: &Path, sample: Sample) -> Result<Self, Error> {
        let program = env::current_exe().map_err(Error::Programs)?;
        // Cargo puts this program in `examples`, below the two others.
        let programs = program.ancestors().nth(2).unwrap_or(&program).to_owned();
        let root = path::absolute(directory)
            .map_err(file_error(directory))?
            .join(sample.name());
        let configuration_home = root.join("config");
        let data_home = root.join("data");

        Ok(Self {
            sample,
            programs,
            workspace: data_home.join("trasker").join(sample.name()),
            socket: root.join("run/socket"),
            server_configuration: configuration_home
                .join("trasker/server")
                .join(format!("{}.toml", sample.name())),
            client_configuration: configuration_home.join("trasker/cli/config.toml"),
            environment: root.join("env"),
            configuration_home,
            data_home,
            root,
        })
    }

    fn fill(&self) -> Result<(), Error> {
        let data = self.workspace.join("data");
        let snapshots = self.workspace.join("snapshots");
        let tokens = self.workspace.join("tokens");
        let run = self.root.join("run");

        for directory in [&data, &snapshots, &tokens, &run] {
            create_directory(directory)?;
        }

        let lock = StoreLock::acquire(&data.join("store.sqlite3"))?;
        let secrets = self.sample.make(lock, SystemClock.now())?;
        let added = secrets.added.iter();
        let added = added.map(|(handle, secret)| (*handle, secret.expose()));
        let mut saved = Map::new();

        // `--as` uses the name of a saved token.
        for (name, secret) in [
            ("human", secrets.human.expose()),
            ("agent", secrets.agent.expose()),
        ]
        .into_iter()
        .chain(added)
        {
            let file = tokens.join(name);

            write_file(&file, secret)?;
            saved.insert(name.to_owned(), self.text(&file)?.into());
        }

        let server = json!({
            "data_dir": self.text(&data)?,
            "socket": self.text(&self.socket)?,
            "snapshots": { "directory": self.text(&snapshots)? },
        });
        // The entry for `/` selects the sample in each directory. It has no
        // lane, because a sample can have many.
        let client = json!({
            "workspaces": {
                self.sample.name(): {
                    "connection": format!("unix://{}", self.text(&self.socket)?),
                    "default_as": "agent",
                    "tokens": saved,
                },
            },
            "directories": [{ "path": "/", "workspace": self.sample.name() }],
        });

        for (path, contents) in [
            (&self.server_configuration, server),
            (&self.client_configuration, client),
        ] {
            create_directory(path.parent().unwrap_or(path))?;
            write_file(path, &toml::to_string(&contents)?)?;
        }

        write_file(&self.environment, &self.environment_script()?)
    }

    fn environment_script(&self) -> Result<String, Error> {
        Ok(format!(
            "# Connects one shell to the sample {name}. To go back, open a new shell.\n\
             for trasker_variable in $(env | sed -n 's/^\\(TRASKER_[A-Za-z0-9_]*\\)=.*/\\1/p'); do\n  \
             unset \"$trasker_variable\"\n\
             done\n\
             unset trasker_variable\n\
             export XDG_CONFIG_HOME={configuration}\n\
             export XDG_DATA_HOME={data}\n\
             export PATH={programs}:\"$PATH\"\n",
            name = self.sample.name(),
            configuration = quoted(self.text(&self.configuration_home)?),
            data = quoted(self.text(&self.data_home)?),
            programs = quoted(self.text(&self.programs)?),
        ))
    }

    /// Stops the server of the old sample, if there is one. In a copied clone,
    /// the old configuration names the server of the original, which must stay.
    fn stop_old_server(&self) -> Result<(), Error> {
        let path = &self.server_configuration;

        if !path.exists() {
            return Ok(());
        }

        let contents = fs::read_to_string(path).map_err(file_error(path))?;
        let OldConfiguration { socket } =
            toml::from_str(&contents).map_err(|source| Error::OldConfiguration {
                path: path.clone(),
                source,
            })?;

        if is_same_place(&socket, &self.socket) {
            self.run_server_command("stop")
        } else {
            Ok(())
        }
    }

    /// Runs `start` or `stop` with the environment of the sample.
    fn run_server_command(&self, command: &'static str) -> Result<(), Error> {
        let mut process = Command::new(self.programs.join("trasker-server"));

        for (variable, _) in env::vars_os() {
            if variable.as_encoded_bytes().starts_with(b"TRASKER_") {
                process.env_remove(variable);
            }
        }

        let status = process
            .args([command, self.sample.name()])
            .env("XDG_CONFIG_HOME", &self.configuration_home)
            .env("XDG_DATA_HOME", &self.data_home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status()
            .map_err(Error::Programs)?;

        if status.success() {
            Ok(())
        } else {
            Err(Error::Server { command, status })
        }
    }

    fn text<'a>(&self, path: &'a Path) -> Result<&'a str, Error> {
        path.to_str().ok_or_else(|| Error::Text(self.root.clone()))
    }
}

/// Two paths can lead to one directory through a symbolic link. The socket itself
/// can be missing.
fn is_same_place(socket: &Path, other: &Path) -> bool {
    let directory = |socket: &Path| socket.parent()?.canonicalize().ok();

    socket == other || directory(socket).is_some_and(|found| directory(other) == Some(found))
}

/// Only the user of the computer can read the samples, as with a real workspace.
fn create_directory(path: &Path) -> Result<(), Error> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(file_error(path))
}

fn write_file(path: &Path, contents: &str) -> Result<(), Error> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut file| file.write_all(contents.as_bytes()))
        .map_err(file_error(path))
}

/// One word for a shell, whatever characters the text has.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

fn file_error(path: &Path) -> impl FnOnce(io::Error) -> Error {
    let path = path.to_owned();

    move |source| Error::File { path, source }
}

/// The reason that no sample is ready.
#[derive(Debug, Error)]
enum Error {
    #[error("cannot use {}: {source}", path.display())]
    File { path: PathBuf, source: io::Error },
    #[error("{} is not correct UTF-8", .0.display())]
    Text(PathBuf),
    #[error("cannot run the two programs: {0}. Use make sample, which builds them")]
    Programs(#[source] io::Error),
    #[error("trasker-server {command} failed with {status}")]
    Server {
        command: &'static str,
        status: ExitStatus,
    },
    #[error("the configuration {} is wrong: {source}", path.display())]
    OldConfiguration {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error(
        "cannot stop the server of the old sample: {source}. If it still runs, stop its process \
         yourself, then delete {}",
        root.display()
    )]
    OldSample { root: PathBuf, source: Box<Error> },
    #[error("cannot write a configuration: {0}")]
    Configuration(#[from] toml::ser::Error),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Sample(#[from] SampleError),
    #[error("cannot use the terminal: {0}")]
    Terminal(#[source] io::Error),
}

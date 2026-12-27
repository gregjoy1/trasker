use std::{
    env,
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    os::unix::{fs::OpenOptionsExt, process::CommandExt},
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use thiserror::Error;
use trasker_operations::store::{StoreError, sqlite::StoreLock};

use super::{
    CHECK_INTERVAL, STORE_IN_USE,
    client::{Answer, ClientError, FoundServer, ask, find_server},
};
use crate::{
    arguments::ServerArguments,
    configuration::{ConfigurationError, ConfiguredWorkspace},
};

/// How long `start` waits without any answer from a server. A server that
/// upgrades its store answers, so it can take longer.
const SILENCE_LIMIT: Duration = Duration::from_secs(30);

/// Starts a server in the background, unless one runs, and waits until it is
/// ready.
pub(crate) fn start(arguments: ServerArguments) -> Result<(), StartError> {
    let workspace = ConfiguredWorkspace::find(arguments)?;
    let store = workspace.configuration.store();
    let socket = &workspace.configuration.socket;
    let mut server: Option<BackgroundServer> = None;
    let mut last_answer = Instant::now();

    loop {
        match ask(socket, &store)? {
            Answer::Ready => break,
            Answer::NotReady => last_answer = Instant::now(),
            Answer::Nothing if server.is_none() && !StoreLock::is_held(&store)? => {
                server = Some(BackgroundServer::start(&workspace)?);
            }
            Answer::Nothing => {
                if let Some(old) = find_server(socket, &store)?
                    && old.socket != *socket
                {
                    return Err(StartError::SocketChanged(old));
                }

                // The server starts, or a different process has the store for now.
            }
        }

        if let Some(running) = &mut server
            && running.lost_the_lock()?
        {
            // The server that won answers soon. If it stops instead, a later
            // round starts a new one.
            server = None;
        }

        if last_answer.elapsed() > SILENCE_LIMIT {
            return Err(StartError::NoAnswer);
        }

        thread::sleep(CHECK_INTERVAL);
    }

    writeln!(io::stdout(), "The server of {} runs.", workspace.name).map_err(StartError::Terminal)
}

struct BackgroundServer {
    process: Child,
    log: File,
    log_path: PathBuf,
}

impl BackgroundServer {
    fn start(workspace: &ConfiguredWorkspace) -> Result<Self, StartError> {
        let log_path = workspace.configuration.data_dir.join("server.log");
        let log_error = |source| StartError::Log {
            path: log_path.clone(),
            source,
        };
        let output = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&log_path)
            .map_err(log_error)?;
        // A copy of the first handle shares its position with the server. This
        // one stays before the first line of the new server.
        let mut log = File::open(&log_path).map_err(log_error)?;

        log.seek(SeekFrom::End(0)).map_err(log_error)?;

        let process = env::current_exe()
            .and_then(|program| {
                Command::new(program)
                    .args(["run", workspace.name.as_str(), "--config"])
                    .arg(&workspace.path)
                    .current_dir("/")
                    // Thus Ctrl-C in the terminal does not reach the server.
                    .process_group(0)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(output)
                    .spawn()
            })
            .map_err(StartError::Process)?;

        Ok(Self {
            process,
            log,
            log_path,
        })
    }

    fn lost_the_lock(&mut self) -> Result<bool, StartError> {
        let Some(status) = self.process.try_wait().map_err(StartError::Process)? else {
            return Ok(false);
        };

        if status.code() == Some(STORE_IN_USE.into()) {
            return Ok(true);
        }

        let mut output = Vec::new();

        self.log
            .read_to_end(&mut output)
            .map_err(|source| StartError::Log {
                path: self.log_path.clone(),
                source,
            })?;

        let output = String::from_utf8_lossy(&output);

        Err(StartError::Stopped {
            log: self.log_path.clone(),
            output: output.trim().trim_start_matches("error: ").to_owned(),
        })
    }
}

/// The reason that no server is ready.
#[derive(Debug, Error)]
pub(crate) enum StartError {
    #[error(transparent)]
    Configuration(#[from] ConfigurationError),
    #[error(transparent)]
    Client(#[from] ClientError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(
        "the socket in the server configuration changed. The server runs as the process {} and \
         still listens on {}. Stop it, then start it again",
        .0.process, .0.socket.display()
    )]
    SocketChanged(FoundServer),
    #[error("cannot start the process of the server")]
    Process(#[source] io::Error),
    #[error("cannot use the server log {}", path.display())]
    Log { path: PathBuf, source: io::Error },
    #[error("the server stopped before it was ready: {output}\nIts log is {}", log.display())]
    Stopped { log: PathBuf, output: String },
    #[error("the server did not answer in {} seconds", SILENCE_LIMIT.as_secs())]
    NoAnswer,
    #[error("cannot use the terminal")]
    Terminal(#[source] io::Error),
}

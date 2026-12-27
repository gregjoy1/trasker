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

/// How long a server can take for its reply. A server that starts can accept a
/// connection a little before it answers.
const REPLY_LIMIT: Duration = Duration::from_secs(5);

/// Starts a server in the background, unless one runs, and waits until it is
/// ready.
pub(crate) fn start(arguments: ServerArguments) -> Result<(), StartError> {
    let workspace = ConfiguredWorkspace::find(arguments)?;

    start_server(&workspace, SILENCE_LIMIT, REPLY_LIMIT)?;

    writeln!(io::stdout(), "The server of {} runs.", workspace.name).map_err(StartError::Terminal)
}

fn start_server(
    workspace: &ConfiguredWorkspace,
    silence_limit: Duration,
    reply_limit: Duration,
) -> Result<(), StartError> {
    let store = workspace.configuration.store();
    let socket = &workspace.configuration.socket;
    let mut server: Option<BackgroundServer> = None;
    let mut last_answer = Instant::now();

    loop {
        match ask(socket, &store, reply_limit)? {
            Answer::Ready => return Ok(()),
            Answer::NotReady => last_answer = Instant::now(),
            Answer::Nothing if server.is_none() && !StoreLock::is_held(&store)? => {
                server = Some(BackgroundServer::start(workspace)?);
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

        if last_answer.elapsed() > silence_limit {
            return Err(StartError::NoAnswer(silence_limit));
        }

        thread::sleep(CHECK_INTERVAL);
    }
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
    #[error("the server did not answer in {} seconds", .0.as_secs())]
    NoAnswer(Duration),
    #[error("cannot use the terminal")]
    Terminal(#[source] io::Error),
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use trasker_domain::access::WorkspaceName;

    use super::*;
    use crate::configuration::ServerConfiguration;

    #[test]
    fn the_wait_for_an_answer_has_a_limit() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path();
        let socket = path.join("socket");
        let workspace = ConfiguredWorkspace {
            name: WorkspaceName::new("personal").unwrap(),
            path: path.join("personal.toml"),
            configuration: ServerConfiguration::new(path, &socket, path),
        };
        let limit = Duration::from_millis(5);
        let _lock = StoreLock::acquire(&workspace.configuration.store()).unwrap();
        let refuses = || {
            matches!(
                start_server(&workspace, limit, limit),
                Err(StartError::NoAnswer(_))
            )
        };

        assert!(refuses());

        // This one accepts connections, but never answers.
        let _listener = UnixListener::bind(&socket).unwrap();

        assert!(refuses());
    }
}

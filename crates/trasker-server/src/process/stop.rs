use std::{
    io::{self, Write},
    path::Path,
    thread,
    time::{Duration, Instant},
};

use rustix::{
    io::Errno,
    process::{Pid, Signal, kill_process},
};
use thiserror::Error;
use trasker_operations::store::{StoreError, sqlite::StoreLock};

use super::{
    CHECK_INTERVAL,
    client::{ClientError, find_server, owns, refuse_other_process},
};
use crate::{
    arguments::ServerArguments,
    configuration::{ConfigurationError, ConfiguredWorkspace},
};

/// Longer than the server waits for its connections.
const LIMIT: Duration = Duration::from_secs(30);

/// Stops a server, and waits until it no longer uses the store.
pub(crate) fn stop(arguments: ServerArguments) -> Result<(), StopError> {
    let workspace = ConfiguredWorkspace::find(arguments)?;
    let configuration = &workspace.configuration;
    let message = if stop_server(&configuration.socket, &configuration.store(), LIMIT)? {
        "Stopped the server of"
    } else {
        "No server runs for"
    };

    writeln!(io::stdout(), "{message} {}.", workspace.name).map_err(StopError::Terminal)
}

/// Says if there was a server.
fn stop_server(socket: &Path, store: &Path, limit: Duration) -> Result<bool, StopError> {
    let wait = Wait {
        store,
        limit,
        start: Instant::now(),
    };

    loop {
        if let Some(server) = find_server(socket, store)? {
            stop_process(server.process, &wait)?;

            return Ok(true);
        }

        if !StoreLock::is_held(store)? {
            refuse_other_process(socket, store)?;

            return Ok(false);
        }

        // A server that starts or stops has the lock and no socket.
        wait.next()?;
    }
}

fn stop_process(process: Pid, wait: &Wait<'_>) -> Result<(), StopError> {
    match kill_process(process, Signal::TERM) {
        Ok(()) => {}
        Err(Errno::SRCH) => return Ok(()),
        Err(error) => return Err(StopError::Signal(error.into())),
    }

    // A supervisor can start a new server at once, and that one is then the
    // owner.
    while owns(process, wait.store)? {
        wait.next()?;
    }

    Ok(())
}

/// The wait for the owner of a store.
struct Wait<'a> {
    store: &'a Path,
    limit: Duration,
    start: Instant,
}

impl Wait<'_> {
    fn next(&self) -> Result<(), StopError> {
        if self.start.elapsed() > self.limit {
            let limit = self.limit;

            if let Some(owner) = StoreLock::owner(self.store)? {
                return Err(StopError::StillRuns {
                    process: owner.process,
                    limit,
                });
            }

            // Without a number, the owner can also have ended just now.
            if StoreLock::is_held(self.store)? {
                return Err(StopError::OwnerUnknown { limit });
            }
        }

        thread::sleep(CHECK_INTERVAL);

        Ok(())
    }
}

/// The reason that a server did not stop.
#[derive(Debug, Error)]
pub(crate) enum StopError {
    #[error(transparent)]
    Configuration(#[from] ConfigurationError),
    #[error(transparent)]
    Client(#[from] ClientError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("cannot send a signal to the server")]
    Signal(#[source] io::Error),
    #[error("the process {process} still uses the store after {} seconds", limit.as_secs())]
    StillRuns { process: u32, limit: Duration },
    #[error(
        "the store is still in use after {} seconds, and store.lock does not name the process that \
         uses it. Find that process, and stop it yourself",
        limit.as_secs()
    )]
    OwnerUnknown { limit: Duration },
    #[error("cannot use the terminal")]
    Terminal(#[source] io::Error),
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::net::UnixListener};

    use super::*;

    #[test]
    fn the_wait_for_an_owner_that_does_not_listen_has_a_limit() {
        let directory = tempfile::tempdir().unwrap();
        let store = directory.path().join("store.sqlite3");
        let socket = directory.path().join("socket");
        let _lock = StoreLock::acquire(&store).unwrap();

        assert!(matches!(
            stop_server(&socket, &store, Duration::from_millis(5)),
            Err(StopError::StillRuns { process, .. }) if process == std::process::id()
        ));
    }

    /// The owner is this test, so a signal would end it.
    #[test]
    fn the_wait_for_an_owner_without_a_number_has_a_limit() {
        let directory = tempfile::tempdir().unwrap();
        let store = directory.path().join("store.sqlite3");
        let socket = directory.path().join("socket");
        let _lock = StoreLock::acquire(&store).unwrap();
        let _listener = UnixListener::bind(&socket).unwrap();

        fs::write(store.with_extension("lock"), "").unwrap();

        let error = stop_server(&socket, &store, Duration::from_millis(5)).unwrap_err();

        assert!(matches!(error, StopError::OwnerUnknown { .. }));
        assert!(error.to_string().contains("does not name the process"));
    }
}

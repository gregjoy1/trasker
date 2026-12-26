use std::{
    io::{self, Write},
    path::Path,
    thread,
    time::{Duration, Instant},
};

use rustix::{
    io::Errno,
    process::{Pid, Signal, kill_process, test_kill_process},
};
use thiserror::Error;
use trasker_operations::store::{StoreError, sqlite::StoreLock};

use super::{
    CHECK_INTERVAL,
    client::{ClientError, listening_process},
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
    let store = workspace.configuration.store();
    let start = Instant::now();

    let message = loop {
        if let Some(process) = listening_process(&workspace.configuration.socket)? {
            stop_process(process, &store, start)?;

            break "Stopped the server of";
        }

        if !StoreLock::is_held(&store)? {
            break "No server runs for";
        }

        // A server that starts or stops has the lock and no socket.
        wait(start)?;
    };

    writeln!(io::stdout(), "{message} {}.", workspace.name).map_err(StopError::Terminal)
}

fn stop_process(process: Pid, store: &Path, start: Instant) -> Result<(), StopError> {
    match kill_process(process, Signal::TERM) {
        Ok(()) => {}
        Err(Errno::SRCH) => return Ok(()),
        Err(error) => return Err(StopError::Signal(error.into())),
    }

    // The parent of a process in the foreground can keep its number after it
    // ended, and a supervisor can start a new server at once. So one of the two
    // is sufficient.
    while test_kill_process(process) != Err(Errno::SRCH) && StoreLock::is_held(store)? {
        wait(start)?;
    }

    Ok(())
}

fn wait(start: Instant) -> Result<(), StopError> {
    if start.elapsed() > LIMIT {
        return Err(StopError::StillRuns);
    }

    thread::sleep(CHECK_INTERVAL);

    Ok(())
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
    #[error("a process still uses the store after {} seconds", LIMIT.as_secs())]
    StillRuns,
    #[error("cannot use the terminal")]
    Terminal(#[source] io::Error),
}

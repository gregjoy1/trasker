use std::{
    fs,
    io::{self, Write},
    os::unix::fs::FileTypeExt,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};

use rustix::fs::Mode;
use thiserror::Error;
use tokio::{
    net::UnixListener,
    runtime,
    signal::unix::{Signal, SignalKind, signal},
    sync::oneshot,
    task::{JoinError, spawn_blocking},
    time::timeout,
};
use trasker_operations::store::{
    StoreError,
    sqlite::{SqliteStore, StoreLock},
};

use crate::{
    arguments::ServerArguments,
    configuration::{ConfigurationError, ConfiguredWorkspace},
    http::{Shared, VERSION, router},
};

/// How long a stop waits for the open connections.
const STOP_LIMIT: Duration = Duration::from_secs(10);

/// Runs the server until a signal stops it.
pub(crate) fn run(arguments: ServerArguments) -> Result<(), RunError> {
    let configuration = ConfiguredWorkspace::find(arguments)?.configuration;

    // Only the user of the computer can use the files and the socket that this
    // process makes.
    rustix::process::umask(Mode::RWXG | Mode::RWXO);

    // Keep the lock until the socket file is gone. Otherwise this process could
    // delete the socket of the next server.
    let lock = StoreLock::acquire(&configuration.store()).map_err(|error| match error {
        StoreError::InUse => RunError::StoreInUse,
        error => RunError::Store(error),
    })?;

    runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(RunError::Runtime)?
        .block_on(serve(&configuration.socket, lock.clone()))
}

async fn serve(socket: &Path, lock: StoreLock) -> Result<(), RunError> {
    let mut stop_signals = StopSignals::listen().map_err(RunError::Runtime)?;
    let listener = bind(socket)?;
    let shared = Arc::new(Shared {
        store: OnceLock::new(),
    });
    let (stop, stopped) = oneshot::channel::<()>();
    let serving =
        axum::serve(listener, router(Arc::clone(&shared))).with_graceful_shutdown(async {
            // An error means that `stop` is gone, which is also a stop.
            stopped.await.ok();
        });
    let serving = tokio::spawn(serving.into_future());

    // The server already answers while the store opens, because an upgrade can
    // take some time.
    let result = operate(&shared, socket, lock, &mut stop_signals).await;

    drop(stop);

    if timeout(STOP_LIMIT, serving).await.is_err() {
        log("stopped before all connections were closed");
    }

    let removed = fs::remove_file(socket).map_err(socket_error(socket));

    result.and(removed)
}

async fn operate(
    shared: &Shared,
    socket: &Path,
    lock: StoreLock,
    stop_signals: &mut StopSignals,
) -> Result<(), RunError> {
    let store = tokio::select! {
        opened = spawn_blocking(move || SqliteStore::open(lock)) => opened??,
        () = stop_signals.next() => return Ok(()),
    };

    shared.store.get_or_init(|| Box::new(store));
    log(&format!(
        "trasker-server {VERSION} is ready on {}",
        socket.display()
    ));

    stop_signals.next().await;
    log("trasker-server stops");

    Ok(())
}

/// Replaces the socket file of a server that stopped without its last steps.
/// The caller has the lock, so no server of this store uses the file.
fn bind(socket: &Path) -> Result<UnixListener, RunError> {
    match fs::symlink_metadata(socket) {
        Ok(metadata) if metadata.file_type().is_socket() => {
            fs::remove_file(socket).map_err(socket_error(socket))?;
        }
        Ok(_) => return Err(RunError::NotASocket(socket.to_owned())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(socket_error(socket)(error)),
    }

    UnixListener::bind(socket).map_err(socket_error(socket))
}

struct StopSignals {
    terminate: Signal,
    interrupt: Signal,
}

impl StopSignals {
    fn listen() -> io::Result<Self> {
        Ok(Self {
            terminate: signal(SignalKind::terminate())?,
            interrupt: signal(SignalKind::interrupt())?,
        })
    }

    async fn next(&mut self) {
        tokio::select! {
            _ = self.terminate.recv() => {}
            _ = self.interrupt.recv() => {}
        }
    }
}

/// The server log is standard error. `start` sends it to a file.
fn log(message: &str) {
    // The server continues if no one can read its log.
    writeln!(io::stderr(), "{message}").ok();
}

fn socket_error(socket: &Path) -> impl FnOnce(io::Error) -> RunError {
    let path = socket.to_owned();

    move |source| RunError::Socket { path, source }
}

/// The reason that a server did not run.
#[derive(Debug, Error)]
pub(crate) enum RunError {
    #[error(transparent)]
    Configuration(#[from] ConfigurationError),
    #[error("a server or a different command of trasker-server already uses the store")]
    StoreInUse,
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("the store did not open")]
    Panic(#[from] JoinError),
    #[error("cannot start the network code")]
    Runtime(#[source] io::Error),
    #[error("{} is not a socket, and the server does not delete it", .0.display())]
    NotASocket(PathBuf),
    #[error("cannot use the socket {}", path.display())]
    Socket { path: PathBuf, source: io::Error },
}

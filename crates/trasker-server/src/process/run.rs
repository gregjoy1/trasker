use std::{
    fs::{self, File, TryLockError},
    io,
    os::unix::fs::FileTypeExt,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use rustix::fs::Mode;
use thiserror::Error;
use tokio::{
    net::UnixListener,
    runtime,
    signal::unix::{Signal, SignalKind, signal},
    sync::oneshot,
    task::{JoinError, spawn_blocking},
    time::{sleep, timeout},
};
use trasker_domain::collaboration::FileLimit;
use trasker_operations::{
    artifact_store::LocalArtifactStore,
    store::{
        StoreError,
        sqlite::{SqliteStore, StoreLock},
    },
};

use super::{
    CHECK_INTERVAL,
    client::{ClientError, refuse_listener},
};
use crate::{
    arguments::ServerArguments,
    configuration::{ConfigurationError, ConfiguredWorkspace},
    http::{Shared, VERSION, router},
    log::log,
    maintenance,
    open_store::OpenStore,
};

/// How long a stop waits for the open connections.
const STOP_LIMIT: Duration = Duration::from_secs(10);

/// How long a server waits for the directory of its socket. A different server
/// needs it for milliseconds. `start` waits longer, so it shows the error.
const DIRECTORY_LIMIT: Duration = Duration::from_secs(10);

/// How long unused files wait for the next clean-up.
const CLEAN_UP_INTERVAL: Duration = Duration::from_hours(1);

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
        .block_on(serve(
            &configuration.socket,
            lock.clone(),
            DIRECTORY_LIMIT,
            STOP_LIMIT,
        ))
}

async fn serve(
    socket: &Path,
    lock: StoreLock,
    directory_limit: Duration,
    stop_limit: Duration,
) -> Result<(), RunError> {
    let mut stop_signals = StopSignals::listen().map_err(RunError::Runtime)?;
    let listener = tokio::select! {
        listener = bind(socket, lock.store(), directory_limit) => listener?,
        () = stop_signals.next() => return Ok(()),
    };

    lock.set_socket(socket)?;

    let shared = Arc::new(Shared {
        store: OnceLock::new(),
        file_limit: FileLimit::USUAL,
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

    // Remove the file while this process still listens. Later, a different
    // server could replace it, and this process would remove that socket.
    let removed = fs::remove_file(socket).map_err(socket_error(socket));

    drop(stop);

    if timeout(stop_limit, serving).await.is_err() {
        log("stopped before all connections were closed");
    }

    result.and(removed)
}

async fn operate(
    shared: &Shared,
    socket: &Path,
    lock: StoreLock,
    stop_signals: &mut StopSignals,
) -> Result<(), RunError> {
    let (store, artifacts) = tokio::select! {
        opened = spawn_blocking(move || open_stores(lock)) => opened??,
        () = stop_signals.next() => return Ok(()),
    };

    let store = OpenStore::new(store, artifacts).map_err(RunError::Runtime)?;

    let store = shared.store.get_or_init(|| store);

    log(&format!(
        "trasker-server {VERSION} is ready on {}",
        socket.display()
    ));

    tokio::select! {
        () = maintenance::run(store, CLEAN_UP_INTERVAL) => {}
        () = stop_signals.next() => {}
    }

    log("trasker-server stops");

    Ok(())
}

fn open_stores(lock: StoreLock) -> Result<(SqliteStore, LocalArtifactStore), StoreError> {
    let database = lock.store().to_owned();
    let store = SqliteStore::open(lock)?;

    Ok((store, LocalArtifactStore::open(&database)?))
}

/// Replaces the socket file of a server that stopped without its last steps.
/// The caller has the lock, so no server of this store uses the file. But a
/// different process can listen on it.
async fn bind(
    socket: &Path,
    store: &Path,
    directory_limit: Duration,
) -> Result<UnixListener, RunError> {
    // Two servers with the same socket path have different store locks. Without
    // this lock, one could remove the new socket of the other. It ends with the
    // function.
    let _lock = lock_directory(socket, directory_limit).await?;

    match fs::symlink_metadata(socket) {
        Ok(metadata) if metadata.file_type().is_socket() => {
            refuse_listener(socket, store).await?;
            fs::remove_file(socket).map_err(socket_error(socket))?;
        }
        Ok(_) => return Err(RunError::NotASocket(socket.to_owned())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(socket_error(socket)(error)),
    }

    UnixListener::bind(socket).map_err(socket_error(socket))
}

/// Any user who can read a shared directory can lock it, so the wait has a
/// limit.
async fn lock_directory(socket: &Path, limit: Duration) -> Result<File, RunError> {
    let path = socket.parent().unwrap_or(socket);
    let directory = File::open(path).map_err(socket_error(socket))?;
    let start = Instant::now();
    let mut is_first = true;

    loop {
        match directory.try_lock() {
            Ok(()) => return Ok(directory),
            Err(TryLockError::Error(source)) => return Err(socket_error(socket)(source)),
            Err(TryLockError::WouldBlock) => {}
        }

        if start.elapsed() > limit {
            return Err(RunError::DirectoryLocked(path.to_owned()));
        }

        if is_first {
            log(&format!(
                "a different process keeps a lock on {}, so the server waits",
                path.display()
            ));
            is_first = false;
        }

        sleep(CHECK_INTERVAL).await;
    }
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
    #[error(transparent)]
    Client(#[from] ClientError),
    #[error("{} is not a socket, and the server does not delete it", .0.display())]
    NotASocket(PathBuf),
    #[error(
        "a different process keeps a lock on the directory of the socket, {}. \
         Stop that process, or select a socket path in a private directory",
        .0.display()
    )]
    DirectoryLocked(PathBuf),
    #[error("cannot use the socket {}", path.display())]
    Socket { path: PathBuf, source: io::Error },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_for_the_directory_has_a_limit() {
        let directory = tempfile::tempdir().unwrap();
        let socket = directory.path().join("socket");
        let runtime = runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let lock = |limit| runtime.block_on(lock_directory(&socket, limit));
        let held = lock(Duration::ZERO).unwrap();

        assert!(matches!(
            lock(Duration::from_millis(20)),
            Err(RunError::DirectoryLocked(path)) if path == directory.path()
        ));

        drop(held);
        lock(Duration::ZERO).unwrap();
    }
}

//! The stores of a server that is ready, with the one thread that writes to it.

use std::{
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        mpsc::{Receiver, SyncSender, TrySendError, sync_channel},
    },
    thread::{self, JoinHandle},
};

use thiserror::Error;
use tokio::{sync::oneshot, task::spawn_blocking};
use trasker_operations::{artifact_store::ArtifactStore, store::Store};

/// The commands that can wait for the write thread.
pub(crate) const QUEUE_LIMIT: usize = 1_024;

/// Runs one operation and sends its reply. The thread knows no operations.
type Command = Box<dyn FnOnce(&dyn Store, &dyn ArtifactStore) + Send>;

/// An open store. When it goes, the command that started finishes first.
pub(crate) struct OpenStore {
    store: Arc<dyn Store>,
    artifacts: Arc<dyn ArtifactStore>,
    // Both are empty only while the value goes.
    queue: Option<SyncSender<Command>>,
    write_thread: Option<JoinHandle<()>>,
}

impl OpenStore {
    /// Starts the write thread.
    pub(crate) fn new(
        store: impl Store + 'static,
        artifacts: impl ArtifactStore + 'static,
    ) -> io::Result<Self> {
        let artifacts: Arc<dyn ArtifactStore> = Arc::new(artifacts);
        let store: Arc<dyn Store> = Arc::new(store);
        let (queue, commands) = sync_channel(QUEUE_LIMIT);
        let of_thread = (Arc::clone(&store), Arc::clone(&artifacts));
        let write_thread = thread::Builder::new()
            .name("writes".to_owned())
            .spawn(move || run_commands(&*of_thread.0, &*of_thread.1, &commands))?;

        Ok(Self {
            store,
            artifacts,
            queue: Some(queue),
            write_thread: Some(write_thread),
        })
    }

    /// Runs a command after all others that wait. If the caller is gone before
    /// its turn, the command does not run.
    pub(crate) async fn write<T: Send + 'static>(
        &self,
        command: impl FnOnce(&dyn Store, &dyn ArtifactStore) -> T + Send + 'static,
    ) -> Result<T, Failure> {
        let (reply, answer) = oneshot::channel();
        let job: Command = Box::new(move |store, artifacts| {
            if !reply.is_closed() {
                // An error means that the caller went away. The command is
                // saved, and it does not need the reply.
                reply.send(command(store, artifacts)).ok();
            }
        });

        self.queue
            .as_ref()
            .ok_or(Failure::Panic)?
            .try_send(job)
            .map_err(|error| match error {
                TrySendError::Full(_) => Failure::QueueFull,
                TrySendError::Disconnected(_) => Failure::Panic,
            })?;

        // A command that panics drops its side of the channel.
        answer.await.map_err(|_| Failure::Panic)
    }

    /// Runs a query. It does not wait for the commands.
    pub(crate) async fn read<T: Send + 'static>(
        &self,
        query: impl FnOnce(&dyn Store, &dyn ArtifactStore) -> T + Send + 'static,
    ) -> Result<T, Failure> {
        let store = Arc::clone(&self.store);
        let artifacts = Arc::clone(&self.artifacts);

        run_blocking(move || query(&*store, &*artifacts)).await
    }
}

impl Drop for OpenStore {
    fn drop(&mut self) {
        // The thread ends when no one can send it a command.
        self.queue = None;

        if let Some(thread) = self.write_thread.take() {
            // It cannot fail, because the thread catches each panic.
            thread.join().ok();
        }
    }
}

/// Runs work with files or the store, which would otherwise stop other requests.
pub(crate) async fn run_blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Failure> {
    spawn_blocking(work).await.map_err(|_| Failure::Panic)
}

fn run_commands(store: &dyn Store, artifacts: &dyn ArtifactStore, commands: &Receiver<Command>) {
    for command in commands {
        // A panic drops the `Writer`, so the store is safe for the next
        // command. Rust prints the panic to the log.
        catch_unwind(AssertUnwindSafe(|| command(store, artifacts))).ok();
    }
}

/// The reason that an operation did not answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub(crate) enum Failure {
    #[error("too many commands wait")]
    QueueFull,
    #[error("the operation panicked")]
    Panic,
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use tempfile::TempDir;
    use tokio::runtime::{Builder, Runtime};
    use trasker_domain::HistoryId;
    use trasker_operations::{
        Identifiers, RandomIdentifiers,
        artifact_store::LocalArtifactStore,
        store::sqlite::{SqliteStore, StoreLock},
    };

    use super::*;

    fn open() -> (TempDir, OpenStore, Runtime) {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("store.sqlite3");
        let artifacts = LocalArtifactStore::open(&database).unwrap();
        let lock = StoreLock::acquire(&database).unwrap();
        let store = SqliteStore::create(lock, HistoryId::new(RandomIdentifiers.next())).unwrap();
        let runtime = Builder::new_multi_thread().build().unwrap();

        (
            directory,
            OpenStore::new(store, artifacts).unwrap(),
            runtime,
        )
    }

    #[test]
    fn a_full_queue_refuses_the_next_command() {
        let (_directory, store, runtime) = open();
        let store = Arc::new(store);
        let (started, has_started) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let blocked = Arc::clone(&store);
        let first = runtime.spawn(async move {
            blocked
                .write(move |_, _| {
                    started.send(()).unwrap();
                    released.recv().unwrap();
                })
                .await
        });

        has_started.recv().unwrap();

        // One poll puts a command in the queue.
        let mut waiting: Vec<_> = (0..QUEUE_LIMIT)
            .map(|number| Box::pin(store.write(move |_, _| number)))
            .collect();
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());

        for command in &mut waiting {
            assert!(command.as_mut().poll(&mut context).is_pending());
        }

        assert_eq!(
            runtime.block_on(store.write(|_, _| ())),
            Err(Failure::QueueFull)
        );

        release.send(()).unwrap();

        assert_eq!(runtime.block_on(first).unwrap(), Ok(()));

        for (number, command) in waiting.into_iter().enumerate() {
            assert_eq!(runtime.block_on(command), Ok(number));
        }
    }

    #[test]
    fn a_command_that_started_finishes_without_its_caller() {
        let (_directory, store, runtime) = open();
        let (started, has_started) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let (finished, has_finished) = mpsc::channel();
        let mut command = Box::pin(store.write(move |_, _| {
            started.send(()).unwrap();
            released.recv().unwrap();
            finished.send(()).unwrap();
        }));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());

        assert!(command.as_mut().poll(&mut context).is_pending());

        has_started.recv().unwrap();
        drop(command);
        release.send(()).unwrap();

        has_finished.recv().unwrap();
        assert_eq!(runtime.block_on(store.write(|_, _| ())), Ok(()));
    }

    #[test]
    fn the_thread_continues_after_a_command_that_panics() {
        let (_directory, store, runtime) = open();
        let failed: Result<(), _> = runtime.block_on(store.write(|store, _| {
            let _writer = store.writer().unwrap();

            panic!("this panic is a part of the test");
        }));

        assert_eq!(failed, Err(Failure::Panic));
        assert!(
            runtime
                .block_on(store.write(|store, _| store.writer().is_ok()))
                .unwrap()
        );
    }
}

//! The work that the server does by itself, one job at a time.

use std::time::Duration;

use thiserror::Error;
use tokio::time::sleep;
use trasker_operations::{
    Clock, SystemClock,
    artifact_store::{find_unused, remove_unused},
    store::StoreError,
};

use crate::{
    log::{log, with_causes},
    open_store::{Failure, OpenStore},
};

/// Removes unused files now and after each interval. It never ends, so the caller
/// drops it at a stop. A failure does not end it.
pub(crate) async fn run(store: &OpenStore, interval: Duration) {
    loop {
        if let Err(error) = clean_up(store).await {
            log(&format!(
                "the clean-up of unused files is not complete, and the server repeats it \
                 later: {}",
                with_causes(&error)
            ));
        }

        sleep(interval).await;
    }
}

/// Each deletion is one command for the write thread, so other commands can come
/// between them.
async fn clean_up(store: &OpenStore) -> Result<(), CleanUpError> {
    let unused = store
        .read(|store, artifacts| find_unused(store, artifacts, SystemClock.now()))
        .await??;
    let mut first_error = None;
    let mut failures = 0;
    let mut stopped_by = None;

    for file in unused {
        let removed = store
            .write(move |store, artifacts| remove_unused(store, artifacts, &file))
            .await;

        match removed {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                failures += 1;
                first_error.get_or_insert(error);
            }
            Err(failure) => {
                stopped_by = Some(failure);
                break;
            }
        }
    }

    match (first_error, stopped_by) {
        (Some(first), stopped_by) => Err(CleanUpError::Files {
            failures,
            stopped_by,
            first,
        }),
        (None, Some(failure)) => Err(failure.into()),
        (None, None) => Ok(()),
    }
}

#[derive(Debug, Error)]
enum CleanUpError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    WriteThread(#[from] Failure),
    #[error(
        "it cannot remove some files ({failures}){}. The first error",
        .stopped_by.map_or_default(|failure| {
            format!(", and it did not try the others, because {failure}")
        })
    )]
    Files {
        failures: usize,
        /// The write thread refused the next deletion.
        stopped_by: Option<Failure>,
        #[source]
        first: StoreError,
    },
}

#[cfg(test)]
mod tests {
    use std::{
        error::Error as _,
        fs,
        future::poll_fn,
        io::Read,
        path::PathBuf,
        pin::pin,
        sync::{Arc, Mutex, mpsc},
        task::{Context, Poll, Waker},
        time::Instant,
    };

    use tempfile::TempDir;
    use tokio::{
        runtime::{Builder, Runtime},
        time::timeout,
    };
    use trasker_domain::{ActorId, HistoryId, UploadId, collaboration::FileHash};
    use trasker_operations::{
        Identifiers, RandomIdentifiers,
        artifact_store::{ArtifactStore, LocalArtifactStore, StoredFile, Upload, UploadWriter},
        store::sqlite::{SqliteStore, StoreLock},
    };

    use super::*;
    use crate::open_store::QUEUE_LIMIT;

    const LIMIT: Duration = Duration::from_secs(30);

    /// Tells the test about each deletion, and waits for its permission.
    struct SlowRemoval {
        artifacts: LocalArtifactStore,
        started: mpsc::Sender<()>,
        permission: Mutex<mpsc::Receiver<()>>,
    }

    impl ArtifactStore for SlowRemoval {
        fn start_upload(
            &self,
            id: UploadId,
            owner: ActorId,
        ) -> Result<Box<dyn UploadWriter>, StoreError> {
            self.artifacts.start_upload(id, owner)
        }

        fn upload_size(&self, upload: &Upload) -> Result<Option<u64>, StoreError> {
            self.artifacts.upload_size(upload)
        }

        fn keep(&self, upload: &Upload) -> Result<(), StoreError> {
            self.artifacts.keep(upload)
        }

        fn read(&self, file: FileHash) -> Result<Box<dyn Read + Send>, StoreError> {
            self.artifacts.read(file)
        }

        fn list(&self) -> Result<Vec<StoredFile>, StoreError> {
            self.artifacts.list()
        }

        fn remove(&self, file: &StoredFile) -> Result<(), StoreError> {
            self.started.send(()).unwrap();
            // An error means that the test ended.
            self.permission.lock().unwrap().recv().ok();
            self.artifacts.remove(file)
        }
    }

    /// Opens a store with a changed artifact store. It also gives the directory of
    /// the permanent files.
    fn open<A: ArtifactStore + 'static>(
        change: impl FnOnce(LocalArtifactStore) -> A,
    ) -> (TempDir, PathBuf, OpenStore, Runtime) {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("store.sqlite3");
        let artifacts = change(LocalArtifactStore::open(&database).unwrap());
        let lock = StoreLock::acquire(&database).unwrap();
        let store = SqliteStore::create(lock, HistoryId::new(RandomIdentifiers.next())).unwrap();
        let files = directory.path().join("artifacts/files");

        (
            directory,
            files,
            OpenStore::new(store, artifacts).unwrap(),
            Builder::new_multi_thread().enable_time().build().unwrap(),
        )
    }

    fn unused_file(number: u8) -> String {
        FileHash::new([number; 32]).to_string()
    }

    #[test]
    fn a_command_can_come_between_two_deletions() {
        let (started, has_started) = mpsc::channel();
        let (permit, permission) = mpsc::channel();
        let (_directory, files, store, runtime) = open(|artifacts| SlowRemoval {
            artifacts,
            started,
            permission: Mutex::new(permission),
        });
        let store = Arc::new(store);

        for number in 0..3 {
            fs::write(files.join(unused_file(number)), "unused").unwrap();
        }

        let of_clean_up = Arc::clone(&store);
        let clean_up = runtime.spawn(async move { clean_up(&of_clean_up).await });

        has_started.recv_timeout(LIMIT).unwrap();

        let directory = files.clone();
        let mut command =
            Box::pin(store.write(move |_, _| fs::read_dir(directory).unwrap().count()));

        // One poll puts the command in the queue.
        assert!(
            command
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        permit.send(()).unwrap();

        let left = runtime.block_on(async { timeout(LIMIT, command).await });

        assert_eq!(left.unwrap(), Ok(2));

        // The other deletions need no permission now.
        drop(permit);
        runtime.block_on(clean_up).unwrap().unwrap();
        assert_eq!(fs::read_dir(files).unwrap().count(), 0);
    }

    #[test]
    fn a_full_queue_does_not_hide_an_earlier_failure() {
        let (started, has_started) = mpsc::channel();
        let (permit, permission) = mpsc::channel();
        let (_directory, files, store, runtime) = open(|artifacts| SlowRemoval {
            artifacts,
            started,
            permission: Mutex::new(permission),
        });

        // A directory with the name of a file cannot be removed like a file.
        for number in 0..2 {
            fs::create_dir(files.join(unused_file(number))).unwrap();
        }

        // Only the test polls the clean-up, so the queue is full before the
        // second deletion.
        let mut clean_up = Box::pin(clean_up(&store));

        runtime.block_on(poll_fn(|context| {
            assert!(clean_up.as_mut().poll(context).is_pending());

            if has_started.try_recv().is_ok() {
                return Poll::Ready(());
            }

            context.waker().wake_by_ref();
            Poll::Pending
        }));

        let (release, released) = mpsc::channel::<()>();
        let (blocked, is_blocked) = mpsc::channel();
        let mut hold = pin!(store.write(move |_, _| {
            blocked.send(()).unwrap();
            released.recv().ok();
        }));
        let mut context = Context::from_waker(Waker::noop());

        assert!(hold.as_mut().poll(&mut context).is_pending());
        permit.send(()).unwrap();
        is_blocked.recv_timeout(LIMIT).unwrap();

        let mut waiting: Vec<_> = (0..QUEUE_LIMIT)
            .map(|_| Box::pin(store.write(|_, _| ())))
            .collect();

        for command in &mut waiting {
            assert!(command.as_mut().poll(&mut context).is_pending());
        }

        let error = runtime.block_on(clean_up).unwrap_err();
        let message = with_causes(&error);

        drop(release);
        assert!(message.contains("some files (1)"), "{message}");
        assert!(message.contains("too many commands wait"), "{message}");
        assert!(error.source().is_some());
    }

    #[test]
    fn the_clean_up_repeats_also_after_a_failure() {
        let (_directory, files, store, runtime) = open(|artifacts| artifacts);
        let store = Arc::new(store);
        let of_maintenance = Arc::clone(&store);
        // A directory with the name of a file cannot be removed like a file.
        let fault = files.join(unused_file(0));

        fs::create_dir(&fault).unwrap();

        let maintenance =
            runtime.spawn(async move { run(&of_maintenance, Duration::from_millis(1)).await });

        for number in 1..4 {
            let file = files.join(unused_file(number));
            let start = Instant::now();

            fs::write(&file, "unused").unwrap();

            while file.exists() {
                assert!(start.elapsed() < LIMIT, "{} stays", file.display());
                std::thread::yield_now();
            }
        }

        assert!(fault.exists());
        maintenance.abort();
    }
}

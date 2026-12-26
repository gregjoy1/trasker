use std::{
    fs::{File, OpenOptions, TryLockError},
    io,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::store::StoreError;

/// The right to use one store. Only one process at a time has it, and the
/// operating system takes it back when that process ends.
///
/// The lock operates until its last clone goes. The server keeps a clone until
/// it has removed its socket file.
#[derive(Clone, Debug)]
pub struct StoreLock {
    store: PathBuf,
    _file: Arc<LockedFile>,
}

#[derive(Debug)]
struct LockedFile(File);

impl Drop for LockedFile {
    fn drop(&mut self) {
        // To close the file is not sufficient. A child process that starts at
        // this moment has a copy of it for a short time. If this fails, the end
        // of the process releases the lock.
        self.0.unlock().ok();
    }
}

impl StoreLock {
    /// Gets the lock of a store, which does not need to exist yet. It does not
    /// wait.
    ///
    /// # Errors
    ///
    /// Fails with [`StoreError::InUse`] if a different owner has the lock.
    pub fn acquire(store: &Path) -> Result<Self, StoreError> {
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(lock_path(store))
            .map_err(failed)?;

        file.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => StoreError::InUse,
            TryLockError::Error(error) => failed(error),
        })?;

        Ok(Self {
            store: store.to_owned(),
            _file: Arc::new(LockedFile(file)),
        })
    }

    /// Says if a server or an offline command uses the store.
    ///
    /// # Errors
    ///
    /// Fails if the lock file cannot be read.
    pub fn is_held(store: &Path) -> Result<bool, StoreError> {
        let file = match File::open(lock_path(store)) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(failed(error)),
        };

        match file.try_lock_shared() {
            Ok(()) => Ok(false),
            Err(TryLockError::WouldBlock) => Ok(true),
            Err(TryLockError::Error(error)) => Err(failed(error)),
        }
    }

    pub(super) fn store(&self) -> &Path {
        &self.store
    }
}

/// A separate file, because `SQLite` has its own locks on the database file.
/// No one deletes it: two processes could then lock two different files.
fn lock_path(store: &Path) -> PathBuf {
    store.with_extension("lock")
}

fn failed(error: io::Error) -> StoreError {
    StoreError::Failed(error.into())
}

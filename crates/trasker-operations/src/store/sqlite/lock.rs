use std::{
    ffi::OsStr,
    fs::{File, OpenOptions, TryLockError},
    io::{self, Read, Write},
    os::unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    process,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use crate::store::StoreError;

/// How long an owner waits for the checks of other processes. Each check takes
/// much less than a millisecond.
const CHECK_LIMIT: Duration = Duration::from_secs(1);

/// The right to use one store. Only one process at a time has it, and the
/// operating system takes it back when that process ends.
///
/// The lock operates until its last clone goes. The server keeps a clone until
/// it has removed its socket file.
#[derive(Clone, Debug)]
pub struct StoreLock {
    store: PathBuf,
    file: Arc<LockedFile>,
}

/// What the owner of a store wrote about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreOwner {
    /// The number of its process.
    pub process: u32,
    /// The socket on which it listens. Only a server has one.
    pub socket: Option<PathBuf>,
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
    /// wait for a different owner.
    ///
    /// # Errors
    ///
    /// Fails with [`StoreError::InUse`] if a different owner has the lock.
    pub fn acquire(store: &Path) -> Result<Self, StoreError> {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(lock_path(store))
            .map_err(failed)?;

        lock(&file, CHECK_LIMIT)?;

        // Only the owner writes, and the number is valid only during its lock.
        file.set_len(0)
            .and_then(|()| writeln!(file, "{}", process::id()))
            .map_err(failed)?;

        Ok(Self {
            store: store.to_owned(),
            file: Arc::new(LockedFile(file)),
        })
    }

    /// Says if a server or an offline command uses the store.
    ///
    /// # Errors
    ///
    /// Fails if the lock file cannot be read.
    pub fn is_held(store: &Path) -> Result<bool, StoreError> {
        Ok(open_held(store)?.is_some())
    }

    /// Writes the socket of a server next to its process number. Call it one
    /// time, when the server listens.
    ///
    /// # Errors
    ///
    /// Fails if the lock file cannot be written.
    pub fn set_socket(&self, socket: &Path) -> Result<(), StoreError> {
        let mut line = socket.as_os_str().as_bytes().to_vec();

        line.push(b'\n');

        (&self.file.0).write_all(&line).map_err(failed)
    }

    /// Gives the process that uses the store. There is none if no process uses
    /// it, or if the owner did not write its number yet.
    ///
    /// An owner that ended without its last steps leaves its number, and the
    /// next owner replaces it immediately after it gets the lock. So compare the
    /// number with a different source before you send a signal.
    ///
    /// # Errors
    ///
    /// Fails if the lock file cannot be read.
    pub fn owner(store: &Path) -> Result<Option<StoreOwner>, StoreError> {
        let Some(mut file) = open_held(store)? else {
            return Ok(None);
        };
        let mut contents = Vec::new();

        file.read_to_end(&mut contents).map_err(failed)?;

        Ok(owner_in(&contents))
    }

    /// The file of the store.
    #[must_use]
    pub fn store(&self) -> &Path {
        &self.store
    }
}

/// Reads the number of the process, and the socket on the next line.
fn owner_in(contents: &[u8]) -> Option<StoreOwner> {
    let line = contents.iter().position(|byte| *byte == b'\n')?;
    let (number, socket) = contents.split_at(line);

    Some(StoreOwner {
        process: str::from_utf8(number).ok()?.parse().ok()?,
        socket: socket[1..]
            .strip_suffix(b"\n")
            .map(|path| PathBuf::from(OsStr::from_bytes(path))),
    })
}

/// Gets the lock, although a check can have a shared lock for a moment.
fn lock(file: &File, limit: Duration) -> Result<(), StoreError> {
    let start = Instant::now();

    loop {
        match file.try_lock() {
            Ok(()) => return Ok(()),
            Err(TryLockError::Error(error)) => return Err(failed(error)),
            Err(TryLockError::WouldBlock) => {}
        }

        if has_owner(file)? || start.elapsed() > limit {
            return Err(StoreError::InUse);
        }

        thread::sleep(Duration::from_millis(1));
    }
}

/// Opens the lock file of a store that has an owner.
fn open_held(store: &Path) -> Result<Option<File>, StoreError> {
    let file = match File::open(lock_path(store)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(failed(error)),
    };

    Ok(has_owner(&file)?.then_some(file))
}

/// An owner has an exclusive lock, and a check has a shared one. So a shared
/// lock is possible only if there is no owner.
fn has_owner(file: &File) -> Result<bool, StoreError> {
    match file.try_lock_shared() {
        Ok(()) => {
            file.unlock().map_err(failed)?;

            Ok(false)
        }
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(error)) => Err(failed(error)),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Gives two handles for one file, as two processes have them.
    fn two_handles() -> (File, File) {
        let file = tempfile::NamedTempFile::new().unwrap();

        (file.reopen().unwrap(), file.reopen().unwrap())
    }

    #[test]
    fn a_check_of_the_lock_does_not_refuse_an_owner() {
        let (owner, check) = two_handles();

        // `has_owner` has this shared lock for a moment.
        check.lock_shared().unwrap();

        thread::scope(|scope| {
            let waiting = scope.spawn(|| lock(&owner, Duration::from_secs(60)));

            check.unlock().unwrap();

            waiting.join().unwrap().unwrap();
        });
    }

    #[test]
    fn the_wait_for_a_check_has_a_limit() {
        let (owner, check) = two_handles();

        let limit = Duration::from_millis(5);
        let start = Instant::now();

        check.lock_shared().unwrap();

        assert!(matches!(lock(&owner, limit), Err(StoreError::InUse)));
        assert!(start.elapsed() >= limit);
    }
}

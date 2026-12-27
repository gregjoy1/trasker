//! The `SQLite` driver.

mod connection;
mod events;
mod load;
mod lock;
mod save;
mod schema;
mod search;
mod tasks;

pub use lock::{StoreLock, StoreOwner};

use std::{
    fs::OpenOptions,
    os::unix::fs::OpenOptionsExt,
    path::Path,
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use rusqlite::Connection;
use trasker_domain::HistoryId;

use super::{Changes, Committed, Prepared, Reader, Store, StoreError, Writer};

const READ_CONNECTIONS: usize = 8;

/// How long a connection waits for a different process, such as `sqlite3`.
const BUSY_LIMIT: Duration = Duration::from_secs(5);

/// A store in one `SQLite` file.
#[derive(Debug)]
pub struct SqliteStore {
    // The last connection that closes empties the WAL file, and a connection
    // that only reads cannot do that. Rust drops the fields in this order.
    readers: ReadConnections,
    writer: Mutex<Connection>,
    // Last, so the files are closed when the lock goes.
    _lock: StoreLock,
}

impl SqliteStore {
    /// Makes an empty store. `history` names its event log.
    ///
    /// # Errors
    ///
    /// Refuses a file that exists.
    pub fn create(lock: StoreLock, history: HistoryId) -> Result<Self, StoreError> {
        let path = lock.store();

        // SQLite cannot refuse a file that exists, so make it here first.
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .map_err(|error| StoreError::Failed(error.into()))?;

        let mut writer = connection::open_for_writes(path, BUSY_LIMIT)?;

        connection::configure_for_writes(&writer)?;
        schema::create(&mut writer, history)?;

        Self::with_writer(lock, writer)
    }

    /// Opens a store that exists.
    ///
    /// # Errors
    ///
    /// Refuses a file that is not a store, and a store of a newer program. It
    /// then changes nothing in the file.
    pub fn open(lock: StoreLock) -> Result<Self, StoreError> {
        let writer = connection::open_for_writes(lock.store(), BUSY_LIMIT)?;

        schema::check(&writer)?;
        connection::configure_for_writes(&writer)?;

        Self::with_writer(lock, writer)
    }

    fn with_writer(lock: StoreLock, writer: Connection) -> Result<Self, StoreError> {
        Ok(Self {
            readers: ReadConnections::open(lock.store(), BUSY_LIMIT)?,
            writer: Mutex::new(writer),
            _lock: lock,
        })
    }
}

impl Store for SqliteStore {
    fn reader(&self) -> Result<Box<dyn Reader + '_>, StoreError> {
        Ok(Box::new(SqliteReader::begin(self.readers.take())?))
    }

    fn writer(&self) -> Result<Box<dyn Writer + '_>, StoreError> {
        Ok(Box::new(SqliteWriter::begin(lock(&self.writer))?))
    }
}

/// A command that panics poisons the lock. Its transaction is gone, because the
/// `Writer` ends it before it releases the lock. Thus the next command is safe.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug)]
struct ReadConnections {
    connections: Vec<Mutex<Connection>>,
    free: Mutex<Vec<usize>>,
    returned: Condvar,
}

impl ReadConnections {
    fn open(path: &Path, busy_limit: Duration) -> Result<Self, StoreError> {
        let connections = (0..READ_CONNECTIONS)
            .map(|_| connection::open_for_reads(path, busy_limit).map(Mutex::new))
            .collect::<Result<_, _>>()?;

        Ok(Self {
            connections,
            free: Mutex::new((0..READ_CONNECTIONS).collect()),
            returned: Condvar::new(),
        })
    }

    /// Waits until a connection is free.
    fn take(&self) -> ReadConnection<'_> {
        let mut free = lock(&self.free);

        loop {
            if let Some(index) = free.pop() {
                return ReadConnection {
                    connection: lock(&self.connections[index]),
                    index,
                    pool: self,
                };
            }

            free = self
                .returned
                .wait(free)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

struct ReadConnection<'store> {
    connection: MutexGuard<'store, Connection>,
    index: usize,
    pool: &'store ReadConnections,
}

impl Drop for ReadConnection<'_> {
    fn drop(&mut self) {
        end_transaction(&self.connection);
        lock(&self.pool.free).push(self.index);
        self.pool.returned.notify_one();
    }
}

struct SqliteReader<'store>(ReadConnection<'store>);

impl<'store> SqliteReader<'store> {
    fn begin(connection: ReadConnection<'store>) -> Result<Self, StoreError> {
        // `BEGIN` alone does not fix the state: the first read does.
        connection
            .connection
            .execute_batch("BEGIN; SELECT history_id FROM store;")?;

        Ok(Self(connection))
    }
}

struct SqliteWriter<'store>(MutexGuard<'store, Connection>);

impl<'store> SqliteWriter<'store> {
    fn begin(connection: MutexGuard<'store, Connection>) -> Result<Self, StoreError> {
        // `IMMEDIATE` gets the write lock before the first read, so all checks
        // of the command are in the transaction (R9).
        connection.execute_batch("BEGIN IMMEDIATE")?;

        Ok(Self(connection))
    }
}

impl Drop for SqliteWriter<'_> {
    fn drop(&mut self) {
        end_transaction(&self.0);
    }
}

impl Writer for SqliteWriter<'_> {
    fn prepare<'a>(self: Box<Self>, changes: Changes) -> Result<Box<dyn Prepared + 'a>, StoreError>
    where
        Self: 'a,
    {
        save::all(&self.0, &changes)?;

        Ok(self)
    }
}

impl Prepared for SqliteWriter<'_> {
    fn commit(self: Box<Self>) -> Result<Committed, StoreError> {
        let last_event = self.position()?.event;

        self.0.execute_batch("COMMIT")?;

        Ok(Committed { last_event })
    }
}

fn end_transaction(connection: &Connection) {
    if connection.is_autocommit() {
        return;
    }

    // If this fails, the transaction stays open and unsaved. The next `BEGIN`
    // on the connection then fails, so the fault does not stay hidden.
    connection.execute_batch("ROLLBACK").ok();
}

/// Gives the queries in `load` to both the reader and the writer.
trait HasConnection {
    fn connection(&self) -> &Connection;
}

impl HasConnection for SqliteReader<'_> {
    fn connection(&self) -> &Connection {
        &self.0.connection
    }
}

impl HasConnection for SqliteWriter<'_> {
    fn connection(&self) -> &Connection {
        &self.0
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Failed(error.into())
    }
}

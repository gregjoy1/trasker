use std::{path::Path, time::Duration};

use rusqlite::{Connection, OpenFlags};

use crate::store::StoreError;

pub(super) fn open_for_writes(path: &Path, busy_limit: Duration) -> Result<Connection, StoreError> {
    open(path, OpenFlags::SQLITE_OPEN_READ_WRITE, busy_limit)
}

pub(super) fn open_for_reads(path: &Path, busy_limit: Duration) -> Result<Connection, StoreError> {
    open(path, OpenFlags::SQLITE_OPEN_READ_ONLY, busy_limit)
}

/// The rules are in `docs/design/storage.md`, "SQLite rules".
pub(super) fn configure_for_writes(connection: &Connection) -> Result<(), StoreError> {
    let mode: String =
        connection.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;

    if mode != "wal" {
        return Err(StoreError::Failed(
            format!("SQLite cannot use WAL mode here, only {mode}: use a local disk").into(),
        ));
    }

    connection.pragma_update(None, "synchronous", "FULL")?;
    // Only macOS reads this one. Its usual sync does not empty the disk cache.
    connection.pragma_update(None, "fullfsync", true)?;
    connection.pragma_update(None, "foreign_keys", true)?;

    Ok(())
}

/// `busy_limit` is how long the connection waits for a different process, such as
/// `sqlite3`.
fn open(path: &Path, access: OpenFlags, busy_limit: Duration) -> Result<Connection, StoreError> {
    let connection = Connection::open_with_flags(path, access | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;

    connection.busy_timeout(busy_limit)?;

    Ok(connection)
}

#[cfg(test)]
mod tests {
    use trasker_domain::HistoryId;
    use uuid::Uuid;

    use super::super::{SqliteStore, StoreLock, lock};

    #[test]
    fn the_write_connection_has_the_necessary_settings() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("store.sqlite3");

        let lock_store = || StoreLock::acquire(&path).unwrap();

        drop(SqliteStore::create(lock_store(), HistoryId::new(Uuid::now_v7())).unwrap());

        // Most settings belong to the connection and not to the file, so check
        // a store that was opened again.
        let store = SqliteStore::open(lock_store()).unwrap();
        let connection = lock(&store.writer);
        let setting = |name: &str| -> String {
            connection
                .query_row(
                    &format!("SELECT CAST({name} AS TEXT) FROM pragma_{name}"),
                    [],
                    |row| row.get(0),
                )
                .unwrap()
        };

        assert_eq!(setting("journal_mode"), "wal");
        assert_eq!(setting("synchronous"), "2", "2 is FULL");
        assert_eq!(setting("fullfsync"), "1");
        assert_eq!(setting("foreign_keys"), "1");
    }

    #[test]
    fn sqlite_has_the_correction_for_wal_mode() {
        assert!(rusqlite::version_number() >= 3_051_003);
    }
}

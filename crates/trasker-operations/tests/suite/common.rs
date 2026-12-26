//! A small workspace for the tests, with a fixed clock and fixed identifiers.

use std::{
    cell::Cell,
    path::{Path, PathBuf},
};

use tempfile::TempDir;
use trasker_domain::{
    HistoryId, Timestamp,
    access::{Handle, WorkspaceName},
};
use trasker_operations::{
    Clock, Identifiers,
    access::{Initialized, initialize},
    store::sqlite::{SqliteStore, StoreLock},
};
use uuid::Uuid;

pub(crate) const NOW: Timestamp = Timestamp::from_unix_millis(1_800_000_000_000);

pub(crate) struct FixedClock(pub(crate) Timestamp);

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

/// Counts up, so the order of the identifiers is the order of creation.
pub(crate) struct FixedIdentifiers(Cell<u128>);

impl FixedIdentifiers {
    pub(crate) fn starting_at(first: u128) -> Self {
        Self(Cell::new(first))
    }
}

impl Identifiers for FixedIdentifiers {
    fn next(&self) -> Uuid {
        let next = self.0.get();

        self.0.set(next + 1);

        Uuid::from_u128(next)
    }
}

/// A store in a directory that goes when the test ends.
pub(crate) struct TestStore {
    pub(crate) store: SqliteStore,
    pub(crate) directory: TempDir,
}

pub(crate) fn path(directory: &TempDir) -> PathBuf {
    directory.path().join("store.sqlite3")
}

pub(crate) fn lock(store: &Path) -> StoreLock {
    StoreLock::acquire(store).unwrap()
}

pub(crate) fn empty() -> TestStore {
    let directory = tempfile::tempdir().unwrap();
    let history = HistoryId::new(Uuid::from_u128(1));
    let store = SqliteStore::create(lock(&path(&directory)), history).unwrap();

    TestStore { store, directory }
}

pub(crate) fn open(directory: &TempDir) -> SqliteStore {
    SqliteStore::open(lock(&path(directory))).unwrap()
}

/// Makes the workspace `personal` with the human `greg`.
pub(crate) fn initialize_store(store: &SqliteStore) -> Initialized {
    initialize(
        store,
        &FixedClock(NOW),
        &FixedIdentifiers::starting_at(100),
        WorkspaceName::new("personal").unwrap(),
        Handle::new("greg").unwrap(),
    )
    .unwrap()
}

pub(crate) fn initialized() -> TestStore {
    let test = empty();

    initialize_store(&test.store);

    test
}

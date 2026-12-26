//! A small workspace for the tests, with a fixed clock and fixed identifiers.

use std::{
    cell::Cell,
    path::{Path, PathBuf},
};

use rusqlite::Connection;
use serde_json::Value;
use tempfile::TempDir;
use trasker_domain::{
    ActorId, GrantId, HistoryId, LaneId, Name, Timestamp,
    access::{Grant, Handle, Level, Scope, WorkspaceName},
    events::{Cause, Event, EventNumber},
    flow::LaneKey,
};
use trasker_operations::{
    Clock, Context, Credentials, Identifiers,
    access::{Initialized, Secret, initialize},
    fields::{Fields, FromFields, Mistakes},
    flow::{CreateLane, create_lane},
    store::{
        Change, Changes, Store,
        sqlite::{SqliteStore, StoreLock},
    },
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

/// An initialized store with everything that an operation needs.
pub(crate) struct TestWorkspace {
    pub(crate) test: TestStore,
    secrets: Initialized,
    clock: FixedClock,
    ids: FixedIdentifiers,
}

impl TestWorkspace {
    pub(crate) fn new() -> Self {
        let test = empty();
        let secrets = initialize_store(&test.store);

        Self {
            test,
            secrets,
            clock: FixedClock(NOW),
            ids: FixedIdentifiers::starting_at(1_000),
        }
    }

    pub(crate) fn context(&self) -> Context<'_> {
        Context {
            store: &self.test.store,
            clock: &self.clock,
            ids: &self.ids,
        }
    }

    /// The workspace admin `greg`.
    pub(crate) fn human(&self) -> Credentials {
        credentials(&self.secrets.human)
    }

    /// The actor `agent`, which has no grants yet.
    pub(crate) fn agent(&self) -> Credentials {
        credentials(&self.secrets.agent)
    }

    /// Makes a lane, and gives the scope of its grants.
    pub(crate) fn add_lane(&self, key: &str) -> Scope {
        let request = CreateLane {
            key: LaneKey::new(key).unwrap(),
            name: Name::new("A lane").unwrap(),
            description: None,
            local_agent_works: false,
        };
        let created = create_lane(self.context(), &self.human(), request);

        Scope::Lane(LaneId::new(created.result.unwrap().id))
    }

    /// The scope of the grants of a lane that exists.
    pub(crate) fn lane_scope(&self, key: &str) -> Scope {
        let reader = self.test.store.reader().unwrap();
        let lane = reader.lane_by_key(&LaneKey::new(key).unwrap());

        Scope::Lane(lane.unwrap().unwrap().id())
    }

    /// Moves the clock.
    pub(crate) fn set_time(&mut self, now: Timestamp) {
        self.clock = FixedClock(now);
    }

    pub(crate) fn give_agent(&self, level: Level, scope: Scope) {
        let reader = self.test.store.reader().unwrap();
        let agent = reader.actor_by_handle(&Handle::first_agent()).unwrap();

        self.give(agent.unwrap().id(), level, scope);
    }

    pub(crate) fn give(&self, actor: ActorId, level: Level, scope: Scope) {
        let writer = self.test.store.writer().unwrap();
        let system = writer.actor_by_handle(&Handle::system()).unwrap().unwrap();
        let grant = Grant::give(GrantId::new(self.ids.next()), actor, level, scope);
        let mut changes = Changes::new(Cause::system(system.id()), NOW);

        changes.add(&self.ids, Change::Grant(grant));
        writer.prepare(changes).unwrap().commit().unwrap();
    }
}

fn credentials(secret: &Secret) -> Credentials {
    Credentials {
        request: None,
        token: secret.hash(),
        session: Some(Name::new("worker 1").unwrap()),
    }
}

pub(crate) fn all_events(workspace: &TestWorkspace) -> Vec<Event> {
    let reader = workspace.test.store.reader().unwrap();

    reader.events_after(EventNumber::START, 1_000).unwrap()
}

/// Reads the checked form of a request from its JSON.
pub(crate) fn read<T: FromFields>(request: &Value) -> Result<T, Mistakes> {
    Fields::new(request.as_object().unwrap().clone()).read()
}

/// Runs a change that no operation can make yet.
pub(crate) fn change_store(workspace: &TestWorkspace, sql: &str) {
    Connection::open(path(&workspace.test.directory))
        .unwrap()
        .execute_batch(sql)
        .unwrap();
}

/// The changes in the first event of a type.
pub(crate) fn stored_changes(workspace: &TestWorkspace, event_type: &str) -> String {
    Connection::open(path(&workspace.test.directory))
        .unwrap()
        .query_row(
            "SELECT changes FROM events WHERE type = ?1 ORDER BY number LIMIT 1",
            [event_type],
            |row| row.get(0),
        )
        .unwrap()
}

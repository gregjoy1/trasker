//! A small workspace for the tests, with a fixed clock and fixed identifiers.

use std::{
    fmt::Debug,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU32, Ordering},
    },
};

use rusqlite::Connection;
use serde_json::{Value, json};
use tempfile::TempDir;
use trasker_domain::{
    ActorId, HistoryId, LaneId, Name, Timestamp,
    access::{Handle, Level, Scope, WorkspaceName},
    events::{Event, EventNumber},
    flow::LaneKey,
    work::TaskKey,
};
use trasker_operations::{
    Answer, Clock, Context, Identifiers, Reference, Sender,
    access::{
        GiveGrant, Initialized, RevokeGrant, ScopeReference, SecretHash, create_actor,
        create_token, deactivate_actor, give_grant, initialize, reactivate_actor, revoke_grant,
        revoke_token,
    },
    artifact_store::LocalArtifactStore,
    fields::{Fields, FromFields, Mistakes, ResponseTo},
    flow::{CreateLane, create_lane},
    store::{
        Store,
        sqlite::{SqliteStore, StoreLock},
    },
    work::{move_task_lane, show_task},
};
use trasker_protocol::{self as protocol, Call, CreatedToken, ErrorBody, Task, TaskOrKey, Token};
use uuid::Uuid;

pub(crate) const NOW: Timestamp = Timestamp::from_unix_millis(1_800_000_000_000);

pub(crate) struct FixedClock(pub(crate) Timestamp);

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

/// Counts up, so the order of the identifiers is the order of creation.
pub(crate) struct FixedIdentifiers(Mutex<u128>);

impl FixedIdentifiers {
    pub(crate) fn starting_at(first: u128) -> Self {
        Self(Mutex::new(first))
    }
}

impl Identifiers for FixedIdentifiers {
    fn next(&self) -> Uuid {
        let mut next = self.0.lock().unwrap();
        let id = Uuid::from_u128(*next);

        *next += 1;

        id
    }
}

/// A store in a directory that goes when the test ends.
pub(crate) struct TestStore {
    pub(crate) store: SqliteStore,
    pub(crate) artifacts: LocalArtifactStore,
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

    TestStore {
        store,
        artifacts: artifacts(&directory),
        directory,
    }
}

/// The contents of the database files.
pub(crate) fn database_files(directory: &TempDir) -> Vec<Vec<u8>> {
    std::fs::read_dir(directory.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
        .map(|path| std::fs::read(path).unwrap())
        .collect()
}

pub(crate) fn artifacts(directory: &TempDir) -> LocalArtifactStore {
    LocalArtifactStore::open(&path(directory)).unwrap()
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
            artifacts: &self.test.artifacts,
        }
    }

    /// The workspace admin `greg`.
    pub(crate) fn human(&self) -> Sender {
        sender(self.secrets.human.hash())
    }

    /// The actor `agent`, which has no grants yet.
    pub(crate) fn agent(&self) -> Sender {
        sender(self.secrets.agent.hash())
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

    /// The scope of the grants of a project that exists.
    pub(crate) fn project_scope(&self, name: &str) -> Scope {
        let reader = self.test.store.reader().unwrap();
        let projects = reader.projects().unwrap();
        let project = projects
            .iter()
            .find(|project| project.name().as_str() == name);

        Scope::Project(project.unwrap().id())
    }

    /// Moves the clock.
    pub(crate) fn set_time(&mut self, now: Timestamp) {
        self.clock = FixedClock(now);
    }

    pub(crate) fn give_agent(&self, level: Level, scope: Scope) {
        self.give(self.actor(&Handle::first_agent()), level, scope);
    }

    /// Makes an actor with `actor create`, and a token for it. `values` can have
    /// the other fields of the request.
    pub(crate) fn add_actor(&self, handle: &str, kind: &str, values: &Value) -> (ActorId, Sender) {
        let mut request = json!({"handle": handle, "kind": kind});

        for (field, value) in values.as_object().unwrap() {
            request[field] = value.clone();
        }

        let created = create_actor(self.context(), &self.human(), read(&request).unwrap());
        let actor = ActorId::new(created.result.unwrap().id);

        (actor, self.add_token(handle, &json!({})).1)
    }

    /// Makes a token with `token create`. `values` can have the other fields of the
    /// request.
    pub(crate) fn add_token(&self, actor: &str, values: &Value) -> (Token, Sender) {
        let mut request = json!({"actor": actor});

        for (field, value) in values.as_object().unwrap() {
            request[field] = value.clone();
        }

        let created = create_token(self.context(), &self.human(), read(&request).unwrap());
        let CreatedToken { token, secret } = created.result.unwrap();

        (token, sender(SecretHash::of(secret.expose())))
    }

    /// Stops a token with `token revoke`, as the human.
    pub(crate) fn revoke_token(&self, token: &str) {
        let request = read(&json!({"token": token})).unwrap();

        revoke_token(self.context(), &self.human(), request)
            .result
            .unwrap();
    }

    /// Deactivates an actor with `actor deactivate`, as the human.
    pub(crate) fn deactivate(&self, actor: &str) {
        let request = read(&json!({"actor": actor})).unwrap();

        deactivate_actor(self.context(), &self.human(), request)
            .result
            .unwrap();
    }

    /// Reactivates an actor with `actor reactivate`, as the human.
    pub(crate) fn reactivate(&self, actor: &str) {
        let request = read(&json!({"actor": actor})).unwrap();

        reactivate_actor(self.context(), &self.human(), request)
            .result
            .unwrap();
    }

    /// Moves a task to a different lane with `task move-lane`, as the human.
    pub(crate) fn move_task(&self, task: &str, lane: &str) {
        let reader = self.test.store.reader().unwrap();
        let saved = reader.task_by_key(&TaskKey::parse(task).unwrap());
        let version = saved.unwrap().unwrap().version.get();
        let request = json!({"task": task, "version": version, "lane": lane});

        drop(reader);
        move_task_lane(self.context(), &self.human(), read(&request).unwrap())
            .result
            .unwrap();
    }

    pub(crate) fn give(&self, actor: ActorId, level: Level, scope: Scope) {
        let request = GiveGrant {
            actor: Reference::Id(actor),
            level,
            scope: match scope {
                Scope::Workspace => ScopeReference::Workspace,
                Scope::Lane(lane) => ScopeReference::Lane(Reference::Id(lane)),
                Scope::Project(project) => ScopeReference::Project(Reference::Id(project)),
            },
        };

        give_grant(self.context(), &self.human(), request)
            .result
            .unwrap();
    }

    /// Revokes all grants of the actor `agent`.
    pub(crate) fn revoke_all_of_agent(&self) {
        let reader = self.test.store.reader().unwrap();
        let grants = reader.grants(self.actor(&Handle::first_agent())).unwrap();

        drop(reader);

        for grant in grants {
            let request = RevokeGrant { grant: grant.id() };

            revoke_grant(self.context(), &self.human(), request)
                .result
                .unwrap();
        }
    }

    pub(crate) fn actor(&self, handle: &Handle) -> ActorId {
        let reader = self.test.store.reader().unwrap();

        reader.actor_by_handle(handle).unwrap().unwrap().id()
    }
}

fn sender(token: SecretHash) -> Sender {
    Sender {
        request: None,
        token,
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

/// A function that does one operation.
pub(crate) type Steps<Q> = fn(Context<'_>, &Sender, Q) -> Answer<ResponseTo<Q>>;

/// Does an operation, and gives its error as a caller gets it.
pub(crate) fn run<Q: FromFields>(
    workspace: &TestWorkspace,
    sender: &Sender,
    steps: Steps<Q>,
    request: &Value,
) -> Result<ResponseTo<Q>, ErrorBody> {
    steps(workspace.context(), sender, read(request).unwrap())
        .result
        .map_err(|error| error.body())
}

/// Does an operation as [`run`] does. The replay then knows which events belong
/// to one command.
pub(crate) fn run_with_request_id<Q: FromFields>(
    workspace: &TestWorkspace,
    sender: &Sender,
    steps: Steps<Q>,
    request: &Value,
) -> Result<ResponseTo<Q>, ErrorBody> {
    static SENT: AtomicU32 = AtomicU32::new(0);

    let number = SENT.fetch_add(1, Ordering::Relaxed);
    let mut request = request.as_object().unwrap().clone();

    request.insert("request_id".to_owned(), format!("command {number}").into());

    let mut fields = Fields::new(request);
    let sender = Sender::of_command(sender.token, Q::Call::OPERATION, &mut fields);

    steps(workspace.context(), &sender, fields.read().unwrap())
        .result
        .map_err(|error| error.body())
}

/// Does an operation as the human, which must succeed.
pub(crate) fn human<Q: FromFields>(
    workspace: &TestWorkspace,
    steps: Steps<Q>,
    request: &Value,
) -> ResponseTo<Q> {
    run(workspace, &workspace.human(), steps, request).unwrap()
}

/// Gives the error of an operation, which must have this code.
pub(crate) fn refused<T: Debug>(result: Result<T, ErrorBody>, code: &str) -> ErrorBody {
    let error = result.unwrap_err();

    assert_eq!(error.code, code, "{error:?}");

    error
}

/// The task in the reply to a caller that can read it.
pub(crate) fn full(reply: TaskOrKey) -> Task {
    match reply {
        TaskOrKey::Task(task) => *task,
        TaskOrKey::Key { key } => unreachable!("the caller can read {key}"),
    }
}

/// The same for the answer to a command that must succeed.
pub(crate) fn full_answer(answer: Answer<TaskOrKey>) -> Task {
    full(answer.result.unwrap())
}

/// Adds the task to a request, and the version that it has now.
pub(crate) fn with_version(workspace: &TestWorkspace, task: &str, mut request: Value) -> Value {
    let shown = human(workspace, show_task, &json!({"task": task}));

    request["task"] = task.into();
    request["version"] = shown.version.into();

    request
}

/// The types of events in the form of the API.
pub(crate) fn types(events: &[protocol::Event]) -> Vec<&str> {
    events
        .iter()
        .map(|event| event.event_type.as_str())
        .collect()
}

/// Runs a change that no operation can make, such as a failure or an exact time,
/// or one that would need hundreds of commands. For each other change, use its
/// operation.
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

/// Compares the search index with the texts of all objects.
pub(crate) fn assert_search_is_complete(database: &Connection) {
    let missing: i64 = database
        .query_row(
            "SELECT count(*) FROM (SELECT id FROM tasks UNION ALL SELECT id FROM comments
                 UNION ALL SELECT id FROM projects UNION ALL SELECT id FROM artifacts)
             WHERE id NOT IN (SELECT object_id FROM search_entries)",
            [],
            |row| row.get(0),
        )
        .unwrap();

    assert_eq!(missing, 0);

    // With `rank` = 1, it also compares the index with the texts outside it.
    database
        .execute(
            "INSERT INTO search (search, rank) VALUES ('integrity-check', 1)",
            [],
        )
        .unwrap();
}

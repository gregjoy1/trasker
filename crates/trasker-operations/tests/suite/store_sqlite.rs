//! The behaviour that only the `SQLite` driver has.

use std::{collections::BTreeMap, path::Path, process};

use crate::{
    common::{
        FixedClock, FixedIdentifiers, NOW, TestWorkspace, all_events, assert_search_is_complete,
        change_store, empty, initialized, lock, open, path, read, stored_changes,
    },
    send::send,
};
use rusqlite::Connection;
use serde_json::json;
use trasker_domain::{
    HistoryId, LabelId, LongText, Name,
    access::{Handle, Origin, Scope, WorkspaceName},
    events::{Cause, EventNumber},
    flow::LaneKey,
    work::{ExternalRef, Label, MetadataKey, MetadataValue, NewLabel, Title},
};
use trasker_operations::{
    OperationError, Reference,
    access::{InitializeError, initialize},
    flow::{CreateLane, create_lane},
    store::{
        Change, Changes, Store, StoreError,
        sqlite::{SqliteStore, StoreLock, StoreOwner},
    },
    work::{CreateTask, SetTaskMetadata, create_task, set_task_metadata},
};
use trasker_protocol::{Operation, TaskOrKey};
use uuid::Uuid;

#[test]
fn the_store_and_each_event_have_a_format_version() {
    let test = initialized();
    let database = Connection::open(path(&test.directory)).unwrap();
    let store_format: i64 = database
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    let event_formats: (i64, i64) = database
        .query_row(
            "SELECT min(format_version), max(format_version) FROM events",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();

    assert_eq!(store_format, 1);
    assert_eq!(event_formats, (1, 1));
}

/// Programs outside this one can read the events, and old events never change.
/// If this test fails, the event format needs a new version.
#[test]
fn the_stored_form_of_an_event_does_not_change() {
    let workspace = TestWorkspace::new();
    let created = create_lane(
        workspace.context(),
        &workspace.human(),
        CreateLane {
            key: LaneKey::new("SHOP").unwrap(),
            name: Name::new("Shop").unwrap(),
            description: None,
            local_agent_works: false,
        },
    );

    assert!(created.result.is_ok());

    let stored = |event_type| stored_changes(&workspace, event_type);

    assert_eq!(
        stored("workspace.initialized"),
        r#"{"name":{"old":null,"new":"personal"}}"#
    );
    assert_eq!(
        stored("actor.created"),
        concat!(
            r#"{"handle":{"old":null,"new":"system"},"#,
            r#""display_name":{"old":null,"new":"system"},"#,
            r#""kind":{"old":null,"new":"system"},"#,
            r#""origin":{"old":null,"new":"internal"},"#,
            r#""state":{"old":null,"new":"active"}}"#
        )
    );
    assert_eq!(
        stored("grant.given"),
        concat!(
            r#"{"actor":{"old":null,"new":"00000000-0000-0000-0000-000000000066"},"#,
            r#""level":{"old":null,"new":"admin"},"#,
            r#""scope":{"old":null,"new":"workspace"},"#,
            r#""lane":{"old":null,"new":null},"#,
            r#""project":{"old":null,"new":null}}"#
        )
    );
    assert_eq!(
        stored("token.created"),
        concat!(
            r#"{"name":{"old":null,"new":"human"},"#,
            r#""actor":{"old":null,"new":"00000000-0000-0000-0000-000000000066"},"#,
            r#""kind":{"old":null,"new":"human"},"#,
            r#""created_at":{"old":null,"new":1800000000000},"#,
            r#""expires_at":{"old":null,"new":null},"#,
            r#""revoked_at":{"old":null,"new":null}}"#
        )
    );
    assert_eq!(
        stored("label.created"),
        concat!(
            r#"{"name":{"old":null,"new":"ready-for-agent"},"#,
            r#""color":{"old":null,"new":null},"#,
            r#""description":{"old":null,"new":"An agent can do this task without a human"},"#,
            r#""scope":{"old":null,"new":"workspace"},"#,
            r#""lane":{"old":null,"new":null}}"#
        )
    );
    assert_eq!(
        stored("lane.created"),
        concat!(
            r#"{"key":{"old":null,"new":"SHOP"},"#,
            r#""name":{"old":null,"new":"Shop"},"#,
            r#""description":{"old":null,"new":null},"#,
            r#""default_status":{"old":null,"new":"00000000-0000-0000-0000-0000000003eb"}}"#
        )
    );
    assert_eq!(
        stored("status.created"),
        concat!(
            r#"{"lane":{"old":null,"new":"00000000-0000-0000-0000-0000000003e8"},"#,
            r#""name":{"old":null,"new":"Triage"},"#,
            r#""type":{"old":null,"new":"triage"},"#,
            r#""position":{"old":null,"new":1},"#,
            r#""color":{"old":null,"new":null},"#,
            r#""description":{"old":null,"new":null}}"#
        )
    );
}

#[test]
fn the_stored_form_of_a_new_task_does_not_change() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("SHOP");

    let created = create_task(
        workspace.context(),
        &workspace.human(),
        CreateTask {
            lane: Reference::Name(LaneKey::new("SHOP").unwrap()),
            title: Title::new("Fix login").unwrap(),
            description: Some(LongText::new("One\nTwo\n").unwrap()),
            priority: None,
            due_at: Some(NOW),
            status: None,
            parent: None,
            project: None,
            relations: Vec::new(),
            labels: Vec::new(),
            origin: Some(Origin::External),
            external_ref: Some(ExternalRef::new("mail-7").unwrap()),
            metadata: [(
                MetadataKey::new("mail.size").unwrap(),
                MetadataValue::integer(12),
            )]
            .into(),
            artifacts: Vec::new(),
        },
    );

    assert!(created.result.is_ok());

    assert_eq!(
        stored_changes(&workspace, "task.created"),
        concat!(
            r#"{"key":{"old":null,"new":"SHOP-1"},"#,
            r#""title":{"old":null,"new":"Fix login"},"#,
            r#""description":{"old":null,"new":"One\nTwo\n"},"#,
            r#""description_origin":{"old":null,"new":"external"},"#,
            r#""lane":{"old":null,"new":"00000000-0000-0000-0000-0000000003e8"},"#,
            r#""status":{"old":null,"new":"00000000-0000-0000-0000-0000000003eb"},"#,
            r#""status_type":{"old":null,"new":"todo"},"#,
            r#""parent":{"old":null,"new":null},"#,
            r#""project":{"old":null,"new":null},"#,
            r#""priority":{"old":null,"new":"medium"},"#,
            r#""labels":{"old":null,"new":[]},"#,
            r#""due_at":{"old":null,"new":1800000000000},"#,
            r#""origin":{"old":null,"new":"external"},"#,
            r#""external_ref":{"old":null,"new":"mail-7"},"#,
            r#""metadata":{"old":null,"new":{"mail.size":12}},"#,
            r#""created_by":{"old":null,"new":"00000000-0000-0000-0000-000000000066"},"#,
            r#""created_at":{"old":null,"new":1800000000000}}"#
        )
    );
}

#[test]
fn the_stored_form_of_a_metadata_change_does_not_change() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("SHOP");

    let human = workspace.human();
    let request: CreateTask =
        read(&json!({"lane": "SHOP", "title": "Fix login", "metadata": {"a": "x", "b": 1}}))
            .unwrap();
    let change: SetTaskMetadata =
        read(&json!({"task": "SHOP-1", "metadata": {"a": null, "b": 2.5, "c": true}})).unwrap();

    create_task(workspace.context(), &human, request)
        .result
        .unwrap();
    set_task_metadata(workspace.context(), &human, change)
        .result
        .unwrap();

    assert_eq!(
        stored_changes(&workspace, "task.metadata_changed"),
        concat!(
            r#"{"metadata":{"old":{"a":"x","b":1,"c":null},"#,
            r#""new":{"a":null,"b":2.5,"c":true}}}"#
        )
    );
}

#[test]
fn a_failed_save_leaves_nothing() {
    let test = empty();

    // Events are the last rows of a commit, so all objects are written before.
    Connection::open(path(&test.directory))
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON events
             WHEN NEW.type = 'label.created'
             BEGIN SELECT RAISE(ABORT, 'refused by the test'); END",
        )
        .unwrap();

    let failed = initialize(
        &test.store,
        &FixedClock(NOW),
        &FixedIdentifiers::starting_at(100),
        WorkspaceName::new("personal").unwrap(),
        Handle::new("greg").unwrap(),
    );
    let reader = test.store.reader().unwrap();

    assert!(matches!(
        failed,
        Err(InitializeError::Store(StoreError::Failed(_)))
    ));
    assert_eq!(reader.workspace().unwrap(), None);
    assert_eq!(reader.actor_by_handle(&Handle::system()).unwrap(), None);
    assert_eq!(reader.position().unwrap().event, EventNumber::START);
}

/// The first refusal is at the last row of the command, and the second one is at
/// `COMMIT` itself, because `SQLite` checks the default status of a lane there.
#[test]
fn a_task_that_cannot_be_saved_leaves_no_event_and_uses_no_number() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("SHOP");

    let create = || {
        create_task(
            workspace.context(),
            &workspace.human(),
            CreateTask {
                lane: Reference::Name(LaneKey::new("SHOP").unwrap()),
                title: Title::new("Fix login").unwrap(),
                description: None,
                priority: None,
                due_at: None,
                status: None,
                parent: None,
                project: None,
                relations: Vec::new(),
                labels: Vec::new(),
                origin: None,
                external_ref: None,
                metadata: BTreeMap::new(),
                artifacts: Vec::new(),
            },
        )
        .result
    };
    let before = all_events(&workspace);
    let database = Connection::open(path(&workspace.test.directory)).unwrap();

    for refusal in [
        "CREATE TRIGGER refuse AFTER UPDATE OF version ON tasks
         BEGIN SELECT RAISE(ABORT, 'refused by the test'); END",
        "CREATE TRIGGER refuse AFTER UPDATE OF version ON tasks
         BEGIN INSERT INTO lanes (id, key, name, default_status_id, is_archived)
         VALUES ('bad', 'BAD', 'Bad', 'missing', 0); END",
    ] {
        change_store(&workspace, refusal);

        let failed = create();

        change_store(&workspace, "DROP TRIGGER refuse");

        assert!(
            matches!(failed, Err(OperationError::Store(StoreError::Failed(_)))),
            "{failed:?}"
        );
        assert_eq!(all_events(&workspace), before);
        assert_search_is_complete(&database);
    }

    let TaskOrKey::Task(created) = create().unwrap() else {
        panic!("the human can read the task");
    };

    assert_eq!(created.key, "SHOP-1");
    assert_eq!(all_events(&workspace).len(), before.len() + 1);
}

#[test]
fn a_new_store_never_replaces_a_file() {
    let test = initialized();
    let path = path(&test.directory);

    drop(test.store);

    let second = SqliteStore::create(lock(&path), HistoryId::new(Uuid::nil()));
    let first = open(&test.directory);

    assert!(matches!(second, Err(StoreError::Failed(_))));
    assert!(first.reader().unwrap().workspace().unwrap().is_some());
}

#[test]
fn a_store_of_a_newer_program_is_refused_and_does_not_change() {
    let test = initialized();
    let path = path(&test.directory);

    drop(test.store);
    Connection::open(&path)
        .unwrap()
        .pragma_update(None, "user_version", 2)
        .unwrap();

    let before = std::fs::read(&path).unwrap();

    assert!(matches!(
        SqliteStore::open(lock(&path)),
        Err(StoreError::NewerFormat {
            found: 2,
            supported: 1
        })
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn a_file_that_is_not_a_store_is_refused() {
    let directory = tempfile::tempdir().unwrap();
    let path = path(&directory);

    assert!(SqliteStore::open(lock(&path)).is_err());
    assert!(!path.exists(), "an open must not make a file");

    Connection::open(&path)
        .unwrap()
        .execute_batch("CREATE TABLE other (id INTEGER)")
        .unwrap();

    assert!(matches!(
        SqliteStore::open(lock(&path)),
        Err(StoreError::NotAStore)
    ));
}

#[test]
fn an_event_number_is_never_given_again() {
    let test = initialized();
    let last = test.store.reader().unwrap().position().unwrap().event;

    drop(test.store);

    let database = Connection::open(path(&test.directory)).unwrap();

    database.execute("DELETE FROM events", []).unwrap();
    drop(database);

    let store = open(&test.directory);
    let writer = store.writer().unwrap();
    let system = writer.actor_by_handle(&Handle::system()).unwrap().unwrap();
    let mut changes = Changes::new(Cause::system(system.id()), NOW);

    let new = NewLabel {
        id: LabelId::new(Uuid::from_u128(999)),
        scope: Scope::Workspace,
        name: Name::new("urgent").unwrap(),
        color: None,
        description: None,
    };

    changes.add(
        &FixedIdentifiers::starting_at(1_000),
        Change::Label(Label::create(new, &[]).unwrap()),
    );

    let committed = writer.prepare(changes).unwrap().commit().unwrap();

    assert!(committed.last_event > last);
}

#[test]
fn only_one_owner_at_a_time_has_the_lock() {
    let test = initialized();
    let path = path(&test.directory);

    assert!(StoreLock::is_held(&path).unwrap());
    assert!(matches!(StoreLock::acquire(&path), Err(StoreError::InUse)));

    drop(test.store);

    assert!(!StoreLock::is_held(&path).unwrap());

    let first = lock(&path);
    let clone = first.clone();

    drop(first);
    assert!(matches!(StoreLock::acquire(&path), Err(StoreError::InUse)));

    drop(clone);
    assert!(StoreLock::acquire(&path).is_ok());
}

#[test]
fn the_lock_names_its_owner_only_while_it_is_held() {
    let directory = tempfile::tempdir().unwrap();
    let path = path(&directory);

    assert_eq!(StoreLock::owner(&path).unwrap(), None);

    let lock = lock(&path);

    let mut owner = StoreOwner {
        process: process::id(),
        socket: None,
    };

    assert_eq!(StoreLock::owner(&path).unwrap(), Some(owner.clone()));

    lock.set_socket(Path::new("/run/a socket")).unwrap();
    owner.socket = Some("/run/a socket".into());

    assert_eq!(StoreLock::owner(&path).unwrap(), Some(owner));

    drop(lock);

    assert_eq!(StoreLock::owner(&path).unwrap(), None);
}

#[test]
fn a_failed_open_releases_the_lock() {
    let directory = tempfile::tempdir().unwrap();
    let path = path(&directory);

    assert!(SqliteStore::open(lock(&path)).is_err());
    assert!(!StoreLock::is_held(&path).unwrap());
}

/// Reads the raw blocks of the search index, also those that no query finds.
fn index_contains(database: &Connection, text: &str) -> bool {
    database
        .query_row(
            "SELECT count(*) > 0 FROM search_data WHERE instr(block, CAST(?1 AS BLOB)) > 0",
            [text],
            |row| row.get(0),
        )
        .unwrap()
}

/// If this is not on from the start, a deleted text stays in the index, and also
/// `VACUUM` keeps it.
#[test]
fn a_new_store_deletes_old_texts_from_the_search_index() {
    let test = empty();
    let database = Connection::open(path(&test.directory)).unwrap();
    let setting: i64 = database
        .query_row(
            "SELECT v FROM search_config WHERE k = 'secure-delete'",
            [],
            |row| row.get(0),
        )
        .unwrap();

    assert_eq!(setting, 1);
}

#[test]
fn an_edit_removes_the_old_text_from_the_search_index() {
    let workspace = TestWorkspace::new();
    let human =
        |operation, request| send(&workspace, &workspace.human(), operation, &request).unwrap();

    workspace.add_lane("ENG");

    let task = human(
        Operation::TaskCreate,
        json!({"lane": "ENG", "title": "aardvark", "description": "buffalo"}),
    );
    let comment = human(
        Operation::CommentAdd,
        json!({"task": "ENG-1", "body": "crocodile"}),
    );
    let project = human(
        Operation::ProjectCreate,
        json!({"name": "dromedary", "description": "elephant"}),
    );
    let old = ["aardvark", "buffalo", "crocodile", "dromedary", "elephant"];
    let database = Connection::open(path(&workspace.test.directory)).unwrap();

    for text in old {
        assert!(index_contains(&database, text), "{text}");
    }

    human(
        Operation::TaskUpdate,
        json!({"task": "ENG-1", "version": task["version"], "title": "New",
               "description": "New"}),
    );
    human(
        Operation::CommentEdit,
        json!({"comment": comment["id"], "body": "New"}),
    );
    human(
        Operation::ProjectUpdate,
        json!({"project": project["id"], "name": "New", "description": null}),
    );

    for text in old {
        assert!(!index_contains(&database, text), "{text}");
    }

    assert_search_is_complete(&database);
}

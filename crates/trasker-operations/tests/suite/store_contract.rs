//! The contract of the data store. Each driver must pass every test here.

use std::sync::mpsc;
use std::thread;

use crate::common::{FixedIdentifiers, NOW, TestStore, initialized, open};
use trasker_domain::{
    ActorId, LabelId, LaneId, Name, StatusId, TaskId, Timestamp, TokenId,
    access::{Access, Handle, NewToken, Origin, Scope, Token, TokenKind, WorkspaceAdmins},
    events::{Cause, EventData, EventNumber},
    flow::{Lane, LaneKey, StatusChoice, StatusType},
    work::{
        Label, LaneMove, Metadata, MetadataKey, MetadataUpdate, MetadataValue, NewLabel, NewTask,
        OpenSubTasks, Priority, SavedTask, StatusFacts, SubTaskChoice, Task, TaskKey, TaskNumber,
        TaskUpdate, Title,
    },
};
use trasker_operations::{
    Identifiers,
    access::SecretHash,
    store::{Change, Changes, Reader, Store, TokenSelection, Writer},
};

/// Runs a test with an initialized store of each driver.
fn for_each_driver(test: impl Fn(&dyn Store)) {
    let sqlite = initialized();

    test(&sqlite.store);
}

fn add_label(ids: &FixedIdentifiers, writer: &dyn Writer, name: &str) -> Changes {
    let system = writer.actor_by_handle(&Handle::system()).unwrap().unwrap();
    let new = NewLabel {
        id: LabelId::new(ids.next()),
        scope: Scope::Workspace,
        name: Name::new(name).unwrap(),
        color: None,
        description: None,
    };
    let label = Label::create(new, &writer.labels().unwrap()).unwrap();
    let mut changes = Changes::new(Cause::system(system.id()), NOW);

    changes.add(ids, Change::Label(label));

    changes
}

fn has_label(reader: &dyn Reader, name: &str) -> bool {
    let labels = reader.labels().unwrap();

    labels.iter().any(|label| label.name().as_str() == name)
}

#[test]
fn a_commit_saves_a_change_with_its_event() {
    for_each_driver(|store| {
        let before = store.reader().unwrap().position().unwrap();
        let writer = store.writer().unwrap();
        let changes = add_label(&FixedIdentifiers::starting_at(1_000), &*writer, "urgent");
        let committed = writer.prepare(changes).unwrap().commit().unwrap();

        let reader = store.reader().unwrap();
        let events = reader.events_after(before.event, 10).unwrap();

        assert!(has_label(&*reader, "urgent"));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].number, committed.last_event);
        assert_eq!(reader.position().unwrap().event, committed.last_event);
        assert_eq!(reader.position().unwrap().history, before.history);
        assert!(matches!(
            &events[0].data,
            EventData::LabelCreated(label) if label.name().as_str() == "urgent"
        ));
    });
}

#[test]
fn a_changed_actor_replaces_the_old_one() {
    for_each_driver(|store| {
        let ids = FixedIdentifiers::starting_at(1_000);
        let writer = store.writer().unwrap();
        let load = |reader: &dyn Reader, handle| reader.actor_by_handle(&handle).unwrap().unwrap();
        let system = load(&*writer, Handle::system());
        let updated =
            load(&*writer, Handle::first_agent()).update(Some(Name::new("Builder").unwrap()));
        let expected = updated.object().clone();
        let mut changes = Changes::new(Cause::system(system.id()), NOW);

        changes.add(&ids, Change::Actor(updated));
        writer.prepare(changes).unwrap().commit().unwrap();

        let reader = store.reader().unwrap();

        assert_eq!(load(&*reader, Handle::first_agent()), expected);
        assert_eq!(load(&*reader, Handle::system()), system);
    });
}

#[test]
fn handles_find_their_actors_in_the_same_order() {
    for_each_driver(|store| {
        let reader = store.reader().unwrap();
        let [greg, nobody] = ["greg", "nobody"].map(|name| Handle::new(name).unwrap());
        let id = |handle| reader.actor_by_handle(handle).unwrap().unwrap().id();
        let handles = [greg.clone(), nobody, Handle::first_agent()];

        assert_eq!(
            reader.actors_by_handles(&handles).unwrap(),
            [id(&greg), id(&Handle::first_agent())]
        );
        assert_eq!(reader.actors_by_handles(&[]).unwrap(), []);
    });
}

#[test]
fn a_token_keeps_its_values_and_its_hash_after_a_revoke() {
    for_each_driver(|store| {
        let ids = FixedIdentifiers::starting_at(1_000);
        let writer = store.writer().unwrap();
        let load = |handle| writer.actor_by_handle(&handle).unwrap().unwrap();
        let system = load(Handle::system()).id();
        let agent = load(Handle::first_agent());
        let greg = load(Handle::new("greg").unwrap());
        let hash = SecretHash::of("trasker_test");
        let new = NewToken {
            id: TokenId::new(ids.next()),
            name: Some(Name::new("Mail").unwrap()),
            kind: Some(TokenKind::Human),
            created_at: Timestamp::from_unix_millis(NOW.unix_millis() + 1),
            expires_at: Some(Timestamp::from_unix_millis(NOW.unix_millis() + 2)),
        };
        let created = Token::create(new, &agent).unwrap();
        let token = created.object().clone();
        let admins = writer.admin_tokens().unwrap();

        // The agent is not an admin.
        assert!(admins.iter().all(|token| token.actor() == greg.id()));
        assert_eq!(admins.len(), 1);

        let admins = WorkspaceAdmins::new(vec![(greg.clone(), admins[0].clone())]);
        let revoked = token.revoke(&admins, NOW).unwrap();
        let expected = revoked.object().clone();
        let mut changes = Changes::new(Cause::system(system), NOW);

        changes.add(&ids, Change::NewToken(created, hash));
        changes.add(&ids, Change::RevokedToken(revoked));
        writer.prepare(changes).unwrap().commit().unwrap();

        let reader = store.reader().unwrap();

        assert_eq!(reader.token(token.id()).unwrap(), Some(expected.clone()));
        assert_eq!(reader.token_by_hash(&hash).unwrap(), Some(expected));

        let list = |actor: Option<ActorId>, after: Option<&Token>, limit| {
            let selection = TokenSelection {
                actor,
                after: after.map(|token| (token.created_at(), token.id())),
                limit,
            };

            reader.tokens(&selection).unwrap()
        };
        let all = list(None, None, 10);

        assert_eq!(all.len(), 3);
        assert_eq!(all[2].id(), token.id());
        assert_eq!(list(None, None, 2), all[..2]);

        // The first two have the same time.
        for number in 0..all.len() {
            assert_eq!(list(None, Some(&all[number]), 10), all[number + 1..]);
        }

        let of_agent: Vec<_> = all
            .iter()
            .filter(|token| token.actor() == agent.id())
            .cloned()
            .collect();

        assert_eq!(of_agent.len(), 2);
        assert_eq!(list(Some(agent.id()), None, 10), of_agent);
    });
}

/// Saves two new tasks in one lane, and gives their identifiers.
fn add_tasks(ids: &FixedIdentifiers, store: &dyn Store, creator: ActorId) -> [TaskId; 2] {
    let lane = Lane::create(
        LaneId::new(ids.next()),
        LaneKey::new("ENG").unwrap(),
        Name::new("Engineering").unwrap(),
        None,
        [(); 7].map(|()| StatusId::new(ids.next())),
        false,
    )
    .unwrap();
    let statuses: Vec<_> = lane
        .statuses
        .iter()
        .map(|new| new.object().clone())
        .collect();
    let mut changes = Changes::new(Cause::system(creator), NOW);
    let tasks = [1, 2].map(|number| {
        let new = NewTask {
            id: TaskId::new(ids.next()),
            number: TaskNumber::new(number).unwrap(),
            title: Title::new("Fix login").unwrap(),
            description: None,
            status: None,
            parent: None,
            project: None,
            priority: Priority::Medium,
            labels: Vec::new(),
            due_at: None,
            origin: Origin::Internal,
            external_ref: None,
            metadata: Metadata::default(),
            created_by: creator,
            created_at: NOW,
        };

        Task::create(lane.lane.object(), &statuses, &[], new).unwrap()
    });
    let task_ids = tasks.each_ref().map(|task| task.object().id());

    changes.add_new_lane(ids, lane);

    for task in tasks {
        changes.add(ids, Change::Task(task));
    }

    let writer = store.writer().unwrap();

    writer.prepare(changes).unwrap().commit().unwrap();

    task_ids
}

#[test]
fn a_changed_task_replaces_the_old_one_and_gets_the_version_of_its_last_change() {
    for_each_driver(|store| {
        let ids = FixedIdentifiers::starting_at(1_000);
        let later = Timestamp::from_unix_millis(NOW.unix_millis() + 1);
        let system = store.reader().unwrap().actor_by_handle(&Handle::system());
        let system = system.unwrap().unwrap().id();
        let [id, other] = add_tasks(&ids, store, system);
        let before = store.reader().unwrap().task(id).unwrap().unwrap();
        let unchanged = store.reader().unwrap().task(other).unwrap();

        let writer = store.writer().unwrap();
        let statuses = writer.lane_statuses(before.task.lane()).unwrap();
        let mut changes = Changes::new(Cause::system(system), later);
        let update = TaskUpdate {
            title: Some(Title::new("Fix the login").unwrap()),
            priority: Some(Priority::High),
            ..TaskUpdate::default()
        };
        let updated = before
            .update(
                before.version,
                update,
                Origin::Internal,
                &[],
                OpenSubTasks::default(),
                later,
            )
            .unwrap();
        let updated_task = SavedTask {
            task: updated.object().clone(),
            version: before.version,
        };
        let active = StatusChoice::Type(StatusType::Active);
        let moved = updated_task
            .set_status(
                before.version,
                &active,
                SubTaskChoice::Keep,
                StatusFacts {
                    statuses: [(before.task.lane(), statuses)].into(),
                    ..StatusFacts::default()
                },
                later,
            )
            .unwrap()
            .task;
        let session = Some(Name::new("worker 1").unwrap());
        let taken = moved.object().take(system, session, later).unwrap();
        let expected = taken.object().clone();

        changes.add(&ids, Change::Task(updated));
        changes.add(&ids, Change::Task(moved));
        changes.add(&ids, Change::Task(taken));

        let committed = writer.prepare(changes).unwrap().commit().unwrap();
        let reader = store.reader().unwrap();
        let after = reader.task(id).unwrap().unwrap();
        let events = reader.task_events_after(id, before.version).unwrap();

        assert_eq!(after.task, expected);
        assert_eq!(reader.task(other).unwrap(), unchanged);
        assert!(matches!(
            events.iter().map(|event| &event.data).collect::<Vec<_>>()[..],
            [
                EventData::TaskUpdated(_),
                EventData::TaskStatusChanged(_),
                EventData::TaskTaken(_)
            ]
        ));
        // A take gives no version.
        assert_eq!(events[1].number, after.version);
        assert_eq!(events[2].number, committed.last_event);
        assert_eq!(
            reader.events_after(before.version, 10).unwrap()[1..],
            events
        );
        assert_eq!(
            reader.task_events_after(id, after.version).unwrap(),
            events[2..]
        );
    });
}

#[test]
fn a_task_keeps_all_its_old_keys_and_its_lanes_never_use_them_again() {
    for_each_driver(|store| {
        let ids = FixedIdentifiers::starting_at(1_000);
        let system = store.reader().unwrap().actor_by_handle(&Handle::system());
        let system = system.unwrap().unwrap().id();
        let [id, other] = add_tasks(&ids, store, system);
        let new = Lane::create(
            LaneId::new(ids.next()),
            LaneKey::new("OPS").unwrap(),
            Name::new("Operations").unwrap(),
            None,
            [(); 7].map(|()| StatusId::new(ids.next())),
            false,
        )
        .unwrap();
        let eng = store.reader().unwrap().task(id).unwrap().unwrap();
        let eng = eng.task.lane();
        let ops = new.lane.object().id();
        let mut changes = Changes::new(Cause::system(system), NOW);

        changes.add_new_lane(&ids, new);
        let writer = store.writer().unwrap();

        writer.prepare(changes).unwrap().commit().unwrap();

        for lane in [ops, eng] {
            let writer = store.writer().unwrap();
            let before = writer.task(id).unwrap().unwrap();
            let to = LaneMove {
                lane: writer.lane(lane).unwrap().unwrap(),
                statuses: writer.lane_statuses(lane).unwrap(),
                number: writer.next_task_number(lane).unwrap(),
                status: None,
                labels: Vec::new(),
                assignee: Access::new(Vec::new()),
            };
            let facts = StatusFacts::default();
            let moved = before
                .move_lane(before.version, &to, SubTaskChoice::Keep, facts, NOW)
                .unwrap()
                .task;
            let mut changes = Changes::new(Cause::system(system), NOW);

            changes.add(&ids, Change::Task(moved.clone()));

            let committed = writer.prepare(changes).unwrap().commit().unwrap();
            let after = store.reader().unwrap().task(id).unwrap().unwrap();

            assert_eq!(after.task, *moved.object());
            assert_eq!(after.version, committed.last_event);
        }

        let reader = store.reader().unwrap();
        let find = |key: &str| {
            let task = reader.task_by_key(&TaskKey::parse(key).unwrap()).unwrap();

            task.map(|saved| saved.task.id())
        };

        for key in ["ENG-1", "OPS-1", "ENG-3"] {
            assert_eq!(find(key), Some(id), "{key}");
        }

        assert_eq!(find("ENG-2"), Some(other));
        assert_eq!(find("OPS-2"), None);
        assert_eq!(reader.next_task_number(eng).unwrap().get(), 4);
        assert_eq!(reader.next_task_number(ops).unwrap().get(), 2);
    });
}

#[test]
fn metadata_changes_without_a_new_version_and_only_on_its_task() {
    for_each_driver(|store| {
        let ids = FixedIdentifiers::starting_at(1_000);
        let system = store.reader().unwrap().actor_by_handle(&Handle::system());
        let system = system.unwrap().unwrap().id();
        let [id, other] = add_tasks(&ids, store, system);
        let load = |id| store.reader().unwrap().task(id).unwrap().unwrap();
        let set = |id, values: &[(&str, Option<MetadataValue>)]| {
            let values = values
                .iter()
                .map(|(key, value)| (MetadataKey::new(*key).unwrap(), value.clone()))
                .collect();
            let update = MetadataUpdate {
                values,
                ..MetadataUpdate::default()
            };
            let new_state = load(id).set_metadata(None, update, NOW).unwrap();
            let expected = new_state.object().clone();
            let mut changes = Changes::new(Cause::system(system), NOW);

            changes.add(&ids, Change::Task(new_state));

            let writer = store.writer().unwrap();

            writer.prepare(changes).unwrap().commit().unwrap();
            assert_eq!(load(id).task, expected);
        };
        let text = |text: &str| Some(MetadataValue::text(text).unwrap());
        let version = load(id).version;

        set(other, &[("a", text("other"))]);
        // The text `1` and the number 1 are different values.
        set(
            id,
            &[
                ("a", text("1")),
                ("b", Some(MetadataValue::integer(i64::MIN))),
                ("c", Some(MetadataValue::decimal(0.1 + 0.2).unwrap())),
                ("d", Some(MetadataValue::truth(false))),
            ],
        );
        set(id, &[("a", Some(MetadataValue::integer(1))), ("b", None)]);

        assert_eq!(load(id).version, version);
        assert_eq!(
            load(other).task.metadata().iter().next().unwrap().1,
            &text("other").unwrap()
        );
    });
}

#[test]
fn a_writer_that_is_dropped_saves_nothing() {
    for_each_driver(|store| {
        let before = store.reader().unwrap().position().unwrap();
        let writer = store.writer().unwrap();
        let changes = add_label(&FixedIdentifiers::starting_at(1_000), &*writer, "urgent");

        drop(changes);
        drop(writer);

        assert_eq!(store.reader().unwrap().position().unwrap(), before);
        // The next command must not wait for the dropped one.
        assert!(store.writer().is_ok());
    });
}

#[test]
fn only_the_writer_sees_its_changes_before_the_commit() {
    for_each_driver(|store| {
        let before = store.reader().unwrap().position().unwrap();
        let writer = store.writer().unwrap();
        let changes = add_label(&FixedIdentifiers::starting_at(1_000), &*writer, "urgent");
        let prepared = writer.prepare(changes).unwrap();

        assert!(has_label(&*prepared, "urgent"));
        assert!(!has_label(&*store.reader().unwrap(), "urgent"));

        drop(prepared);

        assert_eq!(store.reader().unwrap().position().unwrap(), before);
        assert!(!has_label(&*store.writer().unwrap(), "urgent"));
    });
}

#[test]
fn a_reader_sees_one_fixed_state() {
    for_each_driver(|store| {
        let reader = store.reader().unwrap();
        let writer = store.writer().unwrap();
        let changes = add_label(&FixedIdentifiers::starting_at(1_000), &*writer, "urgent");

        writer.prepare(changes).unwrap().commit().unwrap();

        assert!(!has_label(&*reader, "urgent"));
        assert!(has_label(&*store.reader().unwrap(), "urgent"));
    });
}

#[test]
fn a_command_waits_for_the_one_before_it() {
    for_each_driver(|store| {
        let ids = FixedIdentifiers::starting_at(1_000);
        let first = store.writer().unwrap();
        let (started, has_started) = mpsc::channel();

        thread::scope(|scope| {
            let second = scope.spawn(move || {
                started.send(()).unwrap();

                has_label(&*store.writer().unwrap(), "urgent")
            });

            has_started.recv().unwrap();

            let changes = add_label(&ids, &*first, "urgent");

            first.prepare(changes).unwrap().commit().unwrap();

            assert!(second.join().unwrap(), "the second command saw old data");
        });
    });
}

#[test]
fn more_readers_than_connections_all_get_a_turn() {
    for_each_driver(|store| {
        thread::scope(|scope| {
            for _ in 0..50 {
                scope.spawn(|| assert!(store.reader().unwrap().workspace().unwrap().is_some()));
            }
        });
    });
}

#[test]
fn events_come_in_order_from_any_position() {
    for_each_driver(|store| {
        let reader = store.reader().unwrap();
        let all = reader.events_after(EventNumber::START, 1_000).unwrap();

        assert!(all.is_sorted_by(|one, next| one.number < next.number));

        let mut in_pages = Vec::new();
        let mut position = EventNumber::START;

        loop {
            let page = reader.events_after(position, 2).unwrap();
            let Some(last) = page.last() else { break };

            position = last.number;
            in_pages.extend(page);
        }

        assert_eq!(in_pages, all);
    });
}

#[test]
fn a_store_keeps_its_contents_after_it_closes() {
    let TestStore {
        store, directory, ..
    } = initialized();
    let before = store.reader().unwrap().position().unwrap();

    drop(store);

    let store = open(&directory);
    let reader = store.reader().unwrap();

    assert_eq!(reader.position().unwrap(), before);
    assert!(reader.workspace().unwrap().is_some());
}

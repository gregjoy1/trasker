//! The contract of the data store. Each driver must pass every test here.

use std::sync::mpsc;
use std::thread;

use crate::common::{FixedIdentifiers, NOW, TestStore, initialized, open};
use trasker_domain::{
    LabelId, Name,
    access::Handle,
    events::{Cause, EventData, EventNumber},
    work::Label,
};
use trasker_operations::{
    Identifiers,
    store::{Change, Changes, Reader, Store, Writer},
};

/// Runs a test with an initialized store of each driver.
fn for_each_driver(test: impl Fn(&dyn Store)) {
    let sqlite = initialized();

    test(&sqlite.store);
}

fn add_label(ids: &FixedIdentifiers, writer: &dyn Writer, name: &str) -> Changes {
    let system = writer.actor_by_handle(&Handle::system()).unwrap().unwrap();
    let label = Label::create(LabelId::new(ids.next()), Name::new(name).unwrap(), None);
    let mut changes = Changes::new(Cause::system(system.id()), NOW);

    changes.add(ids, Change::Label(label));

    changes
}

fn has_label(reader: &dyn Reader, name: &str) -> bool {
    let labels = reader.workspace_labels().unwrap();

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
    let TestStore { store, directory } = initialized();
    let before = store.reader().unwrap().position().unwrap();

    drop(store);

    let store = open(&directory);
    let reader = store.reader().unwrap();

    assert_eq!(reader.position().unwrap(), before);
    assert!(reader.workspace().unwrap().is_some());
}

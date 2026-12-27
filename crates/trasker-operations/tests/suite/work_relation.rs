//! The relations between tasks, and the events that the tracker calculates from
//! them.

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use trasker_domain::{
    Name,
    access::{Handle, Level},
    events::{ContentHash, Event, EventNumber, SentRequest},
    flow::LaneKey,
};
use trasker_operations::{
    Sender,
    events::list_events,
    store::Store,
    work::{
        add_relation, create_task, list_relations, remove_relation, set_task_status, show_task,
        take_task,
    },
};
use trasker_protocol::{
    Choice, ErrorBody, ErrorClass, Page, RelationType, Task, TaskLink, TaskOrKey,
};

use crate::common::{NOW, TestWorkspace, all_events, read, stored_changes};

type Links = Result<Page<TaskLink>, ErrorBody>;

/// The lanes `ENG` and `OPS`, without tasks.
fn with_lanes() -> TestWorkspace {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");
    workspace.add_lane("OPS");

    workspace
}

fn try_create(
    workspace: &TestWorkspace,
    sender: &Sender,
    lane: &str,
    values: &Value,
) -> Result<TaskOrKey, ErrorBody> {
    let mut request = values.clone();

    request["lane"] = lane.into();
    request["title"] = format!("Work in {lane}").into();

    create_task(workspace.context(), sender, read(&request).unwrap())
        .result
        .map_err(|error| error.body())
}

fn create(workspace: &TestWorkspace, lane: &str, values: &Value) -> Task {
    match try_create(workspace, &workspace.human(), lane, values).unwrap() {
        TaskOrKey::Task(task) => *task,
        TaskOrKey::Key { key } => unreachable!("the human can read {key}"),
    }
}

/// Makes this number of tasks in `ENG`.
fn add_tasks(workspace: &TestWorkspace, count: usize) {
    for _ in 0..count {
        create(workspace, "ENG", &json!({}));
    }
}

fn add(workspace: &TestWorkspace, by: &Sender, [task, kind, other]: [&str; 3]) -> Links {
    let request = json!({"task": task, "type": kind, "other": other});

    add_relation(workspace.context(), by, read(&request).unwrap())
        .result
        .map_err(|error| error.body())
}

fn remove(workspace: &TestWorkspace, by: &Sender, [task, kind, other]: [&str; 3]) -> Links {
    let request = json!({"task": task, "type": kind, "other": other});

    remove_relation(workspace.context(), by, read(&request).unwrap())
        .result
        .map_err(|error| error.body())
}

fn list(workspace: &TestWorkspace, by: &Sender, request: &Value) -> Links {
    list_relations(workspace.context(), by, read(request).unwrap())
        .result
        .map_err(|error| error.body())
}

fn names(page: &Page<TaskLink>) -> Vec<(&str, &str)> {
    page.items
        .iter()
        .map(|link| (link.link_type.name(), link.task.key.as_str()))
        .collect()
}

/// The links of a task that the human sees.
fn links(workspace: &TestWorkspace, task: &str) -> Vec<(String, String)> {
    let page = list(workspace, &workspace.human(), &json!({"task": task})).unwrap();

    names(&page)
        .into_iter()
        .map(|(name, key)| (name.to_owned(), key.to_owned()))
        .collect()
}

fn set_status(workspace: &TestWorkspace, task: &str, status_type: &str) {
    let request = json!({"task": task});
    let shown = show_task(
        workspace.context(),
        &workspace.human(),
        read(&request).unwrap(),
    );
    let version = shown.result.unwrap().version;
    let request = json!({"task": task, "version": version, "status_type": status_type});

    set_task_status(
        workspace.context(),
        &workspace.human(),
        read(&request).unwrap(),
    )
    .result
    .unwrap();
}

/// Runs a step, and gives the events that it saved.
fn events_of(workspace: &TestWorkspace, step: impl FnOnce()) -> Vec<Event> {
    let before = all_events(workspace)
        .last()
        .map_or(EventNumber::START, |event| event.number);

    step();

    let reader = workspace.test.store.reader().unwrap();

    reader.events_after(before, 100).unwrap()
}

fn types(events: &[Event]) -> Vec<&str> {
    events
        .iter()
        .map(|event| event.data.event_type().name())
        .collect()
}

#[test]
fn each_relation_has_a_name_from_both_sides() {
    for (name, inverse) in [
        ("blocks", "blocked_by"),
        ("blocked_by", "blocks"),
        ("duplicates", "duplicated_by"),
        ("duplicated_by", "duplicates"),
        ("relates_to", "relates_to"),
        ("spawned_from", "spawned"),
        ("spawned", "spawned_from"),
    ] {
        let workspace = with_lanes();
        let human = workspace.human();

        add_tasks(&workspace, 2);

        let added = add(&workspace, &human, ["ENG-1", name, "ENG-2"]).unwrap();

        assert_eq!(names(&added), [(name, "ENG-2")]);
        assert_eq!(
            links(&workspace, "ENG-1"),
            [(name.to_owned(), "ENG-2".to_owned())]
        );
        assert_eq!(
            links(&workspace, "ENG-2"),
            [(inverse.to_owned(), "ENG-1".to_owned())]
        );

        // The other side names the same relation.
        let removed = remove(&workspace, &human, ["ENG-2", inverse, "ENG-1"]).unwrap();

        assert_eq!(names(&removed), []);
        assert_eq!(links(&workspace, "ENG-1"), []);
    }
}

#[test]
fn a_new_task_can_have_all_its_relations() {
    let workspace = with_lanes();

    add_tasks(&workspace, 4);

    let events = events_of(&workspace, || {
        create(
            &workspace,
            "OPS",
            &json!({
                "blocked_by": ["ENG-1", "ENG-2"],
                "blocks": ["ENG-3"],
                "relates_to": ["ENG-1", "ENG-1"],
                "spawned_from": ["ENG-4"],
            }),
        );
    });
    let mut found = links(&workspace, "OPS-1");

    found.sort();
    assert_eq!(
        found,
        [
            ("blocked_by", "ENG-1"),
            ("blocked_by", "ENG-2"),
            ("blocks", "ENG-3"),
            ("relates_to", "ENG-1"),
            ("spawned_from", "ENG-4"),
        ]
        .map(|(name, key)| (name.to_owned(), key.to_owned()))
    );

    let types = types(&events);
    let count = |name| types.iter().filter(|found| **found == name).count();

    assert_eq!(types[0], "task.created");
    assert_eq!(count("relation.added"), 5);
    // One for the new task, although it has two blockers, and one for ENG-3.
    assert_eq!(count("task.blocked"), 2);
    assert_eq!(types.len(), 8);
}

#[test]
fn a_relation_that_exists_changes_nothing() {
    let workspace = with_lanes();
    let human = workspace.human();

    add_tasks(&workspace, 2);
    add(&workspace, &human, ["ENG-1", "blocks", "ENG-2"]).unwrap();
    add(&workspace, &human, ["ENG-1", "relates_to", "ENG-2"]).unwrap();

    let events = events_of(&workspace, || {
        for same in [
            ["ENG-1", "blocks", "ENG-2"],
            ["ENG-2", "blocked_by", "ENG-1"],
            ["ENG-1", "relates_to", "ENG-2"],
            // This type has no direction.
            ["ENG-2", "relates_to", "ENG-1"],
        ] {
            assert_eq!(add(&workspace, &human, same).unwrap().items.len(), 2);
        }

        let missing = remove(&workspace, &human, ["ENG-1", "duplicates", "ENG-2"]);

        assert_eq!(missing.unwrap().items.len(), 2);
    });

    assert_eq!(events, []);

    // The other direction is a different fact, but the pair has one already.
    add(&workspace, &human, ["ENG-1", "spawned_from", "ENG-2"]).unwrap();

    let reversed = add(&workspace, &human, ["ENG-2", "spawned_from", "ENG-1"]).unwrap_err();

    assert_eq!(reversed.class, ErrorClass::Refused);
    assert_eq!(reversed.code, "relation_reversed");
}

#[test]
fn a_task_cannot_relate_to_itself() {
    let workspace = with_lanes();

    add_tasks(&workspace, 1);

    for kind in RelationType::ALL {
        let error = add(
            &workspace,
            &workspace.human(),
            ["ENG-1", kind.name(), "ENG-1"],
        );
        let error = error.unwrap_err();

        assert_eq!(error.class, ErrorClass::Refused);
        assert_eq!(error.code, "relation_to_self");
    }
}

#[test]
fn a_loop_of_blockers_is_refused_and_names_only_the_readable_tasks() {
    let workspace = with_lanes();
    let human = workspace.human();

    add_tasks(&workspace, 2);

    let hidden = create(&workspace, "OPS", &json!({}));

    // ENG-1 blocks OPS-1, which blocks ENG-2.
    add(&workspace, &human, ["ENG-1", "blocks", "OPS-1"]).unwrap();
    add(&workspace, &human, ["OPS-1", "blocks", "ENG-2"]).unwrap();
    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));

    let refused = |by: &Sender| {
        let error = add(&workspace, by, ["ENG-2", "blocks", "ENG-1"]).unwrap_err();
        let keys: Vec<_> = error.details["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| task["key"].as_str().unwrap().to_owned())
            .collect();

        assert_eq!((error.class, &*error.code), (ErrorClass::Refused, "loop"));

        (serde_json::to_string(&error).unwrap(), keys)
    };
    let hidden = hidden.id.to_string();
    let (error, keys) = refused(&human);

    assert_eq!(keys, ["ENG-2", "ENG-1", "OPS-1"]);
    assert!(error.contains("ENG-2, ENG-1, OPS-1"), "{error}");
    assert!(error.contains(&hidden), "{error}");

    let (error, keys) = refused(&workspace.agent());

    assert_eq!(keys, ["ENG-2", "ENG-1"]);
    assert!(!error.contains("OPS"), "{error}");
    assert!(!error.contains(&hidden), "{error}");

    // Only `blocks` relations make a loop.
    add(&workspace, &human, ["ENG-2", "duplicates", "ENG-1"]).unwrap();
}

/// The two relations are correct alone, so each one must see the other.
#[test]
fn the_relations_of_a_new_task_cannot_make_a_loop_together() {
    let workspace = with_lanes();
    let human = workspace.human();

    add_tasks(&workspace, 2);
    add(&workspace, &human, ["ENG-1", "blocks", "ENG-2"]).unwrap();

    let relations = json!({"blocked_by": ["ENG-2"], "blocks": ["ENG-1"]});
    let events = events_of(&workspace, || {
        let error = try_create(&workspace, &human, "ENG", &relations).unwrap_err();

        assert_eq!(error.code, "loop");
    });

    assert_eq!(events, []);
}

#[test]
fn the_first_open_blocker_and_the_end_of_the_last_one_give_an_event() {
    let workspace = with_lanes();
    let human = workspace.human();

    add_tasks(&workspace, 3);
    set_status(&workspace, "ENG-3", "done");

    let step = |expected: &[&str], step: &dyn Fn()| {
        let events = events_of(&workspace, step);

        assert_eq!(types(&events), expected);
    };
    let link = |blocker: &str| {
        add(&workspace, &human, [blocker, "blocks", "OPS-1"]).unwrap();
    };
    let unlink = |blocker: &str| {
        remove(&workspace, &human, [blocker, "blocks", "OPS-1"]).unwrap();
    };

    create(&workspace, "OPS", &json!({}));

    // ENG-3 is closed, so it does not block.
    step(&["relation.added"], &|| link("ENG-3"));
    step(&["relation.added", "task.blocked"], &|| link("ENG-1"));
    step(&["relation.added"], &|| link("ENG-2"));
    step(&["task.status_changed"], &|| {
        set_status(&workspace, "ENG-1", "done");
    });
    // From one closed type to another one.
    step(&["task.status_changed"], &|| {
        set_status(&workspace, "ENG-1", "canceled");
    });
    step(&["task.status_changed", "task.unblocked"], &|| {
        set_status(&workspace, "ENG-2", "canceled");
    });
    step(&["task.status_changed", "task.blocked"], &|| {
        set_status(&workspace, "ENG-1", "todo");
    });
    step(&["task.status_changed"], &|| {
        set_status(&workspace, "ENG-1", "active");
    });
    step(&["relation.removed", "task.unblocked"], &|| unlink("ENG-1"));
    step(&["relation.removed"], &|| unlink("ENG-2"));
}

#[test]
fn the_system_causes_a_calculated_event_from_the_event_of_the_caller() {
    let workspace = with_lanes();

    create(&workspace, "ENG", &json!({}));
    create(&workspace, "OPS", &json!({}));

    let request = json!({"task": "ENG-1", "type": "blocks", "other": "OPS-1"});
    let mut sender = workspace.human();
    let events = events_of(&workspace, || {
        sender.request = Some(SentRequest {
            id: Name::new("first").unwrap(),
            content: ContentHash::new([1; 32]),
        });
        add_relation(workspace.context(), &sender, read(&request).unwrap())
            .result
            .unwrap();
    });
    let [added, blocked] = &events[..] else {
        panic!("two events: {events:?}");
    };
    let reader = workspace.test.store.reader().unwrap();
    let system = reader.actor_by_handle(&Handle::system()).unwrap().unwrap();
    let ops = reader
        .lane_by_key(&LaneKey::new("OPS").unwrap())
        .unwrap()
        .unwrap();

    assert_eq!(added.cause.caused_by, None);
    assert_eq!(added.cause.request_id.as_ref().unwrap().as_str(), "first");
    assert_eq!(added.data.lanes().len(), 2);

    assert_eq!(blocked.cause.actor, system.id());
    assert_eq!(blocked.cause.caused_by, Some(added.id));
    assert_eq!(blocked.cause.token, None);
    assert_eq!(blocked.cause.session, None);
    assert_eq!(blocked.cause.request_id, None);
    assert_eq!(blocked.occurred_at, added.occurred_at);
    assert_eq!(blocked.data.lanes(), [ops.id()]);
    assert_eq!(
        stored_changes(&workspace, "task.blocked"),
        r#"{"blocked":{"old":false,"new":true}}"#
    );
}

/// The release comes after the status, but it did not unblock the task.
#[test]
fn a_held_blocker_that_closes_unblocks_with_its_new_status() {
    let workspace = with_lanes();
    let human = workspace.human();

    add_tasks(&workspace, 2);
    add(&workspace, &human, ["ENG-1", "blocks", "ENG-2"]).unwrap();
    take_task(
        workspace.context(),
        &human,
        read(&json!({"task": "ENG-1"})).unwrap(),
    )
    .result
    .unwrap();

    let events = events_of(&workspace, || set_status(&workspace, "ENG-1", "done"));

    assert_eq!(
        types(&events),
        ["task.status_changed", "task.unblocked", "task.released"]
    );
    assert_eq!(events[1].cause.caused_by, Some(events[0].id));
    assert_eq!(events[2].cause.caused_by, None);
}

#[test]
fn a_relation_changes_no_version_and_blocks_no_status() {
    let workspace = with_lanes();
    let human = workspace.human();
    let before = create(&workspace, "ENG", &json!({}));

    create(&workspace, "ENG", &json!({}));
    add(&workspace, &human, ["ENG-2", "blocks", "ENG-1"]).unwrap();

    // The version from before the relation is still correct.
    let done = json!({"task": "ENG-1", "version": before.version, "status_type": "done"});
    let done = set_task_status(workspace.context(), &human, read(&done).unwrap());

    assert!(done.result.is_ok());
}

#[test]
fn blocks_needs_work_on_the_blocked_task_and_the_others_on_one_of_both() {
    use Level::{Comment, Read, Work};

    // The levels in ENG and in OPS, and the types that ENG-1 can have with OPS-1.
    for (eng, ops, permitted) in [
        (Read, Comment, &[][..]),
        (
            Read,
            Work,
            &[
                "blocks",
                "duplicates",
                "duplicated_by",
                "relates_to",
                "spawned_from",
                "spawned",
            ],
        ),
        (
            Work,
            Read,
            &[
                "blocked_by",
                "duplicates",
                "duplicated_by",
                "relates_to",
                "spawned_from",
                "spawned",
            ],
        ),
    ] {
        for kind in RelationType::ALL {
            let workspace = with_lanes();

            create(&workspace, "ENG", &json!({}));
            create(&workspace, "OPS", &json!({}));
            workspace.give_agent(eng, workspace.lane_scope("ENG"));
            workspace.give_agent(ops, workspace.lane_scope("OPS"));

            let relation = ["ENG-1", kind.name(), "OPS-1"];
            let added = add(&workspace, &workspace.agent(), relation);

            if permitted.contains(&kind.name()) {
                assert!(added.is_ok(), "{eng:?} {ops:?} {kind:?}");
            } else {
                let error = added.unwrap_err();

                assert_eq!(error.code, "access_denied", "{eng:?} {ops:?} {kind:?}");
                assert_eq!(error.details["level"], "work");
            }

            // `work` on one side is sufficient to remove each type.
            add(&workspace, &workspace.human(), relation).unwrap();
            assert_eq!(
                remove(&workspace, &workspace.agent(), relation).is_ok(),
                !permitted.is_empty()
            );
        }
    }
}

#[test]
fn the_relations_of_a_new_task_need_only_the_right_on_the_other_task() {
    let workspace = with_lanes();
    let agent = workspace.agent();
    let try_link = |kind: &str| {
        let values = json!({kind: ["OPS-1"]});

        try_create(&workspace, &agent, "ENG", &values).map_err(|error| error.code)
    };

    create(&workspace, "OPS", &json!({}));
    workspace.give_agent(Level::Submit, workspace.lane_scope("ENG"));

    // `submit` shows no task of the lane.
    workspace.give_agent(Level::Submit, workspace.lane_scope("OPS"));
    assert_eq!(try_link("relates_to").unwrap_err(), "not_found");

    workspace.give_agent(Level::Read, workspace.lane_scope("OPS"));
    assert_eq!(try_link("blocks").unwrap_err(), "access_denied");

    for kind in ["blocked_by", "relates_to", "duplicates", "spawned_from"] {
        assert!(
            matches!(try_link(kind), Ok(TaskOrKey::Key { .. })),
            "{kind}"
        );
    }

    workspace.give_agent(Level::Work, workspace.lane_scope("OPS"));
    try_link("blocks").unwrap();
}

#[test]
fn a_hidden_task_shows_only_its_key_and_if_it_is_open() {
    let workspace = with_lanes();
    let human = workspace.human();
    let agent = workspace.agent();

    create(&workspace, "ENG", &json!({}));
    create(&workspace, "OPS", &json!({}));
    create(&workspace, "OPS", &json!({"status_type": "done"}));
    add(&workspace, &human, ["ENG-1", "blocked_by", "OPS-1"]).unwrap();
    add(&workspace, &human, ["ENG-1", "duplicates", "OPS-2"]).unwrap();
    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));

    let shown = list(&workspace, &agent, &json!({"task": "ENG-1"})).unwrap();
    let hidden = |key: &str, is_open: bool| json!({"id": null, "key": key, "is_open": is_open, "title": null, "status": null});

    assert_eq!(
        serde_json::to_value(&shown).unwrap(),
        json!({
            "items": [
                {"type": "blocked_by", "task": hidden("OPS-1", true)},
                {"type": "duplicates", "task": hidden("OPS-2", false)},
            ],
            "next_cursor": null,
        })
    );

    // A readable task has all its values.
    let shown = list(&workspace, &human, &json!({"task": "ENG-1"})).unwrap();

    assert_eq!(shown.items[0].task.title.as_deref(), Some("Work in OPS"));
    assert_eq!(shown.items[0].task.status.as_ref().unwrap().name, "Todo");

    // The caller knows the key from the list, so it can remove the relation.
    let error = |result: Links| {
        let ErrorBody { code, details, .. } = result.unwrap_err();

        (code, details)
    };
    let missing = |key: &str| {
        let details = json!({"object": "task", "name": key});

        ("not_found".to_owned(), details.as_object().unwrap().clone())
    };

    assert_eq!(
        error(add(&workspace, &agent, ["ENG-1", "relates_to", "OPS-1"])),
        missing("OPS-1")
    );

    // Without the relation, the hidden task looks like a missing one.
    for (key, kind) in [("OPS-1", "relates_to"), ("OPS-9", "blocked_by")] {
        assert_eq!(
            error(remove(&workspace, &agent, ["ENG-1", kind, key])),
            missing(key)
        );
    }

    // The reply shows the task that the caller can read, from both sides.
    let left = remove(&workspace, &agent, ["OPS-1", "blocks", "ENG-1"]).unwrap();

    assert_eq!(names(&left), [("duplicates", "OPS-2")]);

    let left = remove(&workspace, &agent, ["ENG-1", "duplicates", "OPS-2"]).unwrap();

    assert_eq!(names(&left), []);
    assert_eq!(
        error(list(&workspace, &agent, &json!({"task": "OPS-1"}))),
        missing("OPS-1")
    );
}

#[test]
fn the_links_come_in_pages_from_the_oldest() {
    let workspace = with_lanes();
    let human = workspace.human();

    add_tasks(&workspace, 6);

    for other in ["ENG-4", "ENG-2", "ENG-6", "ENG-3", "ENG-5"] {
        add(&workspace, &human, ["ENG-1", "relates_to", other]).unwrap();
    }

    let mut request = json!({"task": "ENG-1", "limit": 2});
    let mut found = Vec::new();

    loop {
        let page = list(&workspace, &human, &request).unwrap();

        found.extend(page.items.iter().map(|link| link.task.key.clone()));

        match page.next_cursor {
            Some(cursor) => request["after"] = cursor.into(),
            None => break,
        }
    }

    assert_eq!(found, ["ENG-4", "ENG-2", "ENG-6", "ENG-3", "ENG-5"]);

    request["task"] = "ENG-2".into();

    let error = list(&workspace, &human, &request).unwrap_err();

    assert_eq!(error.code, "cursor_mismatch");
}

/// A cursor is only encoded, so the caller can read it.
#[test]
fn a_cursor_after_a_hidden_task_has_only_the_values_of_its_row() {
    let workspace = with_lanes();
    let human = workspace.human();
    let agent = workspace.agent();

    add_tasks(&workspace, 2);

    // Two relations of one pair, one of an other task, and a sub-task.
    for _ in 0..2 {
        create(&workspace, "OPS", &json!({}));
    }

    create(&workspace, "OPS", &json!({"parent": "ENG-1"}));

    for [kind, other] in [
        ["blocks", "OPS-1"],
        ["relates_to", "OPS-1"],
        ["blocked_by", "OPS-2"],
        ["relates_to", "ENG-2"],
    ] {
        add(&workspace, &human, ["ENG-1", kind, other]).unwrap();
    }

    workspace.give_agent(Level::Read, workspace.lane_scope("ENG"));

    let mut request = json!({"task": "ENG-1", "limit": 1});
    let mut found = Vec::new();

    loop {
        let page = list(&workspace, &agent, &request).unwrap();
        let [(kind, key)] = names(&page)[..] else {
            panic!("the page has one link");
        };

        found.push(format!("{kind} {key}"));

        let Some(cursor) = page.next_cursor.clone() else {
            break;
        };

        if key.starts_with("OPS") {
            let text = BASE64_URL_SAFE_NO_PAD.decode(&cursor).unwrap();
            let text = String::from_utf8(text).unwrap();

            // Each identifier of the tests starts with zeros.
            for hidden in [NOW.unix_millis().to_string().as_str(), "00000000-"] {
                assert!(!text.contains(hidden), "{text}");
            }
        }

        request["after"] = cursor.into();
    }

    assert_eq!(
        found,
        [
            "relates_to ENG-2",
            "blocks OPS-1",
            "relates_to OPS-1",
            "blocked_by OPS-2",
            "parent_of OPS-3",
        ]
    );
}

/// A relation that is gone has no row, but its events stay.
#[test]
fn the_events_of_a_relation_need_read_on_both_tasks() {
    let workspace = with_lanes();
    let human = workspace.human();
    let relation = ["ENG-1", "duplicates", "OPS-1"];

    create(&workspace, "ENG", &json!({}));
    create(&workspace, "OPS", &json!({}));
    add(&workspace, &human, relation).unwrap();
    remove(&workspace, &human, relation).unwrap();

    let events = |by: &Sender| {
        let request = read(&json!({"type": "relation"})).unwrap();

        list_events(workspace.context(), by, request)
            .result
            .unwrap()
            .items
    };

    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));
    assert_eq!(events(&workspace.agent()), []);
    workspace.give_agent(Level::Read, workspace.lane_scope("OPS"));

    let found = events(&workspace.agent());
    let [added, removed] = &found[..] else {
        panic!("two events: {found:?}");
    };

    assert_eq!(added.event_type, "relation.added");
    assert_eq!(removed.event_type, "relation.removed");
    assert_eq!(removed.lanes.len(), 2);
    assert_eq!(added.changes["type"].new, "duplicates");
    assert_eq!(added.changes["type"].old, Value::Null);

    for (field, change) in &added.changes {
        assert_eq!(removed.changes[field].old, change.new, "{field}");
        assert_eq!(removed.changes[field].new, Value::Null, "{field}");
    }

    assert_eq!(events(&human), found);
}

#[test]
fn the_stored_form_of_the_events_of_a_relation_does_not_change() {
    let workspace = with_lanes();
    let human = workspace.human();
    let relation = ["ENG-1", "spawned_from", "OPS-1"];
    let source = create(&workspace, "ENG", &json!({})).id;
    let target = create(&workspace, "OPS", &json!({})).id;

    add(&workspace, &human, relation).unwrap();
    remove(&workspace, &human, relation).unwrap();

    assert_eq!(
        stored_changes(&workspace, "relation.added"),
        format!(
            r#"{{"type":{{"old":null,"new":"spawned_from"}},"source":{{"old":null,"new":"{source}"}},"#
        ) + &format!(
            r#""target":{{"old":null,"new":"{target}"}},"created_at":{{"old":null,"new":1800000000000}}}}"#
        )
    );
    assert_eq!(
        stored_changes(&workspace, "relation.removed"),
        format!(
            r#"{{"type":{{"old":"spawned_from","new":null}},"source":{{"old":"{source}","new":null}},"#
        ) + &format!(
            r#""target":{{"old":"{target}","new":null}},"created_at":{{"old":1800000000000,"new":null}}}}"#
        )
    );
}

#[test]
fn a_request_reports_its_format_mistakes() {
    use trasker_operations::work::{AddRelation, CreateTask, RemoveRelation};

    // Only the tracker changes the relations of the type `mentions`.
    for kind in ["mentions", "mentioned_by"] {
        let wrong = json!({"task": "ENG-1", "type": kind, "other": "ENG"});
        let mistakes = [
            read::<AddRelation>(&wrong).unwrap_err(),
            read::<RemoveRelation>(&wrong).unwrap_err(),
        ];

        for mistakes in mistakes {
            assert_eq!(Vec::from_iter(mistakes.fields()), ["other", "type"]);
        }
    }

    let empty = read::<AddRelation>(&json!({})).unwrap_err();

    assert_eq!(Vec::from_iter(empty.fields()), ["other", "task", "type"]);

    let new = json!({"lane": "ENG", "title": "One", "blocks": ["ENG"], "mentions": ["ENG-1"]});
    let mistakes = read::<CreateTask>(&new).unwrap_err();

    assert_eq!(Vec::from_iter(mistakes.fields()), ["blocks", "mentions"]);
}

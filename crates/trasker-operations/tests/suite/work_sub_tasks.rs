//! Parents and sub-tasks: no open work stays below closed work.

use serde_json::{Value, json};
use trasker_domain::{
    ActorId,
    access::{Handle, Level},
    events::{Event, EventNumber},
};
use trasker_operations::{
    Sender,
    events::list_events,
    store::Store,
    work::{
        add_relation, create_task, list_relations, set_task_status, show_task, take_task,
        update_task,
    },
};
use trasker_protocol::{ErrorBody, ErrorClass, Page, Task, TaskLink, TaskOrKey};

use crate::common::{TestWorkspace, all_events, read, stored_changes};

type Reply = Result<TaskOrKey, ErrorBody>;

/// The lanes `ENG` and `OPS`, without tasks.
fn with_lanes() -> TestWorkspace {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");
    workspace.add_lane("OPS");

    workspace
}

fn try_create(workspace: &TestWorkspace, by: &Sender, lane: &str, parent: Option<&str>) -> Reply {
    let request = json!({"lane": lane, "title": format!("Work in {lane}"), "parent": parent});

    create_task(workspace.context(), by, read(&request).unwrap())
        .result
        .map_err(|error| error.body())
}

/// Makes a task as the human, and gives its key.
fn create(workspace: &TestWorkspace, lane: &str, parent: Option<&str>) -> String {
    full(try_create(workspace, &workspace.human(), lane, parent)).key
}

/// `ENG-1` is above `OPS-1`, which is above `ENG-2`.
fn add_chain(workspace: &TestWorkspace) {
    create(workspace, "ENG", None);
    create(workspace, "OPS", Some("ENG-1"));
    create(workspace, "ENG", Some("OPS-1"));
}

fn full(reply: Reply) -> Task {
    match reply.unwrap() {
        TaskOrKey::Task(task) => *task,
        TaskOrKey::Key { key } => unreachable!("the caller can read {key}"),
    }
}

fn show(workspace: &TestWorkspace, by: &Sender, task: &str) -> Task {
    show_task(
        workspace.context(),
        by,
        read(&json!({"task": task})).unwrap(),
    )
    .result
    .unwrap()
}

fn status_type(workspace: &TestWorkspace, task: &str) -> Value {
    json!(show(workspace, &workspace.human(), task).status.status_type)
}

/// Adds the version that the task has now.
fn with_version(workspace: &TestWorkspace, task: &str, mut request: Value) -> Value {
    request["task"] = task.into();
    request["version"] = show(workspace, &workspace.human(), task).version.into();

    request
}

fn set_parent(workspace: &TestWorkspace, by: &Sender, task: &str, parent: Option<&str>) -> Reply {
    let request = with_version(workspace, task, json!({"parent": parent}));

    update_task(workspace.context(), by, read(&request).unwrap())
        .result
        .map_err(|error| error.body())
}

fn set_status(workspace: &TestWorkspace, by: &Sender, task: &str, status: &Value) -> Reply {
    let request = with_version(workspace, task, status.clone());

    set_task_status(workspace.context(), by, read(&request).unwrap())
        .result
        .map_err(|error| error.body())
}

fn close(workspace: &TestWorkspace, task: &str) -> Reply {
    set_status(
        workspace,
        &workspace.human(),
        task,
        &json!({"status_type": "done"}),
    )
}

fn cancel_all() -> Value {
    json!({"status_type": "canceled", "cancel_sub_tasks": true})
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

fn actor(workspace: &TestWorkspace, handle: &Handle) -> ActorId {
    let reader = workspace.test.store.reader().unwrap();

    reader.actor_by_handle(handle).unwrap().unwrap().id()
}

/// Gives the agent a level in both lanes.
fn give_both(workspace: &TestWorkspace, [eng, ops]: [Level; 2]) {
    workspace.give_agent(eng, workspace.lane_scope("ENG"));
    workspace.give_agent(ops, workspace.lane_scope("OPS"));
}

fn codes(reply: Reply) -> (ErrorClass, String) {
    let error = reply.unwrap_err();

    (error.class, error.code)
}

fn refused(code: &str) -> (ErrorClass, String) {
    (ErrorClass::Refused, code.to_owned())
}

#[test]
fn a_task_can_have_a_parent_in_any_lane_and_lose_it_again() {
    let workspace = with_lanes();
    let human = workspace.human();

    create(&workspace, "ENG", None);

    let created = full(try_create(&workspace, &human, "OPS", Some("ENG-1")));
    let parent = created.parent.unwrap();

    assert_eq!(parent.key, "ENG-1");
    assert_eq!(parent.title.as_deref(), Some("Work in ENG"));
    assert!(parent.is_open);

    let without = full(set_parent(&workspace, &human, "OPS-1", None));

    assert_eq!(without.parent, None);
    assert!(without.version > created.version);

    let again = full(set_parent(&workspace, &human, "OPS-1", Some("ENG-1")));

    assert_eq!(again.parent.unwrap().key, "ENG-1");

    // The same parent is not a change.
    let same = events_of(&workspace, || {
        let same = full(set_parent(&workspace, &human, "OPS-1", Some("ENG-1")));

        assert_eq!(same.version, again.version);
    });

    assert_eq!(same, []);
}

#[test]
fn an_empty_parent_is_refused() {
    use trasker_operations::work::{CreateTask, UpdateTask};

    let update = json!({"task": "ENG-1", "version": 1, "parent": ""});
    let create = json!({"lane": "ENG", "title": "Work", "parent": ""});

    assert!(read::<UpdateTask>(&update).is_err());
    assert!(read::<CreateTask>(&create).is_err());
}

#[test]
fn a_conflict_names_the_new_parent() {
    let workspace = with_lanes();
    let human = workspace.human();

    add_chain(&workspace);

    let old = with_version(&workspace, "ENG-2", json!({"priority": "high"}));

    set_parent(&workspace, &human, "ENG-2", Some("ENG-1")).unwrap();

    let conflict = update_task(workspace.context(), &human, read(&old).unwrap());
    let conflict = conflict.result.unwrap_err().body();

    assert_eq!(conflict.code, "version_conflict");
    assert_eq!(conflict.details["changes"][0]["fields"], json!(["parent"]));
}

#[test]
fn a_loop_of_parents_names_only_the_tasks_that_the_caller_reads() {
    let workspace = with_lanes();

    add_chain(&workspace);
    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));

    let hidden = show(&workspace, &workspace.human(), "OPS-1").id.to_string();

    for (by, expected) in [
        (workspace.human(), vec!["ENG-1", "ENG-2", "OPS-1"]),
        (workspace.agent(), vec!["ENG-1", "ENG-2"]),
    ] {
        let error = set_parent(&workspace, &by, "ENG-1", Some("ENG-2")).unwrap_err();
        let mut keys: Vec<_> = error.details["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| task["key"].as_str().unwrap())
            .collect();

        keys.sort_unstable();
        assert_eq!(
            (error.class, error.code.as_str()),
            (ErrorClass::Refused, "loop")
        );
        assert_eq!(keys, expected);

        let text = serde_json::to_string(&error).unwrap();

        for sign in ["OPS", hidden.as_str()] {
            assert_eq!(text.contains(sign), expected.len() == 3, "{text}");
        }
    }

    let itself = set_parent(&workspace, &workspace.human(), "ENG-1", Some("ENG-1"));

    assert_eq!(codes(itself), refused("loop"));
}

#[test]
fn a_parent_waits_for_its_open_sub_tasks() {
    let workspace = with_lanes();

    add_chain(&workspace);

    let events = events_of(&workspace, || {
        for (status, can_cancel) in [
            (json!({"status_type": "done"}), false),
            (
                json!({"status_type": "done", "cancel_sub_tasks": true}),
                false,
            ),
            // To cancel the task is not a choice to cancel its sub-tasks.
            (json!({"status_type": "canceled"}), true),
        ] {
            let error = set_status(&workspace, &workspace.human(), "ENG-1", &status).unwrap_err();

            assert_eq!(error.class, ErrorClass::Refused);
            assert_eq!(error.code, "sub_tasks_open");
            assert_eq!(error.details["sub_tasks"][0]["key"], "OPS-1");
            assert_eq!(error.details["sub_tasks"][1]["key"], "ENG-2");
            assert_eq!(error.message.contains("--cancel-sub-tasks"), can_cancel);
        }
    });

    assert_eq!(events, []);

    // Other changes do not wait.
    let active = json!({"status_type": "active"});

    full(set_status(&workspace, &workspace.human(), "ENG-1", &active));

    for task in ["ENG-2", "OPS-1", "ENG-1"] {
        full(close(&workspace, task));
    }
}

#[test]
fn a_canceled_parent_cancels_and_releases_all_open_work_below_it() {
    let workspace = with_lanes();
    let human = workspace.human();

    add_chain(&workspace);
    create(&workspace, "ENG", Some("ENG-1"));
    full(close(&workspace, "ENG-3"));
    create(&workspace, "ENG", None);

    // ENG-4 waits for two tasks that go together.
    for blocker in ["ENG-2", "OPS-1"] {
        let request = json!({"task": blocker, "type": "blocks", "other": "ENG-4"});

        add_relation(workspace.context(), &human, read(&request).unwrap())
            .result
            .unwrap();
    }

    take_task(
        workspace.context(),
        &human,
        read(&json!({"task": "ENG-2"})).unwrap(),
    )
    .result
    .unwrap();

    let events = events_of(&workspace, || {
        full(set_status(&workspace, &human, "ENG-1", &cancel_all()));
    });

    assert_eq!(
        types(&events),
        [
            // ENG-2
            "task.status_changed",
            "task.sub_tasks_closed",
            "task.released",
            // OPS-1
            "task.status_changed",
            "task.unblocked",
            "task.sub_tasks_closed",
            // ENG-1
            "task.status_changed",
        ]
    );

    for task in ["ENG-1", "ENG-2", "OPS-1"] {
        assert_eq!(status_type(&workspace, task), "canceled");
    }

    assert_eq!(show(&workspace, &human, "ENG-2").assignee, None);
    // It was closed before.
    assert_eq!(status_type(&workspace, "ENG-3"), "done");
}

#[test]
fn a_caller_needs_work_on_each_sub_task_that_it_cancels() {
    for level in [Level::Read, Level::Comment] {
        let workspace = with_lanes();

        add_chain(&workspace);
        give_both(&workspace, [Level::Work, level]);

        let events = events_of(&workspace, || {
            let error = set_status(&workspace, &workspace.agent(), "ENG-1", &cancel_all());
            let error = error.unwrap_err();

            assert_eq!(error.class, ErrorClass::Denied);
            assert_eq!(error.details["scope"]["key"], "OPS");
        });

        assert_eq!(events, []);

        workspace.give_agent(Level::Work, workspace.lane_scope("OPS"));
        full(set_status(
            &workspace,
            &workspace.agent(),
            "ENG-1",
            &cancel_all(),
        ));
    }
}

#[test]
fn a_choice_to_cancel_sub_tasks_has_no_effect_for_a_different_status_type() {
    for level in [None, Some(Level::Read), Some(Level::Work)] {
        let workspace = with_lanes();
        let agent = workspace.agent();
        let with_choice = |status_type: &str| {
            let status = json!({"status_type": status_type, "cancel_sub_tasks": true});

            set_status(&workspace, &agent, "ENG-1", &status)
        };

        add_chain(&workspace);
        workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));

        if let Some(level) = level {
            workspace.give_agent(level, workspace.lane_scope("OPS"));
        }

        assert_eq!(
            json!(full(with_choice("active")).status.status_type),
            "active"
        );

        let refused = with_choice("done").unwrap_err();

        assert_eq!(refused.code, "sub_tasks_open");
        assert!(refused.message.contains("Close the sub-tasks first"));
        assert_eq!(status_type(&workspace, "OPS-1"), "todo");
    }
}

/// The key of a direct sub-task is not secret, but a deeper one is only a number.
#[test]
fn a_hidden_sub_task_stops_its_parent_and_shows_almost_nothing() {
    let workspace = with_lanes();

    workspace.add_lane("HR");
    create(&workspace, "ENG", None);
    create(&workspace, "OPS", Some("ENG-1"));
    create(&workspace, "HR", Some("OPS-1"));
    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));

    for status in [json!({"status_type": "done"}), cancel_all()] {
        let error = set_status(&workspace, &workspace.agent(), "ENG-1", &status).unwrap_err();

        assert_eq!(error.code, "sub_tasks_open");
        assert_eq!(
            error.details["sub_tasks"],
            json!([{"key": "OPS-1", "id": null}])
        );
        assert_eq!(error.details["hidden_sub_tasks"], 1);
        assert!(!format!("{error:?}").contains("HR"));
    }

    assert_eq!(status_type(&workspace, "HR-1"), "todo");
}

#[test]
fn no_open_task_comes_below_a_closed_one() {
    let workspace = with_lanes();
    let human = workspace.human();

    add_chain(&workspace);
    create(&workspace, "ENG", None);

    for task in ["ENG-2", "OPS-1"] {
        full(close(&workspace, task));
    }

    let create = try_create(&workspace, &human, "ENG", Some("OPS-1"));
    let update = set_parent(&workspace, &human, "ENG-3", Some("OPS-1"));
    let reopen = set_status(&workspace, &human, "ENG-2", &json!({"status_type": "todo"}));

    for reply in [create, update, reopen] {
        let error = reply.unwrap_err();

        assert_eq!(error.class, ErrorClass::Refused);
        assert_eq!(error.code, "parent_closed");
        assert_eq!(error.details["parent"], "OPS-1");
    }

    // A closed task can be there.
    full(close(&workspace, "ENG-3"));
    full(set_parent(&workspace, &human, "ENG-3", Some("OPS-1")));

    // From the top, each one can open again.
    for task in ["OPS-1", "ENG-2"] {
        let open = json!({"status_type": "todo"});

        full(set_status(&workspace, &human, task, &open));
    }
}

#[test]
fn a_parent_needs_work_on_both_sides() {
    let workspace = with_lanes();
    let agent = workspace.agent();

    create(&workspace, "ENG", None);
    create(&workspace, "OPS", None);
    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));

    let hidden = || {
        [
            try_create(&workspace, &agent, "ENG", Some("OPS-1")),
            set_parent(&workspace, &agent, "ENG-1", Some("OPS-1")),
        ]
    };

    for reply in hidden() {
        assert_eq!(codes(reply), (ErrorClass::NotFound, "not_found".to_owned()));
    }

    workspace.give_agent(Level::Comment, workspace.lane_scope("OPS"));

    for reply in hidden() {
        let error = reply.unwrap_err();

        assert_eq!(error.code, "access_denied");
        assert_eq!(error.details["scope"]["key"], "OPS");
    }

    // The other way: `submit` is sufficient for the lane of a new sub-task.
    let submits = with_lanes();

    create(&submits, "ENG", None);
    give_both(&submits, [Level::Work, Level::Submit]);

    let created = try_create(&submits, &submits.agent(), "OPS", Some("ENG-1"));

    assert_eq!(
        created.unwrap(),
        TaskOrKey::Key {
            key: "OPS-1".to_owned()
        }
    );
}

#[test]
fn the_parent_learns_when_its_last_open_sub_task_is_gone() {
    let workspace = with_lanes();
    let human = workspace.human();
    let system = actor(&workspace, &Handle::system());

    create(&workspace, "ENG", None);
    create(&workspace, "OPS", None);

    for _ in 0..3 {
        create(&workspace, "ENG", Some("ENG-1"));
    }

    let first = events_of(&workspace, || {
        full(close(&workspace, "ENG-2"));
        full(set_parent(&workspace, &human, "ENG-3", Some("OPS-1")));
    });

    assert_eq!(
        types(&first),
        ["task.status_changed", "task.parent_changed"]
    );

    let by_status = events_of(&workspace, || {
        full(close(&workspace, "ENG-4"));
    });
    let by_parent = events_of(&workspace, || {
        full(set_parent(&workspace, &human, "ENG-3", None));
    });

    for (events, cause, parent) in [
        (by_status, "task.status_changed", "ENG-1"),
        (by_parent, "task.parent_changed", "OPS-1"),
    ] {
        assert_eq!(types(&events), [cause, "task.sub_tasks_closed"]);

        let [cause, closed] = events.try_into().unwrap();

        assert_eq!(closed.cause.actor, system);
        assert_eq!(closed.cause.caused_by, Some(cause.id));

        let request = json!({"type": ["task.sub_tasks_closed"], "subject": [parent]});
        let listed = list_events(workspace.context(), &human, read(&request).unwrap());
        let listed = listed.result.unwrap();

        assert_eq!(listed.items[0].id, closed.id.as_uuid());
    }

    // The tracker does not move or change the parent.
    let parent = show(&workspace, &human, "ENG-1");

    assert_eq!(status_type(&workspace, "ENG-1"), "todo");
    assert_eq!(parent.created_at, parent.updated_at);

    // A closed sub-task that leaves was not open.
    let leaves = events_of(&workspace, || {
        full(set_parent(&workspace, &human, "ENG-2", None));
    });

    assert_eq!(types(&leaves), ["task.parent_changed"]);
}

fn links(workspace: &TestWorkspace, by: &Sender, task: &str) -> Page<TaskLink> {
    list_relations(
        workspace.context(),
        by,
        read(&json!({"task": task})).unwrap(),
    )
    .result
    .unwrap()
}

#[test]
fn the_links_of_a_task_contain_its_parent_and_its_sub_tasks() {
    let workspace = with_lanes();

    add_chain(&workspace);
    create(&workspace, "ENG", None);

    let relation = json!({"task": "OPS-1", "type": "blocks", "other": "ENG-3"});

    add_relation(
        workspace.context(),
        &workspace.human(),
        read(&relation).unwrap(),
    )
    .result
    .unwrap();

    let page = links(&workspace, &workspace.human(), "OPS-1");
    let names: Vec<_> = page
        .items
        .iter()
        .map(|link| (link.link_type.name(), link.task.key.as_str()))
        .collect();

    assert_eq!(names.len(), 3);

    for link in [
        ("sub_task_of", "ENG-1"),
        ("parent_of", "ENG-2"),
        ("blocks", "ENG-3"),
    ] {
        assert!(names.contains(&link), "{link:?}");
    }

    // A hidden one shows only its key and whether it is open, also as a parent.
    workspace.give_agent(Level::Read, workspace.lane_scope("ENG"));

    let hidden = links(&workspace, &workspace.agent(), "ENG-1")
        .items
        .remove(0);
    let parent = show(&workspace, &workspace.agent(), "ENG-2")
        .parent
        .unwrap();

    assert_eq!(hidden.link_type.name(), "parent_of");

    for task in [hidden.task, parent] {
        assert_eq!(task.key, "OPS-1");
        assert!(task.is_open);
        assert_eq!((task.id, task.title, task.status), (None, None, None));
    }
}

#[test]
fn a_page_of_links_can_end_between_two_sub_tasks() {
    let workspace = with_lanes();
    let human = workspace.human();

    create(&workspace, "ENG", None);

    for _ in 0..3 {
        create(&workspace, "OPS", Some("ENG-1"));
    }

    let mut after = None;
    let mut keys = Vec::new();

    loop {
        let request = json!({"task": "ENG-1", "limit": 1, "after": after});
        let page = list_relations(workspace.context(), &human, read(&request).unwrap());
        let page = page.result.unwrap();

        keys.extend(page.items.into_iter().map(|link| link.task.key));
        after = page.next_cursor;

        if after.is_none() {
            break;
        }
    }

    assert_eq!(keys, ["OPS-1", "OPS-2", "OPS-3"]);
}

#[test]
fn only_an_update_changes_the_parent() {
    use trasker_operations::work::AddRelation;

    for name in ["parent_of", "sub_task_of"] {
        let request = json!({"task": "ENG-1", "type": name, "other": "ENG-2"});

        assert!(read::<AddRelation>(&request).is_err());
    }
}

/// See `the_stored_form_of_an_event_does_not_change`.
#[test]
fn the_stored_form_of_the_parent_events_does_not_change() {
    let workspace = with_lanes();
    let human = workspace.human();

    create(&workspace, "ENG", None);
    create(&workspace, "ENG", Some("ENG-1"));

    let parent = show(&workspace, &human, "ENG-1").id;

    full(set_parent(&workspace, &human, "ENG-2", None));

    assert_eq!(
        stored_changes(&workspace, "task.parent_changed"),
        format!(r#"{{"parent":{{"old":"{parent}","new":null}}}}"#)
    );
    assert_eq!(
        stored_changes(&workspace, "task.sub_tasks_closed"),
        r#"{"has_open_sub_tasks":{"old":true,"new":false}}"#
    );
}

#[test]
fn the_error_for_open_sub_tasks_says_what_to_do() {
    let workspace = with_lanes();

    add_chain(&workspace);

    assert_eq!(
        close(&workspace, "ENG-1").unwrap_err().message,
        "ENG-1 has open sub-tasks: OPS-1, ENG-2. Close the sub-tasks first."
    );
}

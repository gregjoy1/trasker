//! The list of events: its order, its filters, and who can read each event.

use serde_json::{Value, json};
use trasker_domain::{
    access::{Handle, Level, Scope},
    events::EventType,
};
use trasker_operations::{
    Sender,
    events::list_events,
    store::Store,
    work::{create_label, create_task, set_task_status, update_task},
};
use trasker_protocol::{ErrorBody, ErrorClass, Event, Page, TaskOrKey};

use crate::common::{TestWorkspace, all_events, change_store, read};

fn list(
    workspace: &TestWorkspace,
    sender: &Sender,
    request: &Value,
) -> Result<Page<Event>, ErrorBody> {
    list_events(workspace.context(), sender, read(request).unwrap())
        .result
        .map_err(|error| error.body())
}

fn as_human(workspace: &TestWorkspace, request: &Value) -> Vec<Event> {
    list(workspace, &workspace.human(), request).unwrap().items
}

fn as_agent(workspace: &TestWorkspace, request: &Value) -> Vec<Event> {
    list(workspace, &workspace.agent(), request).unwrap().items
}

/// Makes a task, and gives its identifier.
fn add(workspace: &TestWorkspace, lane: &str, title: &str) -> String {
    let request = json!({"lane": lane, "title": title});
    let created = create_task(
        workspace.context(),
        &workspace.human(),
        read(&request).unwrap(),
    );

    match created.result.unwrap() {
        TaskOrKey::Task(task) => task.id.to_string(),
        TaskOrKey::Key { key } => key,
    }
}

fn add_label(workspace: &TestWorkspace, lane: &str, name: &str) {
    let request = json!({"lane": lane, "name": name});

    create_label(
        workspace.context(),
        &workspace.human(),
        read(&request).unwrap(),
    )
    .result
    .unwrap();
}

/// Changes the content of a task without a check for lost changes.
fn change(workspace: &TestWorkspace, task: &str, values: &Value) {
    let mut request = values.clone();

    request["task"] = task.into();
    request["version"] = version(workspace, task).into();
    update_task(
        workspace.context(),
        &workspace.human(),
        read(&request).unwrap(),
    )
    .result
    .unwrap();
}

fn set_status(workspace: &TestWorkspace, task: &str, status_type: &str) {
    let version = version(workspace, task);
    let request = json!({"task": task, "status_type": status_type, "version": version});

    set_task_status(
        workspace.context(),
        &workspace.human(),
        read(&request).unwrap(),
    )
    .result
    .unwrap();
}

/// The number of the last event of a task.
fn version(workspace: &TestWorkspace, task: &str) -> i64 {
    let request = json!({"subject": task, "newest_first": true, "limit": 1});

    as_human(workspace, &request)[0].number
}

fn numbers(events: &[Event]) -> Vec<i64> {
    events.iter().map(|event| event.number).collect()
}

fn types(events: &[Event]) -> Vec<&str> {
    events
        .iter()
        .map(|event| event.event_type.as_str())
        .collect()
}

fn subjects(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .map(|event| event.subject.id.to_string())
        .collect()
}

fn problem(request: &Value) -> String {
    let mistakes = read::<trasker_operations::events::ListEvents>(request).unwrap_err();

    mistakes.to_string()
}

#[test]
fn the_events_are_in_the_order_of_their_numbers_in_both_directions() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");
    add(&workspace, "ENG", "One");

    let all: Vec<_> = all_events(&workspace)
        .iter()
        .map(|event| event.number.get())
        .collect();

    for newest_first in [false, true] {
        let mut request = json!({"newest_first": newest_first, "limit": 4});
        let mut found = Vec::new();

        loop {
            let page = list(&workspace, &workspace.human(), &request).unwrap();

            assert!(page.items.len() <= 4);
            found.extend(numbers(&page.items));

            match page.next_cursor {
                Some(cursor) => request["after"] = cursor.into(),
                None => break,
            }
        }

        if newest_first {
            found.reverse();
        }

        assert_eq!(found, all, "{newest_first}");
    }
}

#[test]
fn an_event_must_match_each_kind_of_filter_and_one_value_of_it() {
    let workspace = TestWorkspace::new();

    for lane in ["ENG", "OPS", "WEB"] {
        workspace.add_lane(lane);
    }

    let eng = add(&workspace, "ENG", "Eng");
    let ops = add(&workspace, "OPS", "Ops");
    let web = add(&workspace, "WEB", "Web");
    let found = |request: Value| subjects(&as_human(&workspace, &request));

    assert_eq!(
        found(json!({"type": "task"})),
        [eng.clone(), ops.clone(), web.clone()]
    );
    assert_eq!(
        found(json!({"type": "task", "lane": ["WEB", "ENG"]})),
        [eng.clone(), web.clone()]
    );
    assert_eq!(
        found(json!({"subject": ["OPS-1", web.as_str()]})),
        [ops.clone(), web]
    );
    assert_eq!(
        found(json!({"type": "task", "lane": ["ENG", "OPS"], "subject": ["OPS-1", "WEB-1"]})),
        [ops]
    );
    assert_eq!(found(json!({"type": "lane", "subject": "ENG-1"})), [""; 0]);

    // A lane concerns its own event, its statuses and its tasks.
    let in_lane = as_human(&workspace, &json!({"lane": "ENG"}));

    assert_eq!(in_lane.len(), 1 + 7 + 1);
    assert_eq!(in_lane.last().unwrap().subject.id.to_string(), eng);
}

#[test]
fn a_group_matches_each_type_of_its_object() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");
    add(&workspace, "ENG", "One");

    let found = |filter: Value| {
        let events = as_human(&workspace, &json!({"type": filter, "limit": 200}));

        types(&events)
            .into_iter()
            .map(ToOwned::to_owned)
            .collect::<Vec<_>>()
    };

    change(&workspace, "ENG-1", &json!({"title": "Two"}));
    set_status(&workspace, "ENG-1", "done");

    for filter in ["task", "task.*"] {
        assert_eq!(
            found(json!(filter)),
            ["task.created", "task.updated", "task.status_changed"],
            "{filter}"
        );
    }

    assert_eq!(
        found(json!(["task", "lane.created", "lane"])),
        [
            "lane.created",
            "task.created",
            "task.updated",
            "task.status_changed"
        ]
    );
    assert_eq!(found(json!("task.updated")), ["task.updated"]);
    assert_eq!(found(json!("status")), ["status.created"; 7]);

    // Without a filter, no type is missing.
    let all: Vec<_> = all_events(&workspace)
        .iter()
        .map(|event| event.data.event_type().name())
        .collect();

    assert_eq!(types(&as_human(&workspace, &json!({"limit": 200}))), all);
}

#[test]
fn an_unknown_type_is_refused_with_the_permitted_values() {
    for wrong in [
        "",
        "*",
        "*.created",
        "task.",
        "task.*_changed",
        "task.*.*",
        "task.unknown",
        "tasks",
        "Task",
        "task ",
        "task.created:done",
        "task.status_changed:",
        "task.status_changed:closed",
        "task.status_changed:Done",
        "task.status_changed:done:done",
        "task:done",
        "task.*:done",
    ] {
        let problem = problem(&json!({"type": ["task", wrong]}));

        assert!(problem.starts_with("type has the unknown value"), "{wrong}");
        assert!(problem.contains("task.created"));
        assert!(problem.contains("The groups are: "));
    }
}

#[test]
fn an_event_has_all_its_values_and_names_other_objects_only_by_identifier() {
    let workspace = TestWorkspace::new();
    let Scope::Lane(lane) = workspace.add_lane("ENG") else {
        panic!("a lane has its own scope");
    };
    let task = add(&workspace, "ENG", "Fix login");
    let events = as_human(&workspace, &json!({"subject": "ENG-1"}));
    let event = serde_json::to_value(&events[0]).unwrap();
    let stored = all_events(&workspace).pop().unwrap();
    let linked = |id: &dyn ToString| json!({"id": id.to_string()});
    let created = |value: Value| json!({"old": null, "new": value});
    let status = event["changes"]["status"]["new"]["id"].clone();

    assert_eq!(
        event,
        json!({
            "format_version": 1,
            "number": stored.number.get(),
            "id": stored.id.to_string(),
            "occurred_at": "2027-01-15T08:00:00.000Z",
            "actor": linked(&stored.cause.actor),
            "session": "worker 1",
            "token": linked(&stored.cause.token.unwrap().0),
            "token_kind": "human",
            "type": "task.created",
            "subject": linked(&task),
            "lanes": [linked(&lane)],
            "changes": {
                "key": created(json!("ENG-1")),
                "title": created(json!("Fix login")),
                "description": created(Value::Null),
                "description_origin": created(Value::Null),
                "lane": created(linked(&lane)),
                "status": created(json!({"id": status})),
                "status_type": created(json!("todo")),
                "priority": created(json!("medium")),
                "due_at": created(Value::Null),
                "labels": created(json!([])),
                "parent": created(Value::Null),
                "origin": created(json!("internal")),
                "external_ref": created(Value::Null),
                "metadata": created(json!({})),
                "created_by": created(linked(&stored.cause.actor)),
                "created_at": created(json!("2027-01-15T08:00:00.000Z")),
            },
            "caused_by": null,
            "request_id": null,
        })
    );
}

#[test]
fn a_status_type_in_the_filter_is_the_new_one() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    let [first, second] = ["One", "Two"].map(|title| add(&workspace, "ENG", title));

    set_status(&workspace, "ENG-1", "active");
    set_status(&workspace, "ENG-1", "done");
    set_status(&workspace, "ENG-2", "canceled");
    // The old type is `done`.
    set_status(&workspace, "ENG-1", "active");

    let found = |filter: Value| {
        as_human(&workspace, &json!({"type": filter}))
            .iter()
            .map(|event| {
                let new = event
                    .changes
                    .get("status_type")
                    .map_or(&Value::Null, |change| &change.new);

                (event.subject.id.to_string(), new.clone())
            })
            .collect::<Vec<_>>()
    };

    assert_eq!(
        found(json!("task.status_changed:done")),
        [(first.clone(), json!("done"))]
    );
    assert_eq!(
        found(json!([
            "task.status_changed:done",
            "task.status_changed:canceled"
        ])),
        [(first.clone(), json!("done")), (second, json!("canceled"))]
    );
    assert_eq!(found(json!("task.status_changed:review")), []);
    // Each value stands alone.
    assert_eq!(
        found(json!(["task.status_changed:done", "task.status_changed"])).len(),
        4
    );
    assert_eq!(
        found(json!(["task.status_changed:done", "lane.created"])).len(),
        2
    );
}

#[test]
fn a_change_has_only_its_fields_with_the_old_and_the_new_value() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");
    add(&workspace, "ENG", "One");
    change(
        &workspace,
        "ENG-1",
        &json!({"title": "Two", "priority": "high", "due_at": "2027-02-01T09:00:00+01:00"}),
    );
    set_status(&workspace, "ENG-1", "done");

    let events = as_human(&workspace, &json!({"subject": "ENG-1"}));
    let changes = |index: usize| serde_json::to_value(&events[index].changes).unwrap();
    let created = changes(0);
    let moved = changes(2);

    assert_eq!(
        changes(1),
        json!({
            "title": {"old": "One", "new": "Two"},
            "priority": {"old": "medium", "new": "high"},
            "due_at": {"old": null, "new": "2027-02-01T08:00:00.000Z"},
        })
    );
    assert_eq!(moved["status"]["old"], created["status"]["new"]);
    assert_ne!(moved["status"]["new"], moved["status"]["old"]);
    assert_eq!(moved["status_type"], json!({"old": "todo", "new": "done"}));
}

/// One row for each type of object in "Who can read and create other objects".
#[test]
fn a_caller_gets_only_the_events_that_it_can_read() {
    /// The workspace and its labels, and the own events of the agent.
    const WITHOUT_GRANTS: [(&str, usize); 4] =
        [("workspace", 1), ("label", 6), ("actor", 1), ("token", 1)];
    /// The label of the lane comes after the six labels of the workspace.
    const IN_LANE: &[(&str, usize)] = &[("grant", 1), ("lane", 1), ("status", 7), ("task", 1)];

    for (level, visible) in [
        (None, &[][..]),
        // `submit` shows the lane, but an event has all of it.
        (Some(Level::Submit), &[("grant", 1)][..]),
        (Some(Level::Read), IN_LANE),
        (Some(Level::Work), IN_LANE),
        (Some(Level::Admin), IN_LANE),
    ] {
        let workspace = TestWorkspace::new();
        let eng = workspace.add_lane("ENG");

        workspace.add_lane("HIDDEN");
        add_label(&workspace, "ENG", "visible");
        add_label(&workspace, "HIDDEN", "a hidden label");
        add(&workspace, "ENG", "Visible");
        add(&workspace, "HIDDEN", "A hidden title");

        if let Some(level) = level {
            workspace.give_agent(level, eng);
        }

        let events = as_agent(&workspace, &json!({"limit": 200}));
        let expected: usize = WITHOUT_GRANTS
            .iter()
            .chain(visible)
            .map(|(_, count)| count)
            .sum();

        let has_label = level.is_some_and(|level| level != Level::Submit);
        let labels = usize::from(has_label);

        for (object, count) in WITHOUT_GRANTS.iter().chain(visible) {
            let count = if *object == "label" {
                count + labels
            } else {
                *count
            };
            let group = as_agent(&workspace, &json!({"type": object, "limit": 200}));

            assert_eq!(group.len(), count, "{level:?} {object}");
        }

        assert_eq!(events.len(), expected + labels, "{level:?}");
        assert!(!serde_json::to_string(&events).unwrap().contains("hidden"));
        assert!(!serde_json::to_string(&events).unwrap().contains("HIDDEN"));
    }
}

#[test]
fn an_admin_reads_the_grants_of_its_scope() {
    let workspace = TestWorkspace::new();
    let [eng, ops] = ["ENG", "OPS"].map(|key| workspace.add_lane(key));
    let greg = workspace
        .test
        .store
        .reader()
        .unwrap()
        .actor_by_handle(&Handle::new("greg").unwrap())
        .unwrap()
        .unwrap()
        .id();
    let grants = |sender: &Sender| {
        list(&workspace, sender, &json!({"type": "grant"}))
            .unwrap()
            .items
            .len()
    };

    workspace.give_agent(Level::Admin, eng);
    workspace.give_agent(Level::Submit, ops);
    // A grant of a different actor in each lane.
    for lane in [eng, ops] {
        workspace.give(greg, Level::Read, lane);
    }

    // Its own two, and the one of the other actor in ENG.
    assert_eq!(grants(&workspace.agent()), 3);
    // The first grant of the human, and all four.
    assert_eq!(grants(&workspace.human()), 5);
}

/// The history moves with a task, and the current lane decides who reads it.
#[test]
fn the_current_lane_of_a_task_decides_who_reads_its_events() {
    let workspace = TestWorkspace::new();
    let eng = workspace.add_lane("ENG");

    workspace.add_lane("OPS");
    workspace.give_agent(Level::Read, eng);

    let task = add(&workspace, "ENG", "One");
    let request = json!({"type": "task"});

    assert_eq!(subjects(&as_agent(&workspace, &request)), [task]);

    // No operation can move a task yet.
    change_store(
        &workspace,
        "UPDATE tasks SET lane_id = (SELECT id FROM lanes WHERE key = 'OPS')",
    );

    assert_eq!(as_agent(&workspace, &request), []);
}

#[test]
fn a_filter_with_a_hidden_object_gets_the_error_of_a_missing_one() {
    let workspace = TestWorkspace::new();
    let Scope::Lane(hidden) = workspace.add_lane("HIDDEN") else {
        panic!("a lane has its own scope");
    };
    let task = add(&workspace, "HIDDEN", "One");
    let refused = |request: Value| list(&workspace, &workspace.agent(), &request).unwrap_err();
    let same = |field: &str, hidden: &str, missing: &str| {
        let hidden_error = refused(json!({field: hidden}));
        let missing_error = refused(json!({field: missing}));

        assert_eq!(hidden_error.class, ErrorClass::NotFound);
        assert_eq!(
            serde_json::to_string(&hidden_error).unwrap(),
            serde_json::to_string(&missing_error)
                .unwrap()
                .replace(missing, hidden)
        );
    };
    let missing = "01900000-0000-7000-8000-000000000000";

    same("subject", "HIDDEN-1", "NONE-1");
    same("subject", "HIDDEN", "NONE");
    same("subject", &task, missing);
    same("subject", &hidden.to_string(), missing);
    same("lane", "HIDDEN", "NONE");
    same("lane", &hidden.to_string(), missing);

    // The agent knows the handle of each actor, but not its events.
    assert_eq!(refused(json!({"subject": "greg"})).code, "access_denied");
    assert_eq!(refused(json!({"subject": "nobody"})).code, "not_found");
    assert_eq!(
        types(&as_agent(&workspace, &json!({"subject": "agent"}))),
        ["actor.created"]
    );
    assert_eq!(
        types(&as_human(&workspace, &json!({"subject": "agent"}))),
        ["actor.created"]
    );
}

#[test]
fn a_lane_that_the_caller_can_only_submit_to_is_denied() {
    let workspace = TestWorkspace::new();
    let eng = workspace.add_lane("ENG");

    workspace.give_agent(Level::Submit, eng);

    for request in [json!({"lane": "ENG"}), json!({"subject": "ENG"})] {
        let error = list(&workspace, &workspace.agent(), &request).unwrap_err();

        assert_eq!(error.code, "access_denied");
        assert_eq!(error.details["level"], "read");
    }
}

#[test]
fn a_position_selects_the_events_after_it() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    let position = list_events(
        workspace.context(),
        &workspace.human(),
        read(&json!({})).unwrap(),
    )
    .position
    .unwrap();

    assert_eq!(
        as_human(&workspace, &json!({"position": position.to_string()})),
        []
    );

    let [first, second] = ["One", "Two"].map(|title| add(&workspace, "ENG", title));

    for (newest_first, expected) in [
        (false, [first.clone(), second.clone()]),
        (true, [second, first]),
    ] {
        let mut request = json!({
            "position": position.to_string(),
            "newest_first": newest_first,
            "limit": 1,
        });
        let page = list(&workspace, &workspace.human(), &request).unwrap();

        assert_eq!(subjects(&page.items), expected[..1]);

        request["after"] = page.next_cursor.into();

        let page = list(&workspace, &workspace.human(), &request).unwrap();

        assert_eq!(subjects(&page.items), expected[1..]);
        assert_eq!(page.next_cursor, None);
    }
}

#[test]
fn a_position_of_a_different_history_is_refused() {
    let workspace = TestWorkspace::new();
    let request = json!({"position": "01900000-0000-7000-8000-000000000000:3"});
    let error = list(&workspace, &workspace.human(), &request).unwrap_err();

    assert_eq!(error.class, ErrorClass::Conflict);
    assert_eq!(error.code, "history_changed");

    for wrong in [
        "",
        "3",
        ":3",
        "01900000-0000-7000-8000-000000000000",
        "01900000-0000-7000-8000-000000000000:",
        "01900000-0000-7000-8000-000000000000:-1",
        "01900000-0000-7000-8000-000000000000:a",
    ] {
        assert!(
            problem(&json!({"position": wrong})).contains("position is not a position"),
            "{wrong}"
        );
    }
}

#[test]
fn a_cursor_belongs_to_its_filters_and_its_order() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    let page = list(&workspace, &workspace.human(), &json!({"limit": 1})).unwrap();
    let cursor = page.next_cursor.unwrap();
    let position = list_events(
        workspace.context(),
        &workspace.human(),
        read(&json!({})).unwrap(),
    )
    .position
    .unwrap()
    .to_string();

    for (field, value) in [
        ("lane", json!("ENG")),
        ("type", json!("task")),
        ("subject", json!("ENG")),
        ("position", json!(position)),
        ("newest_first", json!(true)),
    ] {
        let request = json!({"after": cursor, field: value});
        let error = list(&workspace, &workspace.human(), &request).unwrap_err();

        assert_eq!(error.code, "cursor_mismatch", "{field}");
    }
}

/// The filter for the access is in the query of the page. After it, a page would
/// be too short, or would end the list too soon.
#[test]
fn hidden_events_take_no_place_in_a_page() {
    let workspace = TestWorkspace::new();
    let agent = workspace.agent();
    let eng = workspace.add_lane("ENG");

    workspace.add_lane("HIDDEN");

    for number in 0..5 {
        add(&workspace, "ENG", &format!("Visible {number}"));

        for _ in 0..3 {
            add(&workspace, "HIDDEN", "A hidden title");
        }
    }

    workspace.give_agent(Level::Read, eng);

    for newest_first in [false, true] {
        let mut request = json!({"type": "task", "limit": 2, "newest_first": newest_first});
        let mut pages = Vec::new();

        loop {
            let page = list(&workspace, &agent, &request).unwrap();

            pages.push(numbers(&page.items));

            match page.next_cursor {
                Some(cursor) => request["after"] = cursor.into(),
                None => break,
            }
        }

        let sizes: Vec<_> = pages.iter().map(Vec::len).collect();
        let mut found = pages.concat();

        if newest_first {
            found.reverse();
        }

        assert_eq!(sizes, [2, 2, 1]);
        assert_eq!(
            found,
            numbers(&as_human(
                &workspace,
                &json!({"type": "task", "lane": "ENG"})
            ))
        );
    }
}

/// The server checks the access again for each page. A cursor gives none.
#[test]
fn a_cursor_gives_no_access() {
    let workspace = TestWorkspace::new();
    let eng = workspace.add_lane("ENG");

    for _ in 0..3 {
        add(&workspace, "ENG", "One");
    }

    let first = json!({"type": "task", "limit": 1});
    let cursor = |by: &Sender| list(&workspace, by, &first).unwrap().next_cursor;
    let of_human = cursor(&workspace.human());

    workspace.give_agent(Level::Read, eng);

    let of_agent = cursor(&workspace.agent());

    assert!(of_agent.is_some());
    change_store(&workspace, "DELETE FROM grants WHERE lane_id IS NOT NULL");

    for cursor in [of_human, of_agent] {
        let request = json!({"type": "task", "limit": 1, "after": cursor});
        let page = list(&workspace, &workspace.agent(), &request).unwrap();

        assert_eq!((page.items, page.next_cursor), (Vec::new(), None));
    }
}

/// A label of a lane also has the lane in its events.
#[test]
fn the_filter_of_a_lane_selects_its_labels_and_not_those_of_the_workspace() {
    let workspace = TestWorkspace::new();

    for lane in ["ENG", "OPS"] {
        workspace.add_lane(lane);
        add_label(&workspace, lane, "bug");
    }

    let found = as_human(&workspace, &json!({"lane": "ENG", "type": "label"}));

    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].changes["lane"].new,
        json!({"id": found[0].lanes[0].id})
    );
}

/// The compiler finds a type without a reply. This finds one that the store
/// cannot select.
#[test]
fn each_type_is_a_filter() {
    let workspace = TestWorkspace::new();

    for event in EventType::ALL {
        for filter in [event.name(), event.object().name()] {
            as_human(&workspace, &json!({"type": filter}));
        }
    }

    for status in ["triage", "backlog", "todo", "active", "review", "done"] {
        let filter = format!("task.status_changed:{status}");

        assert_eq!(as_human(&workspace, &json!({"type": filter})), []);
    }
}

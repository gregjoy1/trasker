//! The move of a task to a different lane.

use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::{Value, json};
use trasker_domain::access::{Level, Scope};
use trasker_operations::{
    Sender,
    events::list_events,
    fields::{Fields, FromFields, ResponseTo},
    flow::{archive_lane, archive_status, create_status, update_lane},
    work::{
        add_relation, assign_task, create_label, create_task, list_relations, move_task_lane,
        set_task_metadata, set_task_status, show_task, take_task,
    },
};
use trasker_protocol::{Call, ErrorBody, ErrorClass, Event, Operation, Task, TaskOrKey};

use crate::{
    common::{Steps, TestWorkspace, all_events, full, refused, types, with_version},
    history::assert_events_explain,
    send::send,
};

fn run<Q: FromFields>(
    workspace: &TestWorkspace,
    sender: &Sender,
    steps: Steps<Q>,
    request: &Value,
) -> Result<ResponseTo<Q>, ErrorBody> {
    static SENT: AtomicU32 = AtomicU32::new(0);

    // With a `request_id`, the replay knows which events belong together.
    let number = SENT.fetch_add(1, Ordering::Relaxed);
    let mut request = request.as_object().unwrap().clone();

    request.insert("request_id".to_owned(), format!("command {number}").into());

    let mut fields = Fields::new(request);
    let sender = Sender::of_command(sender.token, Q::Call::OPERATION, &mut fields);

    steps(workspace.context(), &sender, fields.read().unwrap())
        .result
        .map_err(|error| error.body())
}

/// Runs a step as the human, which must succeed.
fn human<Q: FromFields>(
    workspace: &TestWorkspace,
    steps: Steps<Q>,
    request: &Value,
) -> ResponseTo<Q> {
    run(workspace, &workspace.human(), steps, request).unwrap()
}

/// The lanes `ENG` and `OPS`, without tasks.
fn with_lanes() -> TestWorkspace {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");
    workspace.add_lane("OPS");

    workspace
}

/// Makes a task in `ENG`. `values` can have the other fields of the request.
fn add(workspace: &TestWorkspace, values: Value) -> Task {
    let mut request = values;

    request["title"] = "Work".into();

    if request["lane"].is_null() {
        request["lane"] = "ENG".into();
    }

    full(human(workspace, create_task, &request))
}

fn show(workspace: &TestWorkspace, task: &str) -> Task {
    human(workspace, show_task, &json!({"task": task}))
}

fn try_move(
    workspace: &TestWorkspace,
    sender: &Sender,
    task: &str,
    values: Value,
) -> Result<TaskOrKey, ErrorBody> {
    let request = with_version(workspace, task, values);

    run(workspace, sender, move_task_lane, &request)
}

/// Moves a task to `OPS` as the human.
fn to_ops(workspace: &TestWorkspace, task: &str, mut values: Value) -> Task {
    values["lane"] = "OPS".into();

    full(try_move(workspace, &workspace.human(), task, values).unwrap())
}

/// The events after a number, as the human reads them. The state of the store
/// must also follow from all events.
fn events_after(workspace: &TestWorkspace, before: usize) -> Vec<Event> {
    assert_events_explain(&workspace.test.store, &[].into());

    let events = human(workspace, list_events, &json!({"limit": 200})).items;

    events.into_iter().skip(before).collect()
}

#[test]
fn a_moved_task_gets_a_new_key_and_all_its_old_keys_operate() {
    let workspace = with_lanes();
    let first = add(&workspace, json!({}));

    add(&workspace, json!({"lane": "OPS"}));

    let there = to_ops(&workspace, "ENG-1", json!({}));

    assert_eq!((there.id, there.key.as_str()), (first.id, "OPS-2"));
    assert_eq!(there.lane.key, "OPS");
    // A lane never uses a number again.
    assert_eq!(add(&workspace, json!({})).key, "ENG-2");

    let back = json!({"lane": "ENG"});
    let back = full(try_move(&workspace, &workspace.human(), "ENG-1", back).unwrap());

    assert_eq!((back.id, back.key.as_str()), (first.id, "ENG-3"));

    for key in ["ENG-1", "OPS-2", "ENG-3"] {
        assert_eq!(show(&workspace, key), back, "{key}");
    }

    let of_old_key = human(&workspace, list_events, &json!({"subject": "ENG-1"}));

    assert_eq!(
        types(&of_old_key.items),
        ["task.created", "task.lane_changed", "task.lane_changed"]
    );
    events_after(&workspace, 0);
}

#[test]
fn the_event_has_both_lanes_and_gives_a_new_version() {
    let workspace = with_lanes();
    let before = add(&workspace, json!({}));
    let count = all_events(&workspace).len();
    let after = to_ops(&workspace, "ENG-1", json!({}));
    let events = events_after(&workspace, count);

    assert_eq!(types(&events), ["task.lane_changed"]);
    assert_eq!(events[0].number, after.version);

    assert_eq!(
        json!(events[0].lanes),
        json!([{"id": before.lane.id}, {"id": after.lane.id}])
    );
    assert_eq!(
        json!(events[0].changes),
        json!({
            "lane": {"old": {"id": before.lane.id}, "new": {"id": after.lane.id}},
            "key": {"old": "ENG-1", "new": "OPS-1"},
            "status": {"old": {"id": before.status.id}, "new": {"id": after.status.id}},
            "status_type": {"old": "todo", "new": "todo"},
        })
    );

    for lane in ["ENG", "OPS"] {
        let filter = json!({"lane": lane, "type": "task.lane_changed"});

        assert_eq!(human(&workspace, list_events, &filter).items, events);
    }

    // A caller that read the task before the move learns what changed.
    let old = json!({"task": "ENG-1", "version": before.version, "lane": "ENG"});
    let conflict = refused(
        run(&workspace, &workspace.human(), move_task_lane, &old),
        "version_conflict",
    );

    assert_eq!(
        conflict.details["changes"][0]["fields"],
        json!(["lane", "status"])
    );
    assert_eq!(all_events(&workspace).len(), count + 1);
}

#[test]
fn the_caller_needs_admin_on_the_old_lane_and_submit_on_the_new_one() {
    let workspace = with_lanes();
    let agent = workspace.agent();
    let [eng, ops] = ["ENG", "OPS"].map(|lane| workspace.lane_scope(lane));

    add(&workspace, json!({}));

    let move_to = |lane: &str| try_move(&workspace, &agent, "ENG-1", json!({"lane": lane}));

    workspace.give_agent(Level::Work, eng);
    workspace.give_agent(Level::Admin, ops);
    assert_eq!(
        refused(move_to("OPS"), "access_denied").details["level"],
        "admin"
    );

    workspace.revoke_all_of_agent();
    workspace.give_agent(Level::Admin, eng);

    // A hidden lane looks like a missing one.
    let hidden = refused(move_to("OPS"), "not_found");
    let missing = refused(move_to("NONE"), "not_found");

    assert_eq!(hidden.message.replace("OPS", "NONE"), missing.message);

    workspace.give_agent(Level::Read, ops);
    assert_eq!(
        refused(move_to("OPS"), "access_denied").details["level"],
        "submit"
    );

    workspace.revoke_all_of_agent();
    workspace.give_agent(Level::Admin, eng);
    workspace.give_agent(Level::Submit, ops);

    // The caller cannot read the new lane.
    let reply = move_to("OPS").unwrap();

    assert_eq!(
        serde_json::to_value(reply).unwrap(),
        json!({"key": "OPS-1"})
    );
}

#[test]
fn after_the_move_only_readers_of_the_new_lane_read_the_task_and_its_history() {
    let workspace = with_lanes();
    let [eng, ops] = ["ENG", "OPS"].map(|lane| workspace.lane_scope(lane));
    let (old_reader, old) = workspace.add_actor("old", "agent", &json!({}));
    let (new_reader, new) = workspace.add_actor("new", "agent", &json!({}));

    workspace.give(old_reader, Level::Work, eng);
    workspace.give(new_reader, Level::Read, ops);
    add(&workspace, json!({}));
    refused(
        run(&workspace, &new, show_task, &json!({"task": "ENG-1"})),
        "not_found",
    );
    to_ops(&workspace, "ENG-1", json!({}));

    for key in ["ENG-1", "OPS-1"] {
        let request = json!({"task": key});

        refused(run(&workspace, &old, show_task, &request), "not_found");
        run(&workspace, &new, show_task, &request).unwrap();
    }

    let tasks = |reader| {
        let page = run(&workspace, reader, list_events, &json!({"type": "task"}));

        page.unwrap().items
    };

    assert_eq!(tasks(&old), []);
    assert_eq!(types(&tasks(&new)), ["task.created", "task.lane_changed"]);
}

#[test]
fn the_new_status_is_the_choice_or_has_the_same_type_or_is_the_default() {
    let workspace = with_lanes();
    let new = |name: &str, status_type: &str| {
        let request = json!({"name": name, "type": status_type, "lane": "OPS"});

        human(&workspace, create_status, &request).status.id
    };
    let statuses = human(
        &workspace,
        trasker_operations::flow::show_lane,
        &json!({"lane": "OPS"}),
    );
    let id = |name: &str| {
        let mut all = statuses.statuses.iter();

        all.find(|status| status.name == name).unwrap().id
    };

    new("Second Review", "review");
    human(
        &workspace,
        update_lane,
        &json!({"lane": "OPS", "default_status": "Backlog"}),
    );

    // The first status of each type, by position, is not archived.
    for name in ["In Review", "Triage"] {
        human(&workspace, archive_status, &json!({"status": id(name)}));
    }

    for (from, choice, expected) in [
        ("todo", json!({}), "Todo"),
        ("done", json!({}), "Done"),
        ("review", json!({}), "Second Review"),
        // `OPS` has no such status in use.
        ("triage", json!({}), "Backlog"),
        ("todo", json!({"status": "in progress"}), "In Progress"),
        ("todo", json!({"status_type": "review"}), "Second Review"),
    ] {
        let task = add(&workspace, json!({"status_type": from}));

        assert_eq!(
            to_ops(&workspace, &task.key, choice.clone()).status.name,
            expected,
            "{from} {choice}"
        );
    }

    let task = add(&workspace, json!({}));
    let choose = |mut choice: Value| {
        choice["lane"] = "OPS".into();

        try_move(&workspace, &workspace.human(), &task.key, choice)
    };

    refused(choose(json!({"status": "In Review"})), "archived");
    refused(choose(json!({"status": "Doing"})), "not_found");
    refused(choose(json!({"status_type": "triage"})), "not_found");
    // The identifier belongs to a status of the old lane.
    refused(choose(json!({"status": task.status.id})), "not_found");
    assert_eq!(show(&workspace, &task.key), task);
    events_after(&workspace, 0);
}

#[test]
fn a_move_that_closes_a_task_obeys_the_rules_and_a_filter_finds_it() {
    let workspace = with_lanes();

    add(&workspace, json!({}));
    add(&workspace, json!({"parent": "ENG-1", "blocks": []}));
    add(&workspace, json!({"blocked_by": ["ENG-2"]}));
    human(&workspace, take_task, &json!({"task": "ENG-2"}));

    let before = all_events(&workspace).len();
    let done = to_ops(&workspace, "ENG-2", json!({"status_type": "done"}));
    let events = events_after(&workspace, before);

    assert_eq!(
        types(&events),
        [
            "task.lane_changed",
            "task.status_changed",
            "task.unblocked",
            "task.sub_tasks_closed",
            "task.released",
        ]
    );
    assert_eq!((done.assignee, done.version), (None, events[1].number));
    // Only one event has the new status.
    assert!(!events[0].changes.contains_key("status"));
    assert_eq!(events[1].changes["status_type"].new, "done");
    assert_eq!(events[2].caused_by, Some(event_id(&events[1])));

    let filter = json!({"type": "task.status_changed:done"});

    assert_eq!(human(&workspace, list_events, &filter).items, events[1..2]);
}

fn event_id(event: &Event) -> trasker_protocol::ObjectId {
    trasker_protocol::ObjectId { id: event.id }
}

#[test]
fn a_move_obeys_the_rules_for_parents_and_sub_tasks() {
    let workspace = with_lanes();

    add(&workspace, json!({}));
    add(&workspace, json!({"parent": "ENG-1"}));
    add(&workspace, json!({"parent": "ENG-2", "lane": "OPS"}));

    let choose = |sender: &Sender, task: &str, mut choice: Value| {
        choice["lane"] = "OPS".into();

        try_move(&workspace, sender, task, choice)
    };
    let greg = workspace.human();

    for status_type in ["done", "canceled"] {
        let choice = json!({"status_type": status_type});

        refused(choose(&greg, "ENG-2", choice), "sub_tasks_open");
    }

    // The caller also needs `work` on each sub-task that it cancels.
    let cancel = json!({"status_type": "canceled", "cancel_sub_tasks": true});

    workspace.give_agent(Level::Admin, workspace.lane_scope("ENG"));
    workspace.give_agent(Level::Submit, workspace.lane_scope("OPS"));
    refused(
        choose(&workspace.agent(), "ENG-2", cancel.clone()),
        "sub_tasks_open",
    );

    let before = all_events(&workspace).len();

    choose(&greg, "ENG-2", cancel).unwrap();
    assert_eq!(
        types(&events_after(&workspace, before)),
        [
            "task.status_changed",
            "task.sub_tasks_closed",
            "task.lane_changed",
            "task.status_changed",
            "task.sub_tasks_closed",
        ]
    );
}

#[test]
fn a_move_that_opens_a_sub_task_of_a_closed_parent_is_refused() {
    let workspace = with_lanes();

    add(&workspace, json!({"status_type": "done"}));
    add(
        &workspace,
        json!({"status_type": "done", "parent": "ENG-1"}),
    );

    let open = json!({"lane": "OPS", "status_type": "todo"});

    refused(
        try_move(&workspace, &workspace.human(), "ENG-2", open),
        "parent_closed",
    );
    to_ops(&workspace, "ENG-2", json!({}));
}

#[test]
fn only_the_labels_of_the_old_lane_go() {
    let workspace = with_lanes();

    for (name, lane) in [("ui", Some("ENG")), ("everywhere", None)] {
        human(
            &workspace,
            create_label,
            &json!({"name": name, "lane": lane}),
        );
    }

    add(&workspace, json!({"labels": ["ui", "everywhere"]}));
    add(&workspace, json!({"labels": ["everywhere"]}));
    human(
        &workspace,
        set_task_metadata,
        &json!({"task": "ENG-1", "metadata": {"test.run": 1}}),
    );

    let before = all_events(&workspace).len();
    let moved = to_ops(&workspace, "ENG-1", json!({}));
    let events = events_after(&workspace, before);
    let names: Vec<_> = moved
        .labels
        .iter()
        .map(|label| label.name.as_str())
        .collect();

    assert_eq!(names, ["everywhere"]);
    assert_eq!(json!(moved.metadata), json!({"test.run": 1}));
    assert_eq!(types(&events), ["task.lane_changed", "task.labels_changed"]);
    assert_eq!(moved.version, events[1].number);

    to_ops(&workspace, "ENG-2", json!({}));
    assert_eq!(
        types(&events_after(&workspace, before + 2)),
        ["task.lane_changed"]
    );
}

#[test]
fn an_assignee_without_work_in_the_new_lane_loses_the_task() {
    let workspace = with_lanes();
    let agent = workspace.agent();
    let ops = workspace.lane_scope("OPS");

    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));
    workspace.give_agent(Level::Comment, ops);

    // The agent holds two tasks, and two are reserved for it.
    for (number, is_held) in [(1, true), (2, false), (3, true), (4, false)] {
        let task = add(&workspace, json!({})).key;

        assert_eq!(task, format!("ENG-{number}"));

        if is_held {
            run(&workspace, &agent, take_task, &json!({"task": task})).unwrap();
        } else {
            let request = json!({"task": task, "assignee": "agent", "expected_assignee": null});

            human(&workspace, assign_task, &request);
        }
    }

    for task in ["ENG-1", "ENG-2"] {
        let before = all_events(&workspace).len();
        let moved = to_ops(&workspace, task, json!({}));
        let events = events_after(&workspace, before);

        assert_eq!((moved.assignee, moved.taken_at), (None, None));
        assert_eq!(types(&events), ["task.lane_changed", "task.released"]);
        // A release gives no version.
        assert_eq!(moved.version, events[0].number);
    }

    workspace.give_agent(Level::Work, ops);

    for task in ["ENG-3", "ENG-4"] {
        let old = show(&workspace, task);
        let moved = to_ops(&workspace, task, json!({}));

        assert_eq!(moved.assignee, old.assignee);
        assert_eq!(moved.assignee_session, old.assignee_session);
        assert_eq!(moved.taken_at, old.taken_at);
    }
}

#[test]
fn the_links_of_a_task_stay() {
    let workspace = with_lanes();

    for values in [
        json!({}),
        json!({"parent": "ENG-1", "blocks": ["ENG-1"], "description": "#ENG-1"}),
        json!({"parent": "ENG-2"}),
    ] {
        add(&workspace, values);
    }

    human(
        &workspace,
        add_relation,
        &json!({"task": "ENG-2", "type": "relates_to", "other": "ENG-3"}),
    );

    let links = || {
        let page = human(&workspace, list_relations, &json!({"task": "ENG-2"}));

        serde_json::to_value(page.items).unwrap()
    };
    let before = links();

    assert_eq!(before.as_array().unwrap().len(), 5);
    to_ops(&workspace, "ENG-2", json!({}));
    assert_eq!(links(), before);
    assert_eq!(show(&workspace, "ENG-3").parent.unwrap().key, "OPS-1");
    events_after(&workspace, 0);
}

#[test]
fn a_move_to_an_archived_lane_is_refused() {
    let workspace = with_lanes();
    let task = add(&workspace, json!({}));

    human(&workspace, archive_lane, &json!({"lane": "OPS"}));

    let count = all_events(&workspace).len();
    let greg = workspace.human();
    let try_move = |values: Value| try_move(&workspace, &greg, "ENG-1", values);

    assert_eq!(
        refused(try_move(json!({"lane": "OPS"})), "archived").details["name"],
        "OPS"
    );

    assert_eq!(show(&workspace, "ENG-1"), task);
    assert_eq!(all_events(&workspace).len(), count);
}

#[test]
fn a_move_to_the_same_lane_changes_nothing_and_refuses_a_different_status() {
    let workspace = with_lanes();
    let task = add(&workspace, json!({}));
    let second = json!({"name": "Second Todo", "type": "todo", "lane": "ENG"});
    let second = human(&workspace, create_status, &second).status.id;
    let in_second = add(&workspace, json!({"status": second}));

    let triage = add(&workspace, json!({"status_type": "triage"})).status.id;

    human(
        &workspace,
        set_task_status,
        &with_version(&workspace, "ENG-3", json!({"status_type": "done"})),
    );
    human(&workspace, archive_status, &json!({"status": triage}));

    let count = all_events(&workspace).len();
    let greg = workspace.human();
    let move_to_eng = |task: &str, mut values: Value| {
        values["lane"] = "ENG".into();

        try_move(&workspace, &greg, task, values)
    };

    for same in [
        json!({}),
        json!({"status": "todo"}),
        json!({"status": task.status.id}),
        json!({"status_type": "todo"}),
    ] {
        assert_eq!(full(move_to_eng("ENG-1", same).unwrap()), task);
    }

    // The type is the same, although it selects a different status.
    let same_type = json!({"status_type": "todo"});

    assert_eq!(full(move_to_eng("ENG-2", same_type).unwrap()), in_second);

    for different in [
        json!({"status": "Backlog"}),
        json!({"status": second}),
        json!({"status_type": "backlog"}),
        json!({"status_type": "canceled", "cancel_sub_tasks": true}),
    ] {
        let error = refused(move_to_eng("ENG-1", different), "already_in_lane");

        assert_eq!(error.class, ErrorClass::Refused);
        assert!(error.message.contains("ENG-1 is already in the lane ENG"));
        assert!(error.message.contains("trasker task set-status ENG-1"));
        assert_eq!(json!(error.details), json!({"key": "ENG-1", "lane": "ENG"}));
    }

    // All other checks come first.
    let old = json!({"task": "ENG-1", "version": 1, "lane": "ENG", "status": "Backlog"});

    refused(
        run(&workspace, &greg, move_task_lane, &old),
        "version_conflict",
    );

    for (choice, code) in [
        (json!({"status": "Doing"}), "not_found"),
        (json!({"status": "Triage"}), "archived"),
        (json!({"status_type": "triage"}), "not_found"),
    ] {
        refused(move_to_eng("ENG-1", choice), code);
    }

    assert_eq!(show(&workspace, "ENG-1"), task);
    assert_eq!(all_events(&workspace).len(), count);
}

#[test]
fn an_external_ref_finds_the_task_in_its_new_lane() {
    let workspace = with_lanes();
    let agent = workspace.agent();
    let import = json!({"lane": "ENG", "title": "Mail", "external_ref": "mail 1"});

    workspace.give_agent(Level::Submit, workspace.lane_scope("ENG"));

    let task = full(human(&workspace, create_task, &import));

    to_ops(&workspace, "ENG-1", json!({}));

    // The importer cannot see the lane `OPS`, so nothing names it.
    let hidden = refused(run(&workspace, &agent, create_task, &import), "not_found");

    assert_eq!(hidden.details["name"], task.id.to_string());
    workspace.give_agent(Level::Read, Scope::Workspace);
    assert_eq!(
        full(run(&workspace, &agent, create_task, &import).unwrap()).key,
        "OPS-1"
    );
}

#[test]
fn the_history_hides_each_lane_that_the_reader_cannot_read() {
    let workspace = with_lanes();

    workspace.add_lane("HR");

    let [eng, hr, ops] = ["ENG", "HR", "OPS"].map(|lane| workspace.lane_scope(lane));
    let agent = workspace.agent();
    let history = |sender: &Sender| {
        let page = run(
            &workspace,
            sender,
            list_events,
            &json!({"subject": "OPS-1"}),
        );

        serde_json::to_value(page.unwrap().items).unwrap()
    };

    add(&workspace, json!({"description": "See ENG-1"}));

    let first_task = show(&workspace, "ENG-1");
    let values = json!({"task": "ENG-1", "assignee": "greg", "expected_assignee": null});

    human(&workspace, assign_task, &values);
    workspace.move_task("ENG-1", "HR");
    workspace.move_task("ENG-1", "OPS");
    workspace.give_agent(Level::Read, ops);

    let stored = all_events(&workspace);
    let all = history(&workspace.human());
    let hidden = json!({"hidden": true});
    let mut expected = all.clone();

    // The creation and the assignment in `ENG`, and the two moves.
    for path in [
        "/0/lanes/0",
        "/0/changes/key/new",
        "/0/changes/lane/new",
        "/1/lanes/0",
        "/2/lanes/0",
        "/2/lanes/1",
        "/2/changes/key/old",
        "/2/changes/key/new",
        "/2/changes/lane/old",
        "/2/changes/lane/new",
        "/3/lanes/0",
        "/3/changes/key/old",
        "/3/changes/lane/old",
    ] {
        *expected.pointer_mut(path).unwrap() = hidden.clone();
    }

    assert_eq!(all.as_array().unwrap().len(), 4);
    assert_eq!(all[0]["changes"]["key"]["new"], "ENG-1");
    assert_eq!(all[0]["lanes"], json!([{"id": first_task.lane.id}]));
    assert_eq!(all[3]["changes"]["key"]["old"], "HR-1");
    assert_eq!(history(&agent), expected);
    // A text of a person stays, also if it has an old key.
    assert_eq!(expected[0]["changes"]["description"]["new"], "See ENG-1");

    // `submit` shows no task of a lane, so it shows no old key.
    workspace.give_agent(Level::Submit, hr);
    assert_eq!(history(&agent), expected);

    // The access at the time of the read decides.
    workspace.give_agent(Level::Read, hr);

    let with_hr = history(&agent);

    assert_eq!(
        with_hr[2]["changes"]["key"],
        json!({"old": hidden, "new": "HR-1"})
    );
    assert_eq!(with_hr[3], all[3]);

    workspace.give_agent(Level::Read, eng);
    assert_eq!(history(&agent), all);
    workspace.revoke_all_of_agent();
    workspace.give_agent(Level::Read, ops);
    assert_eq!(history(&agent), expected);

    // A filter for a hidden lane is refused, and the store keeps all values.
    let of_hr = json!({"subject": "OPS-1", "lane": "HR"});

    refused(run(&workspace, &agent, list_events, &of_hr), "not_found");
    assert_eq!(all_events(&workspace)[..stored.len()], stored);
}

#[test]
fn the_event_of_a_relation_hides_the_old_lanes_of_its_tasks() {
    let workspace = with_lanes();
    let agent = workspace.agent();

    add(&workspace, json!({}));
    add(&workspace, json!({"lane": "OPS"}));
    human(
        &workspace,
        add_relation,
        &json!({"task": "ENG-1", "type": "relates_to", "other": "OPS-1"}),
    );
    to_ops(&workspace, "ENG-1", json!({}));
    workspace.give_agent(Level::Read, workspace.lane_scope("OPS"));

    let page = run(
        &workspace,
        &agent,
        list_events,
        &json!({"type": "relation"}),
    );
    let events = serde_json::to_value(page.unwrap().items).unwrap();

    assert_eq!(events.as_array().unwrap().len(), 1);
    assert_eq!(
        events[0]["lanes"],
        json!([{"hidden": true}, {"id": show(&workspace, "OPS-1").lane.id}])
    );
}

#[test]
fn no_other_reply_shows_an_old_key_of_a_hidden_lane() {
    let workspace = with_lanes();
    let agent = workspace.agent();
    let before = add(&workspace, json!({}));
    let hidden_lane = before.lane.id.to_string();
    let shows_hidden_lane = |reply: &str| reply.contains("ENG") || reply.contains(&hidden_lane);

    workspace.give_agent(Level::Admin, workspace.lane_scope("ENG"));
    workspace.give_agent(Level::Work, workspace.lane_scope("OPS"));

    let request = json!({
        "task": "ENG-1", "version": before.version, "lane": "OPS", "request_id": "move",
    });
    let move_it = || {
        let mut fields = Fields::new(request.as_object().unwrap().clone());
        let sender = Sender::of_command(agent.token, Operation::TaskMoveLane, &mut fields);

        move_task_lane(workspace.context(), &sender, fields.read().unwrap())
    };
    let reply_to = |operation, request: &Value| {
        let reply = send(&workspace, &agent, operation, request);

        serde_json::to_string(&reply.unwrap_or_else(|error| json!(error))).unwrap()
    };

    move_it().result.unwrap();
    workspace.revoke_all_of_agent();
    workspace.give_agent(Level::Work, workspace.lane_scope("OPS"));

    let repeat = move_it();

    assert!(repeat.is_repeat());

    let repeat = serde_json::to_string(&repeat.result.unwrap()).unwrap();

    assert!(
        repeat.contains("OPS-1") && !shows_hidden_lane(&repeat),
        "{repeat}"
    );

    let id = before.id;

    for (operation, request, sign) in [
        (Operation::TaskShow, json!({"task": id}), "OPS-1"),
        (Operation::TaskList, json!({}), "OPS-1"),
        (
            Operation::TaskUpdate,
            json!({"task": id, "version": before.version, "title": "New"}),
            "version_conflict",
        ),
        // The events of its own old grant name the lane on purpose.
        (
            Operation::EventList,
            json!({"type": "task"}),
            "task.lane_changed",
        ),
        (Operation::RelationList, json!({"task": id}), "items"),
    ] {
        let reply = reply_to(operation, &request);

        assert!(reply.contains(sign), "{operation:?}: {reply}");
        assert!(!shows_hidden_lane(&reply), "{operation:?}: {reply}");
    }
}

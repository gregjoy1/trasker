//! The operations that give a lane its own workflow.

use std::{collections::BTreeMap, fmt::Debug};

use serde_json::{Value, json};
use trasker_domain::access::{Level, Scope};
use trasker_operations::{
    Answer, Context, Sender,
    events::list_events,
    fields::{FromFields, ResponseTo},
    flow::{
        archive_status, create_status, reorder_statuses, restore_status, show_lane, update_lane,
        update_status,
    },
    work::{create_task, list_tasks, set_task_status, show_task},
};
use trasker_protocol::{ErrorBody, Lane, Status, Task, TaskOrKey};

use crate::{
    common::{TestWorkspace, all_events, read, stored_changes},
    history::assert_events_explain,
};

type Steps<Q> = fn(Context<'_>, &Sender, Q) -> Answer<ResponseTo<Q>>;

fn run<Q: FromFields>(
    workspace: &TestWorkspace,
    sender: &Sender,
    steps: Steps<Q>,
    request: &Value,
) -> Result<ResponseTo<Q>, ErrorBody> {
    steps(workspace.context(), sender, read(request).unwrap())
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

/// Runs a step as the human, which must fail with this code.
fn refused<Q: FromFields>(
    workspace: &TestWorkspace,
    steps: Steps<Q>,
    request: &Value,
    code: &str,
) -> ErrorBody
where
    ResponseTo<Q>: Debug,
{
    let error = run(workspace, &workspace.human(), steps, request).unwrap_err();

    assert_eq!(error.code, code, "{request}: {error:?}");

    error
}

fn with_lane() -> TestWorkspace {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    workspace
}

fn lane(workspace: &TestWorkspace) -> Lane {
    human(workspace, show_lane, &json!({"lane": "ENG"}))
}

fn status(workspace: &TestWorkspace, name: &str) -> Status {
    let lane = lane(workspace);

    lane.statuses
        .into_iter()
        .find(|status| status.name == name)
        .unwrap()
}

/// The request that names one status.
fn of(workspace: &TestWorkspace, name: &str) -> Value {
    json!({"status": status(workspace, name).id.to_string()})
}

fn archive(workspace: &TestWorkspace, name: &str) {
    human(workspace, archive_status, &of(workspace, name));
}

fn add_status(workspace: &TestWorkspace, name: &str, status_type: &str) {
    human(
        workspace,
        create_status,
        &json!({"lane": "ENG", "name": name, "type": status_type}),
    );
}

fn reorder(workspace: &TestWorkspace, statuses: &[&str]) -> Lane {
    human(
        workspace,
        reorder_statuses,
        &json!({"lane": "ENG", "statuses": statuses}),
    )
}

/// Makes a task in `ENG`.
fn add_task(workspace: &TestWorkspace, values: Value) -> Task {
    let mut request = values;

    request["lane"] = "ENG".into();
    request["title"] = "A task".into();
    full(human(workspace, create_task, &request))
}

fn move_task(workspace: &TestWorkspace, task: &str, values: Value) -> Task {
    full(human(
        workspace,
        set_task_status,
        &with_version(workspace, task, values),
    ))
}

fn with_version(workspace: &TestWorkspace, task: &str, mut values: Value) -> Value {
    values["version"] = show(workspace, task).version.into();
    values["task"] = task.into();

    values
}

fn show(workspace: &TestWorkspace, task: &str) -> Task {
    human(workspace, show_task, &json!({"task": task}))
}

fn full(reply: TaskOrKey) -> Task {
    match reply {
        TaskOrKey::Task(task) => *task,
        TaskOrKey::Key { key } => unreachable!("the human can read {key}"),
    }
}

/// The changes in the events of one type, in the form of the API.
fn changes(workspace: &TestWorkspace, event_type: &str) -> Vec<Value> {
    let page = human(workspace, list_events, &json!({"type": event_type}));

    page.items
        .iter()
        .map(|event| serde_json::to_value(&event.changes).unwrap())
        .collect()
}

#[test]
fn a_lane_shows_the_values_of_a_new_status_at_its_end() {
    let workspace = with_lane();
    let created = human(
        &workspace,
        create_status,
        &json!({
            "lane": "ENG",
            "name": "Execute",
            "type": "active",
            "color": "#d73a4a",
            "description": "The work itself",
        }),
    );

    assert_eq!(created.lane.key, "ENG");
    assert_eq!(
        serde_json::to_value(&created).unwrap(),
        json!({
            "id": created.status.id,
            "name": "Execute",
            "type": "active",
            "position": 8,
            "color": "#d73a4a",
            "description": "The work itself",
            "archived": false,
            "lane": {"id": created.lane.id, "key": "ENG"},
        })
    );
    assert_eq!(
        lane(&workspace).statuses.last(),
        Some(&created.status.clone())
    );
    assert_eq!(
        changes(&workspace, "status.created").last().unwrap(),
        &json!({
            "lane": {"old": null, "new": {"id": created.lane.id}},
            "name": {"old": null, "new": "Execute"},
            "type": {"old": null, "new": "active"},
            "position": {"old": null, "new": 8},
            "color": {"old": null, "new": "#d73a4a"},
            "description": {"old": null, "new": "The work itself"},
        })
    );
    assert_events_explain(&workspace.test.store, &BTreeMap::new());
}

#[test]
fn an_update_keeps_the_other_values_and_its_event_has_only_the_new_ones() {
    let workspace = with_lane();
    let old = status(&workspace, "In Progress");
    let update = |mut values: Value| {
        values["status"] = old.id.to_string().into();

        human(&workspace, update_status, &values).status
    };
    let changed = update(json!({"name": "Planning", "color": "#0000ff"}));

    assert_eq!(
        changed,
        Status {
            name: "Planning".to_owned(),
            color: Some("#0000ff".to_owned()),
            ..old.clone()
        }
    );

    let events = all_events(&workspace);

    assert_eq!(update(json!({"name": "Planning"})), changed);
    assert_eq!(all_events(&workspace), events);

    let renamed = update(json!({"name": "planning", "color": null, "description": "Think"}));

    assert_eq!(renamed.color, None);
    assert_eq!(status(&workspace, "planning"), renamed);
    assert_eq!(
        stored_changes(&workspace, "status.updated"),
        concat!(
            r#"{"name":{"old":"In Progress","new":"Planning"},"#,
            r##""color":{"old":null,"new":"#0000ff"}}"##
        )
    );
    assert_eq!(
        changes(&workspace, "status.updated"),
        [
            json!({
                "name": {"old": "In Progress", "new": "Planning"},
                "color": {"old": null, "new": "#0000ff"},
            }),
            json!({
                "name": {"old": "Planning", "new": "planning"},
                "color": {"old": "#0000ff", "new": null},
                "description": {"old": null, "new": "Think"},
            }),
        ]
    );
    assert_events_explain(&workspace.test.store, &BTreeMap::new());
}

#[test]
fn a_request_with_a_wrong_field_is_refused() {
    let id = "00000000-0000-0000-0000-000000000001";

    for (request, wrong) in [
        // The type is permanent.
        (json!({"status": id, "type": "done"}), "type"),
        (json!({"status": id, "position": 1}), "position"),
        (json!({"status": id, "name": null}), "name"),
        (json!({"status": id, "color": "red"}), "color"),
        (json!({"status": "Todo"}), "status"),
    ] {
        let mistakes = read::<trasker_operations::flow::UpdateStatus>(&request).unwrap_err();

        assert_eq!(Vec::from_iter(mistakes.fields()), [wrong]);
    }

    let mistakes =
        read::<trasker_operations::flow::CreateStatus>(&json!({"type": "waiting"})).unwrap_err();

    assert_eq!(Vec::from_iter(mistakes.fields()), ["lane", "name", "type"]);
}

#[test]
fn a_name_is_unique_in_its_lane_also_against_an_archived_status() {
    let workspace = with_lane();

    workspace.add_lane("OPS");
    archive(&workspace, "In Review");

    let mut rename = of(&workspace, "Triage");

    for taken in ["TODO", "in review"] {
        let request = json!({"lane": "ENG", "name": taken, "type": "review"});
        let error = refused(&workspace, create_status, &request, "name_taken");

        assert_eq!(error.details["object"], "status");
        assert_eq!(error.details["name"], taken);

        rename["name"] = taken.into();
        refused(&workspace, update_status, &rename, "name_taken");
    }

    add_status(&workspace, "Shipped", "done");
    human(
        &workspace,
        create_status,
        &json!({"lane": "OPS", "name": "Shipped", "type": "done"}),
    );
}

#[test]
fn a_change_of_a_status_needs_admin_on_its_lane() {
    let workspace = with_lane();
    let eng = workspace.lane_scope("ENG");
    let ops = workspace.add_lane("OPS");
    let agent = workspace.agent();
    let status = of(&workspace, "In Review");
    let try_all = || {
        let new = json!({"lane": "ENG", "name": "Shipped", "type": "done"});
        let order = json!({"lane": "ENG", "statuses": ["Todo"]});

        [
            run(&workspace, &agent, create_status, &new).map(drop),
            run(&workspace, &agent, update_status, &status).map(drop),
            run(&workspace, &agent, reorder_statuses, &order).map(drop),
            run(&workspace, &agent, archive_status, &status).map(drop),
            run(&workspace, &agent, restore_status, &status).map(drop),
        ]
    };
    let codes = || try_all().map(|result| result.map_err(|error| error.code));

    workspace.give_agent(Level::Admin, ops);
    assert_eq!(codes(), [(); 5].map(|()| Err("not_found".to_owned())));

    workspace.give_agent(Level::Submit, eng);
    workspace.give_agent(Level::Work, Scope::Workspace);

    for denied in try_all() {
        let denied = denied.unwrap_err();

        assert_eq!(denied.code, "access_denied");
        assert_eq!(denied.details["level"], "admin");
        assert_eq!(denied.details["scope"]["key"], "ENG");
    }

    workspace.give_agent(Level::Admin, eng);

    let [created, updated, reordered, archived, restored] = codes();

    for permitted in [created, updated, archived, restored] {
        assert_eq!(permitted, Ok(()));
    }

    // The order is not complete.
    assert_eq!(reordered, Err("invalid_value".to_owned()));
}

#[test]
fn a_hidden_status_looks_missing() {
    let workspace = with_lane();
    let hidden = of(&workspace, "Todo");
    let missing = json!({"status": "00000000-0000-0000-0000-00000000ffff"});
    let message = |request: &Value| {
        let error = run(&workspace, &workspace.agent(), archive_status, request).unwrap_err();
        let id = request["status"].as_str().unwrap();

        assert_eq!(error.code, "not_found");

        error.message.replace(id, "")
    };

    assert_eq!(message(&hidden), message(&missing));
}

#[test]
fn a_type_selects_its_first_status_in_the_new_order() {
    let workspace = with_lane();

    for (name, status_type) in [("Planning", "active"), ("Declined", "canceled")] {
        add_status(&workspace, name, status_type);
    }

    let active = json!({"status_type": "active"});

    assert_eq!(
        add_task(&workspace, active.clone()).status.name,
        "In Progress"
    );

    let count = all_events(&workspace).len();
    let order = [
        "Triage",
        "Backlog",
        "Todo",
        "Planning",
        "in progress",
        "In Review",
        "Done",
        "Declined",
        "Canceled",
    ];
    let lane = reorder(&workspace, &order);
    let shown: Vec<_> = lane
        .statuses
        .iter()
        .map(|status| (status.name.as_str(), status.position))
        .collect();

    assert_eq!(
        shown,
        [
            ("Triage", 1),
            ("Backlog", 2),
            ("Todo", 3),
            ("Planning", 4),
            ("In Progress", 5),
            ("In Review", 6),
            ("Done", 7),
            ("Declined", 8),
            ("Canceled", 9),
        ]
    );

    // One event for each status with a new position.
    assert_eq!(all_events(&workspace).len(), count + 6);
    assert_eq!(
        changes(&workspace, "status.updated")[0],
        json!({"position": {"old": 8, "new": 4}})
    );

    // The same order again changes nothing.
    assert_eq!(reorder(&workspace, &order), lane);
    assert_eq!(all_events(&workspace).len(), count + 6);

    assert_eq!(add_task(&workspace, active.clone()).status.name, "Planning");
    add_task(&workspace, json!({}));
    assert_eq!(
        move_task(&workspace, "ENG-3", active).status.name,
        "Planning"
    );

    add_task(&workspace, json!({"parent": "ENG-3"}));
    move_task(
        &workspace,
        "ENG-3",
        json!({"status": "Canceled", "cancel_sub_tasks": true}),
    );
    assert_eq!(show(&workspace, "ENG-4").status.name, "Declined");
    assert_events_explain(&workspace.test.store, &BTreeMap::new());
}

#[test]
fn an_order_must_have_each_status_one_time() {
    let workspace = with_lane();

    archive(&workspace, "Triage");

    let events = all_events(&workspace);
    let try_order = |statuses: &[&str], code: &str| {
        let request = json!({"lane": "ENG", "statuses": statuses});

        refused(&workspace, reorder_statuses, &request, code)
    };
    let missing = try_order(&["Todo", "Backlog", "Done", "Canceled"], "invalid_value");

    assert_eq!(missing.details["mistakes"][0]["field"], "statuses");
    assert!(
        missing.message.contains("In Progress, In Review"),
        "{missing:?}"
    );
    assert!(!missing.message.contains("Triage"));

    try_order(&[], "invalid_value");
    try_order(&["Todo", "todo"], "invalid_value");
    try_order(&["Waiting"], "not_found");
    try_order(&["Triage"], "archived");
    assert_eq!(all_events(&workspace), events);

    // The archived status goes to the end.
    let lane = reorder(
        &workspace,
        &[
            "Backlog",
            "Todo",
            "In Progress",
            "In Review",
            "Done",
            "Canceled",
        ],
    );

    assert_eq!(lane.statuses[6].name, "Triage");
    assert!(lane.statuses[6].archived);
}

#[test]
fn a_necessary_status_or_one_with_open_tasks_cannot_be_archived() {
    let workspace = with_lane();

    add_task(&workspace, json!({"status": "In Review"}));

    let events = all_events(&workspace);
    let try_archive =
        |name: &str, code: &str| refused(&workspace, archive_status, &of(&workspace, name), code);
    let in_use = try_archive("In Review", "in_use");

    assert_eq!(in_use.details["object"], "status");
    assert_eq!(in_use.details["name"], "In Review");
    assert_eq!(in_use.details["open_tasks"], 1);

    let default = try_archive("Todo", "last_one");

    assert!(default.message.contains("--default-status"));

    for (name, status_type) in [("Done", "done"), ("Canceled", "canceled")] {
        assert_eq!(try_archive(name, "last_one").details["type"], status_type);
    }

    assert_eq!(all_events(&workspace), events);

    // A closed task does not stop the archive, and a second status of the type
    // makes the first one unnecessary.
    move_task(&workspace, "ENG-1", json!({"status": "Done"}));
    add_status(&workspace, "Shipped", "done");
    archive(&workspace, "In Review");
    archive(&workspace, "Done");
    try_archive("Shipped", "last_one");

    // A different default status permits the archive of the old one.
    human(
        &workspace,
        update_lane,
        &json!({"lane": "ENG", "default_status": "Triage"}),
    );
    archive(&workspace, "Todo");
}

#[test]
fn an_archived_status_stays_on_its_closed_tasks_and_gets_no_new_ones() {
    let workspace = with_lane();
    let human_sender = workspace.human();

    add_task(&workspace, json!({"status": "Done"}));
    add_task(&workspace, json!({}));
    add_status(&workspace, "Shipped", "done");
    archive(&workspace, "Done");
    archive(&workspace, "Triage");

    assert_eq!(show(&workspace, "ENG-1").status.name, "Done");

    let done = status(&workspace, "Done").id.to_string();

    for name in ["done", &done] {
        let page = human(&workspace, list_tasks, &json!({"status": name}));
        let keys: Vec<_> = page.items.iter().map(|task| task.key.as_str()).collect();

        assert_eq!(keys, ["ENG-1"]);

        let error = refused(
            &workspace,
            create_task,
            &json!({"lane": "ENG", "title": "New", "status": name}),
            "archived",
        );

        assert_eq!(error.details["object"], "status");
        assert_eq!(error.details["name"], "Done");

        let request = with_version(&workspace, "ENG-2", json!({"status": name}));

        refused(&workspace, set_task_status, &request, "archived");
    }

    refused(
        &workspace,
        update_lane,
        &json!({"lane": "ENG", "default_status": "Triage"}),
        "archived",
    );

    // No status of the type is left, so the type is unknown in this lane.
    refused(
        &workspace,
        create_task,
        &json!({"lane": "ENG", "title": "New", "status_type": "triage"}),
        "not_found",
    );

    let done_type = json!({"status_type": "done"});

    assert_eq!(
        add_task(&workspace, done_type.clone()).status.name,
        "Shipped"
    );
    assert_eq!(
        move_task(&workspace, "ENG-2", done_type.clone())
            .status
            .name,
        "Shipped"
    );

    // The type of a filter has all closed tasks, also with an archived status.
    let page = run(&workspace, &human_sender, list_tasks, &done_type).unwrap();

    assert_eq!(page.items.len(), 3);

    human(&workspace, restore_status, &of(&workspace, "Done"));
    assert_eq!(add_task(&workspace, done_type).status.name, "Done");
    assert_events_explain(&workspace.test.store, &BTreeMap::new());
}

#[test]
fn an_archive_and_a_restore_have_one_event_each() {
    let workspace = with_lane();
    let request = of(&workspace, "In Review");
    let old = status(&workspace, "In Review");

    for _ in 0..2 {
        let archived = human(&workspace, archive_status, &request).status;

        assert_eq!(
            archived,
            Status {
                archived: true,
                ..old.clone()
            }
        );
    }

    for _ in 0..2 {
        assert_eq!(human(&workspace, restore_status, &request).status, old);
    }

    assert_eq!(
        changes(&workspace, "status.archived"),
        [json!({"archived": {"old": false, "new": true}})]
    );
    assert_eq!(
        changes(&workspace, "status.restored"),
        [json!({"archived": {"old": true, "new": false}})]
    );

    let page = human(&workspace, list_events, &json!({"subject": old.id}));

    assert_eq!(page.items.len(), 3);
    assert!(
        page.items
            .iter()
            .all(|event| event.lanes[0].id == lane(&workspace).id)
    );
    assert_events_explain(&workspace.test.store, &BTreeMap::new());
}

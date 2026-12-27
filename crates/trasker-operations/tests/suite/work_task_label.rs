//! The labels of a task.

use serde_json::{Value, json};
use trasker_domain::access::{Level, Scope};
use trasker_operations::{
    Answer, Credentials,
    events::list_events,
    work::{
        CreateTask, UpdateTask, archive_label, create_label, create_task, list_tasks, show_task,
        update_task,
    },
};
use trasker_protocol::{ErrorBody, ErrorClass, Label, Task, TaskOrKey};

use crate::common::{TestWorkspace, all_events, read, stored_changes};

/// A workspace with the lanes `ENG` and `OPS`. `ENG` has the label `ui`, `OPS`
/// has `disk`, and the workspace has `Bug`.
fn with_labels() -> TestWorkspace {
    let workspace = TestWorkspace::new();

    for (name, lane) in [("Bug", None), ("ui", Some("ENG")), ("disk", Some("OPS"))] {
        if let Some(lane) = lane {
            workspace.add_lane(lane);
        }

        add_label(&workspace, name, lane);
    }

    workspace
}

fn add_label(workspace: &TestWorkspace, name: &str, lane: Option<&str>) -> Label {
    let request = read(&json!({"name": name, "lane": lane})).unwrap();

    create_label(workspace.context(), &workspace.human(), request)
        .result
        .unwrap()
}

fn archive(workspace: &TestWorkspace, label: &Label) {
    let request = read(&json!({"label": label.id.to_string()})).unwrap();

    archive_label(workspace.context(), &workspace.human(), request)
        .result
        .unwrap();
}

fn create(
    workspace: &TestWorkspace,
    credentials: &Credentials,
    labels: &Value,
) -> Answer<TaskOrKey> {
    let request: CreateTask =
        read(&json!({"lane": "ENG", "title": "Fix login", "labels": labels})).unwrap();

    create_task(workspace.context(), credentials, request)
}

/// Changes the labels of `ENG-1` as the human.
fn update(workspace: &TestWorkspace, version: i64, values: Value) -> Answer<TaskOrKey> {
    let mut request = values;

    request["task"] = "ENG-1".into();
    request["version"] = version.into();

    let request: UpdateTask = read(&request).unwrap();

    update_task(workspace.context(), &workspace.human(), request)
}

fn show(workspace: &TestWorkspace) -> Task {
    let request = read(&json!({"task": "ENG-1"})).unwrap();

    show_task(workspace.context(), &workspace.human(), request)
        .result
        .unwrap()
}

fn full(answer: Answer<TaskOrKey>) -> Task {
    let TaskOrKey::Task(task) = answer.result.unwrap() else {
        unreachable!("the caller can read the task");
    };

    *task
}

fn error(answer: Answer<TaskOrKey>) -> ErrorBody {
    answer.result.unwrap_err().body()
}

fn names(task: &Task) -> Vec<&str> {
    task.labels
        .iter()
        .map(|label| label.name.as_str())
        .collect()
}

#[test]
fn a_new_task_can_have_labels_of_its_lane_and_of_the_workspace() {
    let workspace = with_labels();
    let task = full(create(
        &workspace,
        &workspace.human(),
        // Two names of one label are one label.
        &json!(["UI", "bug", "Bug"]),
    ));

    assert_eq!(names(&task), ["Bug", "ui"]);
    assert_eq!(show(&workspace), task);

    let last = all_events(&workspace).pop().unwrap();

    assert_eq!(last.data.event_type().name(), "task.created");
    assert_eq!(last.number.get(), task.version);

    let request = read(&json!({"lane": "ENG"})).unwrap();
    let rows = list_tasks(workspace.context(), &workspace.human(), request);

    assert_eq!(rows.result.unwrap().items[0].labels, task.labels);

    let by_id = json!([task.labels[1].id.to_string()]);
    let other = full(create(&workspace, &workspace.human(), &by_id));

    assert_eq!(names(&other), ["ui"]);
}

#[test]
fn a_label_change_gives_an_event_and_a_new_version() {
    let workspace = with_labels();
    let first = full(create(&workspace, &workspace.human(), &json!(["bug"])));
    let [bug] = &first.labels[..] else {
        panic!("the task has one label");
    };
    let second = full(update(
        &workspace,
        first.version,
        json!({"add_labels": ["ui"], "remove_labels": ["BUG"]}),
    ));

    assert_eq!(names(&second), ["ui"]);
    assert!(second.version > first.version);
    assert_eq!(show(&workspace), second);

    let last = all_events(&workspace).pop().unwrap();

    assert_eq!(last.number.get(), second.version);
    assert_eq!(
        stored_changes(&workspace, "task.labels_changed"),
        format!(
            r#"{{"labels":{{"old":["{}"],"new":["{}"]}}}}"#,
            bug.id, second.labels[0].id
        )
    );

    let page = list_events(
        workspace.context(),
        &workspace.human(),
        read(&json!({"type": "task.labels_changed"})).unwrap(),
    );
    let event = page.result.unwrap().items.pop().unwrap();

    assert_eq!(event.subject.id, second.id);
    assert_eq!(
        serde_json::to_value(event.changes).unwrap(),
        json!({"labels": {"old": [{"id": bug.id}], "new": [{"id": second.labels[0].id}]}})
    );

    // The labels come after the content, so their event gives the version.
    let third = full(update(
        &workspace,
        second.version,
        json!({"title": "Fix the login", "add_labels": ["bug"]}),
    ));
    let types: Vec<_> = all_events(&workspace)
        .iter()
        .rev()
        .take(2)
        .map(|event| (event.data.event_type().name(), event.number.get()))
        .collect();

    assert_eq!(types[0], ("task.labels_changed", third.version));
    assert_eq!(types[1].0, "task.updated");
}

#[test]
fn a_label_that_changes_nothing_gives_no_event_and_no_version() {
    let workspace = with_labels();
    let task = full(create(&workspace, &workspace.human(), &json!(["bug"])));
    let events = all_events(&workspace);

    for values in [
        json!({"add_labels": ["BUG"]}),
        json!({"remove_labels": ["ui"]}),
        json!({"add_labels": ["bug"], "remove_labels": ["ui"]}),
        json!({"add_labels": [], "remove_labels": null}),
    ] {
        assert_eq!(
            full(update(&workspace, task.version, values.clone())),
            task,
            "{values}"
        );
    }

    assert_eq!(all_events(&workspace), events);
}

#[test]
fn an_unknown_label_and_one_of_a_different_lane_are_refused() {
    let workspace = with_labels();
    let task = full(create(&workspace, &workspace.human(), &json!([])));
    let events = all_events(&workspace);
    let network = add_label(&workspace, "network", Some("OPS")).id.to_string();
    let events_with_network = all_events(&workspace);

    assert_eq!(events_with_network.len(), events.len() + 1);

    for name in ["bugs", "disk", &network] {
        for refused in [
            create(&workspace, &workspace.human(), &json!(["bug", name])),
            update(&workspace, task.version, json!({"add_labels": [name]})),
            update(&workspace, task.version, json!({"remove_labels": [name]})),
        ] {
            let refused = error(refused);

            assert_eq!(refused.class, ErrorClass::NotFound);
            assert_eq!(refused.code, "not_found");
            assert_eq!(refused.details["object"], "label");
            assert_eq!(refused.details["name"], *name);
        }
    }

    assert_eq!(all_events(&workspace), events_with_network);
}

#[test]
fn an_archived_label_stays_on_old_tasks_and_new_ones_cannot_get_it() {
    let workspace = with_labels();
    let label = add_label(&workspace, "Old", None);
    let task = full(create(&workspace, &workspace.human(), &json!(["old"])));

    archive(&workspace, &label);

    // A label does not change its tasks.
    assert_eq!(show(&workspace), task);
    assert_eq!(names(&task), ["Old"]);

    let same = update(&workspace, task.version, json!({"add_labels": ["old"]}));

    assert_eq!(full(same), task);

    let refused = error(create(&workspace, &workspace.human(), &json!(["old"])));

    assert_eq!(refused.class, ErrorClass::Refused);
    assert_eq!(refused.code, "archived");
    assert_eq!(refused.details["object"], "label");
    assert_eq!(refused.details["name"], "Old");

    let without = full(update(
        &workspace,
        task.version,
        json!({"remove_labels": ["old"]}),
    ));

    assert_eq!(names(&without), [""; 0]);

    let again = update(&workspace, without.version, json!({"add_labels": ["old"]}));

    assert_eq!(error(again).code, "archived");
}

#[test]
fn an_old_version_names_the_labels_as_a_changed_field() {
    let workspace = with_labels();
    let task = full(create(&workspace, &workspace.human(), &json!([])));

    full(update(
        &workspace,
        task.version,
        json!({"title": "New", "add_labels": ["ui"]}),
    ));

    // The version comes before the check of the label.
    let conflict = error(update(
        &workspace,
        task.version,
        json!({"add_labels": ["missing"]}),
    ));
    let changes: Vec<_> = conflict.details["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|change| &change["fields"])
        .collect();

    assert_eq!(conflict.code, "version_conflict");
    assert_eq!(changes, [&json!(["title"]), &json!(["labels"])]);
}

/// `submit` does not show the labels of the lane, so an error must not either.
#[test]
fn a_caller_with_submit_can_use_only_the_labels_of_the_workspace() {
    let workspace = with_labels();
    let eng = workspace.lane_scope("ENG");
    let ops = workspace.lane_scope("OPS");
    let archived = add_label(&workspace, "secret", Some("ENG"));

    archive(&workspace, &archived);
    workspace.give_agent(Level::Submit, eng);

    let submitted = create(&workspace, &workspace.agent(), &json!(["bug"]));

    assert!(matches!(submitted.result, Ok(TaskOrKey::Key { .. })));
    assert_eq!(names(&show(&workspace)), ["Bug"]);

    for hidden in ["ui", "secret", "missing"] {
        let hidden = error(create(&workspace, &workspace.agent(), &json!([hidden])));

        assert_eq!(hidden.code, "not_found");
    }

    // The right to read a different lane has no effect.
    workspace.give_agent(Level::Admin, ops);
    assert_eq!(
        error(create(&workspace, &workspace.agent(), &json!(["disk"]))).code,
        "not_found"
    );

    workspace.give_agent(Level::Read, Scope::Workspace);
    assert_eq!(
        names(&full(create(
            &workspace,
            &workspace.agent(),
            &json!(["ui"])
        ))),
        ["ui"]
    );
}

#[test]
fn one_request_cannot_add_and_remove_the_same_label() {
    let workspace = with_labels();
    let task = full(create(&workspace, &workspace.human(), &json!(["ui"])));
    let id = task.labels[0].id.to_string();
    let events = all_events(&workspace);

    for (add, remove) in [("ui", "UI"), ("ui", &id), (&id, "ui"), (&id, &id)] {
        let values = json!({"add_labels": ["bug", add], "remove_labels": [remove]});
        let refused = error(update(&workspace, task.version, values));

        assert_eq!(refused.class, ErrorClass::Invalid);
        assert_eq!(refused.code, "invalid_value");
        assert_eq!(
            refused.details["mistakes"],
            json!([{
                "field": "remove_labels",
                "problem": "has a label that add_labels also has, so select one",
            }])
        );
    }

    assert_eq!(all_events(&workspace), events);
}

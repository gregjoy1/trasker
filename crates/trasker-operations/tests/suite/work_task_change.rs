//! The operations that change a task.

use serde_json::{Value, json};
use trasker_domain::{
    Timestamp,
    access::Level,
    events::{EventData, Replaced},
    flow::StatusType,
    work::Priority,
};
use trasker_operations::{
    Answer, Credentials, OperationError,
    fields::FromFields,
    work::{
        CreateTask, SetTaskStatus, ShowTask, UpdateTask, create_task, set_task_status, show_task,
        update_task,
    },
};
use trasker_protocol::{ErrorBody, ErrorClass, Task, TaskOrKey};

use crate::common::{NOW, TestWorkspace, all_events, read, stored_changes};

const MINUTE: i64 = 60_000;

/// A workspace with the lane `ENG` and one task in it, which the human made.
fn with_task() -> (TestWorkspace, Task) {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    let request = json!({"lane": "ENG", "title": "Fix login", "description": "It fails."});
    let request: CreateTask = read(&request).unwrap();
    let task = full(create_task(
        workspace.context(),
        &workspace.human(),
        request,
    ));

    (workspace, task)
}

fn full(answer: Answer<TaskOrKey>) -> Task {
    let TaskOrKey::Task(task) = answer.result.unwrap() else {
        unreachable!("the caller can read the task");
    };

    *task
}

/// Adds the task and the version to the values, and reads the request.
fn request<T: FromFields>(version: i64, values: &Value) -> T {
    let mut request = json!({"task": "ENG-1", "version": version});

    for (field, value) in values.as_object().unwrap() {
        request[field] = value.clone();
    }

    read(&request).unwrap()
}

fn update(
    workspace: &TestWorkspace,
    credentials: &Credentials,
    version: i64,
    values: &Value,
) -> Answer<TaskOrKey> {
    let request: UpdateTask = request(version, values);

    update_task(workspace.context(), credentials, request)
}

fn set_status(
    workspace: &TestWorkspace,
    credentials: &Credentials,
    version: i64,
    values: &Value,
) -> Answer<TaskOrKey> {
    let request: SetTaskStatus = request(version, values);

    set_task_status(workspace.context(), credentials, request)
}

fn show(workspace: &TestWorkspace) -> Task {
    let request: ShowTask = read(&json!({"task": "ENG-1"})).unwrap();

    show_task(workspace.context(), &workspace.human(), request)
        .result
        .unwrap()
}

fn error(answer: Answer<TaskOrKey>) -> ErrorBody {
    answer.result.unwrap_err().body()
}

fn minutes_after(minutes: i64) -> Timestamp {
    Timestamp::from_unix_millis(NOW.unix_millis() + minutes * MINUTE)
}

#[test]
fn an_update_changes_only_the_fields_of_the_request() {
    let (mut workspace, before) = with_task();

    workspace.set_time(minutes_after(1));

    let values = json!({"title": "Fix the login", "due_at": "2026-12-31T17:00:00+01:00"});
    let after = full(update(
        &workspace,
        &workspace.human(),
        before.version,
        &values,
    ));
    let last = all_events(&workspace).pop().unwrap();

    assert_eq!(
        after,
        Task {
            title: "Fix the login".to_owned(),
            due_at: Some("2026-12-31T16:00:00.000Z".to_owned()),
            updated_at: "2027-01-15T08:01:00.000Z".to_owned(),
            version: last.number.get(),
            ..before.clone()
        }
    );
    assert!(after.version > before.version);
    assert_eq!(show(&workspace), after);
    assert_eq!(
        stored_changes(&workspace, "task.updated"),
        concat!(
            r#"{"title":{"old":"Fix login","new":"Fix the login"},"#,
            r#""due_at":{"old":null,"new":1798732800000}}"#
        )
    );

    let EventData::TaskUpdated(change) = last.data else {
        panic!("the last event must be the update");
    };

    assert_eq!(change.title.unwrap().old.as_str(), "Fix login");
    assert_eq!(change.priority, None);
    assert_eq!(change.lane.as_uuid(), before.lane.id);
}

#[test]
fn null_removes_a_value_and_the_event_keeps_the_old_one() {
    let (workspace, task) = with_task();
    let set = json!({"priority": "high", "due_at": "2026-12-31T16:00:00Z"});
    let task = full(update(&workspace, &workspace.human(), task.version, &set));
    let removed = json!({"description": null, "due_at": null});
    let task = full(update(
        &workspace,
        &workspace.human(),
        task.version,
        &removed,
    ));

    assert_eq!((&task.description, &task.due_at), (&None, &None));
    assert_eq!(show(&workspace), task);

    let mut events = all_events(&workspace);
    let mut last_change = || match events.pop().unwrap().data {
        EventData::TaskUpdated(change) => change,
        other => panic!("not an update: {other:?}"),
    };
    let (second, first) = (last_change(), last_change());
    let due_at = Some(Timestamp::from_unix_millis(1_798_732_800_000));

    assert_eq!(
        first.priority,
        Some(Replaced {
            old: Priority::Medium,
            new: Priority::High,
        })
    );
    assert_eq!(first.description, None);
    assert_eq!(
        second.due_at,
        Some(Replaced {
            old: due_at,
            new: None,
        })
    );
    assert_eq!(
        second.description.unwrap().old.unwrap().as_str(),
        "It fails."
    );
}

#[test]
fn a_status_comes_from_its_name_in_any_case_its_id_or_its_type() {
    let (workspace, mut task) = with_task();
    let done = json!({"status_type": "done"});

    for (values, name) in [
        (json!({"status": "in progress"}), "In Progress"),
        (json!({"status": task.status.id}), "Todo"),
        (done.clone(), "Done"),
    ] {
        let after = full(set_status(
            &workspace,
            &workspace.human(),
            task.version,
            &values,
        ));

        assert_eq!(after.status.name, name);
        assert!(after.version > task.version);
        task = after;
    }

    assert_eq!(show(&workspace), task);

    let last = all_events(&workspace).pop().unwrap();
    let EventData::TaskStatusChanged(change) = last.data else {
        panic!("the last event must be the change of the status");
    };

    assert_eq!(last.number.get(), task.version);
    assert_eq!(change.status.new.as_uuid(), task.status.id);
    assert_eq!(
        change.status_type,
        Replaced {
            old: StatusType::Todo,
            new: StatusType::Done,
        }
    );
    assert_eq!(change.lane.as_uuid(), task.lane.id);
    assert_eq!(
        stored_changes(&workspace, "task.status_changed"),
        concat!(
            r#"{"status":{"old":"00000000-0000-0000-0000-0000000003eb","#,
            r#""new":"00000000-0000-0000-0000-0000000003ec"},"#,
            r#""status_type":{"old":"todo","new":"active"}}"#
        )
    );

    let unknown = json!({"status": "Doing"});
    let unknown = error(set_status(
        &workspace,
        &workspace.human(),
        task.version,
        &unknown,
    ));

    assert_eq!(unknown.code, "not_found");
    assert_eq!(unknown.details["object"], "status");
}

#[test]
fn a_command_that_changes_nothing_succeeds_without_an_event_or_a_new_version() {
    let (mut workspace, task) = with_task();
    let events = all_events(&workspace);

    workspace.set_time(minutes_after(1));

    for values in [
        json!({}),
        json!({"title": "Fix login", "description": "It fails.", "priority": "medium"}),
        json!({"due_at": null}),
    ] {
        let after = update(&workspace, &workspace.human(), task.version, &values);

        assert_eq!(full(after), task, "{values}");
    }

    for values in [json!({"status": "todo"}), json!({"status_type": "todo"})] {
        let after = set_status(&workspace, &workspace.human(), task.version, &values);

        assert_eq!(full(after), task, "{values}");
    }

    assert_eq!(all_events(&workspace), events);
}

#[test]
fn an_old_version_is_refused_with_the_later_changes_but_not_their_text() {
    let (mut workspace, first) = with_task();
    let lane = workspace.lane_scope("ENG");

    workspace.give_agent(Level::Work, lane);

    let values = json!({"title": "A secret title", "description": "A secret text"});
    let second = full(update(
        &workspace,
        &workspace.agent(),
        first.version,
        &values,
    ));

    workspace.set_time(minutes_after(58));

    let done = json!({"status": "Done"});
    let third = full(set_status(
        &workspace,
        &workspace.human(),
        second.version,
        &done,
    ));
    let events = all_events(&workspace);

    workspace.set_time(minutes_after(60));

    // Any newer version is a conflict, also for a different field, and also if
    // the command changes nothing or names an unknown status.
    let unknown = json!({"status": "Doing"});
    let refused = [
        update(
            &workspace,
            &workspace.agent(),
            first.version,
            &json!({"priority": "low"}),
        ),
        update(&workspace, &workspace.agent(), first.version, &json!({})),
        set_status(&workspace, &workspace.agent(), first.version, &done),
        set_status(&workspace, &workspace.agent(), first.version, &unknown),
    ]
    .map(error);

    for error in &refused {
        assert_eq!(error, &refused[0]);
    }

    let [error, ..] = refused;

    assert_eq!(
        (error.class, error.code.as_str()),
        (ErrorClass::Conflict, "version_conflict")
    );
    assert_eq!(
        error.message,
        format!(
            "ENG-1 changed after version {}. The current version is {}.\n  \
             title and description, by agent, 1 hour ago\n  \
             status, by greg, 2 minutes ago\n\
             Read the task again before you change it: trasker task show ENG-1",
            first.version, third.version
        )
    );
    assert_eq!(error.details["expected_version"], first.version);
    assert_eq!(error.details["current_version"], third.version);
    assert_eq!(error.details["task"]["key"], "ENG-1");
    assert_eq!(
        error.details["changes"][0]["fields"],
        json!(["title", "description"])
    );
    assert_eq!(error.details["changes"][0]["actor"]["handle"], "agent");
    assert_eq!(
        error.details["changes"][1]["occurred_at"],
        "2027-01-15T08:58:00.000Z"
    );
    assert!(!serde_json::to_string(&error).unwrap().contains("secret"));

    assert_eq!(all_events(&workspace), events);
    assert_eq!(show(&workspace), third);
}

#[test]
fn a_version_that_the_task_never_had_is_a_conflict() {
    let (workspace, first) = with_task();
    let task = full(update(
        &workspace,
        &workspace.human(),
        first.version,
        &json!({"title": "Fix the login"}),
    ));

    // The task has a change after the first two numbers. Each one belongs to a
    // different object.
    for version in [1, first.version - 1, task.version + 1] {
        let error = error(update(
            &workspace,
            &workspace.human(),
            version,
            &json!({"priority": "low"}),
        ));

        assert_eq!(error.code, "version_conflict");
        assert!(
            error
                .message
                .starts_with(&format!("ENG-1 never had the version {version}.")),
            "{error:?}"
        );
        assert_eq!(error.details["changes"], json!([]));
    }
}

#[test]
fn a_change_needs_work_and_a_hidden_task_looks_missing() {
    let (workspace, task) = with_task();
    let lane = workspace.lane_scope("ENG");
    let agent = workspace.agent();
    // An old version must not show that the task exists.
    let try_all = || {
        [task.version, 1].map(|version| {
            [
                error(update(
                    &workspace,
                    &agent,
                    version,
                    &json!({"priority": "low"}),
                )),
                error(set_status(
                    &workspace,
                    &agent,
                    version,
                    &json!({"status_type": "done"}),
                )),
            ]
        })
    };

    for hidden in try_all().as_flattened() {
        assert_eq!(hidden.code, "not_found");
        assert_eq!(
            hidden.details,
            *json!({"object": "task", "name": "ENG-1"})
                .as_object()
                .unwrap()
        );
    }

    workspace.give_agent(Level::Comment, lane);

    for denied in try_all().as_flattened() {
        assert_eq!(denied.code, "access_denied");
        assert_eq!(denied.details["level"], "work");
    }

    assert_eq!(show(&workspace), task);
    workspace.give_agent(Level::Work, lane);

    let changed = update(
        &workspace,
        &agent,
        task.version,
        &json!({"priority": "low"}),
    );
    let changed = full(changed);
    let done = json!({"status_type": "done"});

    assert!(
        set_status(&workspace, &agent, changed.version, &done)
            .result
            .is_ok()
    );
}

#[test]
fn a_change_reports_all_its_format_mistakes_together() {
    let mistakes = |error: trasker_operations::fields::Mistakes| {
        OperationError::from(error).body().details["mistakes"].clone()
    };
    let update = read::<UpdateTask>(&json!({
        "task": "ENG-1",
        "title": null,
        "description": "",
        "priority": null,
        "due_at": "",
        "status": "Done",
    }));

    assert_eq!(
        mistakes(update.unwrap_err()),
        json!([
            {"field": "title", "problem": "cannot be removed"},
            {"field": "priority", "problem": "cannot be removed"},
            {"field": "version", "problem": "is missing"},
            {"field": "description", "problem": "must not be empty"},
            {
                "field": "due_at",
                "problem": "must be a time with an offset, such as 2026-12-31T17:00:00+01:00",
            },
            {"field": "status", "problem": "is not known"},
        ])
    );

    for version in [json!(0), json!("40"), json!(1.5)] {
        let request = json!({"task": "ENG-1", "version": version});

        assert_eq!(
            mistakes(read::<SetTaskStatus>(&request).unwrap_err()),
            json!([
                {"field": "version", "problem": "must be a number above 0, copied from the task"},
                {"field": "status", "problem": "or status_type is necessary"},
            ])
        );
    }
}

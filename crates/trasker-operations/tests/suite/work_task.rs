//! The operations for tasks.

use serde_json::{Value, json};
use trasker_domain::{
    LaneId, StatusId, Timestamp,
    access::{Level, Scope},
    events::EventData,
    flow::StatusType,
    work::TaskKey,
};
use trasker_operations::{
    Answer, Credentials, OperationError,
    fields::{Fields, Mistakes},
    store::Store,
    work::{CreateTask, ShowTask, create_task, show_task},
};
use trasker_protocol::{ErrorBody, ErrorClass, Priority, Task, TaskOrKey};

use crate::common::{NOW, TestWorkspace, all_events, change_store};

fn read(request: &Value) -> Result<CreateTask, Mistakes> {
    Fields::new(request.as_object().unwrap().clone()).read()
}

fn create(
    workspace: &TestWorkspace,
    credentials: &Credentials,
    request: &Value,
) -> Answer<TaskOrKey> {
    create_task(workspace.context(), credentials, read(request).unwrap())
}

/// Creates a task as the human, who can read it.
fn created(workspace: &TestWorkspace, request: &Value) -> Task {
    let reply = create(workspace, &workspace.human(), request).result;
    let TaskOrKey::Task(task) = reply.unwrap() else {
        unreachable!("the human can read each task");
    };

    *task
}

fn show(workspace: &TestWorkspace, credentials: &Credentials, task: &str) -> Answer<Task> {
    let fields = Fields::new(json!({"task": task}).as_object().unwrap().clone());

    show_task(
        workspace.context(),
        credentials,
        fields.read::<ShowTask>().unwrap(),
    )
}

fn error<T: std::fmt::Debug>(answer: Answer<T>) -> ErrorBody {
    answer.result.unwrap_err().body()
}

#[test]
fn a_new_task_has_the_defaults_and_can_be_read_again() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    let task = created(&workspace, &json!({"lane": "ENG", "title": "Fix login"}));

    assert_eq!(task.key, "ENG-1");
    assert_eq!(task.title, "Fix login");
    assert_eq!(task.lane.key, "ENG");
    assert_eq!(task.status.name, "Todo");
    assert_eq!(task.priority, Priority::Medium);
    assert_eq!((&task.due_at, &task.description), (&None, &None));
    assert_eq!(task.created_by.handle, "greg");
    assert_eq!(task.created_at, "2027-01-15T08:00:00.000Z");
    assert_eq!(task.updated_at, task.created_at);

    for name in ["ENG-1".to_owned(), task.id.to_string()] {
        let shown = show(&workspace, &workspace.human(), &name).result.unwrap();

        assert_eq!(shown, task);
    }
}

#[test]
fn a_task_has_each_value_that_the_caller_gives() {
    let workspace = TestWorkspace::new();
    let Scope::Lane(lane) = workspace.add_lane("ENG") else {
        panic!("a lane has its own scope");
    };
    let description = "  # Steps\r\n\n\t1. Look \u{1b}[31m\n\n";
    let task = created(
        &workspace,
        &json!({
            "lane": lane.to_string(),
            "title": "Fix login",
            "description": description,
            "priority": "urgent",
            "due_at": "2026-12-31T17:00:00+01:00",
            "status": "in progress",
        }),
    );

    assert_eq!(task.description.as_deref(), Some(description));
    assert_eq!(task.priority, Priority::Urgent);
    assert_eq!(task.due_at.as_deref(), Some("2026-12-31T16:00:00.000Z"));
    assert_eq!(task.status.name, "In Progress");

    for (field, value, name) in [
        ("status", task.status.id.to_string(), "In Progress"),
        ("status_type", "done".to_owned(), "Done"),
    ] {
        let request = json!({"lane": "ENG", "title": "Fix login", field: value});

        assert_eq!(created(&workspace, &request).status.name, name);
    }
}

#[test]
fn a_number_is_never_used_again_and_each_lane_counts_alone() {
    let workspace = TestWorkspace::new();
    let key = |lane: &str| created(&workspace, &json!({"lane": lane, "title": "A task"})).key;

    workspace.add_lane("ENG");
    workspace.add_lane("OPS");

    assert_eq!(
        [key("ENG"), key("ENG"), key("OPS")],
        ["ENG-1", "ENG-2", "OPS-1"]
    );

    // No command deletes a task. This only shows that the store remembers.
    change_store(&workspace, "DELETE FROM tasks");
    assert_eq!(key("ENG"), "ENG-3");
}

#[test]
fn a_refused_task_uses_no_number_and_saves_no_event() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    let before = all_events(&workspace);

    for (field, value, object) in [
        ("status", "Doing", "status"),
        ("status", "00000000-0000-0000-0000-000000000001", "status"),
        ("lane", "OPS", "lane"),
    ] {
        let mut request = json!({"lane": "ENG", "title": "A task"});

        request[field] = value.into();

        let error = error(create(&workspace, &workspace.human(), &request));

        assert_eq!(
            (error.class, error.code.as_str()),
            (ErrorClass::NotFound, "not_found")
        );
        assert_eq!(error.details["object"], object);
        assert_eq!(error.details["name"], value);
    }

    assert_eq!(all_events(&workspace), before);
    assert_eq!(
        created(&workspace, &json!({"lane": "ENG", "title": "A task"})).key,
        "ENG-1"
    );
}

#[test]
fn the_event_of_a_new_task_has_all_its_values_and_gives_the_version() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    let task = created(
        &workspace,
        &json!({
            "lane": "ENG",
            "title": "Fix login",
            "description": "Now",
            "priority": "low",
            "due_at": "2026-12-31T16:00:00Z",
            "status_type": "canceled",
        }),
    );
    let event = all_events(&workspace).pop().unwrap();
    let saved = workspace
        .test
        .store
        .reader()
        .unwrap()
        .task_by_key(&TaskKey::parse("ENG-1").unwrap())
        .unwrap()
        .unwrap();

    assert_eq!(event.data, EventData::TaskCreated(saved.task.clone()));
    assert_eq!(event.data.lanes(), [LaneId::new(task.lane.id)]);
    assert_eq!(event.number, saved.version);
    assert_eq!(event.number.get(), task.version);

    let EventData::TaskCreated(recorded) = event.data else {
        panic!("the last event must be the new task");
    };

    assert_eq!(recorded.title().as_str(), "Fix login");
    assert_eq!(recorded.description().unwrap().as_str(), "Now");
    assert_eq!(recorded.status(), StatusId::new(task.status.id));
    assert_eq!(recorded.status_type(), StatusType::Canceled);
    assert_eq!(
        recorded.due_at(),
        Some(Timestamp::from_unix_millis(1_798_732_800_000))
    );
    assert_eq!(recorded.created_by(), event.cause.actor);
    assert_eq!(recorded.created_at(), NOW);

    // A later event does not change the version of this task.
    created(&workspace, &json!({"lane": "ENG", "title": "Another"}));
    assert_eq!(
        show(&workspace, &workspace.human(), "ENG-1")
            .result
            .unwrap(),
        task
    );
}

#[test]
fn a_task_that_the_caller_cannot_read_looks_missing() {
    let workspace = TestWorkspace::new();
    let lane = workspace.add_lane("ENG");
    let other = workspace.add_lane("OPS");
    let show = |name: &str| error(show(&workspace, &workspace.agent(), name));
    let missing = show("ENG-1");
    let task = created(&workspace, &json!({"lane": "ENG", "title": "A task"}));
    let id = task.id.to_string();

    assert_eq!(
        (missing.class, missing.code.as_str()),
        (ErrorClass::NotFound, "not_found")
    );
    assert_eq!(
        missing.details,
        *json!({"object": "task", "name": "ENG-1"})
            .as_object()
            .unwrap()
    );
    assert!(!missing.message.contains("A task"));

    assert_eq!(show("ENG-1"), missing);
    assert_eq!(show(&id).details["name"], id);

    workspace.give_agent(Level::Admin, other);
    assert_eq!(show("ENG-1"), missing);

    // `submit` shows the lane, but no task in it.
    workspace.give_agent(Level::Submit, lane);
    assert_eq!(show("ENG-1"), missing);

    workspace.give_agent(Level::Read, lane);
    assert_eq!(
        self::show(&workspace, &workspace.agent(), "ENG-1")
            .result
            .unwrap(),
        task
    );
}

#[test]
fn a_new_task_needs_submit_on_the_lane() {
    let workspace = TestWorkspace::new();
    let lane = workspace.add_lane("ENG");
    let request = json!({"lane": "ENG", "title": "A task"});
    let create = || create(&workspace, &workspace.agent(), &request);
    let hidden = error(create());

    assert_eq!(hidden.code, "not_found");
    assert_eq!(hidden.details["object"], "lane");

    // The actor sees the lane, so it can learn the level that it needs.
    workspace.give_agent(Level::Comment, lane);

    let denied = error(create());

    assert_eq!(
        (denied.class, denied.code.as_str()),
        (ErrorClass::Denied, "access_denied")
    );
    assert_eq!(denied.details["level"], "submit");

    workspace.give_agent(Level::Work, lane);
    assert!(matches!(create().result.unwrap(), TaskOrKey::Task(_)));
}

#[test]
fn an_actor_with_only_submit_gets_the_key_and_nothing_else() {
    let workspace = TestWorkspace::new();
    let lane = workspace.add_lane("ENG");

    workspace.give_agent(Level::Submit, lane);

    let request = json!({"lane": "ENG", "title": "A task"});
    let reply = create(&workspace, &workspace.agent(), &request)
        .result
        .unwrap();

    assert_eq!(
        serde_json::to_value(reply).unwrap(),
        json!({"key": "ENG-1"})
    );
    assert_eq!(
        show(&workspace, &workspace.human(), "ENG-1")
            .result
            .unwrap()
            .created_by
            .handle,
        "agent"
    );
}

fn mistakes(request: &Value) -> ErrorBody {
    OperationError::from(read(request).unwrap_err()).body()
}

#[test]
fn a_request_reports_all_its_format_mistakes_together() {
    let error = mistakes(&json!({
        "lane": "eng",
        "title": " Fix login",
        "description": "a\0b",
        "priority": "none",
        "due_at": "2026-12-31T17:00:00",
        "status": "Todo",
        "status_type": "todo",
        "state": "open",
    }));

    assert_eq!(
        (error.class, error.code.as_str()),
        (ErrorClass::Invalid, "invalid_value")
    );
    assert_eq!(
        error.details["mistakes"],
        json!([
            {"field": "lane", "problem": "must start with an uppercase letter"},
            {"field": "title", "problem": "must not start or end with a space"},
            {"field": "description", "problem": "must not contain the NUL character"},
            {"field": "priority", "problem": "must be one of these: low, medium, high, urgent"},
            {
                "field": "due_at",
                "problem": "must be a time with an offset, such as 2026-12-31T17:00:00+01:00",
            },
            {
                "field": "status_type",
                "problem": "cannot come with status, so remove one of them",
            },
            {"field": "state", "problem": "is not known"},
        ])
    );
}

#[test]
fn a_text_above_its_limit_gives_the_limit_and_the_actual_size() {
    let error = mistakes(&json!({
        "lane": "ENG",
        "title": "ä".repeat(201),
        "description": "ä".repeat(40_000),
    }));

    assert_eq!(error.code, "too_large");
    assert_eq!(
        error.details["mistakes"],
        json!([
            {
                "field": "title",
                "problem": "has 201 characters, and the maximum is 200",
                "limit": 200,
                "actual": 201,
            },
            {
                "field": "description",
                "problem": "has 80000 bytes, and the maximum is 65536",
                "limit": 65_536,
                "actual": 80_000,
            },
        ])
    );
}

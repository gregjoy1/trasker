//! Commands that a caller sends a second time with the same `request_id` (R8).

use rusqlite::Connection;
use serde_json::{Value, json};
use trasker_domain::{
    LaneId, Timestamp,
    access::{Level, Scope},
};
use trasker_operations::{
    Answer, Context, Credentials, OperationError,
    fields::{Fields, FromFields, ResponseTo},
    flow::create_lane,
    work::{CreateTask, create_task, set_task_status, update_task},
};
use trasker_protocol::{Call, ErrorBody, ErrorClass, Lane, Operation, Task, TaskOrKey};

use crate::common::{FixedClock, NOW, TestWorkspace, all_events, change_store, path};

const DAY: i64 = 24 * 60 * 60 * 1_000;

/// Sends the JSON of a command, as the server receives it.
fn send<Q: FromFields>(
    context: Context<'_>,
    sender: &Credentials,
    steps: fn(Context<'_>, &Credentials, Q) -> Answer<ResponseTo<Q>>,
    request: &Value,
) -> Answer<ResponseTo<Q>> {
    let mut fields = Fields::new(request.as_object().unwrap().clone());
    let credentials = Credentials::of_command(sender.token, Q::Call::OPERATION, &mut fields);

    steps(context, &credentials, fields.read().unwrap())
}

fn create(workspace: &TestWorkspace, sender: &Credentials, request: &Value) -> Answer<TaskOrKey> {
    send(workspace.context(), sender, create_task, request)
}

fn task_request(request_id: &str) -> Value {
    json!({"lane": "ENG", "title": "Fix login", "request_id": request_id})
}

fn full(answer: Answer<TaskOrKey>) -> Task {
    let TaskOrKey::Task(task) = answer.result.unwrap() else {
        unreachable!("the sender can read the task");
    };

    *task
}

fn error<T: std::fmt::Debug>(answer: Answer<T>) -> ErrorBody {
    answer.result.unwrap_err().body()
}

fn saved_requests(workspace: &TestWorkspace) -> i64 {
    Connection::open(path(&workspace.test.directory))
        .unwrap()
        .query_row("SELECT count(*) FROM requests", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn a_repeat_changes_nothing_and_returns_the_current_state() {
    let workspace = TestWorkspace::new();
    let human = workspace.human();

    workspace.add_lane("ENG");

    let first = create(&workspace, &human, &task_request("first"));

    assert!(!first.is_repeat());

    let first = full(first);
    let events = all_events(&workspace);

    assert_eq!(
        events
            .last()
            .unwrap()
            .cause
            .request_id
            .as_ref()
            .unwrap()
            .as_str(),
        "first"
    );

    change_store(&workspace, "UPDATE tasks SET title = 'Fix logout'");

    let repeat = create(&workspace, &human, &task_request("first"));

    assert!(repeat.is_repeat());
    assert_eq!(
        full(repeat),
        Task {
            title: "Fix logout".to_owned(),
            ..first
        }
    );
    assert_eq!(all_events(&workspace), events);

    let second = create(&workspace, &human, &task_request("second"));

    assert!(!second.is_repeat());
    assert_eq!(full(second).key, "ENG-2");
}

/// After the first command, its version is old. Without the `request_id`, the
/// second one would be a conflict.
#[test]
fn a_repeat_of_a_change_is_not_a_conflict() {
    let workspace = TestWorkspace::new();
    let human = workspace.human();

    workspace.add_lane("ENG");

    let task = full(create(&workspace, &human, &task_request("first")));
    let values = json!({
        "task": "ENG-1",
        "version": task.version,
        "title": "Fix logout",
        "request_id": "second",
    });
    let update = || send(workspace.context(), &human, update_task, &values);
    let updated = full(update());
    let done = json!({
        "task": "ENG-1",
        "version": updated.version,
        "status_type": "done",
        "request_id": "third",
    });
    let set_status = |request: &Value| send(workspace.context(), &human, set_task_status, request);
    let done_task = full(set_status(&done));

    // It changes nothing, but the tracker remembers it.
    let mut same = done.clone();

    same["version"] = done_task.version.into();
    same["request_id"] = "fourth".into();
    assert!(!set_status(&same).is_repeat());

    let events = all_events(&workspace);

    for repeat in [update(), set_status(&done), set_status(&same)] {
        assert!(repeat.is_repeat());
        assert_eq!(full(repeat), done_task);
    }

    assert_eq!(all_events(&workspace), events);
}

#[test]
fn a_command_without_a_request_id_is_never_a_repeat() {
    let workspace = TestWorkspace::new();
    let request = json!({"lane": "ENG", "title": "Fix login"});

    workspace.add_lane("ENG");

    for key in ["ENG-1", "ENG-2"] {
        let answer = create(&workspace, &workspace.human(), &request);

        assert!(!answer.is_repeat());
        assert_eq!(full(answer).key, key);
    }
}

#[test]
fn a_new_session_can_repeat_the_command_of_an_old_one() {
    let workspace = TestWorkspace::new();
    let with_session = |session: &str| {
        let mut request = task_request("first");

        request["session"] = session.into();
        create(&workspace, &workspace.human(), &request)
    };

    workspace.add_lane("ENG");

    assert!(!with_session("old").is_repeat());
    assert!(with_session("new").is_repeat());
}

#[test]
fn the_same_request_id_with_different_content_is_refused() {
    let workspace = TestWorkspace::new();
    let human = workspace.human();
    let refused = |error: ErrorBody| {
        assert_eq!(
            (error.class, error.code.as_str()),
            (ErrorClass::Invalid, "request_id_reused")
        );
        assert_eq!(error.details["request_id"], "first");
        assert!(!error.message.contains("Fix login"));
    };

    workspace.add_lane("ENG");
    full(create(&workspace, &human, &task_request("first")));

    let events = all_events(&workspace);

    for (field, value) in [("title", "Fix logout"), ("priority", "low")] {
        let mut request = task_request("first");

        request[field] = value.into();
        refused(error(create(&workspace, &human, &request)));
    }

    let lane = json!({"key": "OPS", "name": "Operations", "request_id": "first"});

    refused(error(send(workspace.context(), &human, create_lane, &lane)));
    assert_eq!(all_events(&workspace), events);
}

#[test]
fn a_request_id_is_unique_for_each_actor() {
    let workspace = TestWorkspace::new();
    let lane = workspace.add_lane("ENG");

    workspace.give_agent(Level::Work, lane);

    let human = create(&workspace, &workspace.human(), &task_request("first"));
    let agent = create(&workspace, &workspace.agent(), &task_request("first"));

    assert!(!agent.is_repeat());
    assert_eq!([full(human).key, full(agent).key], ["ENG-1", "ENG-2"]);
}

#[test]
fn a_refused_command_can_come_again_with_its_request_id() {
    let workspace = TestWorkspace::new();
    let refused = create(&workspace, &workspace.human(), &task_request("first"));

    assert_eq!(error(refused).code, "not_found");
    assert_eq!(saved_requests(&workspace), 0);

    workspace.add_lane("ENG");

    let answer = create(&workspace, &workspace.human(), &task_request("first"));

    assert!(!answer.is_repeat());
    assert_eq!(full(answer).key, "ENG-1");
}

#[test]
fn a_request_id_is_forgotten_after_7_days() {
    let workspace = TestWorkspace::new();
    let human = workspace.human();
    let create_at = |time: i64, request_id: &str| {
        let clock = FixedClock(Timestamp::from_unix_millis(time));
        let context = Context {
            clock: &clock,
            ..workspace.context()
        };

        send(context, &human, create_task, &task_request(request_id))
    };
    let start = NOW.unix_millis();

    workspace.add_lane("ENG");

    assert!(!create_at(start, "first").is_repeat());
    assert!(create_at(start + 7 * DAY - 1, "first").is_repeat());
    assert!(!create_at(start + 7 * DAY, "first").is_repeat());

    // Any later command removes the old ones from the store.
    assert!(!create_at(start + 20 * DAY, "second").is_repeat());
    assert_eq!(saved_requests(&workspace), 1);
}

#[test]
fn a_caller_that_lost_its_access_does_not_see_the_object_of_its_repeat() {
    let workspace = TestWorkspace::new();
    let lane = workspace.add_lane("ENG");
    let agent = workspace.agent();
    let lane_request = json!({"key": "OPS", "name": "Operations", "request_id": "second"});
    let create_ops =
        || -> Answer<Lane> { send(workspace.context(), &agent, create_lane, &lane_request) };

    workspace.give_agent(Level::Admin, Scope::Workspace);

    let task = full(create(&workspace, &agent, &task_request("first")));
    let ops = create_ops().result.unwrap();

    // No operation can revoke a grant yet.
    change_store(
        &workspace,
        "DELETE FROM grants
         WHERE actor_id = (SELECT id FROM actors WHERE handle = 'agent')",
    );
    workspace.give_agent(Level::Submit, lane);

    let only_key = create(&workspace, &agent, &task_request("first"));

    assert!(only_key.is_repeat());
    assert_eq!(
        serde_json::to_value(only_key.result.unwrap()).unwrap(),
        json!({"key": "ENG-1"})
    );

    let assert_hidden = |repeated: bool, error: ErrorBody, object: &str, id: String| {
        assert!(repeated);
        assert_eq!(error.code, "not_found");
        assert_eq!(
            error.details,
            *json!({"object": object, "name": id}).as_object().unwrap()
        );
        assert!(!error.message.contains("ENG") && !error.message.contains("OPS"));
    };
    let hidden = create_ops();

    assert_hidden(
        hidden.is_repeat(),
        error(hidden),
        "lane",
        ops.id.to_string(),
    );

    change_store(&workspace, "DELETE FROM grants WHERE lane_id IS NOT NULL");

    // The key of the task names a lane that the agent cannot see.
    let hidden = create(&workspace, &agent, &task_request("first"));

    assert_hidden(
        hidden.is_repeat(),
        error(hidden),
        "task",
        task.id.to_string(),
    );

    workspace.give_agent(Level::Submit, Scope::Lane(LaneId::new(ops.id)));

    let partly = create_ops().result.unwrap();

    assert_eq!((partly.key.as_str(), partly.default_status), ("OPS", None));

    change_store(&workspace, "UPDATE tokens SET revoked_at = 1");

    let refused = create(&workspace, &agent, &task_request("first"));

    assert!(matches!(
        refused.result,
        Err(OperationError::TokenInvalid(_))
    ));
}

#[test]
fn a_wrong_request_id_comes_with_the_other_mistakes() {
    let request = json!({"title": "Fix login", "request_id": ""});
    let mut fields = Fields::new(request.as_object().unwrap().clone());

    let _credentials = Credentials::of_command(
        TestWorkspace::new().human().token,
        Operation::TaskCreate,
        &mut fields,
    );

    let mistakes = fields.read::<CreateTask>().unwrap_err();

    assert_eq!(Vec::from_iter(mistakes.fields()), ["lane", "request_id"]);
}

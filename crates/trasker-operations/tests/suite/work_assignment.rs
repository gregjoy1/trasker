//! The operations that change the holder of a task.

use std::{sync::Barrier, thread};

use serde_json::{Value, json};
use trasker_domain::{Name, Timestamp, access::Level, events::EventData};
use trasker_operations::{
    Answer, Context, RandomIdentifiers, Sender, SystemClock,
    fields::{Fields, FromFields, ResponseTo},
    work::{
        CreateTask, ListTasks, ShowTask, assign_task, create_task, list_tasks, release_task,
        set_task_status, show_task, take_task, update_task,
    },
};
use trasker_protocol::{CalculatedValues, ErrorBody, ErrorClass, Task, TaskOrKey};

use crate::common::{NOW, TestWorkspace, all_events, read, stored_changes};

const MINUTE: i64 = 60_000;
/// `NOW`, in the form of a reply.
const NOW_TEXT: &str = "2027-01-15T08:00:00.000Z";

type Steps<Q> = fn(Context<'_>, &Sender, Q) -> Answer<ResponseTo<Q>>;

/// A workspace with the lane `ENG`, one task in it, and an agent with `work`.
fn with_task() -> (TestWorkspace, Task) {
    let workspace = TestWorkspace::new();
    let lane = workspace.add_lane("ENG");

    workspace.give_agent(Level::Work, lane);

    let request: CreateTask = read(&json!({"lane": "ENG", "title": "Fix login"})).unwrap();
    let task = full(create_task(
        workspace.context(),
        &workspace.human(),
        request,
    ));

    (workspace, task)
}

/// Sends a command for the task, with these values.
fn send<Q: FromFields<Call: trasker_protocol::Call<Response = TaskOrKey>>>(
    workspace: &TestWorkspace,
    sender: &Sender,
    steps: Steps<Q>,
    values: &Value,
) -> Answer<TaskOrKey> {
    let mut request = json!({"task": "ENG-1"});

    for (field, value) in values.as_object().unwrap() {
        request[field] = value.clone();
    }

    steps(workspace.context(), sender, read(&request).unwrap())
}

fn take(workspace: &TestWorkspace, sender: &Sender) -> Answer<TaskOrKey> {
    send(workspace, sender, take_task, &json!({}))
}

/// Joins the holder of a task with other values of a request.
fn expecting(task: &Task, values: Value) -> Value {
    let mut request = values;

    request["expected_assignee"] = json!(task.assignee.as_ref().map(|assignee| assignee.id));
    request["expected_assignee_session"] = json!(task.assignee_session);
    request["expected_taken_at"] = json!(task.taken_at);

    request
}

fn release(workspace: &TestWorkspace, sender: &Sender, read: &Task) -> Answer<TaskOrKey> {
    send(workspace, sender, release_task, &expecting(read, json!({})))
}

fn assign(
    workspace: &TestWorkspace,
    sender: &Sender,
    read: &Task,
    assignee: &str,
) -> Answer<TaskOrKey> {
    let request = expecting(read, json!({"assignee": assignee}));

    send(workspace, sender, assign_task, &request)
}

fn show(workspace: &TestWorkspace) -> Task {
    let request: ShowTask = read(&json!({"task": "ENG-1"})).unwrap();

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

fn in_session(sender: Sender, session: &str) -> Sender {
    Sender {
        session: Some(Name::new(session).unwrap()),
        ..sender
    }
}

fn without_session(sender: Sender) -> Sender {
    Sender {
        session: None,
        ..sender
    }
}

fn handle(task: &Task) -> Option<&str> {
    task.assignee
        .as_ref()
        .map(|assignee| assignee.handle.as_str())
}

fn minutes_after(minutes: i64) -> Timestamp {
    Timestamp::from_unix_millis(NOW.unix_millis() + minutes * MINUTE)
}

#[test]
fn a_take_shows_the_holder_and_does_not_change_the_version() {
    let (mut workspace, before) = with_task();

    workspace.set_time(minutes_after(1));

    let taken = full(take(&workspace, &workspace.agent()));

    assert_eq!(handle(&taken), Some("agent"));
    assert_eq!(
        taken,
        Task {
            assignee: taken.assignee.clone(),
            assignee_session: Some("worker 1".to_owned()),
            taken_at: Some("2027-01-15T08:01:00.000Z".to_owned()),
            updated_at: "2027-01-15T08:01:00.000Z".to_owned(),
            calculated: CalculatedValues {
                is_ready: false,
                ..before.calculated
            },
            ..before
        }
    );
    assert_eq!(show(&workspace), taken);

    // The same session gets the first hold again.
    let events = all_events(&workspace);

    workspace.set_time(minutes_after(5));
    assert_eq!(full(take(&workspace, &workspace.agent())), taken);
    assert_eq!(all_events(&workspace), events);
}

#[test]
fn a_held_task_is_refused_with_its_holder_and_the_age_of_the_hold() {
    let (mut workspace, _) = with_task();

    full(take(&workspace, &workspace.agent()));
    workspace.set_time(minutes_after(3));

    for other in [
        in_session(workspace.agent(), "worker 2"),
        without_session(workspace.agent()),
        workspace.human(),
    ] {
        let refused = error(take(&workspace, &other));

        assert_eq!(
            (refused.class, refused.code.as_str()),
            (ErrorClass::Conflict, "task_held")
        );
        assert_eq!(
            refused.message,
            "ENG-1 is held by agent for 3 minutes in the session worker 1. To get other work, \
             use: trasker task next"
        );
        assert_eq!(refused.details["task"]["key"], "ENG-1");
        assert_eq!(refused.details["assignee"]["handle"], "agent");
        assert_eq!(refused.details["assignee_session"], "worker 1");
        assert_eq!(refused.details["taken_at"], NOW_TEXT);
    }
}

#[test]
fn without_a_session_a_second_take_is_refused() {
    let (workspace, _) = with_task();
    let agent = without_session(workspace.agent());

    assert_eq!(full(take(&workspace, &agent)).assignee_session, None);

    let refused = error(take(&workspace, &agent));

    assert_eq!(refused.code, "task_held");
    assert_eq!(refused.details["assignee_session"], Value::Null);
}

#[test]
fn two_sessions_that_take_at_the_same_time_get_one_hold() {
    let (workspace, _) = with_task();
    let store = &workspace.test.store;
    let start = Barrier::new(8);
    let results: Vec<_> = thread::scope(|scope| {
        let workers: Vec<_> = (0..8)
            .map(|number| {
                let sender = in_session(workspace.agent(), &format!("worker {number}"));
                let start = &start;

                scope.spawn(move || {
                    let context = Context {
                        store,
                        clock: &SystemClock,
                        ids: &RandomIdentifiers,
                    };
                    let request = read(&json!({"task": "ENG-1"})).unwrap();

                    start.wait();
                    take_task(context, &sender, request)
                        .result
                        .map_err(|error| error.body().code)
                })
            })
            .collect();

        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect()
    });
    let (taken, refused): (Vec<_>, Vec<_>) = results.into_iter().partition(Result::is_ok);

    assert_eq!(taken.len(), 1);
    assert_eq!(refused, vec![Err("task_held".to_owned()); 7]);

    let holds_started = all_events(&workspace)
        .iter()
        .filter(|event| matches!(event.data, EventData::TaskTaken(_)))
        .count();

    assert_eq!(holds_started, 1);
}

/// Each session belongs to the same actor, so only the expected values protect
/// the newer hold.
#[test]
fn a_late_release_does_not_remove_a_newer_hold() {
    let (mut workspace, _) = with_task();
    let old = full(take(&workspace, &workspace.agent()));

    full(release(&workspace, &workspace.agent(), &old));

    let free = error(release(&workspace, &workspace.agent(), &old));

    assert_eq!(free.code, "holder_changed");
    assert_eq!(free.details["assignee"], Value::Null);

    // The same session takes the task again, so only the start is different.
    workspace.set_time(minutes_after(1));
    full(take(&workspace, &workspace.agent()));
    assert_eq!(
        error(release(&workspace, &workspace.agent(), &old)).code,
        "holder_changed"
    );

    let current = show(&workspace);

    full(release(&workspace, &workspace.agent(), &current));

    let newer = full(take(&workspace, &in_session(workspace.agent(), "worker 2")));

    workspace.set_time(minutes_after(3));

    let late = [
        release(&workspace, &workspace.agent(), &old),
        assign(&workspace, &workspace.agent(), &old, "greg"),
        // An admin can make the same mistake.
        release(&workspace, &workspace.human(), &old),
    ]
    .map(error);

    for refused in &late {
        assert_eq!(refused, &late[0]);
    }

    assert_eq!(
        (late[0].class, late[0].code.as_str()),
        (ErrorClass::Conflict, "holder_changed")
    );
    assert_eq!(
        late[0].message,
        "The holder is not the one that you expected. Now ENG-1 is held by agent for 2 minutes \
         in the session worker 2. Read the task again before you decide: trasker task show ENG-1"
    );
    assert_eq!(late[0].details["assignee_session"], "worker 2");
    assert_eq!(show(&workspace), newer);
}

#[test]
fn an_assignment_reserves_the_task_for_one_actor() {
    let (workspace, before) = with_task();
    let assigned = full(assign(&workspace, &workspace.human(), &before, "agent"));

    assert_eq!(handle(&assigned), Some("agent"));
    assert_eq!(
        (&assigned.assignee_session, &assigned.taken_at),
        (&None, &None)
    );
    assert_eq!(assigned.version, before.version);

    let refused = error(take(&workspace, &workspace.human()));

    assert_eq!(
        (refused.class, refused.code.as_str()),
        (ErrorClass::Conflict, "task_reserved")
    );
    assert_eq!(
        refused.message,
        "ENG-1 is reserved for agent. Only this actor can take it. To get other work, use: \
         trasker task next"
    );
    assert_eq!(refused.details["assignee"]["handle"], "agent");

    // The first of its sessions gets the task.
    let taken = full(take(&workspace, &in_session(workspace.agent(), "worker 9")));

    assert_eq!(taken.assignee_session.as_deref(), Some("worker 9"));
    assert_eq!(
        error(take(&workspace, &workspace.agent())).code,
        "task_held"
    );
}

#[test]
fn a_new_assignee_must_exist_and_have_work_on_the_lane() {
    let (workspace, before) = with_task();

    for (assignee, code) in [("system", "actor_lacks_access"), ("nobody", "not_found")] {
        let refused = error(assign(&workspace, &workspace.human(), &before, assignee));

        assert_eq!(refused.code, code);
    }

    let refused = error(assign(&workspace, &workspace.human(), &before, "system"));

    assert_eq!(refused.class, ErrorClass::Refused);
    assert_eq!(
        refused.message,
        "The actor system is deactivated, or does not have the level work on the lane ENG. Select \
         a different actor."
    );
    assert_eq!(refused.details["actor"]["handle"], "system");
    assert_eq!(show(&workspace), before);
}

#[test]
fn a_task_of_a_deactivated_actor_stays_assigned_until_a_lane_admin_releases_it() {
    let (workspace, _) = with_task();
    let lane = workspace.lane_scope("ENG");
    let (boss, sender) = workspace.add_actor("boss", "agent", &json!({}));

    workspace.give(boss, Level::Admin, lane);

    let held = full(take(&workspace, &workspace.agent()));

    workspace.deactivate("agent");
    assert_eq!(show(&workspace), held);

    let free = full(release(&workspace, &sender, &held));

    assert_eq!(free.assignee, None);

    let refused = error(assign(&workspace, &sender, &free, "agent"));

    assert_eq!(refused.code, "actor_lacks_access");
    assert!(refused.message.contains("agent is deactivated, or"));

    workspace.reactivate("agent");
    full(assign(&workspace, &sender, &free, "agent"));
}

/// `greg` has `admin`, and `agent` has only `work`.
#[test]
fn only_the_assignee_or_a_lane_admin_can_release_or_assign_again() {
    let (workspace, free) = with_task();
    let human = workspace.human();
    let agent = workspace.agent();
    let mine = full(assign(&workspace, &human, &free, "greg"));

    for refused in [
        release(&workspace, &agent, &mine),
        assign(&workspace, &agent, &mine, "agent"),
    ] {
        let refused = error(refused);

        assert_eq!(refused.code, "access_denied");
        assert_eq!(refused.details["level"], "admin");
        assert_eq!(refused.details["scope"]["key"], "ENG");
    }

    let held = full(assign(&workspace, &human, &mine, "agent"));
    let held = {
        assert_eq!(handle(&held), Some("agent"));
        full(take(&workspace, &agent))
    };

    // A new session continues after the old one stopped.
    let other_session = in_session(workspace.agent(), "worker 2");

    full(release(&workspace, &other_session, &held));

    let held = full(take(&workspace, &agent));

    assert_eq!(handle(&full(release(&workspace, &human, &held))), None);

    let held = full(take(&workspace, &agent));
    let given = full(assign(&workspace, &agent, &held, "greg"));

    assert_eq!(
        (handle(&given), &given.taken_at),
        (Some("greg"), &None),
        "the assignee can give the task to a different actor"
    );
}

#[test]
fn a_release_records_its_reason_and_the_old_hold() {
    let (workspace, _) = with_task();
    let held = full(take(&workspace, &workspace.agent()));
    let agent = held.assignee.as_ref().unwrap().id;
    let request = expecting(&held, json!({"reason": "The tests need a phone"}));
    let released = full(send(&workspace, &workspace.agent(), release_task, &request));

    assert_eq!(released, {
        let mut free = held;

        (free.assignee, free.assignee_session, free.taken_at) = (None, None, None);
        free.calculated.is_ready = true;
        free
    });
    assert_eq!(
        stored_changes(&workspace, "task.taken"),
        format!(
            r#"{{"assignee":{{"old":null,"new":"{agent}"}},"assignee_session":{{"old":null,"new":"worker 1"}},"taken_at":{{"old":null,"new":1800000000000}}}}"#
        )
    );
    assert_eq!(
        stored_changes(&workspace, "task.released"),
        format!(
            r#"{{"assignee":{{"old":"{agent}","new":null}},"assignee_session":{{"old":"worker 1","new":null}},"taken_at":{{"old":1800000000000,"new":null}},"reason":{{"old":null,"new":"The tests need a phone"}}}}"#
        )
    );

    // The events come back from their stored form.
    let last = all_events(&workspace).pop().unwrap();
    let EventData::TaskReleased(change, Some(reason)) = last.data else {
        panic!("the last event must be the release");
    };

    assert_eq!(reason.as_str(), "The tests need a phone");
    assert_eq!(change.of.lane.as_uuid(), released.lane.id);

    let old = change.assignment.old.unwrap();

    assert_eq!(old.assignee.as_uuid(), agent);
    assert_eq!(old.hold.unwrap().taken_at, NOW);
    assert_eq!(change.assignment.new, None);

    // Nothing changes without an assignee, so there is no event.
    let events = all_events(&workspace);

    assert_eq!(
        full(release(&workspace, &workspace.agent(), &released)),
        released
    );
    assert_eq!(all_events(&workspace), events);
}

#[test]
fn a_task_that_closes_is_released_and_cannot_be_taken_or_assigned() {
    let (workspace, task) = with_task();

    full(take(&workspace, &workspace.agent()));

    // The hold is no lock, so a different actor can close the task.
    let done = json!({"version": task.version, "status_type": "done"});
    let closed = full(send(&workspace, &workspace.human(), set_task_status, &done));

    assert_eq!((handle(&closed), &closed.taken_at), (None, &None));

    let events = all_events(&workspace);

    assert!(matches!(
        events.iter().rev().take(2).collect::<Vec<_>>()[..],
        [released, changed]
            if matches!(released.data, EventData::TaskReleased(_, None))
                && matches!(changed.data, EventData::TaskStatusChanged(_))
                && changed.number.get() == closed.version
    ));

    for refused in [
        take(&workspace, &workspace.agent()),
        assign(&workspace, &workspace.human(), &closed, "agent"),
    ] {
        let refused = error(refused);

        assert_eq!(
            (refused.class, refused.code.as_str()),
            (ErrorClass::Refused, "task_closed")
        );
    }
}

#[test]
fn a_status_change_can_release_the_task_if_the_holder_did_not_change() {
    let (workspace, task) = with_task();
    let review = |expected: &Task| {
        let values = json!({
            "version": task.version,
            "status": "In Review",
            "release": true,
        });

        expecting(expected, values)
    };
    let agent = workspace.agent();
    let held = full(take(&workspace, &agent));

    // The version is current, but the hold is newer.
    assert_eq!(
        error(send(&workspace, &agent, set_task_status, &review(&task))).code,
        "holder_changed"
    );
    assert_eq!(show(&workspace), held);

    let reviewed = full(send(&workspace, &agent, set_task_status, &review(&held)));

    assert_eq!(reviewed.status.name, "In Review");
    assert_eq!(handle(&reviewed), None);

    // Without the right to release, the status does not change either.
    let mine = full(assign(&workspace, &workspace.human(), &reviewed, "greg"));
    let request = expecting(
        &mine,
        json!({"version": mine.version, "status": "Todo", "release": true}),
    );

    assert_eq!(
        error(send(&workspace, &agent, set_task_status, &request)).code,
        "access_denied"
    );
    assert_eq!(show(&workspace), mine);
}

/// A caller reads the task, takes it, and then changes it with the version from
/// before.
#[test]
fn a_task_keeps_its_version_through_a_take_a_release_and_an_assignment() {
    let (workspace, task) = with_task();
    let agent = workspace.agent();
    let held = full(take(&workspace, &agent));
    let free = full(release(&workspace, &agent, &held));
    let assigned = full(assign(&workspace, &agent, &free, "agent"));

    for after in [&held, &free, &assigned] {
        assert_eq!(after.version, task.version);
    }

    let update = json!({"version": task.version, "priority": "low"});

    full(send(&workspace, &agent, update_task, &update));
}

#[test]
fn a_change_of_the_holder_needs_work_and_a_hidden_task_looks_missing() {
    let workspace = TestWorkspace::new();
    let lane = workspace.add_lane("ENG");
    let request: CreateTask = read(&json!({"lane": "ENG", "title": "Fix login"})).unwrap();

    full(create_task(
        workspace.context(),
        &workspace.human(),
        request,
    ));

    // The task is held, and no reply can show that.
    let held = full(take(&workspace, &workspace.human()));
    let agent = workspace.agent();
    let try_all = || {
        [
            take(&workspace, &agent),
            release(&workspace, &agent, &held),
            assign(&workspace, &agent, &held, "agent"),
        ]
        .map(error)
    };

    for hidden in try_all() {
        assert_eq!(hidden.code, "not_found");
        assert_eq!(
            Value::from(hidden.details),
            json!({"object": "task", "name": "ENG-1"})
        );
    }

    workspace.give_agent(Level::Comment, lane);

    for denied in try_all() {
        assert_eq!(denied.code, "access_denied");
        assert_eq!(denied.details["level"], "work");
    }

    assert_eq!(show(&workspace), held);
}

/// If a grant goes, the task stays assigned until a release.
#[test]
fn a_holder_without_access_can_do_nothing_and_an_admin_can_release_the_task() {
    let (workspace, _) = with_task();
    let held = full(take(&workspace, &workspace.agent()));

    workspace.revoke_all_of_agent();
    assert_eq!(
        error(release(&workspace, &workspace.agent(), &held)).code,
        "not_found"
    );
    assert_eq!(show(&workspace), held);
    full(release(&workspace, &workspace.human(), &held));
}

#[test]
fn a_list_shows_the_holder_of_each_task() {
    let (workspace, _) = with_task();

    for title in ["Reserved", "Free"] {
        let request: CreateTask = read(&json!({"lane": "ENG", "title": title})).unwrap();

        full(create_task(
            workspace.context(),
            &workspace.human(),
            request,
        ));
    }

    full(take(&workspace, &workspace.agent()));

    let request = json!({
        "task": "ENG-2",
        "assignee": "greg",
        "expected_assignee": null,
    });

    full(assign_task(
        workspace.context(),
        &workspace.human(),
        read(&request).unwrap(),
    ));

    let request: ListTasks = read(&json!({})).unwrap();
    let list = list_tasks(workspace.context(), &workspace.human(), request)
        .result
        .unwrap();
    let rows: Vec<_> = list
        .items
        .iter()
        .map(|row| {
            (
                row.key.as_str(),
                row.assignee.as_ref().map(|actor| actor.handle.as_str()),
                row.assignee_session.as_deref(),
                row.taken_at.as_deref(),
            )
        })
        .collect();

    assert_eq!(
        rows,
        [
            ("ENG-1", Some("agent"), Some("worker 1"), Some(NOW_TEXT)),
            ("ENG-2", Some("greg"), None, None),
            ("ENG-3", None, None, None),
        ]
    );
}

/// A repeat runs no steps, so a caller without a session also gets its hold
/// again. The reply shows the holder of now.
#[test]
fn a_repeat_of_a_take_starts_no_second_hold() {
    let (workspace, _) = with_task();
    let agent = workspace.agent();
    let take = || {
        let request = json!({"task": "ENG-1", "request_id": "first"});
        let mut fields = Fields::new(request.as_object().unwrap().clone());
        let sender = Sender::of_command(
            agent.token,
            trasker_protocol::Operation::TaskTake,
            &mut fields,
        );

        take_task(workspace.context(), &sender, fields.read().unwrap())
    };
    let held = full(take());
    let repeat = take();

    assert!(repeat.is_repeat());
    assert_eq!(full(repeat), held);

    full(release(&workspace, &agent, &held));
    assert_eq!(handle(&full(take())), None);
}

#[test]
fn a_release_must_name_the_holder_that_the_caller_read() {
    let mistakes = |values: Value| {
        let mut request = json!({"task": "ENG-1"});

        request
            .as_object_mut()
            .unwrap()
            .append(&mut values.as_object().unwrap().clone());

        let error = read::<trasker_operations::work::ReleaseTask>(&request).unwrap_err();

        trasker_operations::OperationError::from(error)
            .body()
            .details["mistakes"][0]
            .clone()
    };

    for (values, field) in [
        (json!({}), "expected_assignee"),
        (json!({"expected_assignee": "Greg"}), "expected_assignee"),
        (
            json!({"expected_assignee": "greg", "expected_assignee_session": "one"}),
            "expected_assignee_session",
        ),
        (
            json!({"expected_assignee": null, "expected_taken_at": NOW_TEXT}),
            "expected_taken_at",
        ),
        (
            json!({"expected_assignee": null, "reason": "two\nlines"}),
            "reason",
        ),
    ] {
        assert_eq!(mistakes(values.clone())["field"], field, "{values}");
    }

    // An expected holder without a release would do nothing.
    let request = json!({
        "task": "ENG-1",
        "version": 1,
        "status": "Done",
        "expected_assignee": null,
    });

    assert!(read::<trasker_operations::work::SetTaskStatus>(&request).is_err());
}

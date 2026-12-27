//! The operation that finds the next ready task and takes it.

use std::{collections::BTreeSet, sync::Barrier, thread};

use rusqlite::Connection;
use serde_json::{Value, json};
use trasker_domain::{
    Name, TaskId,
    access::{Access, Level, Scope},
    flow::{Lane, StatusType},
    work::{Obstacles, RelationType, Task as DomainTask, TaskFilter, TaskKey, TaskOrder},
};
use trasker_operations::{
    Answer, Context, RandomIdentifiers, Sender, SystemClock,
    fields::Fields,
    store::{Reader, Store, TaskSelection},
    work::{assign_task, create_task, next_task, take_task},
};
use trasker_protocol::{ErrorBody, ErrorClass, Operation, TakenTask, Task, TaskOrKey};

use crate::{
    common::{TestWorkspace, all_events, path, read},
    random::{LANES, check, contents},
    takes::{Given, assert_each_was_given_once},
    wrong_store::WrongStore,
};

/// Sends the JSON of the command, as the server receives it.
fn next_in(context: Context<'_>, sender: &Sender, request: &Value) -> Answer<TakenTask> {
    let mut fields = Fields::new(request.as_object().unwrap().clone());
    let sent = Sender::of_command(sender.token, Operation::TaskNext, &mut fields);
    let sender = Sender {
        session: sent.session.or_else(|| sender.session.clone()),
        ..sent
    };

    next_task(context, &sender, fields.read().unwrap())
}

fn next(workspace: &TestWorkspace, sender: &Sender, request: &Value) -> Answer<TakenTask> {
    next_in(workspace.context(), sender, request)
}

fn error(answer: Answer<TakenTask>) -> ErrorBody {
    answer.result.unwrap_err().body()
}

fn given(answer: Answer<TakenTask>) -> Option<Task> {
    answer.result.unwrap().task.map(|task| match task {
        TaskOrKey::Task(task) => *task,
        TaskOrKey::Key { key } => unreachable!("the caller can read {key}"),
    })
}

/// The key of the task that the agent gets.
fn next_key(workspace: &TestWorkspace) -> Option<String> {
    given(next(workspace, &workspace.agent(), &json!({}))).map(|task| task.key)
}

/// Makes a task as the human, with these values.
fn create(workspace: &TestWorkspace, lane: &str, values: Value) -> String {
    let mut request = values;

    request["lane"] = lane.into();
    request["title"] = "Fix login".into();

    let created = create_task(
        workspace.context(),
        &workspace.human(),
        read(&request).unwrap(),
    );

    match created.result.unwrap() {
        TaskOrKey::Task(task) => task.key,
        TaskOrKey::Key { key } => key,
    }
}

/// The agent has `work` on `ENG`, `read` on `OPS`, and nothing on `WEB`.
fn with_lanes() -> TestWorkspace {
    let workspace = TestWorkspace::new();
    let lane = workspace.add_lane("ENG");

    workspace.give_agent(Level::Work, lane);

    let lane = workspace.add_lane("OPS");

    workspace.give_agent(Level::Read, lane);
    workspace.add_lane("WEB");

    workspace
}

fn assign(workspace: &TestWorkspace, task: &str, assignee: &str) {
    let request = json!({"task": task, "assignee": assignee, "expected_assignee": null});

    assign_task(
        workspace.context(),
        &workspace.human(),
        read(&request).unwrap(),
    )
    .result
    .unwrap();
}

#[test]
fn next_takes_the_highest_priority_and_then_the_oldest_task() {
    let workspace = with_lanes();

    for priority in ["low", "medium", "urgent", "medium"] {
        create(&workspace, "ENG", json!({"priority": priority}));
    }

    let first = given(next(&workspace, &workspace.agent(), &json!({}))).unwrap();

    assert_eq!(first.key, "ENG-3");
    assert_eq!(first.assignee.unwrap().handle, "agent");
    assert_eq!(first.assignee_session.as_deref(), Some("worker 1"));
    assert!(first.taken_at.is_some());

    let rest: Vec<_> = std::iter::from_fn(|| next_key(&workspace)).collect();

    assert_eq!(rest, ["ENG-2", "ENG-4", "ENG-1"]);
}

/// Each task that `next` must ignore is more urgent than the correct one.
#[test]
fn next_ignores_each_task_that_is_not_ready_for_the_caller() {
    let workspace = with_lanes();
    let urgent = |lane: &str, mut values: Value| {
        values["priority"] = "urgent".into();

        create(&workspace, lane, values)
    };

    create(&workspace, "ENG", json!({}));

    // A blocker and a sub-task in lanes that the agent cannot read count too.
    let blocked = urgent("ENG", json!({}));
    let parent = urgent("ENG", json!({}));

    create(&workspace, "WEB", json!({"blocks": [blocked]}));
    create(&workspace, "WEB", json!({"parent": parent}));

    let held = urgent("ENG", json!({}));

    take_task(
        workspace.context(),
        &workspace.human(),
        read(&json!({"task": held})).unwrap(),
    )
    .result
    .unwrap();

    assign(&workspace, &urgent("ENG", json!({})), "greg");

    for status_type in ["triage", "backlog", "active", "review", "done", "canceled"] {
        urgent("ENG", json!({"status_type": status_type}));
    }

    urgent("OPS", json!({}));
    urgent("WEB", json!({}));

    assert_eq!(next_key(&workspace).as_deref(), Some("ENG-1"));
    assert_eq!(next_key(&workspace), None);
}

#[test]
fn next_takes_a_task_that_is_reserved_for_the_caller() {
    let workspace = with_lanes();

    create(&workspace, "ENG", json!({}));
    assign(&workspace, "ENG-1", "agent");

    assert_eq!(next_key(&workspace).as_deref(), Some("ENG-1"));
}

#[test]
fn a_closed_blocker_and_a_closed_sub_task_do_not_stop_a_task() {
    let workspace = with_lanes();

    create(&workspace, "ENG", json!({}));

    for link in ["blocks", "parent"] {
        let other = if link == "blocks" {
            json!(["ENG-1"])
        } else {
            json!("ENG-1")
        };

        create(
            &workspace,
            "OPS",
            json!({link: other, "status_type": "done"}),
        );
    }

    assert_eq!(next_key(&workspace).as_deref(), Some("ENG-1"));
}

#[test]
fn the_named_lanes_limit_next_and_each_one_needs_work() {
    let workspace = with_lanes();
    let human = workspace.human();

    for lane in LANES {
        create(&workspace, lane, json!({}));
    }

    for (lane, code) in [("OPS", "access_denied"), ("WEB", "not_found")] {
        let request = json!({"lane": ["ENG", lane]});

        assert_eq!(
            error(next(&workspace, &workspace.agent(), &request)).code,
            code
        );
    }

    let key = |request: Value| given(next(&workspace, &human, &request)).map(|task| task.key);

    assert_eq!(key(json!({"lane": ["WEB"]})).as_deref(), Some("WEB-1"));
    assert_eq!(key(json!({"lane": ["WEB"]})), None);
    assert_eq!(
        key(json!({"lane": ["WEB", "OPS"]})).as_deref(),
        Some("OPS-1")
    );
}

#[test]
fn an_actor_without_grants_gets_nothing_and_the_reply_says_so() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");
    create(&workspace, "ENG", json!({}));

    let answer = next(&workspace, &workspace.agent(), &json!({}));

    assert!(answer.has_no_grants);
    assert_eq!(given(answer), None);
}

#[test]
fn a_repeat_gives_the_same_task_and_takes_no_second_one() {
    let workspace = with_lanes();
    let agent = workspace.agent();
    let request = json!({"request_id": "first"});

    create(&workspace, "ENG", json!({}));
    create(&workspace, "ENG", json!({}));

    let first = given(next(&workspace, &agent, &request)).unwrap();
    let events = all_events(&workspace);
    let repeat = next(&workspace, &agent, &request);

    assert!(repeat.is_repeat());
    assert_eq!(given(repeat), Some(first));
    assert_eq!(all_events(&workspace), events);

    let other = json!({"request_id": "first", "lane": "ENG"});

    assert_eq!(
        error(next(&workspace, &agent, &other)).code,
        "request_id_reused"
    );

    // The rules of each other repeat, after a loss of access.
    workspace.revoke_all_of_agent();
    workspace.give_agent(Level::Submit, workspace.lane_scope("ENG"));
    assert_eq!(
        next(&workspace, &agent, &request).result.unwrap().task,
        Some(TaskOrKey::Key {
            key: "ENG-1".to_owned()
        })
    );
}

/// A command that found nothing has no result to remember, so a repeat looks
/// again.
#[test]
fn next_without_a_ready_task_changes_nothing_and_a_repeat_looks_again() {
    let workspace = with_lanes();
    let agent = workspace.agent();
    let request = json!({"request_id": "first"});
    let events = all_events(&workspace);

    for _ in 0..2 {
        let answer = next(&workspace, &agent, &request);

        assert!(!answer.is_repeat());
        assert_eq!(answer.result.unwrap(), TakenTask { task: None });
    }

    assert_eq!(all_events(&workspace), events);
    create(&workspace, "ENG", json!({}));
    create(&workspace, "ENG", json!({}));

    let found = next(&workspace, &agent, &request);

    assert!(!found.is_repeat());
    assert_eq!(given(found).unwrap().key, "ENG-1");

    let repeat = next(&workspace, &agent, &request);

    assert!(repeat.is_repeat());
    assert_eq!(given(repeat).unwrap().key, "ENG-1");
}

/// The tasks that the domain gives to an actor, in the default list order. The
/// facts come from the tasks and the relations, and not from the queries that
/// the operation uses.
pub(crate) fn ready_in_domain(workspace: &TestWorkspace, sender: &Sender) -> Vec<TaskId> {
    let reader = workspace.test.store.reader().unwrap();
    let actor = reader
        .token_by_hash(&sender.token)
        .unwrap()
        .unwrap()
        .actor();
    let access = Access::new(reader.grants(actor).unwrap());
    let mut tasks = all_tasks(&*reader);

    tasks.sort_by_key(|task| task.place(TaskOrder::default()));

    tasks
        .iter()
        .filter(|task| access.permits(Level::Work, Scope::Lane(task.lane())))
        .filter(|task| task.is_ready_for(actor, obstacles_of(&*reader, &tasks, task)))
        .map(DomainTask::id)
        .collect()
}

/// The open work that stops a task. `tasks` has all tasks.
pub(crate) fn obstacles_of(
    reader: &dyn Reader,
    tasks: &[DomainTask],
    task: &DomainTask,
) -> Obstacles {
    let blockers: Vec<_> = reader
        .relations(task.id())
        .unwrap()
        .iter()
        .filter(|relation| {
            relation.relation_type() == RelationType::Blocks && relation.target() == task.id()
        })
        .map(|relation| {
            let blocker = reader.task(relation.source()).unwrap().unwrap().task;

            (blocker.id(), blocker.status_type())
        })
        .collect();
    let open_sub_tasks: Vec<_> = tasks
        .iter()
        .filter(|other| other.parent() == Some(task.id()))
        .filter(|other| !other.status_type().is_closed())
        .map(DomainTask::id)
        .collect();

    Obstacles::new(&blockers, &open_sub_tasks)
}

pub(crate) fn all_tasks(reader: &dyn Reader) -> Vec<DomainTask> {
    let lanes: Vec<_> = reader.lanes().unwrap().iter().map(Lane::id).collect();
    let all = TaskSelection {
        lanes: &lanes,
        filter: &TaskFilter::default(),
        readable_lanes: &lanes,
        free_for: None,
        order: TaskOrder::default(),
        after: None,
        limit: 1_000,
    };

    reader
        .tasks(&all)
        .unwrap()
        .iter()
        .map(|task| reader.task(task.id).unwrap().unwrap().task)
        .collect()
}

/// The same tasks, from the query of the store.
pub(crate) fn ready_in_store(workspace: &TestWorkspace, sender: &Sender) -> Vec<TaskId> {
    let reader = workspace.test.store.reader().unwrap();
    let actor = reader
        .token_by_hash(&sender.token)
        .unwrap()
        .unwrap()
        .actor();
    let access = Access::new(reader.grants(actor).unwrap());
    let lanes: Vec<_> = reader
        .lanes()
        .unwrap()
        .iter()
        .map(Lane::id)
        .filter(|lane| access.permits(Level::Work, Scope::Lane(*lane)))
        .collect();
    let ready = TaskSelection {
        lanes: &lanes,
        filter: &TaskFilter {
            status_types: vec![StatusType::Todo],
            ..TaskFilter::default()
        },
        readable_lanes: &lanes,
        free_for: Some(actor),
        order: TaskOrder::default(),
        after: None,
        limit: 1_000,
    };

    reader
        .tasks(&ready)
        .unwrap()
        .iter()
        .map(|task| task.id)
        .collect()
}

/// `docs/design/architecture.md`, "Rules in queries".
#[test]
fn in_random_workspaces_the_query_and_the_domain_select_the_same_ready_tasks() {
    check(40, 16, &contents(0..=20), |contents| {
        let workspace = contents.make();

        for sender in [workspace.human(), workspace.agent()] {
            let ready = ready_in_domain(&workspace, &sender);

            assert_eq!(ready_in_store(&workspace, &sender), ready);

            let first = given(next(&workspace, &sender, &json!({})));

            assert_eq!(
                first.map(|task| TaskId::new(task.id)),
                ready.first().copied()
            );
        }
    });
}

/// `docs/design/testing.md`, "Parallel work".
#[test]
fn many_sessions_that_ask_at_the_same_time_each_get_different_tasks() {
    check(41, 1, &contents(80..=80), |mut contents| {
        contents.agent = [Some(Level::Work); 3];

        let workspace = contents.make();
        let senders = [workspace.human(), workspace.agent()];
        let ready: BTreeSet<_> = senders
            .iter()
            .flat_map(|sender| ready_in_domain(&workspace, sender))
            .map(TaskId::as_uuid)
            .collect();

        assert!(ready.len() >= 10, "{}", ready.len());

        let store = &workspace.test.store;
        let artifacts = &workspace.test.artifacts;
        let start = Barrier::new(50);
        let given: Vec<_> = thread::scope(|scope| {
            let workers: Vec<_> = (0..50)
                .map(|number| {
                    let session = format!("worker {number}");
                    let sender = Sender {
                        session: Some(Name::new(session.as_str()).unwrap()),
                        ..senders[number % 2].clone()
                    };
                    let start = &start;

                    scope.spawn(move || {
                        let context = Context {
                            store,
                            clock: &SystemClock,
                            ids: &RandomIdentifiers,
                            artifacts,
                        };

                        start.wait();

                        std::iter::from_fn(|| given(next_in(context, &sender, &json!({}))))
                            .map(|task| Given {
                                session: session.clone(),
                                task,
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();

            workers
                .into_iter()
                .flat_map(|worker| worker.join().unwrap())
                .collect()
        });
        let file = Connection::open(path(&workspace.test.directory)).unwrap();

        assert_each_was_given_once(&file, &ready, &given);
    });
}

#[test]
fn if_the_query_selects_a_task_that_is_not_ready_the_caller_gets_an_error_and_no_task() {
    let workspace = with_lanes();

    create(&workspace, "ENG", json!({}));
    create(&workspace, "OPS", json!({}));
    create(&workspace, "ENG", json!({"blocked_by": ["OPS-1"]}));
    create(&workspace, "ENG", json!({"status_type": "review"}));
    create(&workspace, "ENG", json!({}));
    create(&workspace, "ENG", json!({"parent": "ENG-4"}));
    create(&workspace, "ENG", json!({}));
    take_task(
        workspace.context(),
        &workspace.agent(),
        read(&json!({"task": "ENG-6"})).unwrap(),
    )
    .result
    .unwrap();

    let events = all_events(&workspace);

    // A blocked task, one without `work`, one of a different type, one with an
    // open sub-task, and one that the session itself holds. `take` accepts the
    // last one.
    for wrong in ["ENG-2", "OPS-1", "ENG-3", "ENG-4", "ENG-6"] {
        let store = WrongStore {
            store: &workspace.test.store,
            selects: TaskKey::parse(wrong).unwrap(),
        };
        let context = Context {
            store: &store,
            ..workspace.context()
        };
        let refused = error(next_in(context, &workspace.agent(), &json!({})));

        assert_eq!(
            (refused.class, refused.code.as_str()),
            (ErrorClass::Internal, "internal_error")
        );
        assert_eq!(all_events(&workspace), events);
    }

    assert_eq!(next_key(&workspace).as_deref(), Some("ENG-1"));
}

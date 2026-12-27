//! The tasks of an actor that an admin deactivates.

use std::{sync::Barrier, thread};

use serde_json::{Value, json};
use trasker_domain::{
    TaskId,
    access::{Level, Scope},
    events::{Event, EventData, EventType},
    work::ReleaseReason,
};
use trasker_operations::{
    Context, RandomIdentifiers, Sender, SystemClock,
    access::{deactivate_actor, reactivate_actor, show_actor},
    events::list_events,
    store::Store,
    work::{assign_task, create_task, move_task_lane, set_task_status, show_task, take_task},
};
use trasker_protocol::Task;

use crate::common::{
    TestWorkspace, all_events, change_store, full, human, read, refused, run, with_version,
};

/// The lanes `ENG` and `OPS`, and an agent with `work` in both.
fn with_lanes() -> TestWorkspace {
    let workspace = TestWorkspace::new();

    for lane in ["ENG", "OPS"] {
        let scope = workspace.add_lane(lane);

        workspace.give_agent(Level::Work, scope);
    }

    workspace
}

fn add(workspace: &TestWorkspace, lane: &str) -> String {
    let request = json!({"lane": lane, "title": "Work"});

    full(human(workspace, create_task, &request)).key
}

fn show(workspace: &TestWorkspace, task: &str) -> Task {
    human(workspace, show_task, &json!({"task": task}))
}

/// Makes a task that the sender holds.
fn add_held(workspace: &TestWorkspace, sender: &Sender, lane: &str) -> String {
    let task = add(workspace, lane);

    run(workspace, sender, take_task, &json!({"task": task})).unwrap();

    task
}

/// Makes a task that is reserved for an actor.
fn add_reserved(workspace: &TestWorkspace, assignee: &str, lane: &str) -> String {
    let task = add(workspace, lane);
    let request = json!({"task": task, "assignee": assignee, "expected_assignee": null});

    human(workspace, assign_task, &request);

    task
}

fn released_task(event: &Event) -> TaskId {
    let EventData::TaskReleased(change, reason) = &event.data else {
        unreachable!("{event:?} is not a release");
    };

    assert_eq!(change.assignment.new, None);
    assert_eq!(
        reason.as_ref().map(ReleaseReason::as_str),
        Some("assignee deactivated")
    );

    change.of.task
}

#[test]
fn a_deactivation_releases_each_task_of_the_actor_and_no_other() {
    let workspace = with_lanes();
    let agent = workspace.agent();
    let held = add_held(&workspace, &agent, "ENG");
    let reserved = add_reserved(&workspace, "agent", "OPS");
    let others = [
        add(&workspace, "ENG"),
        add_held(&workspace, &workspace.human(), "ENG"),
        add_reserved(&workspace, "greg", "OPS"),
    ];
    let active = json!({"status_type": "active"});

    human(
        &workspace,
        set_task_status,
        &with_version(&workspace, &held, active),
    );

    let before = [&held, &reserved].map(|task| show(&workspace, task));
    let others_before = others.each_ref().map(|task| show(&workspace, task));
    let count = all_events(&workspace).len();

    workspace.deactivate("agent");

    let events = all_events(&workspace);
    let [deactivation, releases @ ..] = &events[count..] else {
        panic!("a deactivation has an event");
    };

    assert_eq!(deactivation.data.event_type(), EventType::ActorDeactivated);
    assert_eq!(releases.len(), 2);

    let mut found: Vec<_> = releases.iter().map(released_task).collect();
    let mut expected: Vec<_> = before.iter().map(|task| TaskId::new(task.id)).collect();

    found.sort_unstable();
    expected.sort_unstable();
    assert_eq!(found, expected);

    let system = human(&workspace, show_actor, &json!({"actor": "system"}));

    for release in releases {
        assert_eq!(release.cause.caused_by, Some(deactivation.id));
        assert_eq!(release.cause.actor.as_uuid(), system.id);
        assert_eq!(release.occurred_at, deactivation.occurred_at);
    }

    for old in before {
        let task = show(&workspace, &old.key);
        let expected = Task {
            assignee: None,
            assignee_session: None,
            taken_at: None,
            updated_at: task.updated_at.clone(),
            calculated: task.calculated,
            ..old
        };

        assert_eq!(task, expected);
    }

    assert_eq!(
        others.each_ref().map(|task| show(&workspace, task)),
        others_before
    );
}

#[test]
fn a_repeat_and_a_reactivation_change_no_task() {
    let workspace = with_lanes();
    let held = add_held(&workspace, &workspace.agent(), "ENG");

    workspace.deactivate("agent");

    let count = all_events(&workspace).len();
    let free = show(&workspace, &held);

    workspace.deactivate("agent");
    assert_eq!(all_events(&workspace).len(), count);

    workspace.reactivate("agent");
    assert_eq!(all_events(&workspace).len(), count + 1);
    assert_eq!(show(&workspace, &held), free);
}

#[test]
fn a_refused_deactivation_releases_nothing() {
    let workspace = with_lanes();
    let held = add_held(&workspace, &workspace.human(), "ENG");
    let before = show(&workspace, &held);
    let count = all_events(&workspace).len();
    let deactivate = |sender: &Sender, actor| {
        run(
            &workspace,
            sender,
            deactivate_actor,
            &json!({"actor": actor}),
        )
    };

    refused(deactivate(&workspace.human(), "greg"), "last_one");
    refused(deactivate(&workspace.agent(), "greg"), "access_denied");
    assert_eq!(all_events(&workspace).len(), count);
    assert_eq!(show(&workspace, &held), before);
}

#[test]
fn a_deactivation_that_cannot_release_a_task_saves_nothing() {
    let workspace = with_lanes();
    let agent = workspace.agent();
    let tasks = [
        add_held(&workspace, &agent, "ENG"),
        add_held(&workspace, &agent, "OPS"),
    ];
    let before = tasks.each_ref().map(|task| show(&workspace, task));
    let count = all_events(&workspace).len();

    change_store(
        &workspace,
        "CREATE TRIGGER damage BEFORE UPDATE ON tasks
         WHEN NEW.assignee_id IS NULL
             AND (SELECT count(*) FROM tasks WHERE assignee_id IS NOT NULL) = 1
         BEGIN SELECT RAISE(ABORT, 'damage'); END",
    );

    let request = json!({"actor": "agent"});

    run(&workspace, &workspace.human(), deactivate_actor, &request).unwrap_err();
    assert_eq!(all_events(&workspace).len(), count);
    assert_eq!(tasks.each_ref().map(|task| show(&workspace, task)), before);
    // The actor is still active.
    run(&workspace, &agent, show_task, &json!({"task": tasks[0]})).unwrap();
}

/// The access of the actor in the new lane does not matter.
#[test]
fn a_move_never_keeps_the_hold_of_a_deactivated_actor() {
    let workspace = with_lanes();

    for task in [
        add_held(&workspace, &workspace.agent(), "ENG"),
        add_reserved(&workspace, "agent", "ENG"),
    ] {
        workspace.deactivate("agent");

        let request = with_version(&workspace, &task, json!({"lane": "OPS"}));
        let moved = full(human(&workspace, move_task_lane, &request));

        assert_eq!(moved.assignee, None);
        workspace.reactivate("agent");
        assert_eq!(show(&workspace, &moved.key).assignee, None);
    }
}

#[test]
fn a_reader_of_the_lane_sees_why_the_task_is_free_but_not_the_deactivation() {
    let workspace = with_lanes();
    let tasks = [
        add_held(&workspace, &workspace.agent(), "ENG"),
        add_reserved(&workspace, "agent", "ENG"),
    ];
    let (reader, sender) = workspace.add_actor("reader", "agent", &json!({}));

    workspace.give(reader, Level::Read, workspace.lane_scope("ENG"));
    workspace.deactivate("agent");

    let list = |request: Value| {
        run(&workspace, &sender, list_events, &request)
            .unwrap()
            .items
    };

    for task in tasks {
        let releases = list(json!({"subject": task, "type": "task.released"}));

        assert_eq!(releases.len(), 1);
        assert!(releases[0].caused_by.is_some());
        assert_eq!(
            json!(releases[0].changes["reason"]),
            json!({"old": null, "new": "assignee deactivated"})
        );
    }

    assert_eq!(list(json!({"type": "actor.deactivated"})), []);

    let agent = run(&workspace, &sender, show_actor, &json!({"actor": "agent"})).unwrap();

    assert_eq!(agent.state, None);
}

#[test]
fn a_release_before_a_move_hides_the_old_lane_but_not_the_reason() {
    let workspace = with_lanes();
    let task = add_held(&workspace, &workspace.agent(), "ENG");
    let hidden_lane = show(&workspace, &task).lane.id.to_string();
    let (reader, sender) = workspace.add_actor("reader", "agent", &json!({}));

    workspace.give(reader, Level::Read, workspace.lane_scope("OPS"));
    workspace.deactivate("agent");
    workspace.move_task(&task, "OPS");

    let request = json!({"subject": "OPS-1", "type": "task.released"});
    let releases = |sender: &Sender| {
        let page = run(&workspace, sender, list_events, &request).unwrap();

        json!(page.items)
    };
    let all = releases(&workspace.human());
    let mut expected = all.clone();

    assert_eq!(all.as_array().unwrap().len(), 1);
    assert_eq!(all[0]["lanes"], json!([{"id": hidden_lane}]));
    assert_eq!(all[0]["changes"]["reason"]["new"], "assignee deactivated");

    expected[0]["lanes"] = json!([{"hidden": true}]);

    let seen = releases(&sender);
    let text = seen.to_string();

    assert_eq!(seen, expected);
    assert!(
        !text.contains("ENG") && !text.contains(&hidden_lane),
        "{text}"
    );
}

/// Each command runs in one write transaction, so the second one sees the first.
#[test]
fn no_take_or_assignment_at_the_same_time_survives_a_deactivation() {
    for _ in 0..20 {
        let workspace = with_lanes();
        let tasks: [_; 4] = std::array::from_fn(|_| add(&workspace, "ENG"));
        let [agent, greg] = [workspace.agent(), workspace.human()];
        let store: &(dyn Store + Sync) = &workspace.test.store;
        let artifacts = &workspace.test.artifacts;
        let context = || Context {
            store,
            clock: &SystemClock,
            ids: &RandomIdentifiers,
            artifacts,
        };
        let start = Barrier::new(3);
        let [taken, assigned] = [&tasks[..2], &tasks[2..]];

        thread::scope(|scope| {
            scope.spawn(|| {
                start.wait();

                for task in taken {
                    let request = read(&json!({"task": task})).unwrap();

                    // The store refuses it if the deactivation came first.
                    drop(take_task(context(), &agent, request));
                }
            });
            scope.spawn(|| {
                start.wait();

                for task in assigned {
                    let request =
                        json!({"task": task, "assignee": "agent", "expected_assignee": null});

                    drop(assign_task(context(), &greg, read(&request).unwrap()));
                }
            });
            scope.spawn(|| {
                start.wait();

                let request = read(&json!({"actor": "agent"})).unwrap();

                deactivate_actor(context(), &greg, request).result.unwrap();
            });
        });

        for task in &tasks {
            assert_eq!(show(&workspace, task).assignee, None);
        }
    }
}

#[test]
fn a_revoke_of_all_grants_releases_nothing() {
    let workspace = with_lanes();
    let task = add_held(&workspace, &workspace.agent(), "ENG");
    let before = show(&workspace, &task);

    workspace.revoke_all_of_agent();
    assert_eq!(show(&workspace, &task), before);
}

/// The admin needs no grant of its own in the lanes, and can stop itself.
#[test]
fn an_admin_that_deactivates_itself_releases_its_own_tasks() {
    let workspace = with_lanes();

    workspace.give_agent(Level::Admin, Scope::Workspace);

    let agent = workspace.agent();
    let task = add_held(&workspace, &agent, "ENG");

    run(
        &workspace,
        &agent,
        deactivate_actor,
        &json!({"actor": "agent"}),
    )
    .unwrap();
    assert_eq!(show(&workspace, &task).assignee, None);
    human(&workspace, reactivate_actor, &json!({"actor": "agent"}));
}

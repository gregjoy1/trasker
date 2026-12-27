//! The filters and the orders of the task list and of `next`.

use std::collections::{BTreeMap, BTreeSet};

use proptest::{prelude::*, sample::Index};
use serde_json::{Value, json};
use trasker_domain::{
    ActorId, LabelId, LaneId, Name, TaskId, Timestamp,
    access::{Access, Handle, Level, Scope},
    flow::{Lane, StatusType},
    planning::Project,
    work::{
        MetadataKey, MetadataValue, Priority, Task as DomainTask, TaskFacts, TaskFilter, TaskOrder,
        TaskSort, TimeRange,
    },
};
use trasker_operations::{
    OperationError, Sender,
    flow::create_status,
    planning::create_project,
    store::{Reader, Store},
    work::{
        ListTasks, assign_task, create_label, create_task, list_tasks, next_task, set_task_status,
        show_task, take_task, update_task,
    },
};
use trasker_protocol::{ErrorBody, Page, TaskOrKey, TaskRow};

use crate::{
    common::{NOW, TestWorkspace, human, read},
    random::{LABELS, METADATA_KEY, PROJECTS, check, contents, metadata_values, random_time},
    work_next::{all_tasks, obstacles_of},
};

fn list(
    workspace: &TestWorkspace,
    sender: &Sender,
    request: &Value,
) -> Result<Page<TaskRow>, ErrorBody> {
    list_tasks(workspace.context(), sender, read(request).unwrap())
        .result
        .map_err(|error| error.body())
}

fn keys(page: &Page<TaskRow>) -> Vec<&str> {
    page.items.iter().map(|task| task.key.as_str()).collect()
}

/// The keys of the list of the human, in one text.
fn listed(workspace: &TestWorkspace, request: &Value) -> String {
    keys(&list(workspace, &workspace.human(), request).unwrap()).join(" ")
}

fn next(
    workspace: &TestWorkspace,
    sender: &Sender,
    request: &Value,
) -> Result<Option<String>, ErrorBody> {
    next_task(workspace.context(), sender, read(request).unwrap())
        .result
        .map(|taken| taken.task.map(key))
        .map_err(|error| error.body())
}

fn key(task: TaskOrKey) -> String {
    match task {
        TaskOrKey::Task(task) => task.key,
        TaskOrKey::Key { key } => key,
    }
}

/// Makes a task as the human, and gives its key.
fn create(workspace: &TestWorkspace, lane: &str, values: &Value) -> String {
    let mut request = values.clone();

    request["lane"] = lane.into();
    request["title"] = "Fix login".into();

    key(create_task(
        workspace.context(),
        &workspace.human(),
        read(&request).unwrap(),
    )
    .result
    .unwrap())
}

fn add_label(workspace: &TestWorkspace, name: &str, lane: Option<&str>) {
    create_label(
        workspace.context(),
        &workspace.human(),
        read(&json!({"name": name, "lane": lane})).unwrap(),
    )
    .result
    .unwrap();
}

fn version(workspace: &TestWorkspace, task: &str) -> i64 {
    let request = read(&json!({"task": task})).unwrap();

    show_task(workspace.context(), &workspace.human(), request)
        .result
        .unwrap()
        .version
}

fn update(workspace: &TestWorkspace, task: &str, mut change: Value) {
    change["task"] = task.into();
    change["version"] = version(workspace, task).into();
    update_task(
        workspace.context(),
        &workspace.human(),
        read(&change).unwrap(),
    )
    .result
    .unwrap();
}

fn close(workspace: &TestWorkspace, task: &str) {
    let request = json!({
        "task": task,
        "version": version(workspace, task),
        "status_type": "done",
    });

    set_task_status(
        workspace.context(),
        &workspace.human(),
        read(&request).unwrap(),
    )
    .result
    .unwrap();
}

fn at(millis: i64) -> Timestamp {
    Timestamp::from_unix_millis(NOW.unix_millis() + millis)
}

fn with_lane() -> TestWorkspace {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    workspace
}

#[test]
fn a_status_or_a_type_also_selects_closed_tasks_without_closed() {
    let workspace = with_lane();

    workspace.add_lane("OPS");

    for (lane, status_type) in [
        ("ENG", "todo"),
        ("ENG", "review"),
        ("ENG", "done"),
        ("ENG", "canceled"),
        ("OPS", "done"),
    ] {
        create(&workspace, lane, &json!({"status_type": status_type}));
    }

    let reader = workspace.test.store.reader().unwrap();
    let eng = workspace.lane_scope("ENG").lane().unwrap();
    let done = reader
        .lane_statuses(eng)
        .unwrap()
        .iter()
        .find(|status| status.status_type() == StatusType::Done)
        .unwrap()
        .id()
        .to_string();

    for (request, expected) in [
        (json!({}), "ENG-1 ENG-2"),
        (json!({"status_type": "done"}), "ENG-3 OPS-1"),
        (
            json!({"status_type": ["done", "review"]}),
            "ENG-2 ENG-3 OPS-1",
        ),
        // Each lane has a status with this name.
        (json!({"status": "dONE"}), "ENG-3 OPS-1"),
        (json!({"status": done}), "ENG-3"),
        (json!({"status": ["Done", "Todo"]}), "ENG-1 ENG-3 OPS-1"),
        // A task must match both filters.
        (json!({"status": "Done", "status_type": "todo"}), ""),
        (json!({"status_type": "todo", "closed": true}), "ENG-1"),
    ] {
        assert_eq!(listed(&workspace, &request), expected, "{request}");
    }
}

#[test]
fn a_repeated_filter_means_one_of_these_and_a_repeated_label_all_of_these() {
    let workspace = with_lane();

    workspace.add_lane("OPS");
    add_label(&workspace, "bug", None);
    add_label(&workspace, "area", Some("ENG"));
    add_label(&workspace, "area", Some("OPS"));

    create(
        &workspace,
        "ENG",
        &json!({"labels": ["bug", "area"], "priority": "high"}),
    );
    create(
        &workspace,
        "ENG",
        &json!({"labels": ["bug"], "priority": "low"}),
    );
    create(&workspace, "OPS", &json!({"labels": ["area"]}));
    create(&workspace, "OPS", &json!({}));

    for (request, expected) in [
        (json!({"label": "bug"}), "ENG-1 ENG-2"),
        (json!({"label": ["BUG", "area"]}), "ENG-1"),
        // One name for the labels of two lanes.
        (json!({"label": "area"}), "ENG-1 OPS-1"),
        (json!({"without_label": "bug"}), "OPS-1 OPS-2"),
        (json!({"without_label": ["bug", "area"]}), "OPS-2"),
        (json!({"label": "area", "without_label": "bug"}), "OPS-1"),
        (json!({"priority": ["high", "low"]}), "ENG-1 ENG-2"),
        (
            json!({"priority": "medium", "lane": "OPS", "label": "area"}),
            "OPS-1",
        ),
    ] {
        assert_eq!(listed(&workspace, &request), expected, "{request}");
    }
}

#[test]
fn a_task_is_found_by_its_metadata_with_the_exact_value() {
    let workspace = with_lane();

    for metadata in [
        json!({"ci.run": "1"}),
        json!({"ci.run": 1, "ci.ok": true}),
        json!({"ci.run": "a=b"}),
        json!({"ci.ok": true}),
    ] {
        create(&workspace, "ENG", &json!({"metadata": metadata}));
    }

    for (request, expected) in [
        (json!({"metadata": "ci.run=1"}), "ENG-1"),
        (json!({"metadata_json": "ci.run=1"}), "ENG-2"),
        (json!({"metadata_json": "ci.run=1.0"}), "ENG-2"),
        (json!({"metadata": "ci.run=a=b"}), "ENG-3"),
        // One of the values for one key, and all of the keys.
        (
            json!({"metadata": ["ci.run=1", "ci.run=a=b"], "metadata_json": "ci.run=1"}),
            "ENG-1 ENG-2 ENG-3",
        ),
        (
            json!({"metadata_json": ["ci.run=1", "ci.ok=true"]}),
            "ENG-2",
        ),
        (json!({"metadata": "CI.run=1"}), ""),
    ] {
        assert_eq!(listed(&workspace, &request), expected, "{request}");
    }

    for (field, entry) in [
        ("metadata", "ci.run"),
        ("metadata", "ci.run="),
        ("metadata", "ci run=1"),
        ("metadata_json", "ci.run=one"),
        ("metadata_json", "ci.run=null"),
    ] {
        let refused = read::<ListTasks>(&json!({field: entry}));

        assert_eq!(
            Vec::from_iter(refused.unwrap_err().fields()),
            [field],
            "{entry}"
        );
    }
}

#[test]
fn a_task_is_found_by_its_holder_and_by_its_calculated_values() {
    let workspace = with_lane();

    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));

    for values in [
        json!({}),
        json!({}),
        json!({}),
        json!({"blocked_by": ["ENG-1"]}),
        json!({"status_type": "review"}),
        json!({"status_type": "review"}),
    ] {
        create(&workspace, "ENG", &values);
    }

    let assign = json!({"task": "ENG-2", "assignee": "agent", "expected_assignee": null});

    assign_task(
        workspace.context(),
        &workspace.human(),
        read(&assign).unwrap(),
    )
    .result
    .unwrap();

    for task in ["ENG-3", "ENG-6"] {
        take_task(
            workspace.context(),
            &workspace.agent(),
            read(&json!({"task": task})).unwrap(),
        )
        .result
        .unwrap();
    }

    for (request, expected) in [
        (json!({"assignee": "agent"}), "ENG-2 ENG-3 ENG-6"),
        (json!({"assignee": "greg"}), ""),
        (
            json!({"assignee": ["agent", "greg"], "held": false}),
            "ENG-2",
        ),
        (json!({"assignee_session": "worker 1"}), "ENG-3 ENG-6"),
        (json!({"assignee_session": "worker 2"}), ""),
        (json!({"held": false}), "ENG-1 ENG-2 ENG-4 ENG-5"),
        (json!({"held": true}), "ENG-3 ENG-6"),
        // `ENG-2` is reserved for the agent.
        (json!({"ready": true}), "ENG-1"),
        (json!({"ready": false}), "ENG-2 ENG-3 ENG-4 ENG-5 ENG-6"),
        (json!({"blocked": true}), "ENG-4"),
        (
            json!({"blocked": false, "status_type": "todo"}),
            "ENG-1 ENG-2 ENG-3",
        ),
        (json!({"waits_for_review": true}), "ENG-5"),
        (
            json!({"waits_for_review": false, "status_type": "review"}),
            "ENG-6",
        ),
    ] {
        assert_eq!(listed(&workspace, &request), expected, "{request}");
    }

    let of_agent = list(&workspace, &workspace.agent(), &json!({"ready": true})).unwrap();

    assert_eq!(keys(&of_agent), ["ENG-1", "ENG-2"]);

    let unknown = list(
        &workspace,
        &workspace.human(),
        &json!({"assignee": "nobody"}),
    );

    assert_eq!(unknown.unwrap_err().code, "not_found");
}

#[test]
fn a_task_is_found_by_its_times_without_the_limits() {
    let mut workspace = with_lane();

    for (created, due_at) in [(0, None), (10, Some(50)), (20, Some(60))] {
        workspace.set_time(at(created));
        create(
            &workspace,
            "ENG",
            &json!({"due_at": due_at.map(random_time)}),
        );
    }

    workspace.set_time(at(30));
    update(&workspace, "ENG-1", json!({"priority": "low"}));

    for (request, expected) in [
        (json!({"created_after": random_time(0)}), "ENG-2 ENG-3"),
        (json!({"created_before": random_time(20)}), "ENG-2 ENG-1"),
        (
            json!({"created_after": random_time(0), "created_before": random_time(20)}),
            "ENG-2",
        ),
        (json!({"updated_after": random_time(20)}), "ENG-1"),
        (json!({"updated_before": random_time(20)}), "ENG-2"),
        // A task without a date is in no range.
        (json!({"due_before": random_time(60)}), "ENG-2"),
        (json!({"due_after": random_time(0)}), "ENG-2 ENG-3"),
    ] {
        assert_eq!(listed(&workspace, &request), expected, "{request}");
    }
}

#[test]
fn a_parent_selects_its_direct_sub_tasks_and_below_selects_all_levels() {
    let workspace = with_lane();

    workspace.add_lane("OPS");
    create(&workspace, "ENG", &json!({}));
    create(&workspace, "ENG", &json!({"parent": "ENG-1"}));
    create(&workspace, "OPS", &json!({"parent": "ENG-2"}));
    create(&workspace, "ENG", &json!({}));
    create(&workspace, "ENG", &json!({"parent": "ENG-3"}));

    for (request, expected) in [
        (json!({"parent": "ENG-1"}), "ENG-2"),
        (json!({"parent": ["ENG-1", "ENG-3"]}), "ENG-2 ENG-4"),
        (json!({"below": "ENG-1"}), "ENG-2 OPS-1"),
        // A task of the filter can be below a different one.
        (json!({"below": ["ENG-1", "ENG-2"]}), "ENG-2 OPS-1"),
        (json!({"below": "ENG-1", "lane": "OPS"}), "OPS-1"),
        (json!({"below": "OPS-1"}), ""),
    ] {
        assert_eq!(listed(&workspace, &request), expected, "{request}");
    }
}

/// The agent reads `ENG`, and nothing in `OPS`.
#[test]
fn no_filter_shows_that_a_hidden_object_exists() {
    let workspace = with_lane();

    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));
    workspace.add_lane("OPS");
    add_label(&workspace, "secret", Some("OPS"));
    create_status(
        workspace.context(),
        &workspace.human(),
        read(&json!({"lane": "OPS", "name": "Hidden", "type": "review"})).unwrap(),
    )
    .result
    .unwrap();
    create(&workspace, "OPS", &json!({}));

    let agent = workspace.agent();

    for (field, hidden, missing) in [
        ("parent", "OPS-1", "OPS-9"),
        ("below", "OPS-1", "OPS-9"),
        ("label", "secret", "missing"),
        ("without_label", "secret", "missing"),
        ("status", "Hidden", "Missing"),
    ] {
        for send in [
            |workspace: &_, sender: &_, request: &_| list(workspace, sender, request).unwrap_err(),
            |workspace: &_, sender: &_, request: &_| next(workspace, sender, request).unwrap_err(),
        ] {
            let [mut of_hidden, of_missing] =
                [hidden, missing].map(|name| send(&workspace, &agent, &json!({field: name})));

            of_hidden.message = of_hidden.message.replace(hidden, missing);
            of_hidden.details["name"] = missing.into();
            assert_eq!(of_hidden.code, "not_found");
            assert_eq!(of_hidden, of_missing, "{field}");
        }
    }
}

/// `ENG-1` has a hidden sub-task, and below it are a readable and a hidden one.
/// The last task is below two hidden ones, and only their link connects it with
/// `ENG-1`.
#[test]
fn below_follows_no_link_between_two_hidden_tasks() {
    let workspace = with_lane();

    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));
    workspace.add_lane("OPS");

    for (lane, parent) in [
        ("ENG", None),
        ("OPS", Some("ENG-1")),
        ("ENG", Some("OPS-1")),
        ("OPS", Some("OPS-1")),
        ("ENG", Some("OPS-2")),
    ] {
        create(&workspace, lane, &json!({"parent": parent}));
    }

    let below = json!({"below": "ENG-1"});
    let agent = workspace.agent();

    assert_eq!(listed(&workspace, &below), "OPS-1 ENG-2 OPS-2 ENG-3");
    assert_eq!(keys(&list(&workspace, &agent, &below).unwrap()), ["ENG-2"]);
    assert_eq!(
        next(&workspace, &agent, &below).unwrap().as_deref(),
        Some("ENG-2")
    );
    assert_eq!(next(&workspace, &agent, &below).unwrap(), None);
    assert_eq!(
        next(&workspace, &agent, &json!({})).unwrap().as_deref(),
        Some("ENG-3")
    );
}

/// The conditions of too many values make a query that the store cannot run.
#[test]
fn a_filter_has_a_maximum_number_of_values_and_the_store_accepts_it() {
    let workspace = with_lane();

    add_label(&workspace, "ui", None);

    let filter = |values: usize| {
        let entries = |name: &str| -> Vec<_> {
            (0..values)
                .map(|number| format!("{name}.{number}=1"))
                .collect()
        };

        json!({
            "label": vec!["ui"; values],
            "without_label": vec!["ui"; values],
            "metadata": entries("text"),
            "metadata_json": entries("number"),
        })
    };

    assert_eq!(listed(&workspace, &filter(200)), "");
    assert_eq!(
        next(&workspace, &workspace.agent(), &filter(200)).unwrap(),
        None
    );

    let refused = read::<ListTasks>(&filter(201)).unwrap_err();
    let error = OperationError::from(refused).body();

    assert_eq!(error.code, "too_large");
    assert_eq!(
        error.details["mistakes"][0],
        json!({
            "field": "label",
            "problem": "has 201 values, and the maximum is 200",
            "limit": 200,
            "actual": 201,
        })
    );
}

#[test]
fn next_takes_the_best_task_that_matches_its_filters() {
    let workspace = with_lane();
    let human = workspace.human();
    let next = |request: Value| next(&workspace, &human, &request).unwrap();

    create(
        &workspace,
        "ENG",
        &json!({"priority": "low", "labels": ["ready-for-agent"]}),
    );
    create(&workspace, "ENG", &json!({"status_type": "review"}));
    create(&workspace, "ENG", &json!({"status_type": "active"}));
    create(
        &workspace,
        "ENG",
        &json!({"status_type": "done", "priority": "urgent"}),
    );
    create(
        &workspace,
        "ENG",
        &json!({"parent": "ENG-3", "status_type": "backlog"}),
    );
    create(&workspace, "ENG", &json!({"metadata": {"ci.run": 7}}));
    create(&workspace, "ENG", &json!({}));

    assert_eq!(
        next(json!({"label": "ready-for-agent"})).as_deref(),
        Some("ENG-1")
    );
    // Without a status in the filter, only planned tasks.
    assert_eq!(next(json!({"parent": "ENG-3"})), None);
    // An open sub-task still stops its parent, and no one can take a closed task.
    assert_eq!(next(json!({"status_type": "active"})), None);
    assert_eq!(next(json!({"status_type": "done"})), None);
    assert_eq!(next(json!({"status": "Done"})), None);
    assert_eq!(
        next(json!({"status_type": ["review", "done"]})).as_deref(),
        Some("ENG-2")
    );
    assert_eq!(
        next(json!({"below": "ENG-3", "status_type": "backlog"})).as_deref(),
        Some("ENG-5")
    );
    assert_eq!(
        next(json!({"metadata_json": "ci.run=7"})).as_deref(),
        Some("ENG-6")
    );
    assert_eq!(next(json!({})).as_deref(), Some("ENG-7"));

    let refused = read::<trasker_operations::work::NextTask>(&json!({"priority": "high"}));

    assert_eq!(Vec::from_iter(refused.unwrap_err().fields()), ["priority"]);
}

const SORTS: [&str; 4] = ["priority", "created_at", "updated_at", "due_at"];

/// Eight tasks. Each order of them is different.
fn with_different_tasks() -> TestWorkspace {
    let mut workspace = with_lane();

    for (created, priority, due_at) in [
        (0, "low", Some(500)),
        (10, "high", None),
        (20, "medium", Some(300)),
        (30, "urgent", Some(700)),
        (40, "medium", Some(300)),
        (50, "high", Some(100)),
        (60, "low", None),
        (70, "urgent", Some(900)),
    ] {
        workspace.set_time(at(created));
        create(
            &workspace,
            "ENG",
            &json!({"priority": priority, "due_at": due_at.map(random_time)}),
        );
    }

    for (changed, task) in [(100, "ENG-5"), (110, "ENG-2"), (120, "ENG-7")] {
        workspace.set_time(at(changed));
        update(&workspace, task, json!({"title": "New"}));
    }

    workspace.set_time(at(200));

    workspace
}

#[test]
fn each_order_can_be_reversed_and_tasks_without_a_due_date_are_always_last() {
    let workspace = with_different_tasks();

    for (sort, usual, reversed) in [
        ("priority", "4 8 2 6 3 5 1 7", "1 7 3 5 2 6 4 8"),
        ("created_at", "1 2 3 4 5 6 7 8", "8 7 6 5 4 3 2 1"),
        ("updated_at", "7 2 5 8 6 4 3 1", "1 3 4 6 8 5 2 7"),
        ("due_at", "6 3 5 1 4 8 2 7", "8 4 1 3 5 6 2 7"),
    ] {
        for (reverse, expected) in [(false, usual), (true, reversed)] {
            let request = json!({"sort": sort, "reverse": reverse});

            assert_eq!(
                listed(&workspace, &request).replace("ENG-", ""),
                expected,
                "{request}"
            );
        }
    }
}

/// `docs/design/queries.md`, "Pages".
#[test]
fn changes_between_two_pages_hide_no_other_task_in_any_order() {
    for sort in SORTS {
        for reverse in [false, true] {
            let mut workspace = with_different_tasks();
            let request = json!({"sort": sort, "reverse": reverse, "limit": 3});
            let mut all = request.clone();

            all["limit"] = 200.into();

            let before = listed(&workspace, &all);
            let before: Vec<_> = before.split(' ').collect();
            // Two tasks of the first page, and two of the next ones.
            let changed = [before[0], before[2], before[3], before[6]];
            let first = list(&workspace, &workspace.human(), &request).unwrap();
            let mut found: Vec<_> = keys(&first).into_iter().map(ToOwned::to_owned).collect();
            let mut cursor = first.next_cursor;

            assert_eq!(found, before[..3]);

            close(&workspace, changed[0]);
            close(&workspace, changed[2]);
            workspace.set_time(at(1_000));
            update(
                &workspace,
                changed[1],
                json!({"priority": "low", "due_at": random_time(2_000)}),
            );
            update(
                &workspace,
                changed[3],
                json!({"priority": "urgent", "due_at": random_time(1)}),
            );

            while let Some(after) = cursor {
                let mut request = request.clone();

                request["after"] = after.into();

                let page = list(&workspace, &workspace.human(), &request).unwrap();

                found.extend(keys(&page).into_iter().map(ToOwned::to_owned));
                cursor = page.next_cursor;
            }

            let unchanged = |keys: Vec<&str>| -> Vec<String> {
                keys.into_iter()
                    .filter(|key| !changed.contains(key))
                    .map(ToOwned::to_owned)
                    .collect()
            };

            assert!(!found.contains(&changed[2].to_owned()), "{request}");
            assert_eq!(
                unchanged(found.iter().map(String::as_str).collect()),
                unchanged(before.clone()),
                "{request}"
            );
        }
    }
}

#[test]
fn a_cursor_is_refused_with_different_filters_or_a_different_order() {
    let workspace = with_lane();

    workspace.add_lane("OPS");

    human(&workspace, create_project, &json!({"name": "Launch"}));

    for number in 0..3 {
        create(
            &workspace,
            "ENG",
            &json!({
                "parent": (number > 0).then_some("ENG-1"),
                "project": "Launch",
                "labels": ["ready-for-agent"],
                "metadata": {"ci.run": 1},
                "due_at": random_time(0),
            }),
        );
    }

    let greg = workspace.human();
    let cursor = |request: &Value| {
        let mut request = request.clone();

        request["limit"] = 1.into();
        list(&workspace, &greg, &request)
            .unwrap()
            .next_cursor
            .unwrap()
    };
    let after = |request: &Value, cursor: &str| {
        let mut request = request.clone();

        request["after"] = cursor.into();
        list(&workspace, &greg, &request).map_err(|error| error.code)
    };
    let requests = [
        json!({}),
        json!({"closed": true}),
        json!({"status_type": "todo"}),
        json!({"status": "Todo"}),
        json!({"parent": "ENG-1"}),
        json!({"below": "ENG-1"}),
        json!({"label": "ready-for-agent"}),
        json!({"without_label": "wayfinder:map"}),
        json!({"metadata_json": "ci.run=1"}),
        json!({"project": "Launch"}),
        json!({"held": false}),
        json!({"priority": "medium"}),
        json!({"created_after": random_time(-1)}),
        json!({"updated_after": random_time(-1)}),
        json!({"due_after": random_time(-1)}),
        json!({"due_before": random_time(1)}),
        json!({"ready": true}),
        json!({"blocked": false}),
        json!({"waits_for_review": false}),
        json!({"reverse": true}),
        json!({"sort": "created_at"}),
        json!({"sort": "created_at", "reverse": true}),
        json!({"sort": "due_at"}),
        json!({"sort": "updated_at"}),
    ];

    for (index, request) in requests.iter().enumerate() {
        let cursor = cursor(request);

        for (other_index, other) in requests.iter().enumerate() {
            let result = after(other, &cursor);

            if index == other_index {
                assert!(result.is_ok(), "{request}");
            } else {
                assert_eq!(result.unwrap_err(), "cursor_mismatch", "{request} {other}");
            }
        }
    }

    // The same filter in other words.
    for (one, same) in [
        (json!({}), json!({"sort": "priority", "reverse": false})),
        (
            json!({"label": "ready-for-agent"}),
            json!({"label": "Ready-For-Agent"}),
        ),
        (json!({"project": "Launch"}), json!({"project": "LAUNCH"})),
        (
            json!({"priority": ["high", "medium"]}),
            json!({"priority": ["medium", "high", "medium"]}),
        ),
    ] {
        assert!(after(&same, &cursor(&one)).is_ok(), "{same}");
    }

    // A new lane with a status of this name does not change the filter.
    let request = json!({"status": "Todo"});
    let of_todo = cursor(&request);

    workspace.add_lane("WEB");
    assert!(after(&request, &of_todo).is_ok());
}

/// The values of a random filter. A test gives it the objects of a workspace.
#[derive(Clone, Debug)]
struct RandomFilter {
    shared: Shared,
    only_of_list: OnlyOfList,
    order: TaskOrder,
}

/// The filters that `next` has too.
#[derive(Clone, Debug)]
struct Shared {
    status_types: Vec<StatusType>,
    status: Option<&'static str>,
    parent: Option<Index>,
    below: Option<Index>,
    labels: Vec<&'static str>,
    without_label: Option<&'static str>,
    metadata: Vec<Value>,
}

#[derive(Clone, Debug)]
struct OnlyOfList {
    projects: Vec<&'static str>,
    assignee: Option<&'static str>,
    session: Option<&'static str>,
    is_held: Option<bool>,
    priorities: Vec<Priority>,
    /// After and before, for each of the three times.
    times: [(Option<i64>, Option<i64>); 3],
    is_ready: Option<bool>,
    is_blocked: Option<bool>,
    waits_for_review: Option<bool>,
}

fn rarely<T: std::fmt::Debug>(
    values: impl Strategy<Value = T>,
) -> impl Strategy<Value = Option<T>> {
    prop::option::weighted(0.15, values)
}

fn random_filter() -> impl Strategy<Value = RandomFilter> {
    let some_types = prop::sample::subsequence(StatusType::ALL.to_vec(), 1..=5);
    let shared = (
        prop::option::weighted(0.4, some_types).prop_map(Option::unwrap_or_default),
        rarely(prop::sample::select(vec!["Todo", "In Progress", "done"])),
        rarely(any::<Index>()),
        prop::option::weighted(0.3, any::<Index>()),
        rarely(prop::sample::subsequence(LABELS.to_vec(), 1..=2))
            .prop_map(Option::unwrap_or_default),
        rarely(prop::sample::select(LABELS.to_vec())),
        rarely(prop::sample::subsequence(metadata_values(), 1..=2))
            .prop_map(Option::unwrap_or_default),
    )
        .prop_map(
            |(status_types, status, parent, below, labels, without_label, metadata)| Shared {
                status_types,
                status,
                parent,
                below,
                labels,
                without_label,
                metadata,
            },
        );
    let limits = || (rarely(0..5_i64), rarely(0..5_i64));
    let some_priorities = prop::sample::subsequence(
        vec![
            Priority::Low,
            Priority::Medium,
            Priority::High,
            Priority::Urgent,
        ],
        1..=3,
    );
    let only_of_list = (
        rarely(prop::sample::subsequence(PROJECTS.to_vec(), 1..=2))
            .prop_map(Option::unwrap_or_default),
        rarely(prop::sample::select(vec!["greg", "agent"])),
        rarely(prop::sample::select(vec!["worker 1", "worker 2"])),
        rarely(any::<bool>()),
        rarely(some_priorities).prop_map(Option::unwrap_or_default),
        [limits(), limits(), limits()],
        rarely(any::<bool>()),
        rarely(any::<bool>()),
        rarely(any::<bool>()),
    )
        .prop_map(
            |(
                projects,
                assignee,
                session,
                is_held,
                priorities,
                times,
                is_ready,
                is_blocked,
                waits,
            )| {
                OnlyOfList {
                    projects,
                    assignee,
                    session,
                    is_held,
                    priorities,
                    times,
                    is_ready,
                    is_blocked,
                    waits_for_review: waits,
                }
            },
        );
    let sorts = vec![
        TaskSort::Priority,
        TaskSort::CreatedAt,
        TaskSort::UpdatedAt,
        TaskSort::DueAt,
    ];
    let order = (prop::sample::select(sorts), any::<bool>())
        .prop_map(|(sort, is_reversed)| TaskOrder { sort, is_reversed });

    (shared, only_of_list, order).prop_map(|(shared, only_of_list, order)| RandomFilter {
        shared,
        only_of_list,
        order,
    })
}

/// What one actor can see, from the tasks themselves and not from the queries
/// that the operations use.
struct View<'a> {
    reader: &'a dyn Reader,
    actor: ActorId,
    access: Access,
    tasks: Vec<DomainTask>,
}

impl<'a> View<'a> {
    fn new(reader: &'a dyn Reader, sender: &Sender) -> Self {
        let token = reader.token_by_hash(&sender.token).unwrap().unwrap();

        Self {
            reader,
            actor: token.actor(),
            access: Access::new(reader.grants(token.actor()).unwrap()),
            tasks: all_tasks(reader),
        }
    }

    fn can(&self, level: Level, lane: LaneId) -> bool {
        self.access.permits(level, Scope::Lane(lane))
    }

    fn readable_lanes(&self) -> Vec<LaneId> {
        self.reader
            .lanes()
            .unwrap()
            .iter()
            .map(Lane::id)
            .filter(|lane| self.can(Level::Read, *lane))
            .collect()
    }

    fn labels(&self, name: &str) -> Vec<LabelId> {
        self.reader
            .labels()
            .unwrap()
            .iter()
            .filter(|label| label.name().as_str() == name)
            .map(trasker_domain::work::Label::id)
            .collect()
    }

    /// The projects with these names that the actor can read.
    fn projects(&self, names: &[&str]) -> Vec<Project> {
        let mut projects = self.reader.projects().unwrap();

        projects.retain(|project| {
            names.contains(&project.name().as_str())
                && self
                    .access
                    .permits(Level::Read, Scope::Project(project.id()))
        });

        projects
    }

    fn task(&self, id: TaskId) -> &DomainTask {
        self.tasks.iter().find(|task| task.id() == id).unwrap()
    }

    fn facts(&self, task: &DomainTask) -> TaskFacts {
        let mut ancestors = Vec::new();
        let mut current = task;

        while let Some(parent) = current.parent().map(|parent| self.task(parent)) {
            if ![current, parent]
                .map(|task| self.can(Level::Read, task.lane()))
                .contains(&true)
            {
                break;
            }

            ancestors.push(parent.id());
            current = parent;
        }

        TaskFacts {
            obstacles: obstacles_of(self.reader, &self.tasks, task),
            ancestors,
        }
    }

    /// The tasks in lanes with this level that a filter selects, in an order.
    fn select(&self, level: Level, filter: &TaskFilter, order: TaskOrder) -> Vec<&DomainTask> {
        let mut selected: Vec<_> = self
            .tasks
            .iter()
            .filter(|task| self.can(level, task.lane()))
            .filter(|task| filter.selects(task, &self.facts(task)))
            .collect();

        selected.sort_by_key(|task| task.place(order));

        selected
    }
}

impl Shared {
    /// Gives the filter in the form of a request and in that of the domain. It
    /// leaves out a name that the caller cannot know.
    fn make(&self, view: &View<'_>) -> (Value, TaskFilter) {
        let lanes = view.readable_lanes();
        let readable: Vec<_> = view
            .tasks
            .iter()
            .filter(|task| lanes.contains(&task.lane()))
            .collect();
        let find = |index: &Option<Index>| {
            index
                .as_ref()
                .filter(|_| !readable.is_empty())
                .map(|index| index.get(&readable).id())
        };
        let status = self.status.filter(|_| !lanes.is_empty());
        let known_labels = |names: &[&'static str]| -> Vec<&'static str> {
            names
                .iter()
                .copied()
                .filter(|name| *name != "area" || !lanes.is_empty())
                .collect()
        };
        let labels = known_labels(&self.labels);
        let without_labels = known_labels(self.without_label.as_slice());
        let [parent, below] = [&self.parent, &self.below].map(find);
        let types: Vec<_> = self
            .status_types
            .iter()
            .map(|status_type| format!("{status_type:?}").to_lowercase())
            .collect();
        let entries = |are_texts: bool| -> Vec<String> {
            self.metadata
                .iter()
                .filter(|value| value.is_string() == are_texts)
                .map(|value| match value {
                    Value::String(text) => format!("{METADATA_KEY}={text}"),
                    value => format!("{METADATA_KEY}={value}"),
                })
                .collect()
        };
        let request = json!({
            "status_type": types,
            "status": status,
            "parent": parent.map(|id| id.to_string()),
            "below": below.map(|id| id.to_string()),
            "label": labels,
            "without_label": without_labels,
            "metadata": entries(true),
            "metadata_json": entries(false),
        });
        let statuses = lanes
            .iter()
            .flat_map(|lane| view.reader.lane_statuses(*lane).unwrap())
            .filter(|named| {
                status.is_some_and(|name| named.name().as_str().eq_ignore_ascii_case(name))
            })
            .map(|named| named.id())
            .collect();
        let values: Vec<_> = self
            .metadata
            .iter()
            .map(|value| match value {
                Value::String(text) => MetadataValue::text(text.clone()).unwrap(),
                Value::Bool(value) => MetadataValue::truth(*value),
                value => MetadataValue::integer(value.as_i64().unwrap()),
            })
            .collect();
        let filter = TaskFilter {
            status_types: self.status_types.clone(),
            statuses,
            parents: parent.into_iter().collect(),
            ancestors: below.into_iter().collect(),
            labels: labels.iter().map(|name| view.labels(name)).collect(),
            without_labels: without_labels
                .iter()
                .flat_map(|name| view.labels(name))
                .collect(),
            metadata: if values.is_empty() {
                BTreeMap::new()
            } else {
                BTreeMap::from([(MetadataKey::new(METADATA_KEY).unwrap(), values)])
            },
            ..TaskFilter::default()
        };

        (request, filter)
    }

    fn selects_statuses(&self, filter: &TaskFilter) -> bool {
        !(filter.statuses.is_empty() && self.status_types.is_empty())
    }
}

impl OnlyOfList {
    fn add(&self, view: &View<'_>, request: &mut Value, filter: &mut TaskFilter) {
        let projects = view.projects(&self.projects);

        for (name, value) in [
            (
                "project",
                projects
                    .iter()
                    .map(|project| project.name().as_str())
                    .collect(),
            ),
            ("assignee", json!(self.assignee)),
            ("assignee_session", json!(self.session)),
            ("held", json!(self.is_held)),
            ("ready", json!(self.is_ready)),
            ("blocked", json!(self.is_blocked)),
            ("waits_for_review", json!(self.waits_for_review)),
            (
                "priority",
                self.priorities
                    .iter()
                    .map(|priority| format!("{priority:?}").to_lowercase())
                    .collect(),
            ),
        ] {
            request[name] = value;
        }

        for (name, (after, before)) in ["created", "updated", "due"].into_iter().zip(self.times) {
            request[format!("{name}_after")] = json!(after.map(random_time));
            request[format!("{name}_before")] = json!(before.map(random_time));
        }

        let [created_at, updated_at, due_at] = self.times.map(|(after, before)| TimeRange {
            after: after.map(at),
            before: before.map(at),
        });

        *filter = TaskFilter {
            projects: projects.iter().map(Project::id).collect(),
            assignees: self
                .assignee
                .map(|handle| {
                    let handle = Handle::new(handle).unwrap();

                    view.reader.actor_by_handle(&handle).unwrap().unwrap().id()
                })
                .into_iter()
                .collect(),
            sessions: self
                .session
                .map(|session| Name::new(session).unwrap())
                .into_iter()
                .collect(),
            is_held: self.is_held,
            priorities: self.priorities.clone(),
            created_at,
            updated_at,
            due_at,
            is_ready: self.is_ready.map(|is_ready| (view.actor, is_ready)),
            is_blocked: self.is_blocked,
            waits_for_review: self.waits_for_review,
            ..filter.clone()
        };
    }
}

/// All pages, with three rows in each.
fn all_pages(workspace: &TestWorkspace, sender: &Sender, mut request: Value) -> Vec<TaskRow> {
    let mut rows = Vec::new();

    request["limit"] = 3.into();

    loop {
        let page = list(workspace, sender, &request).unwrap();

        rows.extend(page.items);

        match page.next_cursor {
            Some(cursor) => request["after"] = cursor.into(),
            None => return rows,
        }
    }
}

/// `docs/design/architecture.md`, "Rules in queries".
#[test]
fn in_random_workspaces_the_filters_select_the_tasks_that_the_domain_selects() {
    let filters = prop::collection::vec(random_filter(), 6);

    check(
        42,
        16,
        &(contents(0..=20), filters),
        |(contents, filters)| {
            let workspace = contents.make();

            for sender in [workspace.human(), workspace.agent()] {
                for RandomFilter {
                    shared,
                    only_of_list,
                    order,
                } in &filters
                {
                    let reader = workspace.test.store.reader().unwrap();
                    let view = View::new(&*reader, &sender);
                    let (request, filter) = shared.make(&view);
                    let selects_statuses = shared.selects_statuses(&filter);
                    let mut of_list = filter.clone();
                    let mut request_of_list = request.clone();

                    only_of_list.add(&view, &mut request_of_list, &mut of_list);
                    request_of_list["reverse"] = order.is_reversed.into();
                    request_of_list["sort"] = match order.sort {
                        TaskSort::Priority => "priority",
                        TaskSort::CreatedAt => "created_at",
                        TaskSort::UpdatedAt => "updated_at",
                        TaskSort::DueAt => "due_at",
                    }
                    .into();

                    if !selects_statuses {
                        of_list.status_types = StatusType::ALL
                            .into_iter()
                            .filter(|status_type| !status_type.is_closed())
                            .collect();
                    }

                    let expected: Vec<_> = view
                        .select(Level::Read, &of_list, *order)
                        .into_iter()
                        .map(|task| {
                            let values =
                                task.calculated_values(view.actor, view.facts(task).obstacles);

                            let project = view
                                .projects(&PROJECTS)
                                .into_iter()
                                .find(|project| task.project() == Some(project.id()))
                                .map(|project| project.name().to_string());

                            (
                                task.id().as_uuid(),
                                project,
                                values.is_ready,
                                values.is_blocked,
                            )
                        })
                        .collect();
                    let rows: Vec<_> = all_pages(&workspace, &sender, request_of_list.clone())
                        .into_iter()
                        .map(|row| {
                            (
                                row.id,
                                row.project.map(|project| project.name),
                                row.calculated.is_ready,
                                row.calculated.is_blocked,
                            )
                        })
                        .collect();

                    assert_eq!(rows, expected, "{request_of_list}");

                    let mut of_next = filter;

                    if !selects_statuses {
                        of_next.status_types = vec![StatusType::Todo];
                    }

                    let expected = view
                        .select(Level::Work, &of_next, TaskOrder::default())
                        .into_iter()
                        .find(|task| task.is_free_for(view.actor, view.facts(task).obstacles))
                        .map(|task| task.key().to_string());

                    // It takes the task, so the next filter finds different contents.
                    assert_eq!(
                        next(&workspace, &sender, &request).unwrap(),
                        expected,
                        "{request}"
                    );
                }
            }
        },
    );
}

/// The random test proves little if its filters select nothing.
#[test]
fn the_random_filters_often_select_some_of_the_tasks() {
    let selected = std::cell::RefCell::new(BTreeSet::new());

    check(
        42,
        32,
        &(contents(10..=20), random_filter()),
        |(contents, filter)| {
            let workspace = contents.make();
            let reader = workspace.test.store.reader().unwrap();
            let view = View::new(&*reader, &workspace.human());
            let (_, mut of_list) = filter.shared.make(&view);

            filter.only_of_list.add(&view, &mut json!({}), &mut of_list);
            selected
                .borrow_mut()
                .insert(view.select(Level::Read, &of_list, filter.order).len());
        },
    );

    assert!(selected.borrow().len() > 3, "{selected:?}");
}

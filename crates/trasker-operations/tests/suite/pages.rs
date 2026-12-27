//! The lists of tasks and lanes, and the pages that all lists share.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use trasker_domain::{
    LaneId, TaskId,
    access::{Level, Scope},
    flow::StatusType,
    work::{Task, TaskFilter, TaskOrder, TaskSort},
};
use trasker_operations::{
    OperationError, Sender,
    flow::list_lanes,
    store::{Reader, Store, TaskSelection},
    work::{create_task, list_tasks},
};
use trasker_protocol::{ErrorBody, ErrorClass, Lane, Operation, Page, TaskRow};

use crate::{
    common::{TestWorkspace, change_store, read},
    send::send,
};

fn tasks(
    workspace: &TestWorkspace,
    sender: &Sender,
    request: &Value,
) -> Result<Page<TaskRow>, ErrorBody> {
    list_tasks(workspace.context(), sender, read(request).unwrap())
        .result
        .map_err(|error| error.body())
}

fn lanes(workspace: &TestWorkspace, request: &Value) -> Result<Page<Lane>, ErrorBody> {
    list_lanes(
        workspace.context(),
        &workspace.human(),
        read(request).unwrap(),
    )
    .result
    .map_err(|error| error.body())
}

fn add(workspace: &TestWorkspace, lane: &str, title: &str, priority: &str, status: &str) {
    let request = json!({
        "lane": lane,
        "title": title,
        "priority": priority,
        "status_type": status,
        "description": "The details",
    });

    create_task(
        workspace.context(),
        &workspace.human(),
        read(&request).unwrap(),
    )
    .result
    .unwrap();
}

fn titles(page: &Page<TaskRow>) -> Vec<&str> {
    page.items.iter().map(|task| task.title.as_str()).collect()
}

/// The titles of all pages as the human, with one line for each page.
fn all_titles(workspace: &TestWorkspace, request: &Value) -> Vec<Vec<String>> {
    let mut request = request.clone();
    let mut all = Vec::new();

    loop {
        let page = tasks(workspace, &workspace.human(), &request).unwrap();

        all.push(titles(&page).into_iter().map(ToOwned::to_owned).collect());

        match page.next_cursor {
            Some(cursor) => request["after"] = cursor.into(),
            None => return all,
        }
    }
}

#[test]
fn the_highest_priority_is_first_and_then_the_oldest_task() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    for (title, priority) in [
        ("low", "low"),
        ("medium, new", "medium"),
        ("medium, second id", "medium"),
        ("medium, third id", "medium"),
        ("urgent", "urgent"),
        ("high", "high"),
    ] {
        add(&workspace, "ENG", title, priority, "todo");
    }

    change_store(
        &workspace,
        "UPDATE tasks SET created_at = created_at + 1 WHERE title = 'medium, new'",
    );

    let page = tasks(&workspace, &workspace.human(), &json!({})).unwrap();

    assert_eq!(
        titles(&page),
        [
            "urgent",
            "high",
            "medium, second id",
            "medium, third id",
            "medium, new",
            "low"
        ]
    );
    assert_eq!(page.next_cursor, None);
}

#[test]
fn closed_tasks_come_only_on_request() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    for status in [
        "triage", "backlog", "todo", "active", "review", "done", "canceled",
    ] {
        add(&workspace, "ENG", status, "medium", status);
    }

    let list = |request| tasks(&workspace, &workspace.human(), &request).unwrap();

    assert_eq!(
        titles(&list(json!({}))),
        ["triage", "backlog", "todo", "active", "review"]
    );
    assert_eq!(list(json!({"closed": true})).items.len(), 7);
}

#[test]
fn a_row_has_the_short_fields_and_not_the_description() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");
    add(&workspace, "ENG", "Fix login", "high", "active");

    let page = tasks(&workspace, &workspace.human(), &json!({})).unwrap();
    let row = serde_json::to_value(&page.items[0]).unwrap();

    assert_eq!(row["key"], "ENG-1");
    assert_eq!(row["title"], "Fix login");
    assert_eq!(row["lane"]["key"], "ENG");
    assert_eq!(row["status"]["name"], "In Progress");
    assert_eq!(row["status"]["type"], "active");
    assert_eq!(row["priority"], "high");
    assert_eq!(row["due_at"], Value::Null);
    assert_eq!(row["created_by"]["handle"], "greg");
    assert_eq!(row["created_at"], "2027-01-15T08:00:00.000Z");
    assert_eq!(row["has_description"], true);
    assert_eq!(row.get("description"), None);
}

#[test]
fn the_list_has_only_the_tasks_that_the_caller_can_read() {
    let workspace = TestWorkspace::new();
    let [eng, ops, _web] = ["ENG", "OPS", "WEB"].map(|key| {
        let lane = workspace.add_lane(key);

        add(&workspace, key, key, "medium", "todo");
        lane
    });
    let list = |request| tasks(&workspace, &workspace.agent(), &request);

    assert_eq!(titles(&list(json!({})).unwrap()), [""; 0]);

    workspace.give_agent(Level::Read, eng);
    // `submit` shows the lane, but no task in it.
    workspace.give_agent(Level::Submit, ops);

    // One row to load and one more: a hidden row must not count for the page.
    let page = list(json!({"limit": 1})).unwrap();

    assert_eq!(titles(&page), ["ENG"]);
    assert_eq!(page.next_cursor, None);
    assert_eq!(titles(&list(json!({"lane": "ENG"})).unwrap()), ["ENG"]);

    let denied = list(json!({"lane": ["ENG", "OPS"]})).unwrap_err();

    assert_eq!(denied.code, "access_denied");
    assert_eq!(denied.details["level"], "read");

    let [hidden, missing] = ["WEB", "NONE"].map(|lane| list(json!({"lane": lane})).unwrap_err());

    assert_eq!(
        (hidden.code.as_str(), missing.code.as_str()),
        ("not_found", "not_found")
    );

    let human = workspace.human();

    assert_eq!(
        titles(&tasks(&workspace, &human, &json!({"lane": ["WEB", "ENG", "WEB"]})).unwrap()),
        ["ENG", "WEB"]
    );
}

#[test]
fn the_server_checks_the_access_again_for_each_page() {
    let workspace = TestWorkspace::new();
    let lane = workspace.add_lane("ENG");

    for title in ["one", "two"] {
        add(&workspace, "ENG", title, "medium", "todo");
    }

    workspace.give_agent(Level::Read, lane);

    let list = |request| tasks(&workspace, &workspace.agent(), &request);
    let cursor = list(json!({"limit": 1})).unwrap().next_cursor.unwrap();

    assert_eq!(titles(&list(json!({"after": cursor})).unwrap()), ["two"]);

    workspace.revoke_all_of_agent();
    assert_eq!(titles(&list(json!({"after": cursor})).unwrap()), [""; 0]);
}

#[test]
fn pages_continue_after_the_last_row_also_if_that_row_is_gone() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    for title in ["1", "2", "3", "4", "5"] {
        add(&workspace, "ENG", title, "medium", "todo");
    }

    assert_eq!(
        all_titles(&workspace, &json!({"limit": 2})),
        [vec!["1", "2"], vec!["3", "4"], vec!["5"]]
    );
    // A full last page has no cursor to an empty one.
    assert_eq!(all_titles(&workspace, &json!({"limit": 5})).len(), 1);

    let first = tasks(&workspace, &workspace.human(), &json!({"limit": 2})).unwrap();

    for task in ["ENG-1", "ENG-2"] {
        let run =
            |operation, request| send(&workspace, &workspace.human(), operation, &request).unwrap();
        let version = &run(Operation::TaskShow, json!({"task": task}))["version"];

        run(
            Operation::TaskSetStatus,
            json!({"task": task, "version": version, "status_type": "done"}),
        );
    }

    let next = json!({"limit": 2, "after": first.next_cursor});

    assert_eq!(
        titles(&tasks(&workspace, &workspace.human(), &next).unwrap()),
        ["3", "4"]
    );
}

#[test]
fn a_cursor_belongs_to_one_list_with_its_filters() {
    let workspace = TestWorkspace::new();
    let Scope::Lane(eng) = workspace.add_lane("ENG") else {
        panic!("a lane has its own scope");
    };

    workspace.add_lane("OPS");

    for title in ["one", "two"] {
        add(&workspace, "ENG", title, "medium", "todo");
    }

    let list = |request| tasks(&workspace, &workspace.human(), &request);
    let after = |mut request: Value, cursor: &Option<String>| {
        request["after"] = json!(cursor);
        list(request)
    };
    let of_all = list(json!({"limit": 1})).unwrap().next_cursor;
    let of_lane = list(json!({"limit": 1, "lane": "ENG"}))
        .unwrap()
        .next_cursor;
    let of_lanes = lanes(&workspace, &json!({"limit": 1})).unwrap().next_cursor;

    assert!(of_all.is_some() && of_lane.is_some() && of_lanes.is_some());

    // A different page size, and the identifier of the same lane.
    assert_eq!(
        titles(&after(json!({"limit": 7}), &of_all).unwrap()),
        ["two"]
    );
    assert_eq!(
        titles(&after(json!({"lane": eng.to_string()}), &of_lane).unwrap()),
        ["two"]
    );

    for refused in [
        after(json!({"lane": "ENG"}), &of_all),
        after(json!({"closed": true}), &of_all),
        after(json!({}), &of_lane),
        after(json!({"lane": "OPS"}), &of_lane),
        after(json!({"lane": ["ENG", "OPS"]}), &of_lane),
        after(json!({}), &of_lanes),
    ] {
        let error = refused.unwrap_err();

        assert_eq!(
            (error.class, error.code.as_str()),
            (ErrorClass::Invalid, "cursor_mismatch")
        );
    }

    assert_eq!(
        lanes(&workspace, &json!({"after": of_all}))
            .unwrap_err()
            .code,
        "cursor_mismatch"
    );
}

#[test]
fn a_page_has_50_rows_unless_the_caller_asks_for_1_to_200() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    add(&workspace, "ENG", "A task", "medium", "todo");
    // Much faster than 200 commands.
    change_store(
        &workspace,
        "WITH RECURSIVE copies (number) AS (
             SELECT 2 UNION ALL SELECT number + 1 FROM copies WHERE number < 201
         )
         INSERT INTO tasks (id, lane_id, number, title, description, description_origin, status_id,
             priority, due_at, origin, external_ref, created_by, created_at, updated_at, version)
         SELECT format('00000000-0000-0000-0001-%012d', copies.number), lane_id, copies.number,
             title, description, description_origin, status_id, priority, due_at, origin,
             external_ref, created_by, created_at, updated_at, version
         FROM tasks, copies",
    );

    let rows = |request| {
        let page = tasks(&workspace, &workspace.human(), &request).unwrap();

        assert!(page.next_cursor.is_some());
        page.items.len()
    };

    assert_eq!(rows(json!({})), 50);
    assert_eq!(rows(json!({"limit": 1})), 1);
    assert_eq!(rows(json!({"limit": 200})), 200);

    for limit in [json!(0), json!(201), json!(-1), json!(1.5), json!("20")] {
        let refused = read::<trasker_operations::work::ListTasks>(&json!({"limit": limit}));
        let error = OperationError::from(refused.unwrap_err()).body();

        assert_eq!(error.code, "invalid_value", "{limit}");
        assert_eq!(
            error.details["mistakes"],
            json!([{"field": "limit", "problem": "must be a number from 1 to 200"}])
        );
    }
}

#[test]
fn a_text_that_is_not_a_cursor_is_refused() {
    for after in [json!(""), json!("abc"), json!("W10"), json!("ä"), json!(7)] {
        let refused = read::<trasker_operations::flow::ListLanes>(&json!({"after": after}));

        assert_eq!(
            Vec::from_iter(refused.unwrap_err().fields()),
            ["after"],
            "{after}"
        );
    }
}

#[test]
fn lanes_come_in_the_same_pages() {
    let workspace = TestWorkspace::new();

    for key in ["WEB", "ENG", "OPS"] {
        workspace.add_lane(key);
    }

    let keys = |page: &Page<Lane>| -> Vec<String> {
        page.items.iter().map(|lane| lane.key.clone()).collect()
    };
    let first = lanes(&workspace, &json!({"limit": 2})).unwrap();
    let last = lanes(&workspace, &json!({"limit": 2, "after": first.next_cursor})).unwrap();

    assert_eq!(keys(&first), ["ENG", "OPS"]);
    assert_eq!(keys(&last), ["WEB"]);
    assert_eq!(last.next_cursor, None);
}

/// A small generator, so that the same seed always gives the same workspace.
struct Random(u64);

impl Random {
    fn choose<T: Copy>(&mut self, choices: &[T]) -> T {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);

        choices[usize::try_from(self.0 >> 33).unwrap() % choices.len()]
    }
}

const ORDERS: [TaskOrder; 8] = {
    const fn order(sort: TaskSort, is_reversed: bool) -> TaskOrder {
        TaskOrder { sort, is_reversed }
    }

    [
        order(TaskSort::Priority, false),
        order(TaskSort::Priority, true),
        order(TaskSort::CreatedAt, false),
        order(TaskSort::CreatedAt, true),
        order(TaskSort::UpdatedAt, false),
        order(TaskSort::UpdatedAt, true),
        order(TaskSort::DueAt, false),
        order(TaskSort::DueAt, true),
    ]
};

/// The store selects and sorts, so compare it with the rules of the domain:
/// `docs/design/architecture.md`, "Rules in queries".
#[test]
fn each_order_of_the_query_agrees_with_the_domain() {
    for seed in 0..3 {
        let workspace = TestWorkspace::new();
        let mut random = Random(seed);
        let scopes = ["ENG", "OPS", "WEB"].map(|key| workspace.add_lane(key));
        let all_lanes: Vec<_> = scopes.iter().filter_map(|scope| scope.lane()).collect();

        for number in 0..50 {
            let lane = random.choose(&["ENG", "OPS", "WEB"]);
            let priority = random.choose(&["low", "medium", "high", "urgent"]);
            let status = random.choose(&StatusType::ALL);
            let status = format!("{status:?}").to_lowercase();

            add(&workspace, lane, &number.to_string(), priority, &status);
            change_store(
                &workspace,
                &format!(
                    "UPDATE tasks SET created_at = {}, updated_at = {}, due_at = {}
                     WHERE title = '{number}'",
                    random.choose(&[0, 1, 2, 3]),
                    random.choose(&[4, 5, 6]),
                    random.choose(&["7", "8", "9", "NULL"]),
                ),
            );
        }

        let reader = workspace.test.store.reader().unwrap();
        let ids = ids_of_all_tasks(&*reader, &all_lanes);
        let mut all: Vec<Task> = ids
            .into_iter()
            .map(|id| reader.task(id).unwrap().unwrap().task)
            .collect();

        assert_eq!(all.len(), 50);

        for order in ORDERS {
            all.sort_by_key(|task| task.place(order));

            for lanes in [&all_lanes[..], &all_lanes[1..2], &[]] {
                for after in [None, Some(all[25].place(order))] {
                    let expected: Vec<_> = all
                        .iter()
                        .filter(|task| lanes.contains(&task.lane()))
                        .filter(|task| after.is_none_or(|after| task.place(order) > after))
                        .map(Task::id)
                        .take(15)
                        .collect();
                    let selected: Vec<_> = reader
                        .tasks(&TaskSelection {
                            lanes,
                            filter: &TaskFilter::default(),
                            readable_lanes: &[],
                            free_for: None,
                            order,
                            after,
                            limit: 15,
                        })
                        .unwrap()
                        .iter()
                        .map(|task| task.id)
                        .collect();

                    assert_eq!(selected, expected, "seed {seed}, {order:?}");
                }
            }
        }
    }
}

fn ids_of_all_tasks(reader: &dyn Reader, lanes: &[LaneId]) -> BTreeSet<TaskId> {
    let selection = TaskSelection {
        lanes,
        filter: &TaskFilter::default(),
        readable_lanes: lanes,
        free_for: None,
        order: TaskOrder::default(),
        after: None,
        limit: 1_000,
    };

    reader
        .tasks(&selection)
        .unwrap()
        .iter()
        .map(|task| task.id)
        .collect()
}

//! The data that other programs keep on a task: metadata, the external
//! reference and the origin.

use serde_json::{Value, json};
use trasker_domain::{
    Timestamp,
    access::{Level, Scope},
};
use trasker_operations::{
    Answer, Sender,
    events::{ListEvents, list_events},
    fields::{Fields, FromFields},
    work::{
        CreateTask, ListTasks, SetTaskMetadata, ShowTask, UpdateTask, create_task, list_tasks,
        set_task_metadata, show_task, update_task,
    },
};
use trasker_protocol::{Call, ErrorBody, ErrorClass, Origin, Task, TaskOrKey};

use crate::common::{NOW, TestWorkspace, all_events, read};

fn create(workspace: &TestWorkspace, sender: &Sender, values: &Value) -> Answer<TaskOrKey> {
    let mut request = json!({"lane": "ENG", "title": "Fix login"});

    for (field, value) in values.as_object().unwrap() {
        request[field] = value.clone();
    }

    let mut fields = Fields::new(request.as_object().unwrap().clone());
    let sender = Sender::of_command(
        sender.token,
        <CreateTask as FromFields>::Call::OPERATION,
        &mut fields,
    );

    create_task(workspace.context(), &sender, fields.read().unwrap())
}

fn set(workspace: &TestWorkspace, sender: &Sender, values: &Value) -> Answer<TaskOrKey> {
    let mut request = values.clone();

    request["task"] = "ENG-1".into();

    let request: SetTaskMetadata = read(&request).unwrap();

    set_task_metadata(workspace.context(), sender, request)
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

fn show(workspace: &TestWorkspace) -> Task {
    let request: ShowTask = read(&json!({"task": "ENG-1"})).unwrap();

    show_task(workspace.context(), &workspace.human(), request)
        .result
        .unwrap()
}

fn metadata(task: &Task) -> Value {
    serde_json::to_value(&task.metadata).unwrap()
}

/// A workspace with the lane `ENG` and one task with this metadata.
fn with_metadata(values: &Value) -> (TestWorkspace, Task) {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    let task = full(create(
        &workspace,
        &workspace.human(),
        &json!({"metadata": values}),
    ));

    (workspace, task)
}

#[test]
fn a_change_sets_and_removes_keys_and_keeps_the_version() {
    let (mut workspace, before) =
        with_metadata(&json!({"ci.run": "run-1", "ci.old": true, "ci.empty": null}));

    assert_eq!(
        metadata(&before),
        json!({"ci.run": "run-1", "ci.old": true})
    );
    workspace.set_time(Timestamp::from_unix_millis(NOW.unix_millis() + 1_000));

    let after = full(set(
        &workspace,
        &workspace.human(),
        &json!({"metadata": {"ci.old": null, "github.pr": 123, "ci.share": 0.1, "ci.ok": false}}),
    ));

    assert_eq!(
        metadata(&after),
        json!({"ci.run": "run-1", "github.pr": 123, "ci.share": 0.1, "ci.ok": false})
    );
    assert_eq!(after.version, before.version);
    assert_ne!(after.updated_at, before.updated_at);
    assert_eq!(show(&workspace), after);

    // A program does not cause the edit of an agent to fail.
    let update: UpdateTask =
        read(&json!({"task": "ENG-1", "version": before.version, "title": "Fix it"})).unwrap();
    let updated = full(update_task(workspace.context(), &workspace.human(), update));

    assert_eq!(metadata(&updated), metadata(&after));
}

#[test]
fn the_event_of_a_change_has_only_the_changed_keys() {
    let (workspace, _) = with_metadata(&json!({"ci.run": "run-1", "ci.old": true, "ci.keep": 1}));
    let request =
        json!({"metadata": {"ci.run": "run-2", "ci.old": null, "ci.new": 5, "ci.keep": 1}});

    full(set(&workspace, &workspace.human(), &request));

    let request: ListEvents = read(&json!({"type": "task.metadata_changed"})).unwrap();
    let events = list_events(workspace.context(), &workspace.human(), request);
    let events = events.result.unwrap().items;

    assert_eq!(events.len(), 1);
    assert_eq!(
        serde_json::to_value(&events[0].changes).unwrap(),
        json!({"metadata": {
            "old": {"ci.run": "run-1", "ci.old": true, "ci.new": null},
            "new": {"ci.run": "run-2", "ci.old": null, "ci.new": 5},
        }})
    );
}

#[test]
fn a_change_to_the_same_values_saves_no_event() {
    let (workspace, before) = with_metadata(&json!({"ci.run": 1}));
    let events = all_events(&workspace);
    let same = json!({"metadata": {"ci.run": 1.0, "ci.absent": null}});

    assert_eq!(full(set(&workspace, &workspace.human(), &same)), before);
    assert_eq!(all_events(&workspace), events);
}

#[test]
fn a_false_condition_changes_nothing_and_names_its_keys() {
    let (workspace, before) = with_metadata(&json!({"ci.lock": "worker 1", "ci.count": 1}));
    let human = workspace.human();
    let events = all_events(&workspace);

    for (expected, keys) in [
        (json!({"ci.lock": null}), json!(["ci.lock"])),
        (json!({"ci.lock": "worker 2"}), json!(["ci.lock"])),
        // A text is never equal to a number.
        (
            json!({"ci.count": "1", "ci.lock": "worker 1", "ci.absent": 0}),
            json!(["ci.absent", "ci.count"]),
        ),
    ] {
        let values = json!({"ci.lock": "worker 3", "ci.new": 1});
        let refused = error(set(
            &workspace,
            &human,
            &json!({"metadata": values, "expected": expected}),
        ));

        assert_eq!(refused.class, ErrorClass::Conflict);
        assert_eq!(refused.code, "metadata_changed");
        assert_eq!(refused.details["metadata_keys"], keys);
        assert_eq!(refused.details["task"]["key"], "ENG-1");
        assert!(refused.message.contains("trasker task show ENG-1"));
        assert!(!refused.message.contains("worker"), "{}", refused.message);
    }

    assert_eq!(show(&workspace), before);
    assert_eq!(all_events(&workspace), events);

    let taken = json!({
        "metadata": {"ci.lock": "worker 3"},
        "expected": {"ci.lock": "worker 1", "ci.absent": null},
    });

    assert_eq!(
        full(set(&workspace, &human, &taken)).metadata["ci.lock"],
        "worker 3"
    );
}

#[test]
fn an_old_version_is_refused_if_the_caller_gives_one() {
    let (workspace, before) = with_metadata(&json!({}));
    let human = workspace.human();
    let update: UpdateTask =
        read(&json!({"task": "ENG-1", "version": before.version, "title": "Fix it"})).unwrap();
    let after = full(update_task(workspace.context(), &human, update));
    let set = |version| {
        let request = json!({"version": version, "metadata": {"ci.run": 1}});

        set(&workspace, &human, &request)
    };

    assert_eq!(error(set(before.version)).code, "version_conflict");
    assert!(show(&workspace).metadata.is_empty());
    assert_eq!(full(set(after.version)).version, after.version);
}

#[test]
fn a_key_above_the_maximum_number_is_refused_with_all_other_changes() {
    let many = |count: usize| -> Value {
        (0..count)
            .map(|number| (format!("key.{number}"), Value::from(number)))
            .collect()
    };
    let (workspace, before) = with_metadata(&many(100));
    let human = workspace.human();

    let refused = [
        set(
            &workspace,
            &human,
            &json!({"metadata": {"key.0": "new", "one.more": 1}}),
        ),
        create(&workspace, &human, &json!({"metadata": many(101)})),
    ];

    for refused in refused.map(error) {
        assert_eq!(refused.class, ErrorClass::Refused);
        assert_eq!(refused.code, "metadata_full");
        assert_eq!(
            (&refused.details["limit"], &refused.details["actual"]),
            (&json!(100), &json!(101))
        );
    }

    assert_eq!(show(&workspace), before);
    set(
        &workspace,
        &human,
        &json!({"metadata": {"key.0": null, "one.more": 1}}),
    )
    .result
    .unwrap();
}

#[test]
fn all_format_mistakes_come_together() {
    let details = |request: &Value| {
        let mistakes = read::<SetTaskMetadata>(request).unwrap_err();
        let fields: Vec<_> = mistakes.fields().into_iter().map(str::to_owned).collect();
        let code = trasker_operations::OperationError::from(mistakes)
            .body()
            .code;

        (fields, code)
    };
    let request = json!({
        "task": "ENG-1",
        "version": 0,
        "metadata": {
            "a b": 1, "list": [], "none": "", "nul": "a\0", "large": 9_007_199_254_740_993_u64 * 2_000,
        },
        "expected": {"object": {}},
        "origin": "external",
    });

    assert_eq!(
        details(&request).0,
        [
            "expected.object",
            "metadata.a b",
            "metadata.large",
            "metadata.list",
            "metadata.none",
            "metadata.nul",
            "origin",
            "version",
        ]
    );

    for metadata in [
        json!({"a": "x".repeat(4_097)}),
        json!({"a".repeat(101): "x"}),
    ] {
        let request = json!({"task": "ENG-1", "metadata": metadata});

        assert_eq!(details(&request).1, "too_large");
    }

    for metadata in [json!({}), json!(null), json!("a"), json!(["a"])] {
        let request = json!({"task": "ENG-1", "metadata": metadata});

        assert_eq!(details(&request).0, ["metadata"], "{request}");
    }
}

/// JSON gives no other sign that a decimal has too many digits.
#[test]
fn a_decimal_with_too_many_digits_is_rounded() {
    let values = serde_json::from_str(r#"{"long": 0.12345678901234567890, "small": 1e-400}"#);
    let (_, task) = with_metadata(&values.unwrap());

    assert_eq!(
        metadata(&task),
        json!({"long": 0.123_456_789_012_345_68, "small": 0})
    );
}

#[test]
fn a_change_needs_work_and_a_reader_sees_the_metadata() {
    let (workspace, _) = with_metadata(&json!({"ci.run": 1}));
    let agent = workspace.agent();
    let request = json!({"metadata": {"ci.run": 2}});

    assert_eq!(error(set(&workspace, &agent, &request)).code, "not_found");

    workspace.give_agent(Level::Comment, workspace.lane_scope("ENG"));
    assert_eq!(
        error(set(&workspace, &agent, &request)).code,
        "access_denied"
    );

    let shown: ShowTask = read(&json!({"task": "ENG-1"})).unwrap();
    let shown = show_task(workspace.context(), &agent, shown);

    assert_eq!(metadata(&shown.result.unwrap()), json!({"ci.run": 1}));

    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));
    assert_eq!(
        full(set(&workspace, &agent, &request)).metadata["ci.run"],
        2
    );
}

#[test]
fn a_second_create_with_the_same_reference_returns_the_first_task() {
    let workspace = TestWorkspace::new();
    let human = workspace.human();

    for lane in ["ENG", "OPS"] {
        workspace.add_lane(lane);
    }

    let import = json!({"external_ref": "<7@example.com>", "origin": "external"});
    let first = full(create(&workspace, &human, &import));
    let events = all_events(&workspace);

    assert_eq!(first.external_ref.as_deref(), Some("<7@example.com>"));

    let second = create(
        &workspace,
        &human,
        &json!({
            "external_ref": "<7@example.com>",
            "lane": "OPS",
            "title": "Different",
            "metadata": {"ci.run": 1},
            "blocked_by": ["ENG-9"],
            "request_id": "import 7",
        }),
    );

    assert!(!second.is_repeat());
    assert_eq!(full(second), first);
    assert_eq!(all_events(&workspace), events);

    // The case matters, and many tasks can have no reference.
    for other in [
        json!({"external_ref": "<7@EXAMPLE.com>"}),
        json!({}),
        json!({}),
    ] {
        assert_ne!(full(create(&workspace, &human, &other)).id, first.id);
    }
}

/// The tracker does not check the other values of the second request, so its
/// reply cannot show if they name a hidden task.
#[test]
fn a_second_create_does_not_check_its_parent() {
    let workspace = TestWorkspace::new();
    let agent = workspace.agent();
    let eng = workspace.add_lane("ENG");

    workspace.add_lane("HR");
    workspace.give_agent(Level::Work, eng);

    let human = workspace.human();
    let import = json!({"external_ref": "mail 7"});
    let first = full(create(&workspace, &agent, &import));

    // HR-1 is hidden and open, HR-2 is hidden and closed, and HR-3 is missing.
    full(create(&workspace, &human, &json!({"lane": "HR"})));
    full(create(
        &workspace,
        &human,
        &json!({"lane": "HR", "status_type": "done"}),
    ));

    let events = all_events(&workspace);

    for parent in ["HR-1", "HR-2", "HR-3", "ENG-1"] {
        let again = json!({"external_ref": "mail 7", "parent": parent});

        assert_eq!(full(create(&workspace, &agent, &again)), first, "{parent}");
    }

    assert_eq!(all_events(&workspace), events);
}

/// The key names the lane, so the rules are the same as for a repeat.
#[test]
fn a_caller_that_cannot_read_the_first_task_gets_only_what_it_can_see() {
    let workspace = TestWorkspace::new();
    let hidden = workspace.add_lane("HR");
    let mail = workspace.add_lane("ENG");
    let agent = workspace.agent();
    let import = json!({"external_ref": "mail 7", "request_id": "import 7"});

    workspace.give_agent(Level::Submit, mail);

    let first = json!({"external_ref": "mail 7", "lane": "HR", "title": "Secret"});
    let first = full(create(&workspace, &workspace.human(), &first));
    let events = all_events(&workspace);
    let refused = error(create(&workspace, &agent, &import));

    assert_eq!(refused.class, ErrorClass::NotFound);
    assert_eq!(refused.code, "not_found");
    assert_eq!(
        refused.details,
        *json!({"object": "task", "name": first.id.to_string()})
            .as_object()
            .unwrap()
    );
    assert!(!refused.message.contains("HR") && !refused.message.contains("Secret"));

    workspace.give_agent(Level::Submit, hidden);

    // The refusal did not use the `request_id`.
    for is_repeat in [false, true] {
        let only_key = create(&workspace, &agent, &import);

        assert_eq!(only_key.is_repeat(), is_repeat);
        assert_eq!(
            serde_json::to_value(only_key.result.unwrap()).unwrap(),
            json!({"key": "HR-1"})
        );
    }

    // Only the grant is new.
    assert_eq!(all_events(&workspace).len(), events.len() + 1);
}

/// Otherwise a caller could learn which references exist without the right to
/// create a task.
#[test]
fn the_access_to_the_lane_comes_before_the_reference() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    let import = json!({"external_ref": "mail 7"});

    full(create(&workspace, &workspace.human(), &import));

    let refused = error(create(&workspace, &workspace.agent(), &import));

    assert_eq!(refused.details["object"], "lane");
}

#[test]
fn a_task_is_external_if_its_actor_is_or_if_the_caller_says_so() {
    let workspace = TestWorkspace::new();
    let agent = workspace.agent();

    workspace.add_lane("ENG");
    workspace.give_agent(Level::Work, Scope::Workspace);

    let origin = |values| full(create(&workspace, &agent, &values)).origin;

    assert_eq!(origin(json!({})), Origin::Internal);
    assert_eq!(origin(json!({"origin": "external"})), Origin::External);

    let external = json!({"origin": "external"});
    let (importer, importer_sender) = workspace.add_actor("importer", "agent", &external);

    workspace.give(importer, Level::Work, Scope::Workspace);

    for values in [json!({}), json!({"origin": null}), external] {
        let task = full(create(&workspace, &importer_sender, &values));

        assert_eq!(task.origin, Origin::External);
        assert_eq!(task.created_by.handle, "importer");
    }

    let request: ListTasks = read(&json!({})).unwrap();
    let rows = list_tasks(workspace.context(), &agent, request);
    let origins: Vec<_> = rows
        .result
        .unwrap()
        .items
        .iter()
        .map(|row| row.origin)
        .collect();

    assert_eq!(
        origins,
        [
            Origin::Internal,
            Origin::External,
            Origin::External,
            Origin::External,
            Origin::External
        ]
    );
}

#[test]
fn no_request_can_make_the_origin_internal() {
    let create = json!({"lane": "ENG", "title": "Fix login", "origin": "internal"});
    let update = json!({"task": "ENG-1", "version": 1, "origin": "internal"});

    assert_eq!(
        read::<CreateTask>(&create).unwrap_err().to_string(),
        "origin must be one of these: external"
    );
    assert_eq!(
        read::<UpdateTask>(&update).unwrap_err().to_string(),
        "origin is not known"
    );
}

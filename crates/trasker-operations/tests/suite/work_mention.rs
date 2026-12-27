//! The `mentions` relations that the tracker makes from the text of a task.

use serde_json::{Value, json};
use trasker_domain::access::Level;
use trasker_operations::{
    Sender,
    events::list_events,
    work::{add_relation, create_task, list_relations, show_task, update_task},
};
use trasker_protocol::{ErrorBody, Origin, Page, Task, TaskLink, TaskOrKey};

use crate::common::{TestWorkspace, all_events, change_store, read, stored_changes};

/// The lanes `ENG` and `OPS`. `OPS` has one task.
fn with_lanes() -> TestWorkspace {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");
    workspace.add_lane("OPS");
    create(&workspace, "OPS", "A target");

    workspace
}

fn task(reply: TaskOrKey) -> Task {
    match reply {
        TaskOrKey::Task(task) => *task,
        TaskOrKey::Key { key } => unreachable!("the caller can read {key}"),
    }
}

fn create_as(
    workspace: &TestWorkspace,
    by: &Sender,
    lane: &str,
    values: &Value,
) -> Result<Task, ErrorBody> {
    let mut request = values.clone();

    request["lane"] = lane.into();
    request["title"] = "Fix login".into();

    create_task(workspace.context(), by, read(&request).unwrap())
        .result
        .map(task)
        .map_err(|error| error.body())
}

fn create(workspace: &TestWorkspace, lane: &str, description: &str) -> Task {
    let values = json!({"description": description});

    create_as(workspace, &workspace.human(), lane, &values).unwrap()
}

fn show(workspace: &TestWorkspace, key: &str) -> Task {
    show_as(workspace, &workspace.human(), key)
}

fn show_as(workspace: &TestWorkspace, by: &Sender, key: &str) -> Task {
    let request = read(&json!({"task": key})).unwrap();

    show_task(workspace.context(), by, request).result.unwrap()
}

fn update_as(
    workspace: &TestWorkspace,
    by: &Sender,
    key: &str,
    values: &Value,
) -> Result<Task, ErrorBody> {
    let mut request = values.clone();

    request["task"] = key.into();
    request["version"] = show(workspace, key).version.into();

    update_task(workspace.context(), by, read(&request).unwrap())
        .result
        .map(task)
        .map_err(|error| error.body())
}

fn describe(workspace: &TestWorkspace, key: &str, description: &str) -> Task {
    let values = json!({"description": description});

    update_as(workspace, &workspace.human(), key, &values).unwrap()
}

fn page(workspace: &TestWorkspace, by: &Sender, request: &Value) -> Page<TaskLink> {
    list_relations(workspace.context(), by, read(request).unwrap())
        .result
        .unwrap()
}

fn links_as(workspace: &TestWorkspace, by: &Sender, key: &str) -> Vec<String> {
    page(workspace, by, &json!({"task": key}))
        .items
        .iter()
        .map(|link| format!("{} {}", link.link_type.name(), link.task.key))
        .collect()
}

fn links(workspace: &TestWorkspace, key: &str) -> Vec<String> {
    links_as(workspace, &workspace.human(), key)
}

fn relation_events(workspace: &TestWorkspace, by: &Sender, filter: &Value) -> Vec<String> {
    let mut request = filter.clone();

    request["type"] = "relation".into();

    list_events(workspace.context(), by, read(&request).unwrap())
        .result
        .unwrap()
        .items
        .into_iter()
        .map(|event| event.event_type)
        .collect()
}

#[test]
fn many_mentions_make_one_relation_that_goes_with_the_last_one() {
    let workspace = with_lanes();
    let steps = [
        ("#OPS-1 and again #ops-1", &["mentions OPS-1"][..]),
        ("Only one is left: #OPS-1", &["mentions OPS-1"]),
        ("Nothing", &[]),
        ("Back: #OPS-1", &["mentions OPS-1"]),
    ];

    create(&workspace, "ENG", "Nothing");

    for (description, expected) in steps {
        describe(&workspace, "ENG-1", description);

        assert_eq!(links(&workspace, "ENG-1"), expected, "{description}");
    }

    assert_eq!(links(&workspace, "OPS-1"), ["mentioned_by ENG-1"]);
    assert_eq!(
        relation_events(&workspace, &workspace.human(), &json!({})),
        ["relation.added", "relation.removed", "relation.added"]
    );

    // A removed description has no mentions.
    update_as(
        &workspace,
        &workspace.human(),
        "ENG-1",
        &json!({"description": null}),
    )
    .unwrap();
    assert_eq!(links(&workspace, "ENG-1"), [""; 0]);
}

#[test]
fn a_new_task_mentions_the_tasks_in_its_text() {
    let workspace = with_lanes();

    create(&workspace, "OPS", "Another target");
    create(&workspace, "ENG", "See #OPS-1 and #OPS-2.");

    assert_eq!(
        links(&workspace, "ENG-1"),
        ["mentions OPS-1", "mentions OPS-2"]
    );
    assert!(
        stored_changes(&workspace, "relation.added")
            .starts_with(r#"{"type":{"old":null,"new":"mentions"},"#)
    );
}

#[test]
fn code_missing_keys_the_task_itself_and_external_text_make_no_relation() {
    let workspace = with_lanes();
    let external = json!({"description": "#OPS-1", "origin": "external"});

    // The next key is the one of the new task.
    create(&workspace, "ENG", "#ENG-1");
    describe(
        &workspace,
        "ENG-1",
        "#ENG-1 #OPS-9 #NONE-1 `#OPS-1` page#OPS-1",
    );
    assert_eq!(links(&workspace, "ENG-1"), [""; 0]);

    create_as(&workspace, &workspace.human(), "ENG", &external).unwrap();

    let edited = describe(&workspace, "ENG-2", "A person changed the text: #OPS-1");

    assert_eq!(edited.description_origin, Some(Origin::External));
    assert_eq!(links(&workspace, "ENG-2"), [""; 0]);
    assert_eq!(links(&workspace, "OPS-1"), [""; 0]);
}

/// The lanes of `with_lanes`, and an external actor that can work in `ENG` only.
fn with_importer() -> (TestWorkspace, Sender) {
    let workspace = with_lanes();
    let external = json!({"origin": "external"});
    let (importer, sender) = workspace.add_actor("importer", "agent", &external);

    workspace.give(importer, Level::Work, workspace.lane_scope("ENG"));

    (workspace, sender)
}

#[test]
fn a_description_of_an_external_actor_makes_no_mentions_in_an_internal_task() {
    let (workspace, importer) = with_importer();
    let human = workspace.human();
    let update = |by: &Sender, values: Value| {
        let task = update_as(&workspace, by, "ENG-1", &values).unwrap();

        assert_eq!(task.origin, Origin::Internal);

        (task.description_origin, links(&workspace, "ENG-1"))
    };
    let mentions = || vec!["mentions OPS-1".to_owned()];
    let external = json!({"description": "From an email: #OPS-1"});

    create(&workspace, "ENG", "See #OPS-1");
    assert_eq!(links(&workspace, "ENG-1"), mentions());

    assert_eq!(
        update(&importer, external.clone()),
        (Some(Origin::External), vec![])
    );

    // The text is still the one of the importer, also if a person sends it again.
    for later in [json!({"priority": "high"}), external] {
        assert_eq!(update(&human, later), (Some(Origin::External), vec![]));
    }

    assert_eq!(
        update(&human, json!({"description": "A person wrote #OPS-1"})),
        (Some(Origin::Internal), mentions())
    );

    // A change of a different field leaves the text of the person internal.
    assert_eq!(
        update(&importer, json!({"priority": "low"})),
        (Some(Origin::Internal), mentions())
    );
    assert_eq!(
        update(&importer, json!({"description": null})),
        (None, vec![])
    );
}

#[test]
fn an_event_shows_the_origin_of_the_old_and_the_new_description() {
    let (workspace, importer) = with_importer();
    let human = workspace.human();

    create(&workspace, "ENG", "One");

    for (by, values) in [
        (&importer, json!({"description": "Two"})),
        (&importer, json!({"description": "Three"})),
        (&human, json!({"priority": "high"})),
        (&human, json!({"description": "Four"})),
        (&human, json!({"description": null})),
    ] {
        update_as(&workspace, by, "ENG-1", &values).unwrap();
    }

    let request = json!({"subject": "ENG-1", "type": ["task.created", "task.updated"]});
    let events = list_events(workspace.context(), &human, read(&request).unwrap())
        .result
        .unwrap()
        .items;
    let origins: Vec<_> = events
        .iter()
        .map(|event| {
            let origin = event.changes.get("description_origin")?;

            Some((origin.old.clone(), origin.new.clone()))
        })
        .collect();
    let change = |old: Value, new: Value| Some((old, new));

    assert_eq!(
        origins,
        [
            change(Value::Null, json!("internal")),
            change(json!("internal"), json!("external")),
            change(json!("external"), json!("external")),
            None,
            change(json!("external"), json!("internal")),
            change(json!("internal"), Value::Null),
        ]
    );
}

#[test]
fn a_text_and_its_relations_are_saved_together_or_not_at_all() {
    let workspace = with_lanes();

    create(&workspace, "ENG", "Before");

    let events = all_events(&workspace).len();

    change_store(
        &workspace,
        "CREATE TRIGGER fail BEFORE INSERT ON relations BEGIN SELECT raise(ABORT, 'no'); END",
    );

    let values = json!({"description": "After #OPS-1"});

    for failed in [
        update_as(&workspace, &workspace.human(), "ENG-1", &values),
        create_as(&workspace, &workspace.human(), "ENG", &values),
    ] {
        assert_eq!(failed.unwrap_err().code, "storage_failed");
    }

    assert_eq!(all_events(&workspace).len(), events);
    assert_eq!(
        show(&workspace, "ENG-1").description.as_deref(),
        Some("Before")
    );
}

/// The two workspaces are equal, so each difference in the replies comes from
/// the hidden task.
#[test]
fn the_reply_does_not_tell_the_author_if_the_task_exists() {
    let reply = |mentioned: &str, is_new: bool| {
        let workspace = with_lanes();
        let agent = workspace.agent();
        let values = json!({"description": format!("See {mentioned}")});

        workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));

        let replied = if is_new {
            create_as(&workspace, &agent, "ENG", &values)
        } else {
            create(&workspace, "ENG", "Nothing");
            update_as(&workspace, &agent, "ENG-1", &values)
        };
        let has_relation = !links(&workspace, "ENG-1").is_empty();

        assert_eq!(links_as(&workspace, &agent, "ENG-1"), [""; 0]);

        let reply = Task {
            description: None,
            ..replied.unwrap()
        };

        (has_relation, reply)
    };

    for is_new in [true, false] {
        let (found, with_task) = reply("#OPS-1", is_new);
        let (not_found, without_task) = reply("#OPS-2", is_new);

        assert_eq!((found, not_found), (true, false));
        assert_eq!(with_task, without_task);
    }
}

/// The text of the external author removes the relation in both workspaces.
#[test]
fn the_reply_does_not_tell_an_external_author_if_the_task_exists() {
    let reply = |mentioned: &str| {
        let (workspace, importer) = with_importer();

        create(&workspace, "ENG", "See #OPS-1");

        let values = json!({"description": format!("From an email: {mentioned}")});
        let reply = Task {
            description: None,
            ..update_as(&workspace, &importer, "ENG-1", &values).unwrap()
        };

        assert_eq!(links(&workspace, "ENG-1"), [""; 0]);
        assert_eq!(relation_events(&workspace, &importer, &json!({})), [""; 0]);

        reply
    };

    assert_eq!(reply("#OPS-1"), reply("#OPS-2"));
}

/// The relation has events of its own, and the conflict must not count them.
#[test]
fn a_conflict_after_an_edit_does_not_tell_if_the_mentioned_task_exists() {
    let conflict = |mentioned: &str| {
        let workspace = with_lanes();
        let agent = workspace.agent();

        workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));

        let old = create(&workspace, "ENG", "Nothing").version;

        describe(&workspace, "ENG-1", &format!("See {mentioned}"));

        let has_relation = !links(&workspace, "ENG-1").is_empty();
        let request = json!({"task": "ENG-1", "version": old, "priority": "low"});
        let refused = update_task(workspace.context(), &agent, read(&request).unwrap());

        (has_relation, refused.result.unwrap_err().body())
    };
    let (found, with_task) = conflict("#OPS-1");
    let (not_found, without_task) = conflict("#OPS-2");

    assert_eq!((found, not_found), (true, false));
    assert_eq!(with_task.code, "version_conflict");
    assert_eq!(with_task.details["changes"].as_array().unwrap().len(), 1);
    assert_eq!(with_task, without_task);
}

#[test]
fn only_a_reader_of_both_tasks_finds_a_sign_of_the_relation() {
    let workspace = with_lanes();
    let agent = workspace.agent();

    create(&workspace, "ENG", "#OPS-1");
    create(&workspace, "ENG", "A task that both can read");
    describe(&workspace, "ENG-1", "#OPS-1 #ENG-2");

    // The agent reads the source, and then only the target.
    for (lane, task, expected) in [
        ("ENG", "ENG-1", &["mentions ENG-2"][..]),
        ("OPS", "OPS-1", &[]),
    ] {
        workspace.revoke_all_of_agent();
        workspace.give_agent(Level::Admin, workspace.lane_scope(lane));

        assert_eq!(links_as(&workspace, &agent, task), expected);

        // The hidden relation is older, and does not take a place in a page.
        let first = page(&workspace, &agent, &json!({"task": task, "limit": 1}));

        assert_eq!(
            (first.items.len(), first.next_cursor),
            (expected.len(), None)
        );

        let events = relation_events(&workspace, &agent, &json!({}));

        assert_eq!(events.len(), expected.len());
        assert_eq!(
            relation_events(&workspace, &agent, &json!({"lane": [lane]})).len(),
            expected.len()
        );
    }

    workspace.give_agent(Level::Read, workspace.lane_scope("ENG"));

    assert_eq!(
        links_as(&workspace, &agent, "ENG-1"),
        ["mentions OPS-1", "mentions ENG-2"]
    );
    assert_eq!(
        links_as(&workspace, &agent, "OPS-1"),
        ["mentioned_by ENG-1"]
    );
    assert_eq!(relation_events(&workspace, &agent, &json!({})).len(), 2);
}

#[test]
fn a_move_of_one_task_to_a_hidden_lane_leaves_no_sign_of_the_relation() {
    const MISSING: &str = "01900000-0000-7000-8000-000000000000";

    for (moved, left, link) in [
        ("OPS-1", "ENG-1", "mentions OPS-1"),
        ("ENG-1", "OPS-1", "mentioned_by ENG-1"),
    ] {
        let workspace = with_lanes();
        let agent = workspace.agent();

        create(&workspace, "ENG", "#OPS-1");
        workspace.add_lane("HIDDEN");

        for lane in ["ENG", "OPS"] {
            workspace.give_agent(Level::Admin, workspace.lane_scope(lane));
        }

        let events = |request: &Value| {
            list_events(workspace.context(), &agent, read(request).unwrap())
                .result
                .map_err(|error| error.body())
        };
        let relation = events(&json!({"type": "relation"})).unwrap().items[0]
            .subject
            .id
            .to_string();
        let shown = show_as(&workspace, &agent, left);

        assert_eq!(links_as(&workspace, &agent, left), [link]);
        assert_eq!(
            events(&json!({"subject": relation})).unwrap().items.len(),
            1
        );

        workspace.move_task(moved, "HIDDEN");

        assert_eq!(links_as(&workspace, &agent, left), [""; 0]);
        assert_eq!(show_as(&workspace, &agent, left), shown);

        for filter in [json!({}), json!({"lane": ["ENG", "OPS"]})] {
            assert_eq!(relation_events(&workspace, &agent, &filter), [""; 0]);
        }

        // The agent can remember the identifier.
        let [hidden, missing] = [relation.as_str(), MISSING].map(|id| {
            let error = events(&json!({"subject": id})).unwrap_err();

            serde_json::to_string(&error).unwrap().replace(id, "<id>")
        });

        assert_eq!(hidden, missing);

        // The human still sees it, so the relation is there.
        assert_eq!(links(&workspace, left).len(), 1);
    }
}

#[test]
fn an_old_key_finds_the_task_and_the_relation_survives_the_move() {
    let workspace = with_lanes();
    let target = show(&workspace, "OPS-1").id;

    create(&workspace, "ENG", "#OPS-1");
    workspace.move_task("OPS-1", "ENG");

    assert_eq!(links(&workspace, "ENG-1"), ["mentions ENG-2"]);
    assert_eq!(show(&workspace, "OPS-1").id, target);
    assert_eq!(show(&workspace, "OPS-1").key, "ENG-2");

    // The old key and the new one name the same task.
    let events = all_events(&workspace).len();

    describe(&workspace, "ENG-1", "#ENG-2 was #OPS-1");
    assert_eq!(links(&workspace, "ENG-1"), ["mentions ENG-2"]);
    assert_eq!(all_events(&workspace).len(), events + 1);

    create(&workspace, "OPS", "A text with an old key: #OPS-1");
    assert_eq!(links(&workspace, "OPS-2"), ["mentions ENG-2"]);
}

#[test]
fn two_tasks_can_mention_each_other_and_have_other_relations() {
    let workspace = with_lanes();
    let before = show(&workspace, "OPS-1");

    create(&workspace, "ENG", "#OPS-1");
    assert_eq!(show(&workspace, "OPS-1"), before);

    describe(&workspace, "OPS-1", "#ENG-1");

    let relation = json!({"task": "ENG-1", "type": "relates_to", "other": "OPS-1"});

    add_relation(
        workspace.context(),
        &workspace.human(),
        read(&relation).unwrap(),
    )
    .result
    .unwrap();

    assert_eq!(
        links(&workspace, "ENG-1"),
        ["mentions OPS-1", "mentioned_by OPS-1", "relates_to OPS-1"]
    );
}

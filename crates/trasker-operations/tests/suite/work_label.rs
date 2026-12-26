//! The operations for labels.

use std::fmt::Debug;

use serde_json::{Value, json};
use trasker_domain::{
    access::{Level, Scope},
    events::EventData,
};
use trasker_operations::{
    Answer, Context, Credentials, OperationError,
    events::list_events,
    fields::{FromFields, Mistakes, ResponseTo},
    work::{
        CreateLabel, UpdateLabel, archive_label, create_label, list_labels, restore_label,
        update_label,
    },
};
use trasker_protocol::{ErrorBody, ErrorClass, Label};

use crate::common::{TestWorkspace, all_events, change_store, read, stored_changes};

const MISSING: &str = "01900000-0000-7000-8000-000000000000";

type Steps<Q> = fn(Context<'_>, &Credentials, Q) -> Answer<ResponseTo<Q>>;

fn run<Q: FromFields>(
    workspace: &TestWorkspace,
    credentials: &Credentials,
    steps: Steps<Q>,
    request: &Value,
) -> Result<ResponseTo<Q>, ErrorBody> {
    steps(workspace.context(), credentials, read(request).unwrap())
        .result
        .map_err(|error| error.body())
}

/// Makes a label as the human.
fn add(workspace: &TestWorkspace, request: &Value) -> Label {
    run(workspace, &workspace.human(), create_label, request).unwrap()
}

/// Makes a label with only a name, in a lane or in the workspace.
fn add_named(workspace: &TestWorkspace, name: &str, lane: Option<&str>) -> Label {
    add(workspace, &json!({"name": name, "lane": lane}))
}

fn names(workspace: &TestWorkspace, credentials: &Credentials, request: &Value) -> Vec<String> {
    let page = run(workspace, credentials, list_labels, request).unwrap();

    page.items
        .into_iter()
        .map(|label| label.name)
        // Each workspace has these.
        .filter(|name| name != "ready-for-agent" && !name.starts_with("wayfinder:"))
        .collect()
}

fn refused<T: Debug>(result: Result<T, ErrorBody>, code: &str) -> ErrorBody {
    let error = result.unwrap_err();

    assert_eq!(error.code, code, "{error:?}");

    error
}

#[test]
fn a_label_belongs_to_the_workspace_or_to_a_lane() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    let values = json!({"color": "#d73a4a", "description": "It does not operate"});
    let mut of_workspace = values.clone();
    let mut of_lane = values;

    of_workspace["name"] = "Bug".into();
    of_lane["name"] = "ui".into();
    of_lane["lane"] = "ENG".into();

    let bug = add(&workspace, &of_workspace);
    let ui = add(&workspace, &of_lane);

    assert_eq!((bug.name.as_str(), &bug.lane), ("Bug", &None));
    assert_eq!(bug.color.as_deref(), Some("#d73a4a"));
    assert_eq!(bug.description.as_deref(), Some("It does not operate"));
    assert!(!bug.archived);
    assert_eq!(ui.lane.as_ref().unwrap().key, "ENG");

    let last = all_events(&workspace).pop().unwrap();
    let EventData::LabelCreated(created) = &last.data else {
        panic!("the last event must be the new label");
    };

    assert_eq!(created.id().as_uuid(), ui.id);
    assert_eq!(last.data.lanes(), [created.scope().lane().unwrap()]);
}

#[test]
fn a_change_keeps_the_other_values_and_its_event_has_the_old_ones() {
    let workspace = TestWorkspace::new();
    let human = workspace.human();
    let label = add(
        &workspace,
        &json!({"name": "bug", "color": "#d73a4a", "description": "Old"}),
    );
    let update = |values: Value| {
        let mut request = values;

        request["label"] = label.id.to_string().into();
        run(&workspace, &human, update_label, &request).unwrap()
    };
    let changed = update(json!({"name": "Defect", "description": null}));

    assert_eq!(
        changed,
        Label {
            name: "Defect".to_owned(),
            description: None,
            ..label.clone()
        }
    );
    assert_eq!(
        stored_changes(&workspace, "label.updated"),
        r#"{"name":{"old":"bug","new":"Defect"},"description":{"old":"Old","new":null}}"#
    );

    let events = all_events(&workspace);

    assert_eq!(
        update(json!({"name": "Defect", "color": "#d73a4a"})),
        changed
    );
    assert_eq!(update(json!({})), changed);
    assert_eq!(all_events(&workspace), events);

    let page = list_events(
        workspace.context(),
        &human,
        read(&json!({"type": "label.updated"})).unwrap(),
    );
    let event = page.result.unwrap().items.pop().unwrap();

    assert_eq!(
        serde_json::to_value(event.changes).unwrap(),
        json!({
            "name": {"old": "bug", "new": "Defect"},
            "description": {"old": "Old", "new": null},
        })
    );
}

#[test]
fn an_archived_label_keeps_its_name_and_a_restore_always_operates() {
    let workspace = TestWorkspace::new();
    let human = workspace.human();

    workspace.add_lane("ENG");

    let label = add_named(&workspace, "bug", Some("ENG"));
    let request = json!({"label": label.id.to_string()});

    for _ in 0..2 {
        let archived = run(&workspace, &human, archive_label, &request).unwrap();

        assert!(archived.archived);
        assert_eq!(archived.name, "bug");
    }

    assert_eq!(names(&workspace, &human, &json!({})), [""; 0]);
    assert_eq!(
        names(&workspace, &human, &json!({"archived": true})),
        ["bug"]
    );

    for lane in [None, Some("ENG")] {
        let taken = json!({"name": "BUG", "lane": lane});
        let error = refused(run(&workspace, &human, create_label, &taken), "name_taken");

        assert_eq!(error.class, ErrorClass::Refused);
        assert_eq!(error.details["object"], "label");
        assert_eq!(error.details["name"], "BUG");
    }

    for _ in 0..2 {
        assert_eq!(
            run(&workspace, &human, restore_label, &request).unwrap(),
            label
        );
    }

    let events: Vec<_> = all_events(&workspace)
        .iter()
        .rev()
        .take(3)
        .map(|event| (event.data.event_type().name(), event.data.lanes().len()))
        .collect();

    // The second archive and the second restore changed nothing.
    assert_eq!(
        events,
        [
            ("label.restored", 1),
            ("label.archived", 1),
            ("label.created", 1)
        ]
    );
    assert_eq!(
        stored_changes(&workspace, "label.archived"),
        r#"{"archived":{"old":false,"new":true}}"#
    );
}

#[test]
fn a_name_means_one_label_for_each_task_in_any_case() {
    let workspace = TestWorkspace::new();
    let human = workspace.human();

    for lane in ["ENG", "OPS"] {
        workspace.add_lane(lane);
    }

    let of_lane = add_named(&workspace, "Bug", Some("ENG"));

    add_named(&workspace, "bug", Some("OPS"));
    add_named(&workspace, "Größe", None);

    let events = all_events(&workspace);

    for (name, lane) in [
        ("bUG", Some("ENG")),
        ("BUG", None),
        ("GRÖßE", Some("ENG")),
        ("größe", None),
    ] {
        let request = json!({"name": name, "lane": lane});

        refused(
            run(&workspace, &human, create_label, &request),
            "name_taken",
        );
    }

    let rename = json!({"label": of_lane.id.to_string(), "name": "GRÖßE"});

    refused(run(&workspace, &human, update_label, &rename), "name_taken");
    assert_eq!(all_events(&workspace), events);
}

/// Runs each command that changes a label.
fn try_changes(workspace: &TestWorkspace, label: &str) -> [Result<Label, ErrorBody>; 3] {
    let agent = workspace.agent();
    let request = json!({"label": label});

    [
        run(workspace, &agent, update_label, &request),
        run(workspace, &agent, archive_label, &request),
        run(workspace, &agent, restore_label, &request),
    ]
}

#[test]
fn a_change_needs_admin_in_the_scope_of_the_label() {
    let workspace = TestWorkspace::new();
    let eng = workspace.add_lane("ENG");
    let agent = workspace.agent();
    let of_workspace = add_named(&workspace, "bug", None).id.to_string();
    let of_lane = add_named(&workspace, "ui", Some("ENG")).id.to_string();
    let missing = try_changes(&workspace, MISSING);
    let create = |name: &str, lane: Option<&str>| {
        let request = json!({"name": name, "lane": lane});

        run(&workspace, &agent, create_label, &request)
    };

    // `submit` shows the lane, but not its labels.
    for hidden in [None, Some(Level::Submit)] {
        if let Some(level) = hidden {
            workspace.give_agent(level, eng);
        }

        for (hidden, missing) in try_changes(&workspace, &of_lane).iter().zip(&missing) {
            let hidden = serde_json::to_string(hidden.as_ref().unwrap_err()).unwrap();
            let missing = serde_json::to_string(missing.as_ref().unwrap_err()).unwrap();

            assert_eq!(hidden, missing.replace(MISSING, &of_lane));
        }
    }

    workspace.give_agent(Level::Work, eng);

    for denied in try_changes(&workspace, &of_lane) {
        let denied = refused(denied, "access_denied");

        assert_eq!(denied.details["level"], "admin");
        assert_eq!(denied.details["scope"]["key"], "ENG");
    }

    refused(create("new", Some("ENG")), "access_denied");
    refused(create("new", Some("NONE")), "not_found");

    workspace.give_agent(Level::Admin, eng);

    for changed in try_changes(&workspace, &of_lane) {
        changed.unwrap();
    }

    create("new", Some("ENG")).unwrap();

    let denied = refused(create("other", None), "access_denied");

    assert_eq!(denied.details["scope"], json!({"type": "workspace"}));

    for denied in try_changes(&workspace, &of_workspace) {
        refused(denied, "access_denied");
    }

    workspace.give_agent(Level::Admin, Scope::Workspace);
    create("other", None).unwrap();

    for changed in try_changes(&workspace, &of_workspace) {
        changed.unwrap();
    }
}

#[test]
fn the_list_has_the_labels_that_the_caller_can_read_by_name() {
    let workspace = TestWorkspace::new();
    let eng = workspace.add_lane("ENG");
    let ops = workspace.add_lane("OPS");

    for (name, lane) in [
        ("zone", None),
        ("Area", None),
        ("bug", Some("OPS")),
        ("Bug", Some("ENG")),
        ("ui", Some("ENG")),
    ] {
        add_named(&workspace, name, lane);
    }

    let human = |request: Value| names(&workspace, &workspace.human(), &request);
    let agent = |request: Value| names(&workspace, &workspace.agent(), &request);

    // The older of two equal names is first.
    assert_eq!(human(json!({})), ["Area", "bug", "Bug", "ui", "zone"]);
    assert_eq!(
        human(json!({"lane": "ENG"})),
        ["Area", "Bug", "ui", "zone"],
        "a task of the lane can have each of these"
    );
    assert_eq!(human(json!({"name": "BUG"})), ["bug", "Bug"]);
    assert_eq!(human(json!({"name": "bug", "lane": "ENG"})), ["Bug"]);
    assert_eq!(human(json!({"name": "bugs"})), [""; 0]);

    assert_eq!(agent(json!({})), ["Area", "zone"]);
    workspace.give_agent(Level::Submit, eng);
    assert_eq!(agent(json!({})), ["Area", "zone"]);

    let refused_lane = |lane: &str, code: &str| {
        let request = json!({"lane": lane});

        refused(
            run(&workspace, &workspace.agent(), list_labels, &request),
            code,
        );
    };

    refused_lane("ENG", "access_denied");
    refused_lane("OPS", "not_found");

    workspace.give_agent(Level::Read, ops);
    assert_eq!(agent(json!({})), ["Area", "bug", "zone"]);
}

#[test]
fn the_labels_come_in_pages_also_with_equal_names() {
    let workspace = TestWorkspace::new();

    for lane in ["ENG", "OPS", "WEB"] {
        workspace.add_lane(lane);
        add_named(&workspace, "bug", Some(lane));
    }

    let human = workspace.human();
    let mut request = json!({"name": "bug", "limit": 1});
    let mut lanes = Vec::new();

    loop {
        let page = run(&workspace, &human, list_labels, &request).unwrap();

        lanes.extend(page.items.into_iter().map(|label| label.lane.unwrap().key));

        match page.next_cursor {
            Some(cursor) => request["after"] = cursor.into(),
            None => break,
        }
    }

    assert_eq!(lanes, ["ENG", "OPS", "WEB"]);

    for (field, value) in [
        ("name", json!("ui")),
        ("lane", json!("ENG")),
        ("archived", json!(true)),
    ] {
        let mut other = request.clone();

        other[field] = value;
        refused(
            run(&workspace, &human, list_labels, &other),
            "cursor_mismatch",
        );
    }
}

#[test]
fn a_repeat_shows_a_label_only_to_a_caller_that_can_read_it() {
    let workspace = TestWorkspace::new();
    let eng = workspace.add_lane("ENG");
    let mut agent = workspace.agent();

    agent.request = Some(trasker_domain::events::SentRequest {
        id: trasker_domain::Name::new("first").unwrap(),
        content: trasker_domain::events::ContentHash::new([1; 32]),
    });
    workspace.give_agent(Level::Admin, eng);

    let request = json!({"name": "bug", "lane": "ENG"});
    let created = run(&workspace, &agent, create_label, &request).unwrap();

    assert_eq!(
        run(&workspace, &agent, create_label, &request).unwrap(),
        created
    );

    // No operation can revoke a grant yet.
    change_store(&workspace, "DELETE FROM grants WHERE lane_id IS NOT NULL");

    let hidden = refused(run(&workspace, &agent, create_label, &request), "not_found");

    assert_eq!(
        hidden.details,
        *json!({"object": "label", "name": created.id.to_string()})
            .as_object()
            .unwrap()
    );
}

#[test]
fn a_request_reports_all_its_format_mistakes_together() {
    let mistakes = |error: Mistakes| OperationError::from(error).body().details["mistakes"].clone();
    let create = read::<CreateLabel>(&json!({"color": "red", "lane": "e", "size": 1}));
    let update = read::<UpdateLabel>(&json!({"label": "bug", "name": null, "description": ""}));

    assert_eq!(
        mistakes(create.unwrap_err()),
        json!([
            {"field": "name", "problem": "is missing"},
            {"field": "lane", "problem": "must have 2 to 10 characters, and it has 1"},
            {
                "field": "color",
                "problem": "must be # and 6 hexadecimal digits, such as #d73a4a",
            },
            {"field": "size", "problem": "is not known"},
        ])
    );
    assert_eq!(
        mistakes(update.unwrap_err()),
        json!([
            {"field": "name", "problem": "cannot be removed"},
            {"field": "label", "problem": "must be the identifier of a label"},
            {"field": "description", "problem": "must not be empty"},
        ])
    );
}

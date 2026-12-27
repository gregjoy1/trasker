//! The artifacts of tasks, comments and projects.

use serde_json::{Value, json};
use trasker_domain::{
    Timestamp,
    access::{Level, Scope},
};
use trasker_operations::{
    Sender,
    collaboration::{
        AddArtifact, ListArtifacts, add_artifact, add_comment, archive_artifact, list_artifacts,
        restore_artifact, show_artifact,
    },
    events::list_events,
    planning::{archive_project, create_project},
    work::{create_task, show_task},
};
use trasker_protocol::{Artifact, ArtifactParent, ArtifactUsage, ErrorBody, ErrorClass, Origin};

use crate::{
    common::{NOW, TestWorkspace, all_events, human, read, refused, run, stored_changes, types},
    history::assert_events_explain,
};

/// The task `ENG-1` with a comment, the task `ENG-2` and the project `Launch`.
/// The agent has `work` on the lane. Gives the identifier of the comment.
fn with_work() -> (TestWorkspace, String) {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");
    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));

    for title in ["Fix login", "Add a cart"] {
        human(
            &workspace,
            create_task,
            &json!({"lane": "ENG", "title": title}),
        );
    }

    human(&workspace, create_project, &json!({"name": "Launch"}));
    let comment = json!({"task": "ENG-1", "body": "See the pull request"});
    let comment = human(&workspace, add_comment, &comment);

    (workspace, comment.id.to_string())
}

/// The smallest request, with these other values.
fn new(values: &Value) -> Value {
    let mut request = json!({
        "title": "Pull request 7",
        "uri": "https://example.com/7",
        "usage": "output",
    });

    for (field, value) in values.as_object().unwrap() {
        request[field] = value.clone();
    }

    request
}

fn try_add(
    workspace: &TestWorkspace,
    sender: &Sender,
    values: &Value,
) -> Result<Artifact, ErrorBody> {
    run(workspace, sender, add_artifact, &new(values))
}

fn add(workspace: &TestWorkspace, values: &Value) -> Artifact {
    try_add(workspace, &workspace.agent(), values).unwrap()
}

fn list(workspace: &TestWorkspace, request: &Value) -> Vec<Artifact> {
    human(workspace, list_artifacts, request).items
}

fn archive(workspace: &TestWorkspace, artifact: &Artifact) -> Artifact {
    human(
        workspace,
        archive_artifact,
        &json!({"artifact": artifact.id}),
    )
}

fn explain(workspace: &TestWorkspace) {
    assert_events_explain(&workspace.test.store, &[].into());
}

fn later(seconds: i64) -> Timestamp {
    Timestamp::from_unix_millis(NOW.unix_millis() + seconds * 1_000)
}

#[test]
fn a_task_a_comment_and_a_project_can_have_artifacts() {
    let (workspace, comment) = with_work();

    workspace.give_agent(Level::Work, workspace.project_scope("Launch"));

    let of_task = add(
        &workspace,
        &json!({"task": "ENG-1", "kind": "pull_request"}),
    );
    let of_comment = add(&workspace, &json!({"comment": comment, "usage": "input"}));
    let of_project = add(&workspace, &json!({"project": "launch"}));

    assert_eq!(of_task.title, "Pull request 7");
    assert_eq!(of_task.uri.as_deref(), Some("https://example.com/7"));
    assert_eq!(of_task.file_name, None);
    assert_eq!(of_task.usage, ArtifactUsage::Output);
    assert_eq!(of_task.kind.as_deref(), Some("pull_request"));
    assert_eq!(of_task.origin, Origin::Internal);
    assert_eq!(of_task.replaces, None);
    assert_eq!(of_task.created_by.handle, "agent");
    assert!(!of_task.archived);
    assert_eq!(of_comment.usage, ArtifactUsage::Input);
    assert_eq!(of_comment.kind, None);

    let task = human(&workspace, show_task, &json!({"task": "ENG-1"})).id;

    assert_eq!(
        json!(of_task.parent),
        json!({"type": "task", "id": task, "key": "ENG-1"})
    );
    assert_eq!(
        json!(of_comment.parent),
        json!({"type": "comment", "id": comment, "task": {"id": task, "key": "ENG-1"}})
    );

    let ArtifactParent::Project(project) = &of_project.parent else {
        unreachable!("{of_project:?}")
    };

    assert_eq!(project.name, "Launch");

    for artifact in [&of_task, &of_comment, &of_project] {
        let request = json!({"artifact": artifact.id});

        assert_eq!(human(&workspace, show_artifact, &request), *artifact);
    }

    // The list of a task has the artifacts of its comments.
    assert_eq!(
        list(&workspace, &json!({"task": "ENG-1"})),
        [of_task, of_comment.clone()]
    );
    assert_eq!(list(&workspace, &json!({"comment": comment})), [of_comment]);
    assert_eq!(
        list(&workspace, &json!({"project": "Launch"})),
        [of_project]
    );
    assert_eq!(list(&workspace, &json!({"task": "ENG-2"})), []);
    explain(&workspace);
}

#[test]
fn a_request_names_exactly_one_parent_and_all_necessary_values() {
    let id = "01900000-0000-7000-8000-000000000000";
    let parents = [
        ("task", json!("ENG-1")),
        ("comment", json!(id)),
        ("project", json!("Launch")),
    ];

    for selection in 0..8_u8 {
        let parent: serde_json::Map<_, _> = parents
            .iter()
            .enumerate()
            .filter(|(index, _)| selection & (1 << index) != 0)
            .map(|(_, (field, value))| ((*field).to_owned(), value.clone()))
            .collect();
        let is_valid = parent.len() == 1;
        let parent = Value::Object(parent);

        assert_eq!(read::<ListArtifacts>(&parent).is_ok(), is_valid, "{parent}");
        assert_eq!(
            read::<AddArtifact>(&new(&parent)).is_ok(),
            is_valid,
            "{parent}"
        );
    }

    let wrong = |values: &Value| {
        let mistakes = read::<AddArtifact>(&new(values)).unwrap_err();

        mistakes
            .fields()
            .into_iter()
            .map(ToOwned::to_owned)
            .collect::<Vec<_>>()
    };

    assert_eq!(
        wrong(&json!({"task": "ENG-1", "title": null, "uri": null, "usage": null})),
        ["title", "uri", "usage"]
    );
    assert_eq!(
        wrong(&json!({
            "task": "ENG-1",
            "title": "a".repeat(201),
            "uri": "a".repeat(4_001),
            "usage": "both",
            "kind": "a".repeat(101),
            "origin": "internal",
            "replaces": "the old one",
        })),
        ["kind", "origin", "replaces", "title", "uri", "usage"]
    );
}

#[test]
fn a_new_artifact_can_replace_one_of_the_same_task_or_project() {
    let (workspace, comment) = with_work();

    workspace.give_agent(Level::Work, workspace.project_scope("Launch"));

    let of = |parent: &Value, older: &Artifact| {
        let mut values = parent.clone();

        values["replaces"] = json!(older.id);
        try_add(&workspace, &workspace.agent(), &values)
    };
    let task = json!({"task": "ENG-1"});
    let other_task = json!({"task": "ENG-2"});
    let comment = json!({"comment": comment});
    let project = json!({"project": "Launch"});
    let first = add(&workspace, &task);
    // Directly, and through a comment, in both directions.
    let second = of(&comment, &first).unwrap();
    let third = of(&task, &second).unwrap();

    assert_eq!(second.replaces.map(|older| older.id), Some(first.id));
    assert_eq!(third.replaces.map(|older| older.id), Some(second.id));

    // The older ones do not change, and a second one can replace them.
    assert_eq!(
        list(&workspace, &task),
        [first.clone(), second.clone(), third]
    );
    of(&task, &first).unwrap();

    let of_project = add(&workspace, &project);

    of(&project, &of_project).unwrap();

    let events = all_events(&workspace).len();

    for (parent, older) in [
        (&other_task, &first),
        (&other_task, &second),
        (&project, &first),
        (&task, &of_project),
        (&comment, &of_project),
    ] {
        let error = refused(of(parent, older), "invalid_value");

        assert_eq!(error.class, ErrorClass::Invalid);
        assert_eq!(error.details["mistakes"][0]["field"], "replaces");
    }

    archive(&workspace, &first);

    let error = refused(of(&task, &first), "archived");

    assert_eq!(error.details["object"], "artifact");
    assert_eq!(error.details["name"], json!(first.id));
    assert_eq!(all_events(&workspace).len(), events + 1);
    explain(&workspace);
}

#[test]
fn an_archived_artifact_stays_readable_and_a_restore_shows_it_again() {
    let (workspace, _) = with_work();
    let task = json!({"task": "ENG-1"});
    let first = add(&workspace, &task);
    let second = add(&workspace, &task);
    let request = json!({"artifact": first.id});
    let archived = archive(&workspace, &first);
    let mut expected = first.clone();

    expected.archived = true;
    assert_eq!(archived, expected);
    assert_eq!(human(&workspace, show_artifact, &request), expected);
    assert_eq!(list(&workspace, &task), std::slice::from_ref(&second));
    assert_eq!(
        list(&workspace, &json!({"task": "ENG-1", "archived": true})),
        [expected.clone(), second.clone()]
    );

    let events = all_events(&workspace);

    // A repeat changes nothing.
    assert_eq!(archive(&workspace, &first), expected);
    assert_eq!(all_events(&workspace), events);
    assert_eq!(human(&workspace, restore_artifact, &request), first);
    assert_eq!(list(&workspace, &task), [first, second]);
    explain(&workspace);
}

/// Only a new task stops at an archived project.
#[test]
fn an_archived_project_accepts_an_artifact() {
    let (workspace, _) = with_work();
    let Scope::Project(project) = workspace.project_scope("Launch") else {
        unreachable!("the scope of a project")
    };

    human(
        &workspace,
        archive_project,
        &json!({"project": project.to_string()}),
    );
    human(
        &workspace,
        add_artifact,
        &new(&json!({"project": "Launch"})),
    );
}

#[test]
fn an_artifact_is_external_if_its_actor_is_or_if_the_caller_says_so() {
    let (workspace, _) = with_work();
    let (actor, sender) = workspace.add_actor("importer", "agent", &json!({"origin": "external"}));

    workspace.give(actor, Level::Work, Scope::Workspace);

    let imported = try_add(&workspace, &sender, &json!({"task": "ENG-1"})).unwrap();
    let marked = add(&workspace, &json!({"task": "ENG-1", "origin": "external"}));

    assert_eq!(imported.origin, Origin::External);
    assert_eq!(marked.origin, Origin::External);
}

#[test]
fn an_artifact_does_not_change_the_task_and_only_its_number_is_in_the_task() {
    let (mut workspace, comment) = with_work();
    let show = |workspace: &TestWorkspace| human(workspace, show_task, &json!({"task": "ENG-1"}));
    let before = show(&workspace);

    assert_eq!(before.artifact_count, 0);
    workspace.set_time(later(1));

    let first = add(&workspace, &json!({"task": "ENG-1"}));

    add(&workspace, &json!({"comment": comment}));
    add(&workspace, &json!({"task": "ENG-2"}));

    let with_count = |count| {
        let mut task = before.clone();

        task.artifact_count = count;
        task
    };

    // The version and `updated_at` are equal too.
    assert_eq!(show(&workspace), with_count(2));
    archive(&workspace, &first);
    assert_eq!(show(&workspace), with_count(1));
}

#[test]
fn only_readers_of_the_new_lane_read_the_artifacts_of_a_moved_task() {
    let (workspace, comment) = with_work();
    let old_reader = workspace.agent();
    let (new_actor, new_reader) = workspace.add_actor("new-reader", "agent", &json!({}));

    workspace.add_lane("OPS");
    workspace.give(new_actor, Level::Work, workspace.lane_scope("OPS"));

    let of_task = add(&workspace, &json!({"task": "ENG-1"}));
    let of_comment = add(&workspace, &json!({"comment": comment}));
    let events_of = |sender: &Sender| {
        run(
            &workspace,
            sender,
            list_events,
            &json!({"type": "artifact"}),
        )
        .unwrap()
        .items
    };
    let show = |sender: &Sender, artifact: &Artifact| {
        let request = json!({"artifact": artifact.id});

        run(&workspace, sender, show_artifact, &request)
    };

    refused(show(&new_reader, &of_task), "not_found");
    assert_eq!(events_of(&new_reader), []);
    workspace.move_task("ENG-1", "OPS");

    for artifact in [&of_task, &of_comment] {
        let request = json!({"artifact": artifact.id});

        assert!(
            json!(show(&new_reader, artifact).unwrap().parent)
                .to_string()
                .contains("OPS-1")
        );
        refused(show(&old_reader, artifact), "not_found");
        refused(
            run(&workspace, &old_reader, archive_artifact, &request),
            "not_found",
        );
        run(&workspace, &new_reader, archive_artifact, &request).unwrap();
    }

    let events = events_of(&new_reader);
    let lanes: Vec<_> = events.iter().map(|event| json!(event.lanes)).collect();
    let Scope::Lane(ops) = workspace.lane_scope("OPS") else {
        unreachable!("the scope of a lane")
    };
    let hidden = json!([{"hidden": true}]);
    let visible = json!([{"id": ops.to_string()}]);

    assert_eq!(lanes, [hidden.clone(), hidden, visible.clone(), visible]);
    assert_eq!(events_of(&old_reader), []);
    explain(&workspace);
}

#[test]
fn the_oldest_artifact_is_first_on_all_pages() {
    let (mut workspace, comment) = with_work();

    // Two artifacts for each time, one of them on the comment.
    for number in 0..5 {
        workspace.set_time(later(100 - number / 2));

        let mut values = if number % 2 == 0 {
            json!({"task": "ENG-1"})
        } else {
            json!({"comment": comment})
        };

        values["title"] = number.to_string().into();
        add(&workspace, &values);
    }

    let mut request = json!({"task": "ENG-1", "limit": 2});
    let mut pages = Vec::new();

    loop {
        let page = human(&workspace, list_artifacts, &request);
        let titles: Vec<_> = page.items.into_iter().map(|row| row.title).collect();

        pages.push(titles.concat());

        match page.next_cursor {
            Some(cursor) => request["after"] = cursor.into(),
            None => break,
        }
    }

    assert_eq!(pages, ["42", "30", "1"]);

    // A cursor belongs to one selection.
    let page = human(
        &workspace,
        list_artifacts,
        &json!({"task": "ENG-1", "limit": 2}),
    );

    for other in [
        json!({"task": "ENG-2"}),
        json!({"comment": comment}),
        json!({"task": "ENG-1", "archived": true}),
    ] {
        let mut request = other;

        request["after"] = json!(page.next_cursor);
        refused(
            run(&workspace, &workspace.human(), list_artifacts, &request),
            "cursor_mismatch",
        );
    }
}

#[test]
fn the_events_of_an_artifact_have_all_its_values_and_no_other_text() {
    let (workspace, comment) = with_work();
    let older = add(&workspace, &json!({"task": "ENG-1"}));
    let artifact = add(
        &workspace,
        &json!({"comment": comment, "kind": "report", "replaces": older.id}),
    );

    archive(&workspace, &artifact);
    human(
        &workspace,
        add_artifact,
        &new(&json!({"project": "Launch"})),
    );

    let request = json!({"subject": artifact.id});
    let events = human(&workspace, list_events, &request).items;

    assert_eq!(types(&events), ["artifact.added", "artifact.archived"]);

    let added: Value = events[0]
        .changes
        .iter()
        .map(|(field, change)| {
            assert!(change.old.is_null());

            (field.clone(), change.new.clone())
        })
        .collect::<serde_json::Map<_, _>>()
        .into();

    assert_eq!(
        added,
        json!({
            "parent": {"type": "comment", "id": comment},
            "title": "Pull request 7",
            "uri": "https://example.com/7",
            "file_name": null,
            "media_type": null,
            "size": null,
            "content_hash": null,
            "usage": "output",
            "kind": "report",
            "origin": "internal",
            "replaces": {"id": older.id},
            "created_by": {"id": artifact.created_by.id},
            "created_at": artifact.created_at,
        })
    );
    assert_eq!(
        json!(events[1].changes),
        json!({"archived": {"old": false, "new": true}})
    );

    let all = human(&workspace, list_events, &json!({"type": "artifact.added"})).items;

    assert_eq!(all[2].lanes, []);
    explain(&workspace);
}

#[test]
fn the_stored_event_of_an_artifact_keeps_its_form() {
    let (workspace, comment) = with_work();
    let artifact = add(&workspace, &json!({"comment": comment}));
    let task = human(&workspace, show_task, &json!({"task": "ENG-1"}));
    let new = |value: Value| json!({"old": null, "new": value});

    assert_eq!(
        serde_json::from_str::<Value>(&stored_changes(&workspace, "artifact.added")).unwrap(),
        json!({
            "task": new(json!(task.id)),
            "comment": new(comment.into()),
            "project": new(Value::Null),
            "title": new("Pull request 7".into()),
            "uri": new("https://example.com/7".into()),
            "file_name": new(Value::Null),
            "media_type": new(Value::Null),
            "size": new(Value::Null),
            "content_hash": new(Value::Null),
            "usage": new("output".into()),
            "kind": new(Value::Null),
            "origin": new("internal".into()),
            "replaces": new(Value::Null),
            "created_by": new(json!(artifact.created_by.id)),
            "created_at": new(NOW.unix_millis().into()),
        })
    );
}

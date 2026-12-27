//! The operations for projects.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use trasker_domain::{
    ProjectId,
    access::{Level, Scope},
};
use trasker_operations::{
    Sender,
    events::list_events,
    planning::{
        CreateProject, SetProjectStatus, UpdateProject, archive_project, create_project,
        list_projects, restore_project, set_project_status, show_project, update_project,
    },
};
use trasker_protocol::{Project, ProjectStatus};

use crate::{
    common::{TestWorkspace, all_events, human, read, refused, run, stored_changes},
    history::assert_events_explain,
};

const MISSING: &str = "01900000-0000-7000-8000-000000000000";

fn add(workspace: &TestWorkspace, name: &str) -> Project {
    human(workspace, create_project, &json!({"name": name}))
}

/// Adds the project to a request.
fn of(project: &Project, mut request: Value) -> Value {
    request["project"] = project.id.to_string().into();

    request
}

fn scope(project: &Project) -> Scope {
    Scope::Project(ProjectId::new(project.id))
}

fn names(workspace: &TestWorkspace, sender: &Sender, request: &Value) -> Vec<String> {
    let page = run(workspace, sender, list_projects, request).unwrap();

    page.items.into_iter().map(|project| project.name).collect()
}

#[test]
fn a_new_project_is_planned_and_keeps_its_values() {
    let workspace = TestWorkspace::new();
    let created = human(
        &workspace,
        create_project,
        &json!({
            "name": "Launch",
            "description": "The shop is open.\n",
            "target_at": "2026-12-31T17:00:00+01:00",
        }),
    );

    assert_eq!(
        created,
        Project {
            id: created.id,
            name: "Launch".to_owned(),
            description: Some("The shop is open.\n".to_owned()),
            status: ProjectStatus::Planned,
            target_at: Some("2026-12-31T16:00:00.000Z".to_owned()),
            archived: false,
        }
    );
    assert_eq!(
        human(&workspace, show_project, &of(&created, json!({}))),
        created
    );
    assert_eq!(
        stored_changes(&workspace, "project.created"),
        r#"{"name":{"old":null,"new":"Launch"},"description":{"old":null,"new":"The shop is open.\n"},"status":{"old":null,"new":"planned"},"target_at":{"old":null,"new":1798732800000}}"#
    );
}

#[test]
fn each_command_has_its_event_and_one_that_changes_nothing_has_none() {
    let workspace = TestWorkspace::new();
    let project = add(&workspace, "Launch");
    let changes = json!({
        "name": "Open the shop",
        "description": "Text",
        "target_at": "2027-01-01T00:00:00Z",
    });
    let done = of(&project, json!({"status": "done"}));
    let only = of(&project, json!({}));

    for _ in 0..2 {
        human(&workspace, update_project, &of(&project, changes.clone()));
        human(&workspace, set_project_status, &done);
        human(&workspace, archive_project, &only);
    }

    for _ in 0..2 {
        human(&workspace, restore_project, &only);
    }

    human(&workspace, update_project, &only);

    let page = human(&workspace, list_events, &json!({"type": "project"}));
    let events: Vec<_> = page
        .items
        .iter()
        .map(|event| {
            assert_eq!(event.subject.id, project.id);
            assert_eq!(event.lanes, []);

            (event.event_type.as_str(), json!(event.changes))
        })
        .collect();

    assert_eq!(
        events,
        [
            (
                "project.created",
                json!({
                    "name": {"old": null, "new": "Launch"},
                    "description": {"old": null, "new": null},
                    "status": {"old": null, "new": "planned"},
                    "target_at": {"old": null, "new": null},
                })
            ),
            (
                "project.updated",
                json!({
                    "name": {"old": "Launch", "new": "Open the shop"},
                    "description": {"old": null, "new": "Text"},
                    "target_at": {"old": null, "new": "2027-01-01T00:00:00.000Z"},
                })
            ),
            (
                "project.status_changed",
                json!({"status": {"old": "planned", "new": "done"}})
            ),
            (
                "project.archived",
                json!({"archived": {"old": false, "new": true}})
            ),
            (
                "project.restored",
                json!({"archived": {"old": true, "new": false}})
            ),
        ]
    );
    assert_events_explain(&workspace.test.store, &BTreeMap::new());
}

#[test]
fn an_update_changes_only_the_values_in_the_request() {
    let workspace = TestWorkspace::new();
    let project = human(
        &workspace,
        create_project,
        &json!({"name": "Launch", "description": "Text", "target_at": "2027-01-01T00:00:00Z"}),
    );
    let cleared = human(
        &workspace,
        update_project,
        &of(&project, json!({"description": null, "target_at": null})),
    );

    assert_eq!(
        cleared,
        Project {
            description: None,
            target_at: None,
            ..project.clone()
        }
    );
    // A project can change the case of its own name.
    assert_eq!(
        human(
            &workspace,
            update_project,
            &of(&project, json!({"name": "LAUNCH"}))
        )
        .name,
        "LAUNCH"
    );
}

#[test]
fn a_request_with_a_wrong_value_names_the_field() {
    let long = "a".repeat(64 * 1_024 + 1);

    for (request, field) in [
        (json!({}), "name"),
        (json!({"name": " Launch"}), "name"),
        (json!({"name": "a".repeat(101)}), "name"),
        (
            json!({"name": "Launch", "description": long}),
            "description",
        ),
        (json!({"name": "Launch", "target_at": "soon"}), "target_at"),
        // The start is always the same.
        (json!({"name": "Launch", "status": "active"}), "status"),
    ] {
        let mistakes = read::<CreateProject>(&request).unwrap_err();

        assert_eq!(Vec::from_iter(mistakes.fields()), [field]);
    }

    for (request, field) in [
        (json!({"project": "Launch"}), "project"),
        (json!({"project": MISSING, "name": null}), "name"),
    ] {
        let mistakes = read::<UpdateProject>(&request).unwrap_err();

        assert_eq!(Vec::from_iter(mistakes.fields()), [field], "{request}");
    }

    for request in [
        json!({"project": MISSING}),
        json!({"project": MISSING, "status": "paused"}),
    ] {
        assert!(read::<SetProjectStatus>(&request).is_err(), "{request}");
    }
}

/// The name is in use for a caller that cannot read the project, and the error
/// does not say more.
#[test]
fn a_name_is_unique_in_any_case_and_the_error_does_not_say_who_uses_it() {
    let workspace = TestWorkspace::new();
    let hidden = add(&workspace, "Dismissals");
    let archived = add(&workspace, "Old");
    let own = add(&workspace, "Own");

    human(&workspace, archive_project, &of(&archived, json!({})));
    workspace.give_agent(Level::Work, scope(&own));

    for (name, owner) in [("DISMISSALS", &hidden), ("old", &archived)] {
        let before = all_events(&workspace);

        for result in [
            run(
                &workspace,
                &workspace.human(),
                create_project,
                &json!({"name": name}),
            ),
            run(
                &workspace,
                &workspace.agent(),
                update_project,
                &of(&own, json!({"name": name})),
            ),
        ] {
            let error = refused(result, "name_taken");

            assert_eq!(
                json!(error.details),
                json!({"object": "project", "name": name})
            );
            assert!(!error.message.contains(&owner.name));
            assert!(!error.message.contains(&owner.id.to_string()));
        }

        assert_eq!(all_events(&workspace), before);
    }
}

#[test]
fn an_archived_project_can_still_change() {
    let workspace = TestWorkspace::new();
    let project = add(&workspace, "Launch");

    human(&workspace, archive_project, &of(&project, json!({})));

    let renamed = human(
        &workspace,
        update_project,
        &of(&project, json!({"name": "Start"})),
    );
    let done = human(
        &workspace,
        set_project_status,
        &of(&project, json!({"status": "done"})),
    );

    assert!(renamed.archived && done.archived);
    assert_eq!(done.status, ProjectStatus::Done);
}

#[test]
fn the_list_has_the_readable_projects_by_name() {
    let workspace = TestWorkspace::new();
    let (human_sender, agent) = (workspace.human(), workspace.agent());
    let [_, alpha, _, old] = ["beta", "Alpha", "Gamma", "Aged"].map(|name| add(&workspace, name));

    human(&workspace, archive_project, &of(&old, json!({})));
    workspace.give_agent(Level::Read, scope(&alpha));

    let all = ["Alpha", "beta", "Gamma"];

    assert_eq!(names(&workspace, &human_sender, &json!({})), all);
    assert_eq!(
        names(&workspace, &human_sender, &json!({"archived": true})),
        ["Aged", "Alpha", "beta", "Gamma"]
    );
    assert_eq!(names(&workspace, &agent, &json!({})), ["Alpha"]);

    for (name, found) in [("BETA", &["beta"][..]), ("aged", &[]), ("none", &[])] {
        let request = json!({"name": name});

        assert_eq!(names(&workspace, &human_sender, &request), found);
    }

    assert_eq!(names(&workspace, &agent, &json!({"name": "beta"})), [""; 0]);

    let mut request = json!({"limit": 1});
    let mut in_pages = Vec::new();

    loop {
        let page = human(&workspace, list_projects, &request);

        in_pages.extend(page.items.into_iter().map(|project| project.name));

        match page.next_cursor {
            Some(cursor) => request["after"] = cursor.into(),
            None => break,
        }
    }

    assert_eq!(in_pages, all);
}

#[test]
fn a_row_says_only_that_there_is_a_description() {
    let workspace = TestWorkspace::new();

    human(
        &workspace,
        create_project,
        &json!({"name": "Launch", "description": "A long text"}),
    );
    add(&workspace, "Other");

    let page = json!(human(&workspace, list_projects, &json!({})));

    assert_eq!(page["items"][0]["has_description"], true);
    assert_eq!(page["items"][1]["has_description"], false);
    assert!(!page.to_string().contains("A long text"));
}

#[test]
fn a_refusal_names_the_project_and_the_level() {
    let workspace = TestWorkspace::new();
    let project = add(&workspace, "Launch");

    workspace.give_agent(Level::Comment, scope(&project));

    let error = refused(
        run(
            &workspace,
            &workspace.agent(),
            archive_project,
            &of(&project, json!({})),
        ),
        "access_denied",
    );

    assert_eq!(error.details["level"], "work");
    assert_eq!(
        error.details["scope"],
        json!({"type": "project", "id": project.id, "name": "Launch"})
    );
    assert!(error.message.contains("work on the project Launch."));
}

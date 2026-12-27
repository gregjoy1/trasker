//! A project of a task: `task create`, `task update` and `task list`.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use trasker_domain::access::Level;
use trasker_operations::Sender;
use trasker_protocol::{ErrorBody, Operation};

use crate::{
    common::{TestWorkspace, all_events, refused, stored_changes},
    history::assert_events_explain,
    send::send,
};

fn human(workspace: &TestWorkspace, operation: Operation, request: &Value) -> Value {
    send(workspace, &workspace.human(), operation, request).unwrap()
}

/// Makes the lanes `ENG` and `OPS`, and the projects `Launch` and `Secret`. The
/// agent has `work` on both lanes and on `Launch`.
fn with_projects() -> TestWorkspace {
    let workspace = TestWorkspace::new();

    for lane in ["ENG", "OPS"] {
        let lane = workspace.add_lane(lane);

        workspace.give_agent(Level::Work, lane);
    }

    for name in ["Launch", "Secret"] {
        human(&workspace, Operation::ProjectCreate, &json!({"name": name}));
    }

    workspace.give_agent(Level::Work, workspace.project_scope("Launch"));

    workspace
}

/// Makes a task as the human.
fn create(workspace: &TestWorkspace, lane: &str, project: Option<&str>) -> Value {
    human(
        workspace,
        Operation::TaskCreate,
        &json!({"lane": lane, "title": "One", "project": project}),
    )
}

fn show(workspace: &TestWorkspace, sender: &Sender, task: &str) -> Value {
    send(
        workspace,
        sender,
        Operation::TaskShow,
        &json!({"task": task}),
    )
    .unwrap()
}

/// Gives a task a different project, or removes it, with the current version.
fn set_project(
    workspace: &TestWorkspace,
    sender: &Sender,
    task: &str,
    project: Option<&str>,
) -> Result<Value, ErrorBody> {
    let version = &show(workspace, sender, task)["version"];
    let request = json!({"task": task, "version": version, "project": project});

    send(workspace, sender, Operation::TaskUpdate, &request)
}

/// The keys of the tasks in the projects.
fn listed(workspace: &TestWorkspace, sender: &Sender, projects: &[&str]) -> Vec<String> {
    let request = json!({"project": projects, "closed": true});
    let page = send(workspace, sender, Operation::TaskList, &request).unwrap();
    let rows = page["items"].as_array().unwrap();

    rows.iter()
        .map(|row| row["key"].as_str().unwrap().to_owned())
        .collect()
}

fn project_events(workspace: &TestWorkspace, sender: &Sender) -> Vec<Value> {
    let request = json!({"type": "task.project_changed"});
    let page = send(workspace, sender, Operation::EventList, &request).unwrap();

    page["items"].as_array().unwrap().clone()
}

fn archive(workspace: &TestWorkspace, name: &str) {
    let page = human(workspace, Operation::ProjectList, &json!({"name": name}));
    let project = &page["items"][0]["id"];

    human(
        workspace,
        Operation::ProjectArchive,
        &json!({"project": project}),
    );
}

#[test]
fn tasks_from_different_lanes_have_one_project_and_an_update_changes_or_removes_it() {
    let workspace = with_projects();
    let greg = workspace.human();
    let created = create(&workspace, "ENG", Some("launch"));
    let launch = created["project"].clone();

    assert_eq!(launch["name"], "Launch");
    assert_eq!(create(&workspace, "OPS", None)["project"], Value::Null);

    // An identifier also names a project.
    let id = launch["id"].as_str();

    assert_eq!(
        set_project(&workspace, &greg, "OPS-1", id).unwrap()["project"],
        launch
    );
    assert_eq!(
        listed(&workspace, &greg, &["Launch", "Secret"]),
        ["ENG-1", "OPS-1"]
    );

    let moved = set_project(&workspace, &greg, "ENG-1", Some("Secret")).unwrap();

    assert_eq!(moved["project"]["name"], "Secret");
    assert_eq!(listed(&workspace, &greg, &["LAUNCH"]), ["OPS-1"]);
    assert_eq!(listed(&workspace, &greg, &["Secret"]), ["ENG-1"]);

    let removed = set_project(&workspace, &greg, "ENG-1", None).unwrap();

    assert_eq!(removed["project"], Value::Null);
    assert_eq!(listed(&workspace, &greg, &["Secret"]), [""; 0]);
    assert_events_explain(&workspace.test.store, &BTreeMap::new());
}

#[test]
fn a_new_project_of_a_task_has_an_event_and_a_new_version() {
    let workspace = with_projects();
    let greg = workspace.human();
    let created = create(&workspace, "ENG", Some("Launch"));
    let changed = set_project(&workspace, &greg, "ENG-1", Some("Secret")).unwrap();
    let events = project_events(&workspace, &greg);
    let id = |task: &Value| json!({"id": task["project"]["id"]});

    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["subject"]["id"], created["id"]);
    assert_eq!(events[0]["number"], changed["version"]);
    assert_eq!(
        events[0]["changes"],
        json!({"project": {"old": id(&created), "new": id(&changed)}})
    );
    assert_eq!(
        stored_changes(&workspace, "task.project_changed"),
        format!(
            r#"{{"project":{{"old":{},"new":{}}}}}"#,
            created["project"]["id"], changed["project"]["id"]
        )
    );

    // The same project changes nothing.
    let count = all_events(&workspace).len();

    set_project(&workspace, &greg, "ENG-1", Some("SECRET")).unwrap();
    assert_eq!(all_events(&workspace).len(), count);

    let old = json!({"task": "ENG-1", "version": created["version"], "title": "New"});
    let error = refused(
        send(&workspace, &greg, Operation::TaskUpdate, &old),
        "version_conflict",
    );

    assert_eq!(error.details["changes"][0]["fields"], json!(["project"]));
}

#[test]
fn a_task_gets_a_project_only_with_work_on_both() {
    let workspace = with_projects();
    let agent = workspace.agent();
    let new = |lane: &str, project: &str| {
        let request = json!({"lane": lane, "title": "New", "project": project});

        send(&workspace, &agent, Operation::TaskCreate, &request)
    };

    create(&workspace, "ENG", None);
    assert_eq!(new("ENG", "Launch").unwrap()["project"]["name"], "Launch");
    set_project(&workspace, &agent, "ENG-1", Some("Launch")).unwrap();

    let events = all_events(&workspace);
    let hidden = refused(new("ENG", "Secret"), "not_found");
    let missing = refused(new("ENG", "Nothing"), "not_found");

    assert_eq!(hidden.details["object"], "project");
    assert_eq!(
        hidden.message.replace("Secret", ""),
        missing.message.replace("Nothing", "")
    );
    refused(
        set_project(&workspace, &agent, "ENG-1", Some("Secret")),
        "not_found",
    );
    assert_eq!(all_events(&workspace), events);

    workspace.give_agent(Level::Comment, workspace.project_scope("Secret"));

    for result in [
        new("ENG", "Secret"),
        set_project(&workspace, &agent, "ENG-1", Some("Secret")),
    ] {
        let denied = refused(result, "access_denied");

        assert_eq!(denied.details["level"], "work");
        assert_eq!(denied.details["scope"]["name"], "Secret");
    }

    // `work` on the project alone is not sufficient.
    workspace.revoke_all_of_agent();
    workspace.give_agent(Level::Read, workspace.lane_scope("ENG"));
    workspace.give_agent(Level::Admin, workspace.project_scope("Launch"));

    refused(new("ENG", "Launch"), "access_denied");
    refused(
        set_project(&workspace, &agent, "ENG-1", None),
        "access_denied",
    );
}

#[test]
fn an_archived_project_keeps_its_tasks_and_gets_no_new_one() {
    let workspace = with_projects();
    let greg = workspace.human();

    create(&workspace, "ENG", Some("Launch"));
    create(&workspace, "ENG", None);
    archive(&workspace, "Launch");

    let request = json!({"lane": "ENG", "title": "New", "project": "launch"});

    for result in [
        send(&workspace, &greg, Operation::TaskCreate, &request),
        set_project(&workspace, &greg, "ENG-2", Some("Launch")),
    ] {
        let error = refused(result, "archived");

        assert_eq!(
            json!(error.details),
            json!({"object": "project", "name": "Launch"})
        );
    }

    assert_eq!(listed(&workspace, &greg, &["Launch"]), ["ENG-1"]);
    // The task has the project already, so nothing changes.
    set_project(&workspace, &greg, "ENG-1", Some("Launch")).unwrap();
    set_project(&workspace, &greg, "ENG-1", None).unwrap();
    refused(
        set_project(&workspace, &greg, "ENG-1", Some("Launch")),
        "archived",
    );
}

/// R4: the tracker does not check the other values of the command.
#[test]
fn a_repeated_import_does_not_look_at_the_project() {
    let workspace = with_projects();
    let import = |project: &str| {
        let request =
            json!({"lane": "ENG", "title": "One", "external_ref": "mail 1", "project": project});

        human(&workspace, Operation::TaskCreate, &request)
    };
    let first = import("Launch");

    assert_eq!(import("Nothing"), first);
}

#[test]
fn a_reader_that_cannot_read_the_project_sees_nothing_about_it() {
    let workspace = with_projects();
    let (greg, agent) = (workspace.human(), workspace.agent());

    // `ENG-2` goes through both projects, and `ENG-1` only through the hidden one.
    let created = create(&workspace, "ENG", Some("Secret"));

    create(&workspace, "ENG", Some("Launch"));

    for project in [Some("Secret"), None, Some("Secret"), Some("Launch")] {
        set_project(&workspace, &greg, "ENG-2", project).unwrap();
    }

    for project in [None, Some("Secret")] {
        set_project(&workspace, &greg, "ENG-1", project).unwrap();
    }

    let launch = show(&workspace, &agent, "ENG-2")["project"].clone();
    let secret = created["project"]["id"].as_str().unwrap();

    assert_eq!(launch["name"], "Launch");
    assert_eq!(show(&workspace, &agent, "ENG-1")["project"], Value::Null);

    // The agent learns of `ENG-2` only that `Launch` went and came.
    let launch = json!({"id": launch["id"]});
    let changes: Vec<_> = project_events(&workspace, &agent)
        .into_iter()
        .map(|event| event["changes"]["project"].clone())
        .collect();

    assert_eq!(
        changes,
        [
            json!({"old": launch, "new": null}),
            json!({"old": null, "new": launch}),
        ]
    );
    assert_eq!(project_events(&workspace, &greg).len(), 6);

    // A cursor would show that hidden events follow.
    let request = json!({"subject": "ENG-1", "limit": 1});
    let page = send(&workspace, &agent, Operation::EventList, &request).unwrap();

    assert_eq!(page["items"][0]["type"], "task.created");
    assert_eq!(page["next_cursor"], Value::Null);

    let requests = [
        (Operation::TaskList, json!({})),
        (Operation::TaskShow, json!({"task": "ENG-1"})),
        (Operation::EventList, json!({"limit": 200})),
    ];

    for (operation, request) in &requests {
        let reply = send(&workspace, &agent, *operation, request).unwrap();
        let text = reply.to_string();

        assert!(!text.contains(secret), "{operation:?}");
        assert!(!text.contains("Secret"), "{operation:?}");
        assert!(!text.contains("hidden"), "{operation:?}");
    }

    // The access at the time of the read decides.
    workspace.give_agent(Level::Read, workspace.project_scope("Secret"));

    for (operation, request) in requests {
        let reply = send(&workspace, &agent, operation, &request).unwrap();

        assert!(reply.to_string().contains(secret), "{operation:?}");
    }
}

/// The version changes, so the reader learns that something changed. It does not
/// learn that it was the project.
#[test]
fn a_version_conflict_does_not_tell_of_a_hidden_project() {
    let workspace = with_projects();
    let (greg, agent) = (workspace.human(), workspace.agent());
    let old = create(&workspace, "ENG", None)["version"].clone();
    let update = |version: &Value| {
        let request = json!({"task": "ENG-1", "version": version, "title": "New"});

        refused(
            send(&workspace, &agent, Operation::TaskUpdate, &request),
            "version_conflict",
        )
    };

    set_project(&workspace, &greg, "ENG-1", Some("Secret")).unwrap();

    let error = update(&old);

    assert_eq!(error.details["changes"], json!([]));
    assert!(error.message.contains("ENG-1 changed after version"));
    assert!(!error.message.contains("project"), "{}", error.message);

    let with_secret = show(&workspace, &agent, "ENG-1")["version"].clone();

    set_project(&workspace, &greg, "ENG-1", Some("Launch")).unwrap();

    for version in [&old, &with_secret] {
        let error = update(version);
        let changes = error.details["changes"].as_array().unwrap();

        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0]["fields"], json!(["project"]));
    }
}

/// The right to change the task is sufficient, as for a relation to a hidden
/// task.
#[test]
fn a_writer_of_the_task_can_replace_or_remove_a_project_that_it_cannot_read() {
    let workspace = with_projects();
    let (greg, agent) = (workspace.human(), workspace.agent());

    for lane in ["ENG", "OPS"] {
        create(&workspace, lane, Some("Secret"));
    }

    set_project(&workspace, &agent, "ENG-1", Some("Launch")).unwrap();
    set_project(&workspace, &agent, "OPS-1", None).unwrap();

    assert_eq!(
        show(&workspace, &greg, "ENG-1")["project"]["name"],
        "Launch"
    );
    assert_eq!(show(&workspace, &greg, "OPS-1")["project"], Value::Null);
}

#[test]
fn a_task_keeps_its_project_in_a_different_lane() {
    let workspace = with_projects();
    let (greg, agent) = (workspace.human(), workspace.agent());

    create(&workspace, "ENG", Some("Launch"));
    create(&workspace, "ENG", Some("Secret"));
    archive(&workspace, "Launch");

    for task in ["ENG-1", "ENG-2"] {
        workspace.move_task(task, "OPS");
    }

    assert_eq!(listed(&workspace, &greg, &["Launch"]), ["OPS-1"]);
    assert_eq!(listed(&workspace, &greg, &["Secret"]), ["OPS-2"]);
    assert_eq!(show(&workspace, &agent, "OPS-2")["project"], Value::Null);
    assert_eq!(project_events(&workspace, &greg), [Value::Null; 0]);
}

#[test]
fn a_project_stays_open_when_its_last_task_closes() {
    let workspace = with_projects();
    let task = create(&workspace, "ENG", Some("Launch"));
    let request = json!({"task": "ENG-1", "version": task["version"], "status_type": "done"});

    human(&workspace, Operation::TaskSetStatus, &request);

    let page = human(
        &workspace,
        Operation::ProjectList,
        &json!({"name": "Launch"}),
    );
    let events = human(
        &workspace,
        Operation::EventList,
        &json!({"type": "project"}),
    );
    let events = events["items"].as_array().unwrap();

    assert_eq!(page["items"][0]["status"], "planned");
    assert!(
        events
            .iter()
            .all(|event| event["type"] == "project.created")
    );
}

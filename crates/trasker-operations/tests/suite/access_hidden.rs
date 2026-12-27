//! What a caller learns about objects that it cannot read: nothing.
//! `docs/design/errors.md`, "Hidden objects".

#![warn(clippy::wildcard_enum_match_arm)]

use serde_json::{Value, json};
use trasker_domain::{Timestamp, access::Level};
use trasker_operations::Sender;
use trasker_protocol::{ErrorClass, Method, Operation};

use crate::{
    collaboration_file::download,
    common::{NOW, TestWorkspace, all_events},
    send::send,
};

/// How a request names the hidden objects.
struct Names {
    /// The key or the identifier.
    lane: String,
    /// The key or the identifier.
    task: String,
    /// The name or the identifier.
    label: String,
    /// The name or the identifier.
    status: String,
    label_id: String,
    status_id: String,
    /// The name or the identifier.
    project: String,
    project_id: String,
    comment: String,
    question: String,
    artifact: String,
    project_artifact: String,
    grant: String,
    project_grant: String,
    token: String,
    /// The identifiers of all objects, which `event list` accepts.
    subjects: Vec<String>,
}

pub(crate) fn human(workspace: &TestWorkspace, operation: Operation, request: &Value) -> Value {
    send(workspace, &workspace.human(), operation, request).unwrap()
}

pub(crate) fn id(object: &Value) -> String {
    object["id"].as_str().unwrap().to_owned()
}

/// A request for a new artifact of this parent.
pub(crate) fn new_artifact(mut parent: Value, uri: &str) -> Value {
    parent["title"] = "Letter".into();
    parent["uri"] = uri.into();
    parent["usage"] = "input".into();

    parent
}

fn add_hidden_artifacts(workspace: &TestWorkspace, comment: &str, project: &str) -> [String; 2] {
    [json!({"comment": comment}), json!({"project": project})].map(|parent| {
        let new = new_artifact(parent, "https://hr.example");

        id(&human(workspace, Operation::ArtifactAdd, &new))
    })
}

/// `ENG-1` mentions `HR-1`. The human holds `HR-1`, and changed it after its
/// creation. Gives the identifier of `HR-1`.
fn add_tasks(workspace: &TestWorkspace) -> String {
    let human = |operation, request| human(workspace, operation, &request);
    let task = human(
        Operation::TaskCreate,
        json!({"lane": "HR", "title": "Dismiss Tom"}),
    );
    let version = &task["version"];

    human(
        Operation::TaskUpdate,
        json!({"task": "HR-1", "version": version, "title": "Dismiss Ann"}),
    );
    human(Operation::TaskTake, json!({"task": "HR-1"}));
    human(
        Operation::TaskCreate,
        json!({"lane": "HR", "title": "Second", "relates_to": ["HR-1"]}),
    );
    human(
        Operation::TaskCreate,
        json!({"lane": "ENG", "title": "One", "description": "#HR-1"}),
    );

    id(&task)
}

/// Makes `ENG` and the project `Launch`, which the agent administers, and `HR`
/// and the project `Dismissals`, which it cannot see. Gives the names in `HR`, and
/// then the same names as identifiers.
fn with_hidden_lane() -> (TestWorkspace, [Names; 2]) {
    let workspace = TestWorkspace::new();
    let human = |operation, request| human(&workspace, operation, &request);

    for lane in ["ENG", "HR"] {
        workspace.add_lane(lane);
    }

    workspace.add_actor("builder", "agent", &json!({}));
    human(Operation::ProjectCreate, json!({"name": "Launch"}));

    let project = id(&human(
        Operation::ProjectCreate,
        json!({"name": "Dismissals"}),
    ));
    let project_grant = id(&human(
        Operation::GrantGive,
        json!({"actor": "builder", "level": "read", "project": "Dismissals"}),
    ));

    let lane = id(&human(Operation::LaneShow, json!({"lane": "HR"})));
    let label = id(&human(
        Operation::LabelCreate,
        json!({"lane": "HR", "name": "salary"}),
    ));
    let status = id(&human(
        Operation::StatusCreate,
        json!({"lane": "HR", "name": "Interview", "type": "active"}),
    ));
    let task = add_tasks(&workspace);
    let comment = id(&human(
        Operation::CommentAdd,
        json!({"task": "HR-1", "body": "Tom knows it"}),
    ));
    let [artifact, project_artifact] = add_hidden_artifacts(&workspace, &comment, &project);
    let question = ask_agent_without_access(&workspace);

    workspace.give_agent(Level::Admin, workspace.lane_scope("ENG"));
    workspace.give_agent(Level::Admin, workspace.project_scope("Launch"));

    let grant = id(&human(
        Operation::GrantGive,
        json!({"actor": "builder", "level": "read", "lane": "HR"}),
    ));
    let token = id(&human(Operation::TokenCreate, json!({"actor": "builder"})));
    let relations = human(Operation::EventList, json!({"type": "relation"}));
    let relations = relations["items"].as_array().unwrap();

    assert_eq!(relations.len(), 2);

    let mut subjects: Vec<_> = relations
        .iter()
        .map(|event| id(&event["subject"]))
        .collect();

    subjects.extend(
        [
            &lane,
            &label,
            &status,
            &task,
            &comment,
            &question,
            &artifact,
            &project_artifact,
            &grant,
            &token,
            &project,
            &project_grant,
        ]
        .map(Clone::clone),
    );

    let names = |[lane, task, label_name, status_name, project_name]: [&str; 5]| Names {
        lane: lane.to_owned(),
        task: task.to_owned(),
        label: label_name.to_owned(),
        status: status_name.to_owned(),
        label_id: label.clone(),
        status_id: status.clone(),
        project: project_name.to_owned(),
        project_id: project.clone(),
        comment: comment.clone(),
        question: question.clone(),
        artifact: artifact.clone(),
        project_artifact: project_artifact.clone(),
        grant: grant.clone(),
        project_grant: project_grant.clone(),
        token: token.clone(),
        subjects: subjects.clone(),
    };
    let both = [
        names(["HR", "HR-1", "salary", "Interview", "Dismissals"]),
        names([&lane, &task, &label, &status, &project]),
    ];

    (workspace, both)
}

/// The agent loses its access after someone asks it on `HR-1`.
fn ask_agent_without_access(workspace: &TestWorkspace) -> String {
    workspace.give_agent(Level::Comment, workspace.lane_scope("HR"));

    let question = human(
        workspace,
        Operation::QuestionAsk,
        &json!({"task": "HR-1", "asked_actor": "agent", "body": "Does Tom know it?"}),
    );

    workspace.revoke_all_of_agent();

    id(&question)
}

/// Names of the same form, without an object.
fn missing_names() -> [Names; 2] {
    const MISSING: &str = "01900000-0000-7000-8000-000000000000";

    [
        ["NONE", "NONE-1", "missing", "Missing", "Nothing"],
        [MISSING; 5],
    ]
    .map(|[lane, task, label, status, project]| {
        let missing = || MISSING.to_owned();

        Names {
            lane: lane.to_owned(),
            task: task.to_owned(),
            label: label.to_owned(),
            status: status.to_owned(),
            label_id: missing(),
            status_id: missing(),
            project: project.to_owned(),
            project_id: missing(),
            comment: missing(),
            artifact: missing(),
            project_artifact: missing(),
            question: missing(),
            grant: missing(),
            project_grant: missing(),
            token: missing(),
            subjects: vec![missing(); 14],
        }
    })
}

/// What the agent can use in the same request as a hidden object.
struct Visible {
    /// The version of `ENG-1`.
    version: Value,
    /// A question that `ENG-1` has.
    question: Value,
}

/// The requests of an operation that name an object of `Names`, with the name.
/// A new operation does not compile without them.
#[expect(
    clippy::too_many_lines,
    reason = "it is a list with one entry for each operation"
)]
fn naming(operation: Operation, names: &Names, visible: &Visible) -> Vec<(Value, String)> {
    let version = &visible.version;
    let Names {
        lane,
        task,
        label,
        status,
        label_id,
        status_id,
        project,
        project_id,
        comment,
        question,
        artifact,
        project_artifact,
        grant,
        project_grant,
        token,
        subjects,
    } = names;
    let of_lane = |request: Value| (request, lane.clone());
    let of_task = |request: Value| (request, task.clone());
    let of_label = |request: Value| (request, label.clone());
    let of_status = |request: Value| (request, status.clone());
    let of_project = |request: Value| (request, project_id.clone());

    match operation {
        // They name no object, or only actors, and each actor knows all handles.
        Operation::ActorCreate
        | Operation::ActorDeactivate
        | Operation::ActorList
        | Operation::ActorReactivate
        | Operation::ActorShow
        | Operation::ActorUpdate
        | Operation::GrantList
        | Operation::LaneList
        // A name in a filter finds nothing, and gives no error.
        | Operation::ProjectList
        | Operation::Search
        | Operation::SummaryShow
        | Operation::TokenCreate
        | Operation::TokenList
        | Operation::WorkspaceShow
        | Operation::WorkspaceUpdate
        // Only a workspace admin can learn that a key is in use.
        | Operation::LaneCreate
        // Only a caller with `work` on the workspace can learn that a name is in use.
        | Operation::ProjectCreate => Vec::new(),
        Operation::ArtifactAdd => {
            let new = |parent: &str, of: &str, replaces: Option<&String>| {
                json!({parent: of, "title": "New", "uri": "https://example.com", "usage": "output",
                       "replaces": replaces})
            };

            vec![
                of_task(new("task", task, None)),
                (new("comment", comment, None), comment.clone()),
                (new("project", project, None), project.clone()),
                // The caller can add these, but not find the older artifact.
                (new("task", "ENG-1", Some(artifact)), artifact.clone()),
                (new("project", "Launch", Some(project_artifact)), project_artifact.clone()),
            ]
        }
        Operation::ArtifactArchive | Operation::ArtifactRestore | Operation::ArtifactShow => {
            [artifact, project_artifact]
                .map(|artifact| (json!({"artifact": artifact}), artifact.clone()))
                .into()
        }
        Operation::ArtifactList => vec![
            of_task(json!({"task": task})),
            (json!({"comment": comment}), comment.clone()),
            (json!({"project": project}), project.clone()),
        ],
        Operation::CommentAdd => vec![of_task(json!({"task": task, "body": "New"}))],
        Operation::CommentEdit | Operation::CommentReply => {
            vec![(json!({"comment": comment, "body": "New"}), comment.clone())]
        }
        Operation::QuestionAccept => vec![
            (
                json!({"question": question, "reply": comment}),
                question.clone(),
            ),
            (
                json!({"question": visible.question, "reply": comment}),
                comment.clone(),
            ),
        ],
        Operation::QuestionAsk => vec![of_task(
            json!({"task": task, "asked_actor": "greg", "body": "New"}),
        )],
        Operation::QuestionReply => vec![
            (
                json!({"question": question, "body": "New"}),
                question.clone(),
            ),
            of_task(json!({"question": task, "body": "New"})),
        ],
        Operation::QuestionShow | Operation::QuestionWithdraw => {
            vec![(json!({"question": question}), question.clone())]
        }
        Operation::EventList => subjects
            .iter()
            .chain([lane, task])
            .map(|subject| (json!({"subject": subject}), subject.clone()))
            .chain([of_lane(json!({"lane": ["ENG", lane]}))])
            .collect(),
        Operation::GrantGive => vec![
            of_lane(json!({"actor": "greg", "level": "read", "lane": lane})),
            (
                json!({"actor": "greg", "level": "read", "project": project}),
                project.clone(),
            ),
        ],
        Operation::GrantRevoke => vec![
            (json!({"grant": grant}), grant.clone()),
            (json!({"grant": project_grant}), project_grant.clone()),
        ],
        Operation::ProjectArchive | Operation::ProjectRestore | Operation::ProjectShow => {
            vec![of_project(json!({"project": project_id}))]
        }
        Operation::ProjectSetStatus => {
            vec![of_project(json!({"project": project_id, "status": "done"}))]
        }
        Operation::ProjectUpdate => {
            vec![of_project(json!({"project": project_id, "name": "New"}))]
        }
        Operation::LabelArchive | Operation::LabelRestore => {
            vec![(json!({"label": label_id}), label_id.clone())]
        }
        Operation::LabelUpdate => {
            vec![(json!({"label": label_id, "name": "new"}), label_id.clone())]
        }
        Operation::LabelCreate => vec![of_lane(json!({"lane": lane, "name": "new"}))],
        Operation::LabelList
        | Operation::LaneArchive
        | Operation::LaneRestore
        | Operation::LaneShow => vec![of_lane(json!({"lane": lane}))],
        Operation::LaneUpdate => vec![
            of_lane(json!({"lane": lane, "name": "New"})),
            of_status(json!({"lane": "ENG", "default_status": status})),
        ],
        Operation::RelationAdd | Operation::RelationRemove => vec![
            of_task(json!({"task": "ENG-1", "type": "relates_to", "other": task})),
            of_task(json!({"task": task, "type": "relates_to", "other": "ENG-1"})),
            of_task(json!({"task": task, "type": "relates_to", "other": task})),
            // This relation exists, between two hidden tasks.
            of_task(json!({"task": task, "type": "relates_to", "other": "HR-2"})),
        ],
        Operation::CommentList
        | Operation::QuestionList
        | Operation::RelationList
        | Operation::TaskShow
        | Operation::TaskTake => {
            vec![of_task(json!({"task": task}))]
        }
        Operation::StatusArchive | Operation::StatusRestore => {
            vec![(json!({"status": status_id}), status_id.clone())]
        }
        Operation::StatusUpdate => {
            vec![(json!({"status": status_id, "name": "New"}), status_id.clone())]
        }
        Operation::StatusCreate => {
            vec![of_lane(json!({"lane": lane, "name": "New", "type": "active"}))]
        }
        Operation::StatusReorder => vec![
            of_lane(json!({"lane": lane, "statuses": ["Todo"]})),
            of_status(json!({"lane": "ENG", "statuses": [status]})),
        ],
        Operation::TaskAssign => vec![of_task(
            json!({"task": task, "assignee": "agent", "expected_assignee": null}),
        )],
        Operation::TaskCreate => ["blocks", "blocked_by", "duplicates", "duplicated_by",
                                  "relates_to", "spawned_from", "spawned"]
            .iter()
            .map(|relation| {
                of_task(json!({"lane": "ENG", "title": "New", *relation: [task]}))
            })
            .chain([
                of_lane(json!({"lane": lane, "title": "New"})),
                of_task(json!({"lane": "ENG", "title": "New", "parent": task})),
                of_label(json!({"lane": "ENG", "title": "New", "labels": [label]})),
                of_status(json!({"lane": "ENG", "title": "New", "status": status})),
                (
                    json!({"lane": "ENG", "title": "New", "project": project}),
                    project.clone(),
                ),
            ])
            .collect(),
        Operation::TaskList | Operation::TaskNext => [
            of_lane(json!({"lane": ["ENG", lane]})),
            of_task(json!({"parent": task})),
            of_task(json!({"below": task})),
            of_label(json!({"label": label})),
            of_label(json!({"without_label": label})),
            of_status(json!({"status": status})),
        ]
        .into_iter()
        // `next` does not have this filter.
        .chain((operation == Operation::TaskList).then(|| {
            let request = json!({"project": ["Launch", project]});

            (request, project.clone())
        }))
        .collect(),
        Operation::TaskMoveLane => vec![
            of_task(json!({"task": task, "version": 1, "lane": "ENG"})),
            of_lane(json!({"task": "ENG-1", "version": version, "lane": lane})),
        ],
        Operation::TaskRelease => vec![of_task(
            json!({"task": task, "expected_assignee": null}),
        )],
        Operation::TaskSetMetadata => vec![
            of_task(json!({"task": task, "metadata": {"ci.run": 1}})),
            of_task(json!({"task": task, "version": 1, "metadata": {"ci.run": 1}})),
        ],
        Operation::TaskSetStatus => vec![
            of_task(json!({"task": task, "version": 1, "status": "Todo"})),
            of_status(json!({"task": "ENG-1", "version": version, "status": status})),
        ],
        Operation::TaskUpdate => vec![
            of_task(json!({"task": task, "version": 1, "title": "New"})),
            of_task(json!({"task": "ENG-1", "version": version, "parent": task})),
            (
                json!({"task": "ENG-1", "version": version, "project": project}),
                project.clone(),
            ),
            of_label(json!({"task": "ENG-1", "version": version, "add_labels": [label]})),
            of_label(json!({"task": "ENG-1", "version": version, "remove_labels": [label]})),
        ],
        Operation::TokenRevoke => vec![(json!({"token": token}), token.clone())],
    }
}

/// The requests have an old version and an old holder of the hidden task. The
/// check of the access comes first, so they do not change the error.
#[test]
fn a_hidden_object_gives_the_full_error_of_a_missing_one() {
    let (workspace, hidden) = with_hidden_lane();
    let agent = workspace.agent();
    let ask = json!({"task": "ENG-1", "asked_actor": "agent", "body": "7 or 30 days?"});
    let visible = Visible {
        version: human(&workspace, Operation::TaskShow, &json!({"task": "ENG-1"}))["version"]
            .clone(),
        question: human(&workspace, Operation::QuestionAsk, &ask)["id"].clone(),
    };
    let events = all_events(&workspace);
    let refused = |operation, (request, name): (Value, String)| {
        let error = send(&workspace, &agent, operation, &request).unwrap_err();

        assert_eq!(error.class, ErrorClass::NotFound, "{operation:?} {request}");
        assert_eq!(error.details["name"], *name, "{operation:?} {request}");

        // The class, the code, the message and the details.
        let text = serde_json::to_string(&error).unwrap();

        (request, text.replace(&name, "<name>"))
    };

    for (hidden, missing) in hidden.iter().zip(&missing_names()) {
        for operation in Operation::ALL {
            let hidden = naming(operation, hidden, &visible);
            let missing = naming(operation, missing, &visible);

            assert_eq!(hidden.len(), missing.len(), "{operation:?}");

            for (hidden, missing) in hidden.into_iter().zip(missing) {
                let (request, of_hidden) = refused(operation, hidden);
                let (_, of_missing) = refused(operation, missing);

                assert_eq!(of_hidden, of_missing, "{operation:?} {request}");
            }
        }
    }

    assert_eq!(all_events(&workspace), events);
}

/// Both artifacts are links. A visible link gives a different error, because it
/// has no file.
#[test]
fn a_download_of_a_hidden_artifact_gives_the_full_error_of_a_missing_one() {
    let (workspace, [hidden, _]) = with_hidden_lane();
    let [missing, _] = missing_names();
    let error = |artifact: &str| {
        let id = artifact.parse().unwrap();
        let error = download(&workspace, &workspace.agent(), id).unwrap_err();
        let text = serde_json::to_string(&error).unwrap();

        assert_eq!(error.class, ErrorClass::NotFound);

        text.replace(artifact, "<name>")
    };

    for artifact in [&hidden.artifact, &hidden.project_artifact] {
        assert_eq!(error(artifact), error(&missing.artifact));
    }
}

/// Each actor can see all handles, so only an actor that exists can give
/// `access_denied`.
#[test]
fn an_unknown_actor_gives_the_same_error_at_each_level() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");
    workspace.add_actor("reader", "agent", &json!({}));

    let requests = |actor: &str| {
        [
            (
                Operation::ActorUpdate,
                json!({"actor": actor, "display_name": "Anna"}),
            ),
            (Operation::ActorDeactivate, json!({"actor": actor})),
            (Operation::ActorReactivate, json!({"actor": actor})),
            (Operation::TokenCreate, json!({"actor": actor})),
            (
                Operation::GrantGive,
                json!({"actor": actor, "level": "read", "whole_workspace": true}),
            ),
            (
                Operation::GrantGive,
                json!({"actor": actor, "level": "read", "lane": "ENG"}),
            ),
        ]
    };
    let error = |sender: &Sender, (operation, request): (Operation, Value)| {
        send(&workspace, sender, operation, &request).unwrap_err()
    };
    let assert_unknown = || {
        for request in requests("nobody") {
            let [of_agent, of_admin] = [workspace.agent(), workspace.human()]
                .map(|sender| error(&sender, request.clone()));

            assert_eq!(of_agent.code, "not_found", "{request:?}");
            assert_eq!(of_agent.details["object"], "actor", "{request:?}");
            assert_eq!(
                serde_json::to_string(&of_agent).unwrap(),
                serde_json::to_string(&of_admin).unwrap()
            );
        }
    };

    assert_unknown();
    workspace.give_agent(Level::Read, workspace.lane_scope("ENG"));
    assert_unknown();

    for request in requests("reader") {
        assert_eq!(
            error(&workspace.agent(), request.clone()).code,
            "access_denied",
            "{request:?}"
        );
    }
}

/// The requests that show everything that the agent can see. `project` and
/// `question` are the identifiers of those that it can read. The project has the
/// artifact.
fn views(operation: Operation, project: &str, artifact: &str, question: &Value) -> Vec<Value> {
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "the caller gives only queries, and a new one stops the test"
    )]
    match operation {
        Operation::ActorShow => vec![json!({"actor": "greg"}), json!({"actor": "builder"})],
        Operation::EventList => vec![
            json!({}),
            json!({"newest_first": true}),
            json!({"lane": "ENG"}),
            json!({"type": ["relation", "comment", "question", "artifact", "grant", "token"]}),
        ],
        Operation::SummaryShow => vec![json!({}), json!({"session": "worker 1"})],
        Operation::LabelList | Operation::LaneList | Operation::ProjectList => {
            vec![json!({}), json!({"archived": true})]
        }
        Operation::ActorList
        | Operation::GrantList
        | Operation::TokenList
        | Operation::WorkspaceShow => vec![json!({})],
        Operation::ArtifactList => vec![
            json!({"task": "ENG-1", "archived": true}),
            json!({"project": "Launch", "archived": true}),
        ],
        Operation::ArtifactShow => vec![json!({"artifact": artifact})],
        Operation::ProjectShow => vec![json!({"project": project})],
        Operation::LaneShow => vec![json!({"lane": "ENG"})],
        Operation::TaskList => vec![
            json!({}),
            json!({"closed": true, "sort": "updated_at"}),
            json!({"below": "ENG-1"}),
            json!({"blocked": true}),
            json!({"project": "Launch"}),
        ],
        Operation::QuestionShow => vec![json!({"question": question})],
        Operation::QuestionList => vec![
            json!({}),
            json!({"task": "ENG-1"}),
            json!({"my_turn": true}),
            json!({"session": "worker 1"}),
        ],
        Operation::CommentList | Operation::RelationList | Operation::TaskShow => {
            vec![json!({"task": "ENG-1"}), json!({"task": "ENG-2"})]
        }
        // Words that the hidden objects get, and words of the readable ones.
        Operation::Search => ["1", "Tom", "One", "letter", "new"]
            .map(|text| json!({"text": text}))
            .into(),
        other => unreachable!("{other:?} has no view"),
    }
}

/// All replies to the queries of a caller. A list comes in pages of one row, so
/// that each row also has its cursor.
pub(crate) fn everything(workspace: &TestWorkspace, sender: &Sender) -> Vec<(Operation, Value)> {
    let mut replies = Vec::new();
    let project = id(&human(
        workspace,
        Operation::ProjectList,
        &json!({"name": "Launch"}),
    )["items"][0]);
    let questions = send(workspace, sender, Operation::QuestionList, &json!({})).unwrap();
    let question = &questions["items"][0]["id"];
    let artifact = id(&human(
        workspace,
        Operation::ArtifactList,
        &json!({"project": project}),
    )["items"][0]);

    for operation in Operation::ALL {
        if operation.entry().method != Method::Get {
            continue;
        }

        for mut request in views(operation, &project, &artifact, question) {
            let is_list = operation == Operation::Search || operation.entry().name == "list";

            if is_list {
                request["limit"] = 1.into();
            }

            loop {
                let reply = send(workspace, sender, operation, &request).unwrap();
                let cursor = reply["next_cursor"].clone();

                replies.push((operation, reply));

                if cursor.is_null() {
                    break;
                }

                request["after"] = cursor;
            }
        }
    }

    replies
}

/// Changes of artifacts that the agent cannot see.
fn changes_of_hidden_artifacts(names: &Names) -> Vec<(Operation, Value)> {
    let [of_task, of_project] = [
        json!({"task": "HR-1", "replaces": names.artifact}),
        json!({"project": "Dismissals"}),
    ]
    .map(|parent| new_artifact(parent, "https://hr.example"));
    let artifact = json!({"artifact": names.artifact});

    vec![
        (Operation::ArtifactAdd, of_task),
        (Operation::ArtifactArchive, artifact.clone()),
        (Operation::ArtifactRestore, artifact),
        (Operation::ArtifactAdd, of_project),
        (
            Operation::ArtifactArchive,
            json!({"artifact": names.project_artifact}),
        ),
    ]
}

/// Changes that the agent cannot see. They need no version.
fn changes_in_hidden_lanes(names: &Names) -> Vec<(Operation, Value)> {
    vec![
        (
            Operation::LaneUpdate,
            json!({"lane": "HR", "name": "People"}),
        ),
        (
            Operation::StatusUpdate,
            json!({"status": names.status_id, "name": "Call"}),
        ),
        (Operation::StatusArchive, json!({"status": names.status_id})),
        (
            Operation::LabelUpdate,
            json!({"label": names.label_id, "name": "pay"}),
        ),
        (Operation::LabelArchive, json!({"label": names.label_id})),
        (Operation::LabelCreate, json!({"lane": "HR", "name": "new"})),
        (
            Operation::CommentAdd,
            json!({"task": "HR-1", "body": "Third"}),
        ),
        (
            Operation::CommentReply,
            json!({"comment": names.comment, "body": "Yes"}),
        ),
        (
            Operation::CommentEdit,
            json!({"comment": names.comment, "body": "Ann knows it"}),
        ),
        (
            Operation::QuestionReply,
            json!({"question": names.question, "body": "No"}),
        ),
        (Operation::GrantRevoke, json!({"grant": names.grant})),
        (
            Operation::GrantGive,
            json!({"actor": "builder", "level": "read", "lane": "ENG"}),
        ),
        (
            Operation::GrantGive,
            json!({"actor": "builder", "level": "work", "whole_workspace": true}),
        ),
        (
            Operation::QuestionAsk,
            json!({"task": "HR-1", "asked_actor": "builder", "body": "Why?"}),
        ),
        (
            Operation::GrantRevoke,
            json!({"grant": names.project_grant}),
        ),
        (
            Operation::GrantGive,
            json!({"actor": "builder", "level": "read", "project": "Launch"}),
        ),
        (
            Operation::ProjectUpdate,
            json!({"project": names.project_id, "name": "Farewells"}),
        ),
        (
            Operation::ProjectSetStatus,
            json!({"project": names.project_id, "status": "active"}),
        ),
        (
            Operation::ProjectArchive,
            json!({"project": names.project_id}),
        ),
        (
            Operation::ProjectRestore,
            json!({"project": names.project_id}),
        ),
        (Operation::ProjectCreate, json!({"name": "A new secret"})),
        (Operation::TokenRevoke, json!({"token": names.token})),
        (Operation::TokenCreate, json!({"actor": "builder"})),
        (Operation::ActorDeactivate, json!({"actor": "builder"})),
        (
            Operation::TaskCreate,
            json!({"lane": "HR", "title": "Third", "description": "#ENG-1 #ENG-2",
                   "parent": "HR-1", "external_ref": "mail 1"}),
        ),
        (
            Operation::RelationAdd,
            json!({"task": "HR-3", "type": "blocks", "other": "HR-1"}),
        ),
        (
            Operation::RelationRemove,
            json!({"task": "HR-2", "type": "relates_to", "other": "HR-1"}),
        ),
        (
            Operation::TaskSetMetadata,
            json!({"task": "HR-1", "metadata": {"ci.run": 1}}),
        ),
        (Operation::TaskNext, json!({"lane": "HR"})),
        (Operation::LaneArchive, json!({"lane": "LEGAL"})),
        (Operation::LaneRestore, json!({"lane": "LEGAL"})),
        (
            Operation::LaneCreate,
            json!({"key": "BOARD", "name": "Board"}),
        ),
    ]
}

#[test]
fn changes_of_hidden_objects_change_no_list_and_no_cursor() {
    let (mut workspace, [names, _]) = with_hidden_lane();

    workspace.revoke_all_of_agent();
    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));
    workspace.give_agent(Level::Work, workspace.project_scope("Launch"));
    workspace.add_lane("LEGAL");
    // `ENG-2` has links to a hidden task, which show only its key and if it is
    // open.
    human(
        &workspace,
        Operation::TaskCreate,
        &json!({"lane": "ENG", "title": "Two", "parent": "ENG-1", "blocked_by": ["HR-1"],
                "relates_to": ["HR-1"]}),
    );

    human(
        &workspace,
        Operation::QuestionAsk,
        &json!({"task": "ENG-1", "asked_actor": "agent", "body": "7 or 30 days?"}),
    );
    for parent in [json!({"task": "ENG-1"}), json!({"project": "Launch"})] {
        let new = new_artifact(parent, "https://example.com");

        human(&workspace, Operation::ArtifactAdd, &new);
    }

    let before = everything(&workspace, &workspace.agent());

    workspace.set_time(Timestamp::from_unix_millis(NOW.unix_millis() + 60_000));

    let version = |task: &str| {
        human(&workspace, Operation::TaskShow, &json!({"task": task}))["version"].clone()
    };
    let change = |operation: Operation, request: Value| {
        let events = all_events(&workspace).len();
        let reply = human(&workspace, operation, &request);

        assert!(all_events(&workspace).len() > events, "{operation:?}");
        assert_eq!(
            everything(&workspace, &workspace.agent()),
            before,
            "{operation:?} {request}"
        );

        reply
    };

    let changes = [
        changes_of_hidden_artifacts(&names),
        changes_in_hidden_lanes(&names),
    ];

    for (operation, request) in changes.into_iter().flatten() {
        change(operation, request);
    }

    for (operation, task, values) in [
        (
            Operation::TaskUpdate,
            "HR-1",
            json!({"title": "New", "description": "#ENG-1 #ENG-2", "priority": "urgent"}),
        ),
        (
            Operation::TaskSetStatus,
            "HR-1",
            json!({"status_type": "active"}),
        ),
        (Operation::TaskMoveLane, "HR-3", json!({"lane": "LEGAL"})),
        (
            Operation::TaskSetStatus,
            "LEGAL-1",
            json!({"status_type": "done"}),
        ),
    ] {
        let mut request = values;

        request["task"] = task.into();
        request["version"] = version(task);
        change(operation, request);
    }
}

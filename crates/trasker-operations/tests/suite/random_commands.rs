//! Random commands of many workers at the same time, and the rules that need
//! facts about many tasks: `docs/design/testing.md`, "Parallel work".

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, hash_map::RandomState},
    env, fmt,
    hash::BuildHasher,
    io::{self, Write},
    panic::{self, AssertUnwindSafe},
    process,
    sync::{
        Barrier, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::Duration,
};

use proptest::{prelude::*, sample::Index};
use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use trasker_domain::{
    CommentId, Name, ProjectId,
    collaboration::{Artifact, ArtifactParent, Comment, FileHash, FileLimit},
    events::{EventType, ObjectType},
    flow::StatusType,
    work::{SavedTask, TaskKey},
};
use trasker_operations::{
    Answer, Context, OperationError, RandomIdentifiers, Sender, SystemClock,
    access::{deactivate_actor, give_grant, reactivate_actor, revoke_grant},
    artifact_store::ArtifactStore,
    collaboration::{
        ReceivedFile, accept_reply, add_artifact, add_comment, archive_artifact, ask_question,
        edit_comment, reply_to_comment, reply_to_question, restore_artifact, withdraw_question,
    },
    fields::{Fields, FromFields, ResponseTo},
    flow::{archive_lane, archive_status, restore_lane, restore_status},
    planning::{
        archive_project, create_project, restore_project, set_project_status, update_project,
    },
    store::{ArtifactSelection, CommentSelection, Reader, Store},
    work::{
        add_relation, archive_label, assign_task, create_label, create_task, move_task_lane,
        next_task, release_task, remove_relation, restore_label, set_task_metadata,
        set_task_status, take_task, update_label, update_task,
    },
};
use trasker_protocol::{Call, Operation, TaskOrKey, Upload, time_to_text};
use uuid::Uuid;

use crate::{
    common::{assert_search_is_complete, path},
    history::{Next, assert_events_explain},
    random::{Contents, LANES, PROJECTS, check, contents},
    work_next::{all_tasks, ready_in_domain, ready_in_store},
};

/// The errors that a correct tracker can give to these commands. For example, an
/// internal error is not one of them.
const REFUSALS: [&str; 26] = [
    "access_denied",
    "actor_lacks_access",
    "already_in_lane",
    "answer_accepted",
    "archived",
    "holder_changed",
    "in_use",
    "last_one",
    "loop",
    "metadata_changed",
    "name_taken",
    "not_author",
    "not_found",
    "parent_closed",
    "question_ambiguous",
    "question_closed",
    "question_of_others",
    "question_to_self",
    "relation_reversed",
    "relation_to_self",
    "sub_tasks_open",
    "task_closed",
    "task_held",
    "task_reserved",
    "token_invalid",
    "version_conflict",
];

/// A lane that has few tasks, so that a command can archive it.
const QUIET_LANE: &str = "DOCS";

const ACTORS: [&str; 2] = ["greg", "agent"];

/// The contents of the files. Two artifacts often have the same one.
const FILES: [&str; 2] = ["one", "two"];

/// The type in the filter of some commands `next`.
const REVIEW: &str = "review";

/// For the commands of one workspace, which usually need a few seconds.
const TIME_LIMIT: Duration = Duration::from_secs(120);

/// A command before the worker selects its objects.
#[derive(Clone, Debug)]
struct Command {
    operation: Operation,
    /// Its texts can contain `TASK`, `OTHER`, and the word of one more object, such
    /// as `LABEL` or `COMMENT`. The worker replaces them with the names of objects
    /// that exist when it sends the command.
    request: Value,
    task: Index,
    other: Index,
    /// Selects the object of the third word.
    object: Index,
    /// Selects something that belongs to this object: a reply to the question, or
    /// an artifact of the same work.
    part: Index,
}

fn command() -> impl Strategy<Value = Command> {
    let request = prop_oneof![
        3 => create(),
        3 => update(content()),
        6 => update(parent()),
        1 => update(prop_oneof![content(), parent()]),
        8 => new_status(),
        2 => new_lane(),
        3 => Just((Operation::TaskTake, json!({"task": "TASK"}))),
        2 => next(),
        2 => prop::option::of(Just("Later")).prop_map(|reason| {
            (Operation::TaskRelease, json!({"task": "TASK", "reason": reason}))
        }),
        2 => prop::sample::select(ACTORS.to_vec()).prop_map(|assignee| {
            (Operation::TaskAssign, json!({"task": "TASK", "assignee": assignee}))
        }),
        5 => relation(Operation::RelationAdd),
        2 => relation(Operation::RelationRemove),
        2 => metadata(),
        4 => label(),
        4 => archive(),
        5 => access(),
        4 => project(),
        7 => comment(),
        10 => question(),
        6 => artifact(),
    ];
    let index = any::<Index>;

    (request, index(), index(), index(), index()).prop_map(
        |((operation, request), task, other, object, part)| Command {
            operation,
            request,
            task,
            other,
            object,
            part,
        },
    )
}

type Request = (Operation, Value);

/// Half of the values, so that a request is often small.
fn maybe(value: impl Strategy<Value = Value>) -> impl Strategy<Value = Value> {
    prop::option::of(value).prop_map(Value::from)
}

fn one_of(values: &[&'static str]) -> impl Strategy<Value = Value> + use<> {
    prop::sample::select(values.to_vec()).prop_map(Value::from)
}

fn priority() -> impl Strategy<Value = Value> {
    one_of(&["low", "medium", "high", "urgent"])
}

fn description() -> impl Strategy<Value = Value> {
    one_of(&["See #TASK and #OTHER .", "See #OTHER .", "Nothing"])
}

fn status_type() -> impl Strategy<Value = Value> {
    prop_oneof![
        3 => one_of(&["triage", "backlog", "active", "review"]),
        5 => one_of(&["todo"]),
        1 => one_of(&["done"]),
        2 => one_of(&["canceled"]),
    ]
}

/// A lane for a task. Few tasks go to the quiet lane.
fn lane() -> impl Strategy<Value = Value> {
    prop_oneof![
        8 => one_of(&LANES),
        1 => one_of(&[QUIET_LANE]),
    ]
}

fn create() -> impl Strategy<Value = Request> {
    let external = prop::option::weighted(0.3, (one_of(&["mail 1", "mail 2"]), any::<bool>()));

    (
        lane(),
        status_type(),
        priority(),
        maybe(one_of(&["OTHER"])),
        maybe(description()),
        prop::option::of(prop::sample::select(vec!["blocks", "blocked_by"])),
        prop::option::weighted(0.2, Just("LABEL")),
        prop::option::weighted(0.2, new_link()),
        external,
    )
        .prop_map(
            |(
                lane,
                status_type,
                priority,
                parent,
                description,
                relation,
                label,
                link,
                external,
            )| {
                let mut request = json!({
                    "lane": lane,
                    "title": "New work",
                    "status_type": status_type,
                    "priority": priority,
                    "parent": parent,
                    "description": description,
                    "labels": Vec::from_iter(label),
                    "artifacts": Vec::from_iter(link),
                });

                if let Some(relation) = relation {
                    request[relation] = json!(["TASK"]);
                }

                if let Some((external_ref, is_external)) = external {
                    request["external_ref"] = external_ref;
                    request["origin"] = json!(is_external.then_some("external"));
                }

                (Operation::TaskCreate, request)
            },
        )
}

/// Changes one to three values.
fn update(change: impl Strategy<Value = (&'static str, Value)>) -> impl Strategy<Value = Request> {
    prop::collection::vec(change, 1..=3).prop_map(|changes| {
        let mut request = json!({"task": "TASK"});

        for (field, value) in changes {
            request[field] = value;
        }

        // The tracker refuses to add and remove the same label.
        if request.get("add_labels").is_some() {
            request.as_object_mut().unwrap().remove("remove_labels");
        }

        (Operation::TaskUpdate, request)
    })
}

fn content() -> impl Strategy<Value = (&'static str, Value)> {
    prop_oneof![
        one_of(&["One", "Two"]).prop_map(|title| ("title", title)),
        maybe(description()).prop_map(|text| ("description", text)),
        priority().prop_map(|priority| ("priority", priority)),
        maybe(one_of(&["2027-01-01T12:00:00Z"])).prop_map(|due_at| ("due_at", due_at)),
        maybe(one_of(&PROJECTS)).prop_map(|project| ("project", project)),
        Just(("add_labels", json!(["LABEL"]))),
        Just(("remove_labels", json!(["LABEL"]))),
    ]
}

fn parent() -> impl Strategy<Value = (&'static str, Value)> {
    prop::option::weighted(0.9, Just("OTHER")).prop_map(|parent| ("parent", json!(parent)))
}

fn new_status() -> impl Strategy<Value = Request> {
    (status_type(), any::<bool>(), prop::bool::weighted(0.2)).prop_map(
        |(status_type, cancel_sub_tasks, release)| {
            let request = json!({
                "task": "TASK",
                "status_type": status_type,
                "cancel_sub_tasks": cancel_sub_tasks,
                "release": release,
            });

            (Operation::TaskSetStatus, request)
        },
    )
}

fn new_lane() -> impl Strategy<Value = Request> {
    (lane(), maybe(status_type()), any::<bool>()).prop_map(
        |(lane, status_type, cancel_sub_tasks)| {
            let request = json!({
                "task": "TASK",
                "lane": lane,
                "status_type": status_type,
                "cancel_sub_tasks": cancel_sub_tasks,
            });

            (Operation::TaskMoveLane, request)
        },
    )
}

fn next() -> impl Strategy<Value = Request> {
    // Without a lane, an actor without grants also gets an answer.
    let requests = vec![
        json!({}),
        json!({"lane": LANES}),
        json!({"status_type": REVIEW}),
    ];

    prop::sample::select(requests).prop_map(|request| (Operation::TaskNext, request))
}

/// Most of them can make a loop.
fn relation(operation: Operation) -> impl Strategy<Value = Request> {
    let relation_type = prop_oneof![
        5 => one_of(&["blocks", "blocked_by"]),
        2 => one_of(&["duplicates", "duplicated_by", "relates_to", "spawned_from", "spawned"]),
    ];

    relation_type.prop_map(move |relation_type| {
        let request = json!({"task": "TASK", "type": relation_type, "other": "OTHER"});

        (operation, request)
    })
}

fn metadata() -> impl Strategy<Value = Request> {
    let values = || {
        let key = prop::sample::select(vec!["test.run", "test.branch"]).prop_map(str::to_owned);
        let value = prop::sample::select(vec![json!("one"), json!(2), json!(true), json!(null)]);

        prop::collection::btree_map(key, value, 1..=2)
    };

    (values(), prop::option::weighted(0.5, values())).prop_map(|(metadata, expected)| {
        let expected = expected.unwrap_or_default();
        let request = json!({"task": "TASK", "metadata": metadata, "expected": expected});

        (Operation::TaskSetMetadata, request)
    })
}

fn label() -> impl Strategy<Value = Request> {
    let name = || one_of(&["red", "blue", "green"]);
    let lane = maybe(one_of(&LANES));

    prop_oneof![
        3 => (name(), lane).prop_map(|(name, lane)| {
            (Operation::LabelCreate, json!({"name": name, "lane": lane}))
        }),
        1 => (name(), maybe(one_of(&["#ff0000"]))).prop_map(|(name, color)| {
            let request = json!({"label": "LABEL", "name": name, "color": color});

            (Operation::LabelUpdate, request)
        }),
        2 => Just((Operation::LabelArchive, json!({"label": "LABEL"}))),
        2 => Just((Operation::LabelRestore, json!({"label": "LABEL"}))),
    ]
}

/// Archives and restores a status or a lane.
fn archive() -> impl Strategy<Value = Request> {
    prop_oneof![
        2 => Just((Operation::StatusArchive, json!({"status": "STATUS"}))),
        1 => Just((Operation::StatusRestore, json!({"status": "STATUS"}))),
        1 => Just((Operation::LaneArchive, json!({"lane": QUIET_LANE}))),
        1 => Just((Operation::LaneArchive, json!({"lane": "LANE"}))),
        1 => Just((Operation::LaneRestore, json!({"lane": "LANE"}))),
    ]
}

/// Changes what an actor can do. Each of the two actors can lose its access, also
/// the first admin.
fn access() -> impl Strategy<Value = Request> {
    let actor = || one_of(&ACTORS);
    let level = one_of(&["submit", "read", "comment", "work", "admin"]);

    prop_oneof![
        3 => (actor(), level, lane()).prop_map(|(actor, level, lane)| {
            (Operation::GrantGive, json!({"actor": actor, "level": level, "lane": lane}))
        }),
        3 => (actor(), one_of(&["work", "admin"])).prop_map(|(actor, level)| {
            let request = json!({"actor": actor, "level": level, "whole_workspace": true});

            (Operation::GrantGive, request)
        }),
        4 => Just((Operation::GrantRevoke, json!({"grant": "GRANT"}))),
        2 => actor().prop_map(|actor| (Operation::ActorDeactivate, json!({"actor": actor}))),
        3 => actor().prop_map(|actor| (Operation::ActorReactivate, json!({"actor": actor}))),
    ]
}

/// The names of the projects of each workspace, and a new one.
fn project_name() -> impl Strategy<Value = Value> {
    one_of(&[PROJECTS[0], PROJECTS[1], "Third"])
}

fn project() -> impl Strategy<Value = Request> {
    let of_project = |operation| Just((operation, json!({"project": "PROJECT"})));

    prop_oneof![
        1 => project_name().prop_map(|name| (Operation::ProjectCreate, json!({"name": name}))),
        2 => (project_name(), maybe(one_of(&["One", "Two"]))).prop_map(|(name, description)| {
            let request = json!({"project": "PROJECT", "name": name, "description": description});

            (Operation::ProjectUpdate, request)
        }),
        2 => one_of(&["planned", "active", "done", "canceled"]).prop_map(|status| {
            (Operation::ProjectSetStatus, json!({"project": "PROJECT", "status": status}))
        }),
        2 => of_project(Operation::ProjectArchive),
        3 => of_project(Operation::ProjectRestore),
    ]
}

fn body() -> impl Strategy<Value = Value> {
    one_of(&[
        "See #TASK and #OTHER .",
        "Ask @agent about #OTHER .",
        "Ask @greg and @agent .",
        "Ask @nobody .",
        "Nothing",
    ])
}

fn external() -> impl Strategy<Value = Value> {
    prop::option::weighted(0.2, Just("external")).prop_map(Value::from)
}

fn comment() -> impl Strategy<Value = Request> {
    prop_oneof![
        3 => (body(), external()).prop_map(|(body, origin)| {
            (Operation::CommentAdd, json!({"task": "TASK", "body": body, "origin": origin}))
        }),
        2 => (body(), external()).prop_map(|(body, origin)| {
            let request = json!({"comment": "COMMENT", "body": body, "origin": origin});

            (Operation::CommentReply, request)
        }),
        3 => body().prop_map(|body| {
            (Operation::CommentEdit, json!({"comment": "COMMENT", "body": body}))
        }),
    ]
}

fn question() -> impl Strategy<Value = Request> {
    let link = prop::option::weighted(0.2, new_link());
    let asked = (one_of(&ACTORS), body(), external(), link);
    // A task names its only open question.
    let question = prop_oneof![4 => one_of(&["QUESTION"]), 1 => one_of(&["TASK"])];
    let replied = (question, body(), any::<bool>(), any::<bool>());

    prop_oneof![
        5 => asked.prop_map(|(asked_actor, body, origin, link)| {
            let request = json!({
                "task": "TASK",
                "asked_actor": asked_actor,
                "body": body,
                "origin": origin,
                "artifacts": Vec::from_iter(link),
            });

            (Operation::QuestionAsk, request)
        }),
        4 => replied.prop_map(|(question, body, accept, replace)| {
            let request = json!({
                "question": question,
                "body": body,
                "accept": accept,
                "replace": accept && replace,
            });

            (Operation::QuestionReply, request)
        }),
        2 => any::<bool>().prop_map(|replace| {
            let request = json!({"question": "QUESTION", "reply": "PART", "replace": replace});

            (Operation::QuestionAccept, request)
        }),
        2 => Just((Operation::QuestionWithdraw, json!({"question": "QUESTION"}))),
    ]
}

/// A link that comes with its task or its question.
fn new_link() -> impl Strategy<Value = Value> {
    one_of(&["input", "output"])
        .prop_map(|usage| json!({"title": "A page", "usage": usage, "uri": "https://page.example"}))
}

fn artifact() -> impl Strategy<Value = Request> {
    let parent = prop_oneof![
        2 => Just(("task", "TASK")),
        1 => Just(("comment", "COMMENT")),
        1 => Just(("project", "PROJECT")),
    ];
    let contents = prop::option::of(prop::sample::select(FILES.to_vec()));
    let replaces = prop::option::weighted(0.4, Just("PART"));

    prop_oneof![
        4 => (parent, new_link(), contents, replaces).prop_map(
            |((parent, name), mut request, contents, replaces)| {
                if let Some(contents) = contents {
                    request["uri"] = Value::Null;
                    // The worker sends the file, and puts its identifier here.
                    request["upload"] = contents.into();
                    request["file_name"] = "report.txt".into();
                    request["media_type"] = "text/plain".into();
                }

                request[parent] = name.into();
                request["replaces"] = json!(replaces);

                (Operation::ArtifactAdd, request)
            },
        ),
        2 => Just((Operation::ArtifactArchive, json!({"artifact": "ARTIFACT"}))),
        2 => Just((Operation::ArtifactRestore, json!({"artifact": "ARTIFACT"}))),
    ]
}

/// What the workers of one workspace share.
struct Work<'a> {
    store: &'a dyn Store,
    artifacts: &'a dyn ArtifactStore,
    /// The tasks that exist. A worker can use the tasks of the others.
    tasks: Mutex<Vec<String>>,
    sent: Mutex<Vec<Sent>>,
    /// All workers stop after a loop of parents, because some queries of
    /// sub-tasks never end then.
    has_loop: AtomicBool,
}

/// A command that a worker sent.
struct Sent {
    /// Its `request_id`, which its events have too.
    id: Name,
    operation: Operation,
    request: Value,
    /// The code of its error.
    refusal: Option<String>,
}

impl fmt::Display for Sent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            id,
            operation,
            request,
            refusal,
        } = self;
        let outcome = refusal.as_deref().unwrap_or("done");

        write!(formatter, "{id} {operation:?} {request}: {outcome}")
    }
}

/// The word for the object of a command, and the name that takes its place. A
/// command that restores something finds an archived object, if there is one.
fn select_object(reader: &dyn Reader, command: &Command) -> (&'static str, String) {
    let lanes = || reader.lanes().unwrap().into_iter();
    // Each name comes with the answer to "is it archived?".
    let (word, objects): (_, Vec<(String, bool)>) = match command.operation {
        Operation::LaneArchive | Operation::LaneRestore => {
            let lanes = lanes().map(|lane| (lane.key().to_string(), lane.is_archived()));

            ("LANE", lanes.collect())
        }
        Operation::StatusArchive | Operation::StatusRestore => {
            let statuses = lanes()
                .flat_map(|lane| reader.lane_statuses(lane.id()).unwrap())
                .map(|status| (status.id().to_string(), status.is_archived()));

            ("STATUS", statuses.collect())
        }
        Operation::GrantRevoke => {
            let grants = reader.all_grants().unwrap().into_iter();

            (
                "GRANT",
                grants
                    .map(|listed| (listed.grant.id().to_string(), false))
                    .collect(),
            )
        }
        Operation::ProjectUpdate
        | Operation::ProjectSetStatus
        | Operation::ProjectArchive
        | Operation::ProjectRestore => ("PROJECT", projects(reader)),
        Operation::ArtifactAdd if command.request["project"] != Value::Null => {
            ("PROJECT", projects(reader))
        }
        Operation::ArtifactAdd | Operation::CommentReply | Operation::CommentEdit => {
            ("COMMENT", comments(reader, |_| true))
        }
        Operation::QuestionReply | Operation::QuestionAccept | Operation::QuestionWithdraw => (
            "QUESTION",
            comments(reader, |comment| comment.question().is_some()),
        ),
        Operation::ArtifactArchive | Operation::ArtifactRestore => {
            let tasks = all_tasks(reader).into_iter().map(|task| task.id());
            let projects = reader.projects().unwrap().into_iter();
            let artifacts = tasks
                .map(ArtifactParent::Task)
                .chain(projects.map(|project| ArtifactParent::Project(project.id())))
                .flat_map(|parent| artifacts(reader, parent))
                .map(|artifact| (artifact.id().to_string(), artifact.is_archived()));

            ("ARTIFACT", artifacts.collect())
        }
        _ => {
            let labels = reader.labels().unwrap().into_iter();

            (
                "LABEL",
                labels
                    .map(|label| (label.id().to_string(), label.is_archived()))
                    .collect(),
            )
        }
    };
    let restores = [
        Operation::ArtifactRestore,
        Operation::LabelRestore,
        Operation::LaneRestore,
        Operation::ProjectRestore,
        Operation::StatusRestore,
    ];
    let only_archived = restores.contains(&command.operation)
        && objects.iter().any(|(_, is_archived)| *is_archived);
    let names: Vec<_> = objects
        .into_iter()
        .filter(|(_, is_archived)| *is_archived || !only_archived)
        .map(|(name, _)| name)
        .collect();

    (word, select(command.object, &names))
}

/// Without an object, the identifier of nothing.
fn select(index: Index, names: &[String]) -> String {
    if names.is_empty() {
        return Uuid::nil().to_string();
    }

    index.get(names).clone()
}

fn projects(reader: &dyn Reader) -> Vec<(String, bool)> {
    let projects = reader.projects().unwrap().into_iter();

    projects
        .map(|project| (project.id().to_string(), project.is_archived()))
        .collect()
}

fn comments(reader: &dyn Reader, is_in: fn(&Comment) -> bool) -> Vec<(String, bool)> {
    all_tasks(reader)
        .iter()
        .flat_map(|task| {
            let of_task = CommentSelection {
                task: task.id(),
                after: None,
                limit: u32::MAX,
            };

            reader.comments(&of_task).unwrap()
        })
        .filter(|listed| is_in(&listed.comment))
        .map(|listed| (listed.comment.id().to_string(), false))
        .collect()
}

fn artifacts(reader: &dyn Reader, parent: ArtifactParent) -> Vec<Artifact> {
    let selection = ArtifactSelection {
        parent,
        with_archived: true,
        after: None,
        limit: u32::MAX,
    };
    let listed = reader.artifacts(&selection).unwrap().into_iter();

    listed.map(|listed| listed.artifact).collect()
}

/// The replies to the question of a request, or the artifacts of the same work as
/// the new one. `request` has the names of real objects.
fn select_part(reader: &dyn Reader, command: &Command, request: &Value) -> String {
    let id = |field: &str| Uuid::try_parse(request[field].as_str()?).ok();
    let task = |key: &Value| {
        let key = TaskKey::parse(key.as_str().unwrap()).unwrap();

        reader.task_by_key(&key).unwrap().unwrap().task.id()
    };

    if let Some(question) = id("question") {
        let replies = reader.replies(CommentId::new(question)).unwrap();
        let replies = replies.iter().map(|reply| reply.comment.id().to_string());

        return select(command.part, &replies.collect::<Vec<_>>());
    }

    let parent = if let Some(project) = id("project") {
        Some(ArtifactParent::Project(ProjectId::new(project)))
    } else if let Some(comment) = id("comment") {
        let comment = reader.comment(CommentId::new(comment)).unwrap();

        comment.map(|listed| ArtifactParent::Task(listed.comment.task()))
    } else {
        Some(ArtifactParent::Task(task(&request["task"])))
    };
    let artifacts = parent.into_iter().flat_map(|of| artifacts(reader, of));
    let artifacts = artifacts.map(|artifact| artifact.id().to_string());

    select(command.part, &artifacts.collect::<Vec<_>>())
}

impl Work<'_> {
    fn context(&self) -> Context<'_> {
        Context {
            store: self.store,
            clock: &SystemClock,
            ids: &RandomIdentifiers,
            artifacts: self.artifacts,
        }
    }

    /// Puts the names of real objects into a request, and the facts that a
    /// careful client reads immediately before it. They come from the store,
    /// because each actor can lose its access.
    fn complete(&self, command: &Command, id: &Name) -> Value {
        let (task, other) = {
            let tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);

            (
                command.task.get(&tasks).clone(),
                command.other.get(&tasks).clone(),
            )
        };
        let reader = self.store.reader().unwrap();
        let (place, object) = select_object(&*reader, command);
        let text = command
            .request
            .to_string()
            .replace("TASK", &task)
            .replace("OTHER", &other)
            .replace(place, &object);
        let mut request: Value = serde_json::from_str(&text).unwrap();

        for field in ["reply", "replaces"] {
            if request[field] == "PART" {
                request[field] = select_part(&*reader, command, &request).into();
            }
        }

        let has_version = [
            Operation::TaskUpdate,
            Operation::TaskSetStatus,
            Operation::TaskMoveLane,
        ];
        let has_holder = [Operation::TaskRelease, Operation::TaskAssign];
        let SavedTask {
            task: saved,
            version,
        } = reader
            .task_by_key(&TaskKey::parse(&task).unwrap())
            .unwrap()
            .unwrap();

        if has_version.contains(&command.operation) {
            request["version"] = version.get().into();
        }

        if has_holder.contains(&command.operation) || request["release"] == true {
            let assignment = saved.assignment();
            let hold = assignment.and_then(|assignment| assignment.hold.as_ref());
            let assignee = assignment
                .map(|assignment| reader.actor(assignment.assignee).unwrap().unwrap())
                .map(|actor| actor.handle().to_string());

            request["expected_assignee"] = json!(assignee);
            request["expected_assignee_session"] =
                json!(hold.and_then(|hold| hold.session.as_ref().map(Name::as_str)));
            request["expected_taken_at"] = json!(hold.and_then(|hold| time_to_text(hold.taken_at)));
        }

        request["request_id"] = id.as_str().into();

        request
    }

    fn send_all(&self, sender: &Sender, worker: usize, commands: &[Command]) {
        for (place, command) in commands.iter().enumerate() {
            if self.has_loop.load(Ordering::Relaxed) {
                return;
            }

            let id = Name::new(format!("{worker}-{place}")).unwrap();
            let sent = self.send(sender, command, id);

            self.sent
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(sent);
        }
    }

    fn send(&self, sender: &Sender, command: &Command, id: Name) -> Sent {
        let mut request = self.complete(command, &id);

        if let Some(contents) = request["upload"].as_str().map(str::to_owned) {
            match self.upload(sender, &contents) {
                Ok(upload) => {
                    request["upload"] = json!(upload.id);
                    request["content_hash"] = upload.content_hash.into();
                }
                Err(error) => {
                    return Sent {
                        id,
                        operation: command.operation,
                        request,
                        refusal: Some(error.body().code),
                    };
                }
            }
        }

        let result = match command.operation {
            Operation::TaskCreate => self.create(sender, &request),
            Operation::TaskUpdate => self.update(sender, &request),
            Operation::TaskSetStatus => self.run(sender, set_task_status, &request).map(drop),
            Operation::TaskMoveLane => self.run(sender, move_task_lane, &request).map(drop),
            Operation::TaskTake => self.run(sender, take_task, &request).map(drop),
            Operation::TaskNext => self.run(sender, next_task, &request).map(drop),
            Operation::TaskRelease => self.run(sender, release_task, &request).map(drop),
            Operation::TaskAssign => self.run(sender, assign_task, &request).map(drop),
            Operation::RelationAdd => self.run(sender, add_relation, &request).map(drop),
            Operation::RelationRemove => self.run(sender, remove_relation, &request).map(drop),
            Operation::TaskSetMetadata => self.run(sender, set_task_metadata, &request).map(drop),
            Operation::LabelCreate => self.run(sender, create_label, &request).map(drop),
            Operation::LabelUpdate => self.run(sender, update_label, &request).map(drop),
            Operation::LabelArchive => self.run(sender, archive_label, &request).map(drop),
            Operation::LabelRestore => self.run(sender, restore_label, &request).map(drop),
            Operation::StatusArchive => self.run(sender, archive_status, &request).map(drop),
            Operation::StatusRestore => self.run(sender, restore_status, &request).map(drop),
            Operation::LaneArchive => self.run(sender, archive_lane, &request).map(drop),
            Operation::LaneRestore => self.run(sender, restore_lane, &request).map(drop),
            Operation::GrantGive => self.run(sender, give_grant, &request).map(drop),
            Operation::GrantRevoke => self.run(sender, revoke_grant, &request).map(drop),
            Operation::ActorDeactivate => self.run(sender, deactivate_actor, &request).map(drop),
            Operation::ActorReactivate => self.run(sender, reactivate_actor, &request).map(drop),
            Operation::ProjectCreate => self.run(sender, create_project, &request).map(drop),
            Operation::ProjectUpdate => self.run(sender, update_project, &request).map(drop),
            Operation::ProjectSetStatus => self.run(sender, set_project_status, &request).map(drop),
            Operation::ProjectArchive => self.run(sender, archive_project, &request).map(drop),
            Operation::ProjectRestore => self.run(sender, restore_project, &request).map(drop),
            Operation::CommentAdd => self.run(sender, add_comment, &request).map(drop),
            Operation::CommentReply => self.run(sender, reply_to_comment, &request).map(drop),
            Operation::CommentEdit => self.run(sender, edit_comment, &request).map(drop),
            Operation::QuestionAsk => self.run(sender, ask_question, &request).map(drop),
            Operation::QuestionReply => self.run(sender, reply_to_question, &request).map(drop),
            Operation::QuestionAccept => self.run(sender, accept_reply, &request).map(drop),
            Operation::QuestionWithdraw => self.run(sender, withdraw_question, &request).map(drop),
            Operation::ArtifactAdd => self.run(sender, add_artifact, &request).map(drop),
            Operation::ArtifactArchive => self.run(sender, archive_artifact, &request).map(drop),
            Operation::ArtifactRestore => self.run(sender, restore_artifact, &request).map(drop),
            other => unreachable!("no random command is {other:?}"),
        };

        Sent {
            id,
            operation: command.operation,
            request,
            refusal: result.err(),
        }
    }

    fn upload(&self, sender: &Sender, contents: &str) -> Result<Upload, OperationError> {
        let limit = FileLimit::new(100);
        let mut file = ReceivedFile::start(self.context(), sender, limit, None)?;

        file.write(contents.as_bytes())?;

        file.finish()
    }

    fn create(&self, sender: &Sender, request: &Value) -> Result<(), String> {
        let key = match self.run(sender, create_task, request)? {
            TaskOrKey::Task(task) => task.key,
            TaskOrKey::Key { key } => key,
        };
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);

        // The second `create` with one `external_ref` gives the first task.
        if !tasks.contains(&key) {
            tasks.push(key);
        }

        Ok(())
    }

    fn update(&self, sender: &Sender, request: &Value) -> Result<(), String> {
        self.run(sender, update_task, request)?;

        let reader = self.store.reader().unwrap();
        let task = TaskKey::parse(request["task"].as_str().unwrap()).unwrap();
        let task = reader.task_by_key(&task).unwrap().unwrap().task.id();
        let above = reader.parents_above(task).unwrap();

        if above.iter().any(|(_, parent)| *parent == task) {
            self.has_loop.store(true, Ordering::Relaxed);
        }

        Ok(())
    }

    /// Sends the JSON of a command, as the server receives it, and gives the
    /// code of its error.
    fn run<Q: FromFields>(
        &self,
        sender: &Sender,
        steps: fn(Context<'_>, &Sender, Q) -> Answer<ResponseTo<Q>>,
        request: &Value,
    ) -> Result<ResponseTo<Q>, String> {
        let mut fields = Fields::new(request.as_object().unwrap().clone());
        let sent = Sender::of_command(sender.token, Q::Call::OPERATION, &mut fields);
        let sender = Sender {
            session: sender.session.clone(),
            ..sent
        };

        steps(self.context(), &sender, fields.read().unwrap())
            .result
            .map_err(|error| error.body().code)
    }
}

/// Runs random commands, and counts them.
struct Trial {
    seed: u64,
    /// The number of commands of each operation with each outcome.
    commands: RefCell<BTreeMap<(String, String), u32>>,
    events: RefCell<BTreeSet<EventType>>,
}

impl Trial {
    fn new(seed: u64) -> Self {
        Self {
            seed,
            commands: RefCell::default(),
            events: RefCell::default(),
        }
    }

    /// Makes this number of workspaces, each with its own workers.
    fn run(&self, workspaces: u32, workers: usize, commands: usize) {
        let commands = prop::collection::vec(command(), commands);
        let workers = prop::collection::vec(commands, workers..=workers);

        check(
            self.seed,
            workspaces,
            &(contents(4..=10), workers),
            |(contents, workers)| self.assert_no_rule_breaks(&contents, &workers),
        );
    }

    /// Runs the commands of each worker in its own thread, and then checks all
    /// rules.
    fn assert_no_rule_breaks(&self, contents: &Contents, workers: &[Vec<Command>]) {
        let workspace = contents.make();

        workspace.add_lane(QUIET_LANE);

        let senders = [workspace.human(), workspace.agent()];
        let store = &workspace.test.store;
        let tasks = all_tasks(&*store.reader().unwrap());
        let work = Work {
            store,
            artifacts: &workspace.test.artifacts,
            tasks: Mutex::new(tasks.iter().map(|task| task.key().to_string()).collect()),
            sent: Mutex::default(),
            has_loop: AtomicBool::new(false),
        };

        self.run_workers(&work, &senders, workers);

        let sent = work.sent.into_inner().unwrap();
        let rules = panic::catch_unwind(AssertUnwindSafe(|| {
            let events = assert_rules(store, &sent);

            assert_search_is_complete(&Connection::open(path(&workspace.test.directory)).unwrap());
            assert_files_exist(&workspace.test.artifacts, &*store.reader().unwrap());

            for sender in &senders {
                assert_eq!(
                    ready_in_store(&workspace, sender),
                    ready_in_domain(&workspace, sender)
                );
            }

            events
        }));
        let broken = rules.as_ref().err().map(|panic| {
            let text = panic.downcast_ref::<String>().map(String::as_str);

            text.or_else(|| panic.downcast_ref::<&str>().copied())
                .unwrap_or("a panic without a text")
        });

        assert!(
            broken.is_none(),
            "{}\n{}",
            broken.unwrap_or_default(),
            list(&sent)
        );
        self.events.borrow_mut().extend(rules.unwrap_or_default());

        for Sent {
            operation, refusal, ..
        } in sent
        {
            let outcome = refusal.unwrap_or_else(|| "done".to_owned());
            let command = (format!("{operation:?}"), outcome);

            *self.commands.borrow_mut().entry(command).or_default() += 1;
        }
    }

    /// If a rule breaks, a query can run forever, and nothing can stop its
    /// thread. The program then ends, so that the commands still appear.
    fn run_workers(&self, work: &Work<'_>, senders: &[Sender; 2], workers: &[Vec<Command>]) {
        let start = Barrier::new(workers.len());
        let (finished, all_finished) = mpsc::channel::<()>();

        thread::scope(|scope| {
            for (number, commands) in workers.iter().enumerate() {
                // The two actors have two sessions each, so many workers also
                // share a session.
                let sender = Sender {
                    session: Some(Name::new(format!("session {}", number % 4)).unwrap()),
                    ..senders[number % 2].clone()
                };
                let start = &start;
                let finished = finished.clone();

                scope.spawn(move || {
                    // It goes at the end of the thread, also after a panic.
                    let _finished = finished;

                    start.wait();
                    work.send_all(&sender, number, commands);
                });
            }

            drop(finished);

            if all_finished.recv_timeout(TIME_LIMIT) == Err(RecvTimeoutError::Timeout) {
                show(&format!(
                    "seed {}: the commands did not end after {TIME_LIMIT:?}\n{}",
                    self.seed,
                    list(&work.sent.lock().unwrap_or_else(PoisonError::into_inner))
                ));
                process::abort();
            }
        });
    }
}

/// Writes to the terminal, also if the test passes or the program ends early.
pub(crate) fn show(text: &str) {
    io::stderr()
        .write_all(format!("{text}\n").as_bytes())
        .unwrap();
}

/// The text of all commands, in the order of their replies.
fn list(sent: &[Sent]) -> String {
    let lines: Vec<_> = sent.iter().map(ToString::to_string).collect();

    format!(
        "The commands, as worker-place, in the order of their replies:\n{}",
        lines.join("\n")
    )
}

/// Reads the file of each artifact, and compares it with its hash.
fn assert_files_exist(store: &dyn ArtifactStore, reader: &dyn Reader) {
    let tasks = all_tasks(reader);
    let parents = tasks.iter().map(|task| ArtifactParent::Task(task.id()));
    let projects = reader.projects().unwrap().into_iter();

    for artifact in parents
        .chain(projects.map(|project| ArtifactParent::Project(project.id())))
        .flat_map(|parent| artifacts(reader, parent))
    {
        if let Some(file) = artifact.file() {
            let contents = io::read_to_string(store.read(file.hash).unwrap()).unwrap();

            assert_eq!(FileHash::new(Sha256::digest(&contents).into()), file.hash);
        }
    }
}

/// Gives the types of all events.
fn assert_rules(store: &dyn Store, sent: &[Sent]) -> BTreeSet<EventType> {
    let nexts = sent
        .iter()
        .filter(|sent| sent.operation == Operation::TaskNext)
        .map(|sent| {
            let status_type = if sent.request["status_type"] == REVIEW {
                StatusType::Review
            } else {
                StatusType::Todo
            };

            let lanes = sent.request["lane"].as_array().into_iter().flatten();
            let lanes = lanes.map(|lane| lane.as_str().unwrap().to_owned());

            (
                sent.id.to_string(),
                Next {
                    status_type,
                    lanes: lanes.collect(),
                },
            )
        })
        .collect();
    let events = assert_events_explain(store, &nexts);
    let with_events: BTreeSet<_> = events
        .iter()
        .filter_map(|event| event.cause.request_id.as_ref())
        .map(Name::as_str)
        .collect();

    for sent in sent {
        if let Some(code) = &sent.refusal {
            assert!(REFUSALS.contains(&code.as_str()), "{sent}");
            assert!(!with_events.contains(sent.id.as_str()), "{sent} has events");
        }
    }

    events.iter().map(|event| event.data.event_type()).collect()
}

/// One worker has the same result each time, so a failure here gives a small
/// example that repeats.
#[test]
fn random_commands_of_one_worker_break_no_rule_and_cause_each_event() {
    let trial = Trial::new(64);

    trial.run(6, 1, 150);

    let objects = [
        ObjectType::Task,
        ObjectType::Relation,
        ObjectType::Label,
        ObjectType::Grant,
        ObjectType::Project,
        ObjectType::Comment,
        ObjectType::Question,
        ObjectType::Artifact,
    ];
    let others = [
        EventType::ActorDeactivated,
        EventType::ActorReactivated,
        EventType::LaneArchived,
        EventType::LaneRestored,
        EventType::StatusArchived,
        EventType::StatusRestored,
    ];
    let events = trial.events.borrow();
    let missing: Vec<_> = EventType::ALL
        .iter()
        .filter(|event| objects.contains(&event.object()) || others.contains(event))
        .filter(|event| !events.contains(event))
        .collect();

    assert!(missing.is_empty(), "no command caused {missing:?}");
}

#[test]
fn random_commands_of_many_workers_break_no_rule() {
    Trial::new(44).run(2, 8, 60);
}

/// The long form for `make check-slow`. Each run has a new seed. To repeat one,
/// give its seed in the variable `RANDOM_SEED`.
#[test]
#[ignore = "slow: thousands of random commands with a new seed"]
fn many_random_commands_with_a_new_seed_break_no_rule() {
    let seed = env::var("RANDOM_SEED").map_or_else(
        |_| RandomState::new().hash_one(()),
        |seed| seed.parse().unwrap(),
    );
    let trial = Trial::new(seed);

    show(&format!("seed {seed}"));

    for (workspaces, workers, commands) in [(60, 1, 300), (25, 8, 150), (15, 32, 30)] {
        trial.run(workspaces, workers, commands);
    }

    let commands = trial.commands.borrow();

    show(&format!("{} commands", commands.values().sum::<u32>()));

    for ((operation, outcome), count) in &*commands {
        show(&format!("{count:>6} {operation} {outcome}"));
    }
}

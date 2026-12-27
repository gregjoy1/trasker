use std::fmt;

use serde_json::{Value, json};
use thiserror::Error;
use trasker_domain::{
    ActorId, CommentId, LaneId, Name, ProjectId, TaskId,
    access::{Actor, AdminEnd, Handle, HandleTaken, LastAdmin, Level, Scope, TokenInvalid},
    collaboration::{FileTooLarge, QuestionClosed},
    events::RequestIdReused,
    flow::{ArchiveStatusError, LaneArchived, LaneInUse, LaneKey, LaneKeyTaken, StatusNameTaken},
    planning::{ProjectArchived, ProjectNameTaken},
    work::{LabelNameTaken, Metadata, MetadataFull, MetadataKey, TaskKey},
};
use trasker_protocol::{self as protocol, Choice, ErrorBody, ErrorClass};

use crate::{
    access::SecretError,
    collaboration::AmbiguousQuestions,
    fields::Mistakes,
    flow::reply_type,
    store::{Reader, StoreError},
    work::{ChangedMetadata, ChangedTask, OpenWork, TaskHolder},
};

/// The reason that an operation did not succeed.
///
/// All operations share this type, so each error has its class and code in one
/// place. `docs/design/errors.md` gives them.
#[derive(Debug, Error)]
pub enum OperationError {
    /// The request has a wrong format.
    #[error("The request is wrong: {0}. Correct it.")]
    Format(Mistakes),
    /// The token does not prove an actor.
    #[error("The token is not accepted: {0}. Stop, and tell a human.")]
    TokenInvalid(#[from] TokenInvalid),
    /// The object does not exist, or the caller cannot read it. The two cases
    /// give the same error, because a difference shows that the object exists.
    #[error("The {object} {name} does not exist, or you cannot read it. Check the name.")]
    NotFound {
        /// The type of the object.
        object: &'static str,
        /// The name in the request.
        name: String,
    },
    /// The caller sees the object, but cannot do this to it.
    #[error(
        "This command needs the level {} on {}. Stop, and ask an admin.",
        level_name(*level), scope
    )]
    AccessDenied {
        /// The level that the operation needs.
        level: Level,
        /// The scope in which the caller needs it.
        scope: DeniedScope,
    },
    /// The handle belongs to an actor.
    #[error(
        "The handle {} is not available, and no handle is used again. Select a different one.",
        .0.0
    )]
    HandleTaken(#[from] HandleTaken),
    /// The computer cannot make a secret.
    #[error(transparent)]
    Secret(#[from] SecretError),
    /// The key belongs to a lane.
    #[error("The key {} is not available, and no key is used again. Select a different one.", .0.0)]
    LaneKeyTaken(#[from] LaneKeyTaken),
    /// The workspace would have no active admin that has a usable token.
    #[error("{}", last_admin_message(.0.0))]
    LastAdmin(#[from] LastAdmin),
    /// The name belongs to a label. A lane and the workspace share their names.
    #[error(
        "The label name {} is not available, because each name must mean one label for a task. \
         Select a different one.",
        .0.0
    )]
    LabelNameTaken(#[from] LabelNameTaken),
    /// The name belongs to a project. The caller perhaps cannot read it.
    #[error(
        "The project name {} is not available. An archived project and a project that you cannot \
         read also keep their names. Select a different one.",
        .0.0
    )]
    ProjectNameTaken(#[from] ProjectNameTaken),
    /// The name belongs to a status of the lane.
    #[error(
        "The status name {} is not available, because each name must mean one status of the lane. \
         An archived status keeps its name. Select a different one.",
        .0.0
    )]
    StatusNameTaken(#[from] StatusNameTaken),
    /// The lane needs the status, or tasks are still there.
    #[error("{}", archive_refused(.0))]
    StatusNotArchived(#[from] ArchiveStatusError),
    /// New data cannot use an archived object.
    #[error("The {object} {name} is archived. Restore it, or use a different one.")]
    Archived {
        /// The type of the object.
        object: &'static str,
        /// Its name.
        name: String,
    },
    /// An archived lane and its contents are read-only.
    #[error("The lane {} is archived, so it is read-only. Restore it, or use a different one.", .0.0)]
    LaneArchived(#[from] LaneArchived),
    /// The lane has work that no one could complete after an archive.
    #[error(
        "The lane {} has open tasks ({}), so it cannot be archived. Close the tasks, or move them \
         to a different lane first.",
        .0.lane, .0.open_tasks
    )]
    LaneInUse(#[from] LaneInUse),
    /// The caller read an old version of the task.
    #[error("{0}")]
    VersionConflict(Box<ChangedTask>),
    /// Both sides of a relation are the same task.
    #[error("{0} cannot have a relation to itself. Select a different task.")]
    RelationToSelf(TaskKey),
    /// The two tasks have the relation in the other direction.
    #[error(
        "{task} and {other} have a relation of this type in the other direction, and a pair has \
         only one of each type. Remove it first, if it is wrong."
    )]
    RelationReversed {
        /// The task in the request.
        task: TaskKey,
        /// The other task.
        other: TaskKey,
    },
    /// The link would make work wait for itself. It names only the tasks that
    /// the caller can read.
    #[error(
        "This link would make a loop: {}. The loop can also contain tasks that you cannot read. \
         Remove one of its links first.",
        key_list(.0)
    )]
    Loop(Vec<(TaskId, TaskKey)>),
    /// A worker holds the task.
    #[error("{0}. To get other work, use: trasker task next")]
    TaskHeld(Box<TaskHolder>),
    /// The task is assigned to a different actor.
    #[error("{0}. Only this actor can take it. To get other work, use: trasker task next")]
    TaskReserved(Box<TaskHolder>),
    /// The caller expected a different holder.
    #[error(
        "The holder is not the one that you expected. Now {0}. Read the task again before you \
         decide: trasker task show {key}",
        key = .0.key()
    )]
    HolderChanged(Box<TaskHolder>),
    /// The work on the task ended.
    #[error(
        "{0} is closed, so it cannot have an assignee. To get other work, use: trasker task next"
    )]
    TaskClosed(TaskKey),
    /// The new assignee cannot do the task, or the asked actor cannot reply.
    #[error(
        "The actor {handle} is deactivated, or does not have the level {} on the lane \
         {lane}. Select a different actor.",
        level_name(*level)
    )]
    ActorLacksAccess {
        /// The permanent identifier of the actor.
        actor: ActorId,
        /// The visible name of the actor.
        handle: Handle,
        /// The lane of the task.
        lane: LaneKey,
        /// The level that the actor needs there.
        level: Level,
    },
    /// The asked actor is the caller.
    #[error("You cannot ask yourself a question. Ask a different actor.")]
    QuestionToSelf,
    /// The key of a task names no question, or more than one.
    #[error("{0}")]
    QuestionAmbiguous(Box<AmbiguousQuestions>),
    /// Only the two sides of a question select its answer.
    #[error(
        "Only the asker and the asked actor can accept a reply to the question {0}, so nothing \
         changed. Add a reply without --accept: trasker question reply {0} <text>"
    )]
    QuestionOfOthers(CommentId),
    /// The question has an answer already, or it is withdrawn.
    #[error("{}", closed_message(.0))]
    QuestionClosed(#[from] QuestionClosed),
    /// The comment is the answer, so its text stays.
    #[error(
        "The comment {answer} is the accepted answer of the question {question}, so nothing \
         changed. Reply again. The asker or the asked actor can then replace the answer: trasker \
         question accept {question} <reply> --replace"
    )]
    AnswerAccepted {
        /// The question.
        question: CommentId,
        /// The comment.
        answer: CommentId,
    },
    /// The task closes, but its sub-tasks are open.
    #[error("{0}")]
    SubTasksOpen(Box<OpenWork>),
    /// An open task would be below a closed one. It gives the closed parent.
    #[error("{0} is closed, so it cannot have an open sub-task. Reopen {0} first.")]
    ParentClosed(TaskKey),
    /// A move to the lane that the task has selects a different status.
    #[error(
        "{0} is already in the lane {lane}, so this command does not change its status. Nothing \
         changed. To change the status, use: trasker task set-status {0} <status>",
        lane = .0.lane()
    )]
    AlreadyInLane(TaskKey),
    /// The comment has a different author.
    #[error(
        "Only its author can edit the comment {0}, so nothing changed. Add a reply instead: \
         trasker comment reply {0} <text>"
    )]
    NotAuthor(CommentId),
    /// A metadata key does not have the value that the caller expected.
    #[error(
        "The metadata of {key} does not have the expected value of {}. Read the task again before \
         you change it: trasker task show {key}",
        key_names(&.0.metadata_keys), key = .0.key
    )]
    MetadataChanged(ChangedMetadata),
    /// The task would have too many metadata keys.
    #[error(
        "The task would have {} metadata keys, and the maximum is {}. Remove a key first.",
        .0.actual, Metadata::MAX_KEYS
    )]
    MetadataFull(#[from] MetadataFull),
    /// The actor used the `request_id` for a different command.
    #[error("The request_id {} belongs to a command with different content. Use a new one.", .0.0)]
    RequestIdReused(#[from] RequestIdReused),
    /// The file is above its limit.
    #[error(
        "The file is too large: the maximum is {} bytes. Send a smaller file, or add a link.",
        .error.limit
    )]
    FileTooLarge {
        /// The limit.
        error: FileTooLarge,
        /// The full size, if the server knows it.
        actual: Option<u64>,
    },
    /// The cursor comes from a list with other filters or another order.
    #[error(
        "The cursor belongs to a list with other filters or another order. Start this list again \
         without it."
    )]
    CursorMismatch,
    /// The position belongs to the event log of a different store, or of this
    /// one before a restore.
    #[error(
        "The position belongs to a different history: the store was restored. Read the state \
         again, and continue from its position."
    )]
    HistoryChanged,
    /// The store failed.
    #[error(transparent)]
    Store(#[from] StoreError),
}

fn closed_message(closed: &QuestionClosed) -> String {
    let QuestionClosed { question, answer } = closed;
    let Some(answer) = answer else {
        return format!(
            "The question {question} is withdrawn, so nothing changed. This is final: it accepts \
             no reply, no answer and no edit. Ask a new question: trasker question ask <task> \
             <text> --to <actor>"
        );
    };

    format!(
        "The question {question} has the answer {answer} already, so nothing changed. Read it: \
         trasker question show {question}. To correct a wrong answer, accept \
         a different reply with --replace."
    )
}

/// A different token is sufficient after the end of a token. After the end of a
/// grant or an actor, there must be a different admin.
fn last_admin_message(ended: AdminEnd) -> &'static str {
    match ended {
        AdminEnd::Token => {
            "This is the last token that a workspace admin can use, so nothing changed. First make \
             a new token for a workspace admin: trasker token create <actor>"
        }
        AdminEnd::Grant | AdminEnd::Actor => {
            "This would end the access of the last workspace admin that has a usable token, so \
             nothing changed. First give this level to a different active actor: trasker grant \
             give <actor> admin --whole-workspace. If that actor has no usable token, also make \
             one: trasker token create <actor>"
        }
    }
}

/// A [`Scope`] with the name that a person knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeniedScope {
    /// The complete workspace.
    Workspace,
    /// One lane.
    Lane {
        /// The permanent identifier.
        id: LaneId,
        /// The visible name.
        key: LaneKey,
    },
    /// One project.
    Project {
        /// The permanent identifier.
        id: ProjectId,
        /// The visible name.
        name: Name,
    },
}

impl DeniedScope {
    pub(crate) fn load(reader: &dyn Reader, scope: Scope) -> Result<Self, StoreError> {
        match scope {
            Scope::Workspace => Ok(Self::Workspace),
            Scope::Lane(id) => {
                let lane = reader
                    .lane(id)?
                    .ok_or_else(|| StoreError::Damaged(format!("the lane {id} is missing")))?;

                Ok(Self::Lane {
                    id,
                    key: lane.key().clone(),
                })
            }
            Scope::Project(id) => {
                let project = reader
                    .project(id)?
                    .ok_or_else(|| StoreError::Damaged(format!("the project {id} is missing")))?;

                Ok(Self::Project {
                    id,
                    name: project.name().clone(),
                })
            }
        }
    }
}

impl fmt::Display for DeniedScope {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Workspace => formatter.write_str("the workspace"),
            Self::Lane { key, .. } => write!(formatter, "the lane {key}"),
            Self::Project { name, .. } => write!(formatter, "the project {name}"),
        }
    }
}

impl From<Mistakes> for OperationError {
    fn from(mistakes: Mistakes) -> Self {
        Self::Format(mistakes)
    }
}

impl From<ProjectArchived> for OperationError {
    fn from(ProjectArchived(name): ProjectArchived) -> Self {
        Self::Archived {
            object: "project",
            name: name.to_string(),
        }
    }
}

impl OperationError {
    pub(crate) fn actor_lacks_access(actor: &Actor, level: Level, lane: &LaneKey) -> Self {
        Self::ActorLacksAccess {
            actor: actor.id(),
            handle: actor.handle().clone(),
            lane: lane.clone(),
            level,
        }
    }

    /// The error that the caller gets. The log of the server must keep the
    /// cause of a failed store, because this does not contain it.
    #[must_use]
    #[expect(
        clippy::too_many_lines,
        reason = "it is a table with one entry for each error"
    )]
    pub fn body(&self) -> ErrorBody {
        let message = self.to_string();

        match self {
            Self::Format(mistakes) => {
                let code = if mistakes.are_all_sizes() {
                    "too_large"
                } else {
                    "invalid_value"
                };

                ErrorBody::new(ErrorClass::Invalid, code, message)
                    .with("mistakes", mistakes.details())
            }
            Self::TokenInvalid(_) => {
                ErrorBody::new(ErrorClass::Unauthenticated, "token_invalid", message)
            }
            Self::NotFound { object, name } => {
                ErrorBody::new(ErrorClass::NotFound, "not_found", message)
                    .with("object", *object)
                    .with("name", name.as_str())
            }
            Self::AccessDenied { level, scope } => {
                let scope = match scope {
                    DeniedScope::Workspace => json!({"type": "workspace"}),
                    DeniedScope::Lane { id, key } => {
                        json!({"type": "lane", "id": id.to_string(), "key": key.as_str()})
                    }
                    DeniedScope::Project { id, name } => {
                        json!({"type": "project", "id": id.to_string(), "name": name.as_str()})
                    }
                };

                ErrorBody::new(ErrorClass::Denied, "access_denied", message)
                    .with("level", level_name(*level))
                    .with("scope", scope)
            }
            Self::HandleTaken(HandleTaken(handle)) => {
                ErrorBody::new(ErrorClass::Refused, "name_taken", message)
                    .with("object", "actor")
                    .with("handle", handle.as_str())
            }
            Self::LaneKeyTaken(LaneKeyTaken(key)) => {
                ErrorBody::new(ErrorClass::Refused, "name_taken", message)
                    .with("object", "lane")
                    .with("key", key.as_str())
            }
            Self::LastAdmin(LastAdmin(ended)) => {
                let object = match ended {
                    AdminEnd::Grant => "grant",
                    AdminEnd::Actor => "actor",
                    AdminEnd::Token => "token",
                };

                ErrorBody::new(ErrorClass::Refused, "last_one", message)
                    .with("object", object)
                    .with("level", level_name(Level::Admin))
                    .with("scope", json!({"type": "workspace"}))
            }
            Self::LabelNameTaken(LabelNameTaken(name)) => {
                ErrorBody::new(ErrorClass::Refused, "name_taken", message)
                    .with("object", "label")
                    .with("name", name.as_str())
            }
            Self::ProjectNameTaken(ProjectNameTaken(name)) => {
                ErrorBody::new(ErrorClass::Refused, "name_taken", message)
                    .with("object", "project")
                    .with("name", name.as_str())
            }
            Self::StatusNameTaken(StatusNameTaken(name)) => {
                ErrorBody::new(ErrorClass::Refused, "name_taken", message)
                    .with("object", "status")
                    .with("name", name.as_str())
            }
            Self::StatusNotArchived(error) => {
                let refused = |code, name: &Name| {
                    ErrorBody::new(ErrorClass::Refused, code, message)
                        .with("object", "status")
                        .with("name", name.as_str())
                };

                match error {
                    ArchiveStatusError::Default(name) => refused("last_one", name),
                    ArchiveStatusError::LastOfType { name, status_type } => {
                        refused("last_one", name).with("type", reply_type(*status_type).name())
                    }
                    ArchiveStatusError::InUse { name, open_tasks } => {
                        refused("in_use", name).with("open_tasks", *open_tasks)
                    }
                }
            }
            Self::Archived { object, name } => {
                ErrorBody::new(ErrorClass::Refused, "archived", message)
                    .with("object", *object)
                    .with("name", name.as_str())
            }
            Self::LaneArchived(LaneArchived(key)) => {
                ErrorBody::new(ErrorClass::Refused, "archived", message)
                    .with("object", "lane")
                    .with("name", key.as_str())
            }
            Self::LaneInUse(LaneInUse { lane, open_tasks }) => {
                ErrorBody::new(ErrorClass::Refused, "in_use", message)
                    .with("object", "lane")
                    .with("name", lane.as_str())
                    .with("open_tasks", *open_tasks)
            }
            Self::VersionConflict(changed) => {
                let body = ErrorBody::new(ErrorClass::Conflict, "version_conflict", message);

                with_details(body, changed.details())
            }
            Self::RelationToSelf(key) => {
                ErrorBody::new(ErrorClass::Refused, "relation_to_self", message)
                    .with("task", key.to_string())
            }
            Self::RelationReversed { task, other } => {
                ErrorBody::new(ErrorClass::Refused, "relation_reversed", message)
                    .with("task", task.to_string())
                    .with("other", other.to_string())
            }
            Self::Loop(tasks) => {
                let tasks: Vec<_> = tasks
                    .iter()
                    .map(|(id, key)| json!({"id": id.to_string(), "key": key.to_string()}))
                    .collect();

                ErrorBody::new(ErrorClass::Refused, "loop", message).with("tasks", tasks)
            }
            Self::TaskHeld(holder) => conflict_of_holder("task_held", message, holder),
            Self::TaskReserved(holder) => conflict_of_holder("task_reserved", message, holder),
            Self::HolderChanged(holder) => conflict_of_holder("holder_changed", message, holder),
            Self::TaskClosed(key) => ErrorBody::new(ErrorClass::Refused, "task_closed", message)
                .with("key", key.to_string()),
            Self::ActorLacksAccess {
                actor,
                handle,
                lane,
                level,
            } => ErrorBody::new(ErrorClass::Refused, "actor_lacks_access", message)
                .with(
                    "actor",
                    json!({"id": actor.as_uuid(), "handle": handle.as_str()}),
                )
                .with("lane", lane.as_str())
                .with("level", level_name(*level)),
            Self::QuestionToSelf => {
                ErrorBody::new(ErrorClass::Refused, "question_to_self", message)
            }
            Self::QuestionAmbiguous(ambiguous) => {
                let body = ErrorBody::new(ErrorClass::Invalid, "question_ambiguous", message);

                with_details(body, ambiguous.details())
            }
            Self::QuestionOfOthers(question) => {
                ErrorBody::new(ErrorClass::Refused, "question_of_others", message)
                    .with("question", question.to_string())
            }
            Self::QuestionClosed(QuestionClosed { question, answer }) => {
                let state = match answer {
                    Some(_) => protocol::QuestionState::Answered,
                    None => protocol::QuestionState::Withdrawn,
                };

                ErrorBody::new(ErrorClass::Refused, "question_closed", message)
                    .with("question", question.to_string())
                    .with("state", state.name())
                    .with("answer", answer.map(|id| json!({"id": id.as_uuid()})))
            }
            Self::AnswerAccepted { question, answer } => {
                ErrorBody::new(ErrorClass::Refused, "answer_accepted", message)
                    .with("question", question.to_string())
                    .with("comment", answer.to_string())
            }
            Self::SubTasksOpen(open) => {
                let body = ErrorBody::new(ErrorClass::Refused, "sub_tasks_open", message);

                with_details(body, open.details())
            }
            Self::ParentClosed(parent) => {
                ErrorBody::new(ErrorClass::Refused, "parent_closed", message)
                    .with("parent", parent.to_string())
            }
            Self::AlreadyInLane(key) => {
                ErrorBody::new(ErrorClass::Refused, "already_in_lane", message)
                    .with("key", key.to_string())
                    .with("lane", key.lane().as_str())
            }
            Self::NotAuthor(comment) => ErrorBody::new(ErrorClass::Refused, "not_author", message)
                .with("comment", comment.to_string()),
            Self::MetadataChanged(ChangedMetadata {
                task,
                key,
                metadata_keys,
            }) => {
                let metadata_keys: Vec<_> = metadata_keys.iter().map(MetadataKey::as_str).collect();

                ErrorBody::new(ErrorClass::Conflict, "metadata_changed", message)
                    .with(
                        "task",
                        json!({"id": task.to_string(), "key": key.to_string()}),
                    )
                    .with("metadata_keys", metadata_keys)
            }
            Self::MetadataFull(MetadataFull { actual }) => {
                ErrorBody::new(ErrorClass::Refused, "metadata_full", message)
                    .with("limit", Metadata::MAX_KEYS)
                    .with("actual", *actual)
            }
            Self::RequestIdReused(RequestIdReused(id)) => {
                ErrorBody::new(ErrorClass::Invalid, "request_id_reused", message)
                    .with("request_id", id.as_str())
            }
            Self::FileTooLarge {
                error: FileTooLarge { limit },
                actual,
            } => ErrorBody::new(ErrorClass::Invalid, "too_large", message)
                .with("limit", *limit)
                .with("actual", *actual),
            Self::CursorMismatch => ErrorBody::new(ErrorClass::Invalid, "cursor_mismatch", message),
            Self::HistoryChanged => {
                ErrorBody::new(ErrorClass::Conflict, "history_changed", message)
            }
            Self::Store(StoreError::Failed(_)) => ErrorBody::new(
                ErrorClass::Unavailable,
                "storage_failed",
                "The server cannot use its store. The disk can be full. Tell a human, and \
                 repeat the command after the correction.",
            ),
            Self::Secret(_)
            | Self::Store(
                StoreError::InUse
                | StoreError::NotAStore
                | StoreError::NewerFormat { .. }
                | StoreError::Damaged(_),
            ) => ErrorBody::internal(),
        }
    }
}

fn archive_refused(error: &ArchiveStatusError) -> String {
    match error {
        ArchiveStatusError::Default(name) => format!(
            "The status {name} is the default status of its lane, so it cannot be archived. First \
             give the lane a different one: trasker lane update <lane> --default-status <status>"
        ),
        ArchiveStatusError::LastOfType { name, status_type } => format!(
            "The status {name} is the last one of its lane with the type {}, so it cannot be \
             archived. First make or restore a different one.",
            reply_type(*status_type).name()
        ),
        ArchiveStatusError::InUse { name, open_tasks } => format!(
            "The status {name} has open tasks ({open_tasks}), so it cannot be archived. Move the \
             tasks to a different status first."
        ),
    }
}

fn key_list(tasks: &[(TaskId, TaskKey)]) -> String {
    let keys: Vec<_> = tasks.iter().map(|(_, key)| key.to_string()).collect();

    keys.join(", ")
}

fn conflict_of_holder(code: &str, message: String, holder: &TaskHolder) -> ErrorBody {
    with_details(
        ErrorBody::new(ErrorClass::Conflict, code, message),
        holder.details(),
    )
}

fn with_details<const N: usize>(body: ErrorBody, details: [(&str, Value); N]) -> ErrorBody {
    details
        .into_iter()
        .fold(body, |body, (name, value)| body.with(name, value))
}

fn key_names(keys: &[MetadataKey]) -> String {
    let names: Vec<_> = keys.iter().map(MetadataKey::as_str).collect();

    names.join(", ")
}

/// The names in the API do not change if the code changes.
fn level_name(level: Level) -> &'static str {
    match level {
        Level::Submit => "submit",
        Level::Read => "read",
        Level::Comment => "comment",
        Level::Work => "work",
        Level::Admin => "admin",
    }
}

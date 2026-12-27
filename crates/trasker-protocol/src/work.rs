use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, de::Error};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    Call, LinkedActor, LinkedLabel, LinkedLane, LinkedProject, LinkedStatus, LinkedTask,
    NewArtifact, Operation, Page, PageRequest, QuestionRow, StatusType, choice::choices,
};

/// Makes a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CreateTask {
    /// The key or the identifier of the lane.
    pub lane: String,
    /// What the work is, in one line.
    pub title: String,
    /// The details, in Markdown.
    pub description: Option<String>,
    /// `medium` if it is absent.
    pub priority: Option<Priority>,
    /// When the task must be complete: a time with an offset.
    pub due_at: Option<String>,
    /// The name or the identifier of a status of the lane. Without this field
    /// and `status_type`, the task gets the default status.
    pub status: Option<String>,
    /// Selects the first status of this type. It cannot come with `status`.
    pub status_type: Option<StatusType>,
    /// The key or the identifier of the task that this one is a part of. It can
    /// be in any lane.
    pub parent: Option<String>,
    /// The name or the identifier of the project. It needs `work` on it.
    pub project: Option<String>,
    /// The keys or the identifiers of the tasks to link. Each name of a
    /// `RelationType` is a field with a list, such as `blocked_by`.
    #[serde(flatten)]
    pub relations: BTreeMap<&'static str, Vec<String>>,
    /// The names or the identifiers of labels.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// Marks the text as external. Without it, the task has the origin of the
    /// actor that creates it.
    pub origin: Option<ExternalOrigin>,
    /// The identifier in the system that the task comes from. If a task has it
    /// already, the command changes nothing, and the reply shows that task.
    pub external_ref: Option<String>,
    /// The keys and values of other programs. A value is a text, a number, or
    /// true or false.
    pub metadata: BTreeMap<String, Value>,
    /// The links and the files that belong to it from the start. A file must be
    /// an [`Upload`](crate::Upload) of the caller.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<NewArtifact>,
}

impl Call for CreateTask {
    const OPERATION: Operation = Operation::TaskCreate;

    type Response = TaskOrKey;
}

/// Lists the tasks that the caller can read. A task must match all filters. A
/// filter with many values selects the tasks with one of them, except `label`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListTasks {
    /// The keys or the identifiers of the lanes. Without one, all lanes.
    pub lane: Vec<String>,
    /// Adds the closed tasks to the open ones. A filter for a status or a type
    /// does not need it.
    pub closed: bool,
    /// The filters that `next` has too.
    #[serde(flatten)]
    pub filter: TaskFilter,
    /// The names or the identifiers of projects.
    pub project: Vec<String>,
    /// The handles or the identifiers of actors that hold the task, or for which
    /// it is reserved.
    pub assignee: Vec<String>,
    /// The sessions that hold the task.
    pub assignee_session: Vec<String>,
    /// With `false`, the tasks that no one holds.
    pub held: Option<bool>,
    /// How important the tasks are.
    pub priority: Vec<Priority>,
    /// The tasks that an actor created after this time.
    pub created_after: Option<String>,
    /// The tasks that an actor created before this time.
    pub created_before: Option<String>,
    /// The tasks that changed last after this time.
    pub updated_after: Option<String>,
    /// The tasks that changed last before this time.
    pub updated_before: Option<String>,
    /// The tasks that must be complete after this time.
    pub due_after: Option<String>,
    /// The tasks that must be complete before this time.
    pub due_before: Option<String>,
    /// The tasks that are ready for the caller, or are not.
    pub ready: Option<bool>,
    /// The tasks that are blocked, or are not.
    pub blocked: Option<bool>,
    /// The tasks that wait for a review, or do not.
    pub waits_for_review: Option<bool>,
    /// The order. Without it, by priority.
    pub sort: Option<TaskSort>,
    /// Reverses the order.
    pub reverse: bool,
    /// Selects the page.
    #[serde(flatten)]
    pub page: PageRequest,
}

/// The filters that `task list` and `task next` share.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskFilter {
    /// The names or the identifiers of statuses.
    pub status: Vec<String>,
    /// The types of the statuses.
    pub status_type: Vec<StatusType>,
    /// The keys or the identifiers of tasks. It selects their direct sub-tasks.
    pub parent: Vec<String>,
    /// The keys or the identifiers of tasks. It selects the tasks at all levels
    /// below them.
    pub below: Vec<String>,
    /// The names or the identifiers of labels. A task must have all of them.
    pub label: Vec<String>,
    /// The names or the identifiers of labels. A task must have none of them.
    pub without_label: Vec<String>,
    /// Metadata keys with a text, such as `ci.version=1.10`. Two values for one
    /// key select the tasks with one of them.
    pub metadata: Vec<String>,
    /// Metadata keys with a value in JSON, such as `github.pr_number=123`.
    pub metadata_json: Vec<String>,
}

choices! {
    /// The value that decides the order of a task list.
    TaskSort {
        /// The highest priority is first, and then the oldest task.
        Priority = "priority",
        /// The oldest task is first.
        CreatedAt = "created_at",
        /// The last changed task is first.
        UpdatedAt = "updated_at",
        /// The earliest date is first. Tasks without a date are always last.
        DueAt = "due_at",
    }
}

impl Call for ListTasks {
    const OPERATION: Operation = Operation::TaskList;

    type Response = Page<TaskRow>;
}

/// A task in a list. Each time is in UTC.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskRow {
    /// The permanent identifier.
    pub id: Uuid,
    /// The visible name, such as `ENG-12`.
    pub key: String,
    /// What the work is, in one line.
    pub title: String,
    /// The lane that the task belongs to.
    pub lane: LinkedLane,
    /// The step in the workflow of the lane.
    pub status: LinkedStatus,
    /// Proves which state of the task the caller read. Only copy it.
    pub version: i64,
    /// The project of the task. It is also empty if the caller cannot read the
    /// project.
    pub project: Option<LinkedProject>,
    /// How important the task is.
    pub priority: Priority,
    /// The labels, by name.
    pub labels: Vec<LinkedLabel>,
    /// When the task must be complete.
    pub due_at: Option<String>,
    /// The actor that must do the task.
    pub assignee: Option<LinkedActor>,
    /// The session of the assignee that holds the task.
    pub assignee_session: Option<String>,
    /// The start of the hold. Without it, no one holds the task, and an assignee
    /// only has it reserved.
    pub taken_at: Option<String>,
    /// Whether the text of the task came from outside.
    pub origin: Origin,
    /// The identifier in the system that the task came from.
    pub external_ref: Option<String>,
    /// Says that the task has a description. Only the full task contains it.
    pub has_description: bool,
    /// What the tracker calculates for this reply.
    #[serde(flatten)]
    pub calculated: CalculatedValues,
    /// The actor that created the task.
    pub created_by: LinkedActor,
    /// When the actor created it.
    pub created_at: String,
    /// When the task changed last.
    pub updated_at: String,
}

/// The values of a task that the tracker calculates and never stores.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalculatedValues {
    /// The caller can take the task now.
    pub is_ready: bool,
    /// An open task blocks this one.
    pub is_blocked: bool,
    /// The task has the type `review`, and no one holds it.
    pub waits_for_review: bool,
}

/// Reads one task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ShowTask {
    /// The key or the identifier of the task. It is a part of the path.
    pub task: String,
}

impl Call for ShowTask {
    const OPERATION: Operation = Operation::TaskShow;

    type Response = Task;
}

/// Changes the content of a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdateTask {
    /// The key or the identifier of the task. It is a part of the path.
    pub task: String,
    /// The version that the caller read. The server refuses an old one.
    pub version: i64,
    /// What the work is, in one line. A task always has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The details, in Markdown.
    #[serde(skip_serializing_if = "Edit::is_keep")]
    pub description: Edit<String>,
    /// How important the task is. A task always has a priority.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// When the task must be complete: a time with an offset.
    #[serde(skip_serializing_if = "Edit::is_keep")]
    pub due_at: Edit<String>,
    /// The key or the identifier of the task that this one is a part of.
    #[serde(skip_serializing_if = "Edit::is_keep")]
    pub parent: Edit<String>,
    /// The name or the identifier of the project. It needs `work` on it.
    #[serde(skip_serializing_if = "Edit::is_keep")]
    pub project: Edit<String>,
    /// The names or the identifiers of labels that the task gets.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub add_labels: Vec<String>,
    /// The names or the identifiers of labels that the task loses.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remove_labels: Vec<String>,
}

impl Call for UpdateTask {
    const OPERATION: Operation = Operation::TaskUpdate;

    type Response = TaskOrKey;
}

/// What a change does with a value that an object does not need.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Edit<T> {
    /// Does not change it. The request must leave out the field, because an
    /// empty one removes the value.
    #[default]
    Keep,
    /// Gives it this value.
    Set(T),
    /// Removes it. The field is `null`.
    Clear,
}

impl<T> Edit<T> {
    /// Says if the value does not change.
    #[must_use]
    pub fn is_keep(&self) -> bool {
        matches!(self, Self::Keep)
    }
}

/// Moves a task to a different status of its lane. It needs `status` or
/// `status_type`, and not both.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SetTaskStatus {
    /// The key or the identifier of the task. It is a part of the path.
    pub task: String,
    /// The version that the caller read. The server refuses an old one.
    pub version: i64,
    /// The name or the identifier of a status of the lane.
    pub status: Option<String>,
    /// Selects the first status of this type.
    pub status_type: Option<StatusType>,
    /// If the command cancels the task, it cancels its open sub-tasks too, at
    /// all depths. Without it, open sub-tasks stop the command.
    pub cancel_sub_tasks: bool,
    /// Releases the task in the same command.
    pub release: bool,
    /// The holder that the caller read. Only a release has it.
    #[serde(flatten)]
    pub expected: Option<ExpectedHolder>,
}

impl Call for SetTaskStatus {
    const OPERATION: Operation = Operation::TaskSetStatus;

    type Response = TaskOrKey;
}

/// Moves a task with its full history to a different lane, where it gets a new
/// key. The caller also needs `submit` in the new lane. Without a status, the
/// task gets the first one with its type, or the default status of the lane. A
/// move to the lane that the task has changes nothing, and the server refuses it
/// if it selects a different status.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MoveTaskLane {
    /// The key or the identifier of the task. It is a part of the path.
    pub task: String,
    /// The version that the caller read. The server refuses an old one.
    pub version: i64,
    /// The key or the identifier of the new lane.
    pub lane: String,
    /// The name or the identifier of a status of the new lane.
    pub status: Option<String>,
    /// Selects the first status of this type.
    pub status_type: Option<StatusType>,
    /// If the command cancels the task, it cancels its open sub-tasks too, at
    /// all depths. Without it, open sub-tasks stop the command.
    pub cancel_sub_tasks: bool,
}

impl Call for MoveTaskLane {
    const OPERATION: Operation = Operation::TaskMoveLane;

    type Response = TaskOrKey;
}

/// Starts a hold of the caller. The session of the command is the session of the
/// hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TakeTask {
    /// The key or the identifier of the task. It is a part of the path.
    pub task: String,
}

impl Call for TakeTask {
    const OPERATION: Operation = Operation::TaskTake;

    type Response = TaskOrKey;
}

/// Finds the ready task with the highest priority, and then the oldest one, and
/// starts a hold of the caller on it. The session of the command is the session
/// of the hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NextTask {
    /// The keys or the identifiers of the lanes. Without one, all lanes.
    pub lane: Vec<String>,
    /// Without a status and a type, only tasks of the type `todo`.
    #[serde(flatten)]
    pub filter: TaskFilter,
}

impl Call for NextTask {
    const OPERATION: Operation = Operation::TaskNext;

    type Response = TakenTask;
}

/// The task that `next` took.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TakenTask {
    /// `null` if no task was ready. The command then took nothing. In a repeat,
    /// it can be only the key.
    pub task: Option<TaskOrKey>,
}

/// Sets or removes metadata keys of a task. All changes succeed, or none do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SetTaskMetadata {
    /// The key or the identifier of the task. It is a part of the path.
    pub task: String,
    /// The version that the caller read, or `None`. The server refuses an old
    /// one.
    pub version: Option<i64>,
    /// The new values. `null` removes a key.
    pub metadata: BTreeMap<String, Value>,
    /// The values that the task must have before the change. `null` says that
    /// the key must be empty.
    pub expected: BTreeMap<String, Value>,
}

impl Call for SetTaskMetadata {
    const OPERATION: Operation = Operation::TaskSetMetadata;

    type Response = TaskOrKey;
}

/// Removes the assignee of a task, and its hold if there is one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseTask {
    /// The key or the identifier of the task. It is a part of the path.
    pub task: String,
    /// The holder that the caller read. The server refuses a different one.
    #[serde(flatten)]
    pub expected: ExpectedHolder,
    /// Why the work stops, in one line.
    pub reason: Option<String>,
}

impl Call for ReleaseTask {
    const OPERATION: Operation = Operation::TaskRelease;

    type Response = TaskOrKey;
}

/// Reserves a task for one actor. It starts no hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AssignTask {
    /// The key or the identifier of the task. It is a part of the path.
    pub task: String,
    /// The handle or the identifier of the new assignee.
    pub assignee: String,
    /// The holder that the caller read. The server refuses a different one.
    #[serde(flatten)]
    pub expected: ExpectedHolder,
}

impl Call for AssignTask {
    const OPERATION: Operation = Operation::TaskAssign;

    type Response = TaskOrKey;
}

/// The values of the holder that a caller read in the task. A late command thus
/// cannot remove a newer hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ExpectedHolder {
    /// The handle or the identifier of the assignee. `null` says that the task
    /// had none. The server refuses a request without this field.
    pub expected_assignee: Option<String>,
    /// The session of the hold.
    pub expected_assignee_session: Option<String>,
    /// The start of the hold.
    pub expected_taken_at: Option<String>,
}

/// The reply of a command that can leave the caller without the right to read
/// the task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum TaskOrKey {
    /// The caller can read the task.
    Task(Box<Task>),
    /// The caller cannot read it, and gets only its name.
    Key {
        /// The visible name.
        key: String,
    },
}

impl<'de> Deserialize<'de> for TaskOrKey {
    /// Only a task has an `id`. The derived code would take each task that it
    /// cannot read as a key, and hide the problem.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Key {
            key: String,
        }

        let reply = Value::deserialize(deserializer)?;

        if reply.get("id").is_some() {
            Task::deserialize(reply).map(|task| Self::Task(Box::new(task)))
        } else {
            Key::deserialize(reply).map(|Key { key }| Self::Key { key })
        }
        .map_err(D::Error::custom)
    }
}

/// A task with all its values. Each time is in UTC.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    /// The permanent identifier.
    pub id: Uuid,
    /// The visible name, such as `ENG-12`.
    pub key: String,
    /// What the work is, in one line.
    pub title: String,
    /// The lane that the task belongs to.
    pub lane: LinkedLane,
    /// The step in the workflow of the lane.
    pub status: LinkedStatus,
    /// Proves which state of the task the caller read. Only copy it.
    pub version: i64,
    /// The task that this one is a part of.
    pub parent: Option<LinkedTask>,
    /// The project of the task. It is also empty if the caller cannot read the
    /// project.
    pub project: Option<LinkedProject>,
    /// How important the task is.
    pub priority: Priority,
    /// The labels, by name.
    pub labels: Vec<LinkedLabel>,
    /// When the task must be complete.
    pub due_at: Option<String>,
    /// The actor that must do the task.
    pub assignee: Option<LinkedActor>,
    /// The session of the assignee that holds the task.
    pub assignee_session: Option<String>,
    /// The start of the hold. Without it, no one holds the task, and an assignee
    /// only has it reserved.
    pub taken_at: Option<String>,
    /// The details, in Markdown.
    pub description: Option<String>,
    /// Whether the description came from outside. An external actor can write it
    /// in an internal task. It is empty without a description.
    pub description_origin: Option<Origin>,
    /// Whether the task came from outside.
    pub origin: Origin,
    /// The identifier in the system that the task came from.
    pub external_ref: Option<String>,
    /// The keys and values of other programs. A value is a text, a number, or
    /// true or false.
    pub metadata: BTreeMap<String, Value>,
    /// The number of its comments, with the replies. `ListComments` gives them.
    pub comment_count: u32,
    /// The open questions on the task, from the oldest to the newest.
    pub open_questions: Vec<QuestionRow>,
    /// The number of its artifacts and of those of its comments, without the
    /// archived ones. `ListArtifacts` gives them.
    pub artifact_count: u32,
    /// What the tracker calculates for this reply.
    #[serde(flatten)]
    pub calculated: CalculatedValues,
    /// The actor that created the task.
    pub created_by: LinkedActor,
    /// When the actor created it.
    pub created_at: String,
    /// When the task changed last.
    pub updated_at: String,
}

choices! {
    /// How important a task is.
    #[expect(missing_docs, reason = "each name is the priority")]
    Priority {
        Low = "low",
        Medium = "medium",
        High = "high",
        Urgent = "urgent",
    }
}

choices! {
    /// Whether text came from inside or outside, such as an email.
    #[expect(missing_docs, reason = "each name is the origin")]
    Origin {
        Internal = "internal",
        External = "external",
    }
}

choices! {
    /// The only origin that a caller can give to an object. Nobody can mark the
    /// object of an external actor as internal.
    #[expect(missing_docs, reason = "the name is the origin")]
    ExternalOrigin {
        External = "external",
    }
}

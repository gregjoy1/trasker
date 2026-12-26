use serde::{Deserialize, Deserializer, Serialize, de::Error};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    Call, LinkedActor, LinkedLane, LinkedStatus, Operation, Page, PageRequest, StatusType,
    choice::choices,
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
}

impl Call for CreateTask {
    const OPERATION: Operation = Operation::TaskCreate;

    type Response = TaskOrKey;
}

/// Lists the tasks that the caller can read. The highest priority is first, and
/// then the oldest task.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ListTasks {
    /// The keys or the identifiers of the lanes. Without one, all lanes.
    pub lane: Vec<String>,
    /// Adds the closed tasks to the open ones.
    pub closed: bool,
    /// Selects the page.
    #[serde(flatten)]
    pub page: PageRequest,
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
    /// How important the task is.
    pub priority: Priority,
    /// When the task must be complete.
    pub due_at: Option<String>,
    /// Says that the task has a description. Only the full task contains it.
    pub has_description: bool,
    /// The actor that created the task.
    pub created_by: LinkedActor,
    /// When the actor created it.
    pub created_at: String,
    /// When the task changed last.
    pub updated_at: String,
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
    /// How important the task is.
    pub priority: Priority,
    /// When the task must be complete.
    pub due_at: Option<String>,
    /// The details, in Markdown.
    pub description: Option<String>,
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

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Call, Choice, LinkedStatus, Operation, Page, PageRequest, choice::choices};

/// Links two tasks. If they have this relation, nothing changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AddRelation {
    /// The key or the identifier of the task.
    pub task: String,
    /// What the task is to the other one.
    #[serde(rename = "type")]
    pub relation_type: RelationType,
    /// The key or the identifier of the other task.
    pub other: String,
}

impl Call for AddRelation {
    const OPERATION: Operation = Operation::RelationAdd;

    /// The first page of the links of the task.
    type Response = Page<TaskLink>;
}

/// Ends a relation. If the tasks do not have it, nothing changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RemoveRelation {
    /// The key or the identifier of the task.
    pub task: String,
    /// What the task is to the other one.
    #[serde(rename = "type")]
    pub relation_type: RelationType,
    /// The key or the identifier of the other task.
    pub other: String,
}

impl Call for RemoveRelation {
    const OPERATION: Operation = Operation::RelationRemove;

    /// The first page of the links of the task. If the caller can read only the
    /// other one, its links.
    type Response = Page<TaskLink>;
}

/// Lists the direct links of a task, from the oldest to the newest. Those to
/// tasks that the caller cannot read are last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListRelations {
    /// The key or the identifier of the task.
    pub task: String,
    /// Selects the page.
    #[serde(flatten)]
    pub page: PageRequest,
}

impl Call for ListRelations {
    const OPERATION: Operation = Operation::RelationList;

    type Response = Page<TaskLink>;
}

/// One link of a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskLink {
    /// What the task of the list is to the other one.
    #[serde(rename = "type")]
    pub link_type: LinkType,
    /// The other task.
    pub task: LinkedTask,
}

/// What one task is to another one, in a list of links. It has more names than a
/// request can use, because `task update` changes the parent, and the
/// tracker makes the mentions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LinkType {
    /// They have a relation.
    Relation(RelationType),
    /// One is the parent of the other.
    Parent(ParentLinkType),
    /// The text of one names the other.
    Mention(MentionLinkType),
}

impl LinkType {
    /// The name in the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Relation(relation_type) => relation_type.name(),
            Self::Parent(link_type) => link_type.name(),
            Self::Mention(link_type) => link_type.name(),
        }
    }
}

/// A task that another object names. If the caller cannot read it, only the key
/// and `is_open` have a value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedTask {
    /// The permanent identifier.
    pub id: Option<Uuid>,
    /// The visible name, such as `ENG-12`.
    pub key: String,
    /// Says that the task is not `done` or `canceled`.
    pub is_open: bool,
    /// What the work is, in one line.
    pub title: Option<String>,
    /// The step in the workflow of its lane.
    pub status: Option<LinkedStatus>,
}

choices! {
    /// The two sides of the link between a task and its parent.
    ParentLinkType {
        /// The other task is a part of this one.
        ParentOf = "parent_of",
        /// This task is a part of the other one.
        SubTaskOf = "sub_task_of",
    }
}

choices! {
    /// The two sides of the link that the tracker makes from the text of a task.
    MentionLinkType {
        /// The text of this task names the other one.
        Mentions = "mentions",
        /// The text of the other task names this one.
        MentionedBy = "mentioned_by",
    }
}

choices! {
    /// What one task is to another one, for the relations that an actor adds and
    /// removes. Each has a name for each of its two directions.
    RelationType {
        /// The other task cannot sensibly start before this one closes.
        Blocks = "blocks",
        /// The inverse of `blocks`.
        BlockedBy = "blocked_by",
        /// This task is the same work as the other one.
        Duplicates = "duplicates",
        /// The inverse of `duplicates`.
        DuplicatedBy = "duplicated_by",
        /// The tasks are connected. Both directions have this name.
        RelatesTo = "relates_to",
        /// This task was created because of the other one.
        SpawnedFrom = "spawned_from",
        /// The inverse of `spawned_from`.
        Spawned = "spawned",
    }
}

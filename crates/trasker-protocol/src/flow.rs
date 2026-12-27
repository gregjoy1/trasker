use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Call, Edit, Operation, Page, PageRequest, choice::choices};

/// Makes a lane with the default statuses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CreateLane {
    /// The permanent key, such as `SHOP`.
    pub key: String,
    /// The name for display.
    pub name: String,
    /// What the lane is for.
    pub description: Option<String>,
    /// Also gives the local agent `work` on the lane. The local agent is the
    /// one that each new workspace has.
    pub local_agent_works: bool,
}

impl Call for CreateLane {
    const OPERATION: Operation = Operation::LaneCreate;

    type Response = Lane;
}

/// Lists the lanes that the caller can read, by key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListLanes {
    /// Adds the archived lanes to the others.
    pub archived: bool,
    /// Selects the page.
    #[serde(flatten)]
    pub page: PageRequest,
}

impl Call for ListLanes {
    const OPERATION: Operation = Operation::LaneList;

    type Response = Page<Lane>;
}

/// Reads one lane.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ShowLane {
    /// The key or the identifier. It is a part of the path.
    pub lane: String,
}

impl Call for ShowLane {
    const OPERATION: Operation = Operation::LaneShow;

    type Response = Lane;
}

/// Changes the values of a lane. The key never changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdateLane {
    /// The key or the identifier. It is a part of the path.
    pub lane: String,
    /// The new name. A lane always has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What the lane is for.
    #[serde(skip_serializing_if = "Edit::is_keep")]
    pub description: Edit<String>,
    /// The name or the identifier of an open status of the lane. A new task that
    /// names no status gets it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_status: Option<String>,
}

impl Call for UpdateLane {
    const OPERATION: Operation = Operation::LaneUpdate;

    type Response = Lane;
}

/// Makes a lane and its contents read-only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ArchiveLane {
    /// The key or the identifier. It is a part of the path.
    pub lane: String,
}

impl Call for ArchiveLane {
    const OPERATION: Operation = Operation::LaneArchive;

    type Response = Lane;
}

/// Permits changes to an archived lane again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RestoreLane {
    /// The key or the identifier. It is a part of the path.
    pub lane: String,
}

impl Call for RestoreLane {
    const OPERATION: Operation = Operation::LaneRestore;

    type Response = Lane;
}

/// A lane with its workflow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lane {
    /// The permanent identifier.
    pub id: Uuid,
    /// The permanent key.
    pub key: String,
    /// The name for display.
    pub name: String,
    /// What the lane is for. It is also empty for a caller that has only
    /// `submit`.
    pub description: Option<String>,
    /// The status of a new task that names no other one. It is empty for a
    /// caller that has only `submit`.
    pub default_status: Option<LinkedStatus>,
    /// The statuses, also the archived ones, by position.
    pub statuses: Vec<Status>,
    /// Says that the lane and its contents are read-only. It is empty for a
    /// caller that has only `submit`.
    pub archived: Option<bool>,
}

/// A status in the reply for a different object.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedStatus {
    /// The permanent identifier.
    pub id: Uuid,
    /// The name in the words of the lane.
    pub name: String,
    /// The meaning, which is the same in all lanes.
    #[serde(rename = "type")]
    pub status_type: StatusType,
}

/// A lane in the reply for a different object.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedLane {
    /// The permanent identifier.
    pub id: Uuid,
    /// The permanent key.
    pub key: String,
}

/// A step in the workflow of a lane.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// The permanent identifier.
    pub id: Uuid,
    /// The name in the words of the lane.
    pub name: String,
    /// The meaning, which is the same in all lanes.
    #[serde(rename = "type")]
    pub status_type: StatusType,
    /// The place in the workflow, from 1.
    pub position: u32,
    /// The color for display.
    pub color: Option<String>,
    /// What the status means in this lane.
    pub description: Option<String>,
    /// Says that no task can get the status now.
    pub archived: bool,
}

choices! {
    /// The meaning of a status. `docs/design/flow.md` describes each one.
    #[expect(missing_docs, reason = "the design describes the types")]
    StatusType {
        Triage = "triage",
        Backlog = "backlog",
        Todo = "todo",
        Active = "active",
        Review = "review",
        Done = "done",
        Canceled = "canceled",
    }
}

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Call, Operation, Page, PageRequest, choice::choices};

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
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ListLanes {
    /// Selects the page.
    #[serde(flatten)]
    pub page: PageRequest,
}

impl Call for ListLanes {
    const OPERATION: Operation = Operation::LaneList;

    type Response = Page<Lane>;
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
    /// The statuses, by position.
    pub statuses: Vec<Status>,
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

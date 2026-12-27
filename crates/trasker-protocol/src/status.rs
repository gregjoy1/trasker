use serde::{Deserialize, Serialize};

use crate::{Call, Edit, Lane, LinkedLane, Operation, Status, StatusType};

/// Makes a status in a lane. It comes after all others of the lane.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CreateStatus {
    /// The key or the identifier of the lane.
    pub lane: String,
    /// The name. The case has no effect when the tracker compares names.
    pub name: String,
    /// The meaning. It cannot change later.
    #[serde(rename = "type")]
    pub status_type: StatusType,
    /// The color for display, such as `#d73a4a`.
    pub color: Option<String>,
    /// What the status means in this lane.
    pub description: Option<String>,
}

impl Call for CreateStatus {
    const OPERATION: Operation = Operation::StatusCreate;

    type Response = StatusOfLane;
}

/// Changes the values of a status. The type never changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdateStatus {
    /// The identifier of the status. It is a part of the path.
    pub status: String,
    /// The new name. A status always has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The color for display, such as `#d73a4a`.
    #[serde(skip_serializing_if = "Edit::is_keep")]
    pub color: Edit<String>,
    /// What the status means in this lane.
    #[serde(skip_serializing_if = "Edit::is_keep")]
    pub description: Edit<String>,
}

impl Call for UpdateStatus {
    const OPERATION: Operation = Operation::StatusUpdate;

    type Response = StatusOfLane;
}

/// Gives all statuses of a lane a new order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReorderStatuses {
    /// The key or the identifier of the lane.
    pub lane: String,
    /// The names or the identifiers of all statuses of the lane that are not
    /// archived, each one time, in the new order. The archived ones come after
    /// them.
    pub statuses: Vec<String>,
}

impl Call for ReorderStatuses {
    const OPERATION: Operation = Operation::StatusReorder;

    type Response = Lane;
}

/// Stops new uses of a status. Closed tasks keep it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ArchiveStatus {
    /// The identifier of the status. It is a part of the path.
    pub status: String,
}

impl Call for ArchiveStatus {
    const OPERATION: Operation = Operation::StatusArchive;

    type Response = StatusOfLane;
}

/// Permits new uses of an archived status again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RestoreStatus {
    /// The identifier of the status. It is a part of the path.
    pub status: String,
}

impl Call for RestoreStatus {
    const OPERATION: Operation = Operation::StatusRestore;

    type Response = StatusOfLane;
}

/// A status in a reply of its own. It has the same fields as in its lane, and
/// also names this lane.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusOfLane {
    /// The status.
    #[serde(flatten)]
    pub status: Status,
    /// The lane that owns the status.
    pub lane: LinkedLane,
}

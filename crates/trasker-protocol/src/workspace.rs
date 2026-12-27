use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Call, Operation};

/// Shows the workspace of the server. A server has only one, so the request
/// names none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ShowWorkspace {}

impl Call for ShowWorkspace {
    const OPERATION: Operation = Operation::WorkspaceShow;

    type Response = Workspace;
}

/// Changes the name of the workspace in its store. It changes no file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdateWorkspace {
    /// The new name.
    pub name: String,
}

impl Call for UpdateWorkspace {
    const OPERATION: Operation = Operation::WorkspaceUpdate;

    type Response = Workspace;
}

/// The full contents of one store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    /// The permanent identifier.
    pub id: Uuid,
    /// The name for display. The client configuration can have a different one.
    pub name: String,
}

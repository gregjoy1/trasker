use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Call, LinkedActor, LinkedLane, LinkedProject, Operation, Page, PageRequest, choice::choices,
};

/// Gives an actor a level in one scope. The request must have exactly one of
/// a lane, a project and the whole workspace.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GiveGrant {
    /// The handle or the identifier of the actor.
    pub actor: String,
    /// How much the actor can do.
    pub level: Level,
    /// The key or the identifier of the lane that the grant covers.
    pub lane: Option<String>,
    /// The name or the identifier of the project that the grant covers.
    pub project: Option<String>,
    /// Says that the grant covers everything in the workspace.
    pub whole_workspace: bool,
}

impl Call for GiveGrant {
    const OPERATION: Operation = Operation::GrantGive;

    type Response = Grant;
}

/// Lists the grants of the caller, and those in the scopes that it administers.
/// They are in the order of the handles of their actors.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListGrants {
    /// Selects the page.
    #[serde(flatten)]
    pub page: PageRequest,
}

impl Call for ListGrants {
    const OPERATION: Operation = Operation::GrantList;

    type Response = Page<Grant>;
}

/// Ends a grant. Access stops with the next command.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RevokeGrant {
    /// The identifier of the grant. It is a part of the path.
    pub grant: String,
}

impl Call for RevokeGrant {
    const OPERATION: Operation = Operation::GrantRevoke;

    type Response = Grant;
}

/// A level of one actor in one scope.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    /// The permanent identifier.
    pub id: Uuid,
    /// The actor that has the grant.
    pub actor: LinkedActor,
    /// How much the actor can do.
    pub level: Level,
    /// What the grant covers.
    pub scope: GrantScope,
    /// Says that the grant gives no access now. The list has no such grant.
    pub revoked: bool,
}

/// The part of the workspace that a grant covers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GrantScope {
    /// Everything.
    Workspace,
    /// One lane and its tasks.
    Lane(LinkedLane),
    /// One project, but not its tasks.
    Project(LinkedProject),
}

choices! {
    /// How much a grant permits.
    Level {
        /// Create tasks, but not read the lane.
        Submit = "submit",
        /// Read objects and events.
        Read = "read",
        /// `read`, plus comments and questions.
        Comment = "comment",
        /// `comment` and `submit`, plus changes to tasks.
        Work = "work",
        /// `work`, plus the setup and the grants of the scope.
        Admin = "admin",
    }
}

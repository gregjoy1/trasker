use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Call, ExternalOrigin, Operation, Origin, Page, PageRequest, choice::choices};

/// Makes an actor: a human, an agent or an importer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CreateActor {
    /// The permanent short name, such as `greg`.
    pub handle: String,
    /// What the actor is.
    pub kind: NewActorKind,
    /// The name for display. Without it, the name is the handle.
    pub display_name: Option<String>,
    /// Marks everything that the actor creates as external. Without it, the
    /// actor has the origin of the one that creates it.
    pub origin: Option<ExternalOrigin>,
}

impl Call for CreateActor {
    const OPERATION: Operation = Operation::ActorCreate;

    type Response = Actor;
}

/// Lists all actors, by handle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListActors {
    /// Selects the page.
    #[serde(flatten)]
    pub page: PageRequest,
}

impl Call for ListActors {
    const OPERATION: Operation = Operation::ActorList;

    type Response = Page<Actor>;
}

/// Reads one actor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ShowActor {
    /// The handle or the identifier. It is a part of the path.
    pub actor: String,
}

impl Call for ShowActor {
    const OPERATION: Operation = Operation::ActorShow;

    type Response = Actor;
}

/// Changes the display name of an actor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdateActor {
    /// The handle or the identifier. It is a part of the path.
    pub actor: String,
    /// The new name for display. An actor always has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
}

impl Call for UpdateActor {
    const OPERATION: Operation = Operation::ActorUpdate;

    type Response = Actor;
}

/// Stops all tokens of an actor, and releases the tasks that are assigned to it.
/// Its history and grants stay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeactivateActor {
    /// The handle or the identifier. It is a part of the path.
    pub actor: String,
}

impl Call for DeactivateActor {
    const OPERATION: Operation = Operation::ActorDeactivate;

    type Response = Actor;
}

/// Permits a deactivated actor to operate again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReactivateActor {
    /// The handle or the identifier. It is a part of the path.
    pub actor: String,
}

impl Call for ReactivateActor {
    const OPERATION: Operation = Operation::ActorReactivate;

    type Response = Actor;
}

/// A user of the tracker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    /// The permanent identifier.
    pub id: Uuid,
    /// The permanent short name.
    pub handle: String,
    /// The name for display.
    pub display_name: String,
    /// What the actor is.
    pub kind: ActorKind,
    /// The origin of everything that the actor creates. It is empty for a caller
    /// that is not this actor or a workspace admin.
    pub origin: Option<Origin>,
    /// Whether the tokens of the actor operate. It is empty for the same callers
    /// as `origin`.
    pub state: Option<ActorState>,
}

/// An actor in the reply for a different object.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedActor {
    /// The permanent identifier.
    pub id: Uuid,
    /// The permanent short name.
    pub handle: String,
}

choices! {
    /// What an actor is. It gives no access.
    ActorKind {
        /// A person.
        Human = "human",
        /// A program that works.
        Agent = "agent",
        /// The tracker itself.
        System = "system",
    }
}

choices! {
    /// The kinds that a caller can give to an actor. The tracker makes the only
    /// `system` actor itself.
    NewActorKind {
        /// A person.
        Human = "human",
        /// A program that works.
        Agent = "agent",
    }
}

choices! {
    /// Whether the tokens of an actor operate.
    ActorState {
        /// The tokens operate.
        Active = "active",
        /// The tokens do not operate.
        Deactivated = "deactivated",
    }
}

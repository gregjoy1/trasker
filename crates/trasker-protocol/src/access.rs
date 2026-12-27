use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// An actor in the reply for a different object.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedActor {
    /// The permanent identifier.
    pub id: Uuid,
    /// The permanent short name.
    pub handle: String,
}

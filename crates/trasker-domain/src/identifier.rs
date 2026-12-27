use std::fmt;

use uuid::Uuid;

macro_rules! identifiers {
    ($($(#[$doc:meta])* $name:ident;)+) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(Uuid);

        impl $name {
            /// Gives a UUID the type of this identifier.
            pub const fn new(id: Uuid) -> Self {
                Self(id)
            }

            /// The identifier without its type.
            pub const fn as_uuid(self) -> Uuid {
                self.0
            }
        }

        impl From<Uuid> for $name {
            fn from(id: Uuid) -> Self {
                Self(id)
            }
        }

        impl From<$name> for Uuid {
            fn from(id: $name) -> Self {
                id.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(formatter)
            }
        }
    )+};
}

identifiers! {
    /// Identifies a workspace.
    WorkspaceId;
    /// Identifies an actor.
    ActorId;
    /// Identifies a token. It is not the secret.
    TokenId;
    /// Identifies a grant.
    GrantId;
    /// Identifies a label.
    LabelId;
    /// Identifies a lane.
    LaneId;
    /// Identifies a status.
    StatusId;
    /// Identifies a task. Its key can change, and this cannot.
    TaskId;
    /// Identifies a relation between two tasks.
    RelationId;
    /// Identifies a project.
    ProjectId;
    /// Identifies a comment.
    CommentId;
    /// Identifies an artifact.
    ArtifactId;
    /// Identifies a file that an actor sent and that no artifact uses yet.
    UploadId;
    /// Identifies an event. Consumers use it to find repeats.
    EventId;
    /// Names one unbroken event log. A restore gives a new one.
    HistoryId;
}

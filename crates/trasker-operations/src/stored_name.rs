use trasker_domain::access::{ActorKind, ActorState, Level, Origin, Scope, TokenKind};

/// Gives each case of a domain type its name in the tables and the events.
///
/// Stored data keeps these names for all time. A new name in the domain must
/// not change them.
pub(crate) trait StoredName: Sized {
    /// The name in stored data.
    fn stored_name(self) -> &'static str;

    /// Finds the case with this name.
    fn from_stored_name(name: &str) -> Option<Self>;
}

macro_rules! stored_names {
    ($($type:ident { $($case:ident = $name:literal,)+ })+) => {$(
        impl StoredName for $type {
            fn stored_name(self) -> &'static str {
                match self {
                    $(Self::$case => $name,)+
                }
            }

            fn from_stored_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$case),)+
                    _ => None,
                }
            }
        }
    )+};
}

stored_names! {
    ActorKind {
        Human = "human",
        Agent = "agent",
        System = "system",
    }
    ActorState {
        Active = "active",
        Deactivated = "deactivated",
    }
    Origin {
        Internal = "internal",
        External = "external",
    }
    Level {
        Submit = "submit",
        Read = "read",
        Comment = "comment",
        Work = "work",
        Admin = "admin",
    }
    Scope {
        Workspace = "workspace",
    }
    TokenKind {
        Human = "human",
        Agent = "agent",
    }
}

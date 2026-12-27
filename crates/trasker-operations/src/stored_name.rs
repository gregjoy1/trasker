use trasker_domain::{
    LaneId,
    access::{ActorKind, ActorState, Level, Origin, Scope, TokenKind},
    flow::StatusType,
    work::{Priority, RelationType},
};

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
    StatusType {
        Triage = "triage",
        Backlog = "backlog",
        Todo = "todo",
        Active = "active",
        Review = "review",
        Done = "done",
        Canceled = "canceled",
    }
    Priority {
        Low = "low",
        Medium = "medium",
        High = "high",
        Urgent = "urgent",
    }
    RelationType {
        Blocks = "blocks",
        Duplicates = "duplicates",
        RelatesTo = "relates_to",
        SpawnedFrom = "spawned_from",
        Mentions = "mentions",
    }
    TokenKind {
        Human = "human",
        Agent = "agent",
    }
}

/// The number of a priority in the table of the tasks. The highest priority has
/// the lowest number, so an index in one direction gives the default order. The
/// events keep the name.
pub(crate) fn priority_number(priority: Priority) -> i64 {
    match priority {
        Priority::Urgent => 1,
        Priority::High => 2,
        Priority::Medium => 3,
        Priority::Low => 4,
    }
}

/// Finds the priority with this number.
pub(crate) fn priority_from_number(number: i64) -> Option<Priority> {
    [
        Priority::Urgent,
        Priority::High,
        Priority::Medium,
        Priority::Low,
    ]
    .into_iter()
    .find(|priority| priority_number(*priority) == number)
}

const WORKSPACE_SCOPE: &str = "workspace";
const LANE_SCOPE: &str = "lane";

/// The name of a scope in stored data. `Scope::lane` gives its other part.
pub(crate) fn scope_name(scope: Scope) -> &'static str {
    match scope {
        Scope::Workspace => WORKSPACE_SCOPE,
        Scope::Lane(_) => LANE_SCOPE,
    }
}

/// Builds a scope from its two stored parts.
pub(crate) fn stored_scope(name: &str, lane: Option<LaneId>) -> Option<Scope> {
    match (name, lane) {
        (WORKSPACE_SCOPE, None) => Some(Scope::Workspace),
        (LANE_SCOPE, Some(lane)) => Some(Scope::Lane(lane)),
        _ => None,
    }
}

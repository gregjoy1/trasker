use trasker_domain::{
    LaneId, ProjectId,
    access::{ActorKind, ActorState, Level, Origin, Scope, TokenKind},
    collaboration::QuestionState,
    flow::StatusType,
    planning::ProjectStatus,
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
    ProjectStatus {
        Planned = "planned",
        Active = "active",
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
    QuestionState {
        Open = "open",
        Answered = "answered",
        Withdrawn = "withdrawn",
    }
    TokenKind {
        Human = "human",
        Agent = "agent",
    }
}

const WORKSPACE_SCOPE: &str = "workspace";
const LANE_SCOPE: &str = "lane";
const PROJECT_SCOPE: &str = "project";

/// The name of a scope in stored data. `Scope::lane` and
/// `Scope::project` give its other parts.
pub(crate) fn scope_name(scope: Scope) -> &'static str {
    match scope {
        Scope::Workspace => WORKSPACE_SCOPE,
        Scope::Lane(_) => LANE_SCOPE,
        Scope::Project(_) => PROJECT_SCOPE,
    }
}

/// Builds a scope from its stored parts.
pub(crate) fn stored_scope(
    name: &str,
    lane: Option<LaneId>,
    project: Option<ProjectId>,
) -> Option<Scope> {
    match (name, lane, project) {
        (WORKSPACE_SCOPE, None, None) => Some(Scope::Workspace),
        (LANE_SCOPE, Some(lane), None) => Some(Scope::Lane(lane)),
        (PROJECT_SCOPE, None, Some(project)) => Some(Scope::Project(project)),
        _ => None,
    }
}

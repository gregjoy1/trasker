use trasker_domain::{
    CommentId, LaneId, ProjectId, TaskId,
    access::{ActorKind, ActorState, Level, Origin, Scope, TokenKind},
    collaboration::{
        ArtifactContent, ArtifactFile, ArtifactParent, ArtifactUsage, FileHash, FileName,
        MediaType, QuestionState, Uri,
    },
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
    ArtifactUsage {
        Input = "input",
        Output = "output",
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

/// The stored parts of a link or a file. Only one of the two has its parts.
#[derive(Debug)]
pub(crate) struct StoredContent {
    pub(crate) uri: Option<String>,
    pub(crate) file_name: Option<String>,
    pub(crate) media_type: Option<String>,
    pub(crate) size: Option<u64>,
    pub(crate) content_hash: Option<String>,
}

impl StoredContent {
    pub(crate) fn new(content: &ArtifactContent) -> Self {
        let (uri, file) = match content {
            ArtifactContent::Link(uri) => (Some(uri), None),
            ArtifactContent::File(file) => (None, Some(file)),
        };

        Self {
            uri: uri.map(ToString::to_string),
            file_name: file.map(|file| file.name.to_string()),
            media_type: file.map(|file| file.media_type.to_string()),
            size: file.map(|file| file.size),
            content_hash: file.map(|file| file.hash.to_string()),
        }
    }

    pub(crate) fn read(self) -> Option<ArtifactContent> {
        match self {
            Self {
                uri: Some(uri),
                file_name: None,
                media_type: None,
                size: None,
                content_hash: None,
            } => Uri::new(uri).ok().map(ArtifactContent::Link),
            Self {
                uri: None,
                file_name: Some(name),
                media_type: Some(media_type),
                size: Some(size),
                content_hash: Some(hash),
            } => Some(ArtifactContent::File(ArtifactFile {
                name: FileName::new(name).ok()?,
                media_type: MediaType::new(media_type).ok()?,
                size,
                hash: FileHash::parse(&hash)?,
            })),
            _ => None,
        }
    }
}

/// Builds the parent of an artifact from its stored parts.
pub(crate) fn stored_artifact_parent(
    task: Option<TaskId>,
    comment: Option<CommentId>,
    project: Option<ProjectId>,
) -> Option<ArtifactParent> {
    match (task, comment, project) {
        (Some(task), None, None) => Some(ArtifactParent::Task(task)),
        (Some(task), Some(comment), None) => Some(ArtifactParent::Comment { comment, task }),
        (None, None, Some(project)) => Some(ArtifactParent::Project(project)),
        _ => None,
    }
}

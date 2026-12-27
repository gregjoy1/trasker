//! The list of operations, with the request and response types that the server
//! and the clients share.

mod actor;
mod artifact;
mod choice;
mod comment;
mod error;
mod event;
mod grant;
mod label;
mod lane;
mod operation;
mod page;
mod project;
mod question;
mod relation;
mod reply;
mod search;
mod server;
mod status;
mod summary;
mod time;
mod token;
mod work;
mod workspace;

pub use actor::{
    Actor, ActorKind, ActorState, CreateActor, DeactivateActor, LinkedActor, ListActors,
    NewActorKind, ReactivateActor, ShowActor, UpdateActor,
};
pub use artifact::{
    AddArtifact, ArchiveArtifact, Artifact, ArtifactParent, ArtifactUsage, ListArtifacts,
    NewArtifact, RestoreArtifact, ShowArtifact, Upload,
};
pub use choice::Choice;
pub use comment::{
    AddComment, Comment, CommentQuestion, CommentedTask, EditComment, ListComments, ReplyToComment,
};
pub use error::{ErrorBody, ErrorClass, ErrorReply};
pub use event::{
    Change, EVENT_FORMAT_VERSION, Event, EventLane, HiddenValue, ListEvents, ObjectId,
};
pub use grant::{GiveGrant, Grant, GrantScope, Level, ListGrants, RevokeGrant};
pub use label::{
    ArchiveLabel, CreateLabel, Label, LinkedLabel, ListLabels, RestoreLabel, UpdateLabel,
};
pub use lane::{
    ArchiveLane, CreateLane, Lane, LinkedLane, ListLanes, RestoreLane, ShowLane, UpdateLane,
};
pub use operation::{Call, Entry, Method, Operation};
pub use page::{MAX_PAGE_ROWS, Page, PageRequest, USUAL_PAGE_ROWS};
pub use project::{
    ArchiveProject, CreateProject, LinkedProject, ListProjects, Project, ProjectRow, ProjectStatus,
    RestoreProject, SetProjectStatus, ShowProject, UpdateProject,
};
pub use question::{
    AcceptReply, AskQuestion, LastReply, ListQuestions, Question, QuestionRow, QuestionState,
    ReplyToQuestion, ShowQuestion, WithdrawQuestion,
};
pub use relation::{
    AddRelation, LinkType, LinkedTask, ListRelations, MentionLinkType, ParentLinkType,
    RelationType, RemoveRelation, TaskLink,
};
pub use reply::Reply;
pub use search::{FoundObject, Search, SearchRow};
pub use server::ServerState;
pub use status::{
    ArchiveStatus, CreateStatus, LinkedStatus, ReorderStatuses, RestoreStatus, Status,
    StatusOfLane, StatusType, UpdateStatus,
};
pub use summary::{
    Attention, AttentionReason, AttentionRow, MAX_MENTIONS, MentionPart, RecentChange, ShowSummary,
    Summary, SummaryPart,
};
pub use time::{TimeError, length_to_text, time_from_text, time_to_text};
pub use token::{CreateToken, CreatedToken, ListTokens, NewSecret, RevokeToken, Token, TokenKind};
pub use work::{
    AssignTask, CalculatedValues, CreateTask, Edit, ExpectedHolder, ExternalOrigin, ListTasks,
    MoveTaskLane, NextTask, Origin, Priority, ReleaseTask, SetTaskMetadata, SetTaskStatus,
    ShowTask, TakeTask, TakenTask, Task, TaskFilter, TaskOrKey, TaskRow, TaskSort, UpdateTask,
};
pub use workspace::{ShowWorkspace, UpdateWorkspace, Workspace};

/// The version of the HTTP API. It is also the first part of each path, such as
/// `/v1`.
pub const API_VERSION: u32 = 1;

/// The header of each reply that gives the version of the server program.
pub const SERVER_VERSION_HEADER: &str = "trasker-server-version";

/// The header of a reply to an actor that has no grants. An empty list or a
/// refusal otherwise looks like a fault.
pub const GRANTS_HEADER: &str = "trasker-grants";

/// The only value of `GRANTS_HEADER`.
pub const NO_GRANTS: &str = "none";

/// The header of the reply to a query. It gives the position in the event log
/// at which the server read the data.
pub const POSITION_HEADER: &str = "trasker-position";

/// The route that receives a file. Its body is the file itself.
pub const UPLOAD_PATH: &str = "/v1/uploads";

/// The route that gives the file of an artifact.
pub const ARTIFACT_CONTENT_PATH: &str = "/v1/artifacts/{artifact}/content";

/// The maximum size of a JSON body, in bytes.
pub const MAX_BODY_BYTES: usize = 4 * 1_024 * 1_024;

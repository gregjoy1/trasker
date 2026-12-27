//! The domain objects, their rules and their events.
//!
//! This crate decides every rule. It has no database, network, clock or
//! asynchronous code: the caller supplies facts, times and identifiers.

pub mod access;
mod changed;
pub mod collaboration;
mod color;
mod edit;
pub mod events;
pub mod flow;
mod identifier;
mod mentions;
pub mod planning;
mod text;
mod time;
pub mod work;

pub use changed::Changed;
pub use color::{Color, ColorError};
pub use edit::Edit;
pub use identifier::{
    ActorId, ArtifactId, CommentId, EventId, GrantId, HistoryId, LabelId, LaneId, ProjectId,
    RelationId, StatusId, TaskId, TokenId, UploadId, WorkspaceId,
};
pub use mentions::Mentions;
pub use text::{LongText, Name, SearchText, ShortText, Summary, TextError};
pub use time::Timestamp;

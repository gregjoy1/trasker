//! The domain objects, their rules and their events.
//!
//! This crate decides every rule. It has no database, network, clock or
//! asynchronous code: the caller supplies facts, times and identifiers.

pub mod access;
mod changed;
mod color;
pub mod events;
pub mod flow;
mod identifier;
mod mentions;
mod text;
mod time;
pub mod work;

pub use changed::Changed;
pub use color::{Color, ColorError};
pub use identifier::{
    ActorId, EventId, GrantId, HistoryId, LabelId, LaneId, RelationId, StatusId, TaskId, TokenId,
    WorkspaceId,
};
pub use mentions::Mentions;
pub use text::{LongText, Name, ShortText, Summary, TextError};
pub use time::Timestamp;

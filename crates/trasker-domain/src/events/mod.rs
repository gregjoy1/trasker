//! The permanent record of each change.

mod event;
mod request;

pub use event::{
    Cause, Event, EventData, EventNumber, Replaced, Subject, TaskStatusChanged, TaskUpdated,
};
pub use request::{ContentHash, RequestIdReused, SavedRequest, SentRequest};

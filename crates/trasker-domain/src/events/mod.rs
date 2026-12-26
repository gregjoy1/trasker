//! The permanent record of each change.

mod event;
mod request;

pub use event::{Cause, Event, EventData, EventNumber, Subject};
pub use request::{ContentHash, RequestIdReused, SavedRequest, SentRequest};

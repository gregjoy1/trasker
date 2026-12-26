//! The permanent record of each change.

mod event;
mod event_type;

pub use event::{Cause, Event, EventData, EventNumber, Subject};
pub use event_type::{EventType, ObjectType};

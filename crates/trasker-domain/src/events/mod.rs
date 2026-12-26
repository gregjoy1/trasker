//! The permanent record of each change.

mod event;

pub use event::{
    Cause, Event, EventData, EventNumber, Replaced, Subject, TaskStatusChanged, TaskUpdated,
};

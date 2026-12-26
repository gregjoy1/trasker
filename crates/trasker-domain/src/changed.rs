use crate::events::EventData;

/// An object after a command, together with the events that record the change.
///
/// Only the domain can make one, so no other code can save a change without
/// its events (R1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed<T> {
    object: T,
    is_new: bool,
    events: Vec<EventData>,
}

impl<T> Changed<T> {
    /// A new object.
    pub(crate) fn new(object: T, event: EventData) -> Self {
        Self {
            object,
            is_new: true,
            events: vec![event],
        }
    }

    /// An object that existed before the command. Without an event, the command
    /// changed nothing, and `object` must be equal to the old one.
    pub(crate) fn existing(object: T, events: impl IntoIterator<Item = EventData>) -> Self {
        Self {
            object,
            is_new: false,
            events: events.into_iter().collect(),
        }
    }

    /// The object as it is after the change.
    pub fn object(&self) -> &T {
        &self.object
    }

    /// Says if the command made the object.
    pub fn is_new(&self) -> bool {
        self.is_new
    }

    /// The events of the change, in order. If there are none, the command
    /// changed nothing.
    pub fn events(&self) -> &[EventData] {
        &self.events
    }
}

use crate::events::EventData;

/// An object after a change, together with the events that record the change.
///
/// Only the domain can make one, so no other code can save a change without
/// its events (R1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed<T> {
    object: T,
    events: Vec<EventData>,
}

impl<T> Changed<T> {
    pub(crate) fn new(object: T, event: EventData) -> Self {
        Self {
            object,
            events: vec![event],
        }
    }

    /// The object as it is after the change.
    pub fn object(&self) -> &T {
        &self.object
    }

    /// The events of the change, in order.
    pub fn events(&self) -> &[EventData] {
        &self.events
    }
}

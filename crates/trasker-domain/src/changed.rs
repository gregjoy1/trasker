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
    calculated: Vec<Calculated>,
}

/// An event that the tracker calculates from another one. The `system` actor
/// causes it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Calculated {
    /// The place in `events` of the event that started the calculation.
    started_by: usize,
    event: EventData,
}

impl<T> Changed<T> {
    /// A new object.
    pub(crate) fn new(object: T, event: EventData) -> Self {
        Self {
            object,
            is_new: true,
            events: vec![event],
            calculated: Vec::new(),
        }
    }

    /// An object that existed before the command. Without an event, the command
    /// changed nothing, and `object` must be equal to the old one.
    pub(crate) fn existing(object: T, events: impl IntoIterator<Item = EventData>) -> Self {
        Self {
            object,
            is_new: false,
            events: events.into_iter().collect(),
            calculated: Vec::new(),
        }
    }

    /// Adds the events that the tracker calculates from the events of this
    /// change. `effects` gets each event of the change, in order.
    pub(crate) fn calculate<E>(mut self, mut effects: impl FnMut(&EventData) -> E) -> Self
    where
        E: IntoIterator<Item = EventData>,
    {
        for (started_by, event) in self.events.iter().enumerate() {
            let calculated = effects(event)
                .into_iter()
                .map(|event| Calculated { started_by, event });

            self.calculated.extend(calculated);
        }

        self
    }

    /// Changes the object again in the same command. The events of the second
    /// change come after the others.
    pub(crate) fn and_then(self, change: impl FnOnce(&T) -> Self) -> Self {
        let Self {
            object,
            is_new,
            mut events,
            mut calculated,
        } = self;
        let next = change(&object);

        let earlier = events.len();

        events.extend(next.events);
        calculated.extend(next.calculated.into_iter().map(|later| Calculated {
            started_by: earlier + later.started_by,
            ..later
        }));

        Self {
            object: next.object,
            is_new,
            events,
            calculated,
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

    /// Each event of the change, together with the events that the tracker
    /// calculated from it.
    pub fn events_with_effects(&self) -> impl Iterator<Item = (&EventData, Vec<&EventData>)> {
        self.events.iter().enumerate().map(|(index, event)| {
            let effects = self
                .calculated
                .iter()
                .filter(|calculated| calculated.started_by == index)
                .map(|calculated| &calculated.event)
                .collect();

            (event, effects)
        })
    }
}

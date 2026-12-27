use crate::events::EventType;

/// Why a task is in the summary of an actor. It decides when the wait started,
/// and the longest wait is first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskWait {
    /// Someone holds the task. The wait is the hold.
    Held,
    /// The task is reserved for the actor, and ready.
    Reserved,
    /// The task is assigned to the actor, and waits for its review.
    Review,
}

impl TaskWait {
    /// The events that can start the wait. It starts at the last one of them, or
    /// when an actor created the task. A `task.status_changed` counts only if it
    /// changes the type, because a move inside one type ends no wait. A hold has
    /// its own start.
    #[must_use]
    pub const fn starts_with(self) -> &'static [EventType] {
        match self {
            Self::Held => &[],
            Self::Reserved => &[
                EventType::TaskAssigned,
                EventType::TaskStatusChanged,
                EventType::TaskUnblocked,
                EventType::TaskSubTasksClosed,
            ],
            Self::Review => &[EventType::TaskAssigned, EventType::TaskStatusChanged],
        }
    }
}

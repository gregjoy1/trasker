//! The values of the event filters: `docs/design/events.md`, "Filters".
#![warn(clippy::wildcard_enum_match_arm)]

use std::fmt;

use trasker_domain::{
    access::Handle,
    events::{EventType, ObjectType},
    flow::{LaneKey, StatusType},
    work::TaskKey,
};
use trasker_protocol::{self as protocol, Choice};
use uuid::Uuid;

use crate::{fields::Problem, flow::requested_type, stored_name::StoredName};

/// One value of the filter `type`. A group stays a group, so that it also
/// matches the types that a later version adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TypeFilter {
    /// Exactly this type.
    Type(EventType),
    /// Each type of the events of this object.
    Group(ObjectType),
    /// Each change to a status of this type.
    NewStatus(StatusType),
}

impl TypeFilter {
    pub(crate) fn parse(text: &str) -> Result<Self, Problem> {
        let group = text.strip_suffix(".*").unwrap_or(text);

        ObjectType::from_name(group)
            .map(Self::Group)
            .or_else(|| EventType::from_name(text).map(Self::Type))
            .or_else(|| new_status(text).map(Self::NewStatus))
            .ok_or_else(|| unknown(text))
    }

    /// Says if the filter selects each event of a type.
    pub(crate) fn selects(self, event: EventType) -> bool {
        match self {
            Self::Type(selected) => selected == event,
            Self::Group(object) => object == event.object(),
            Self::NewStatus(_) => false,
        }
    }
}

impl fmt::Display for TypeFilter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Type(event) => formatter.write_str(event.name()),
            Self::Group(object) => formatter.write_str(object.name()),
            Self::NewStatus(status) => write!(
                formatter,
                "{}:{}",
                EventType::TaskStatusChanged.name(),
                status.stored_name()
            ),
        }
    }
}

/// Reads a value such as `task.status_changed:done`.
fn new_status(text: &str) -> Option<StatusType> {
    let (event, status) = text.split_once(':')?;

    EventType::from_name(event)
        .filter(|event| *event == EventType::TaskStatusChanged)
        .and_then(|_| protocol::StatusType::from_name(status))
        .map(requested_type)
}

fn unknown(text: &str) -> Problem {
    let types: Vec<_> = EventType::ALL.iter().map(|event| event.name()).collect();
    let groups: Vec<_> = ObjectType::ALL.iter().map(|object| object.name()).collect();

    Problem::new(format!(
        "has the unknown value {text:?}. The types are: {}. The groups are: {}. Only \
         {} accepts a status type, such as {}",
        types.join(", "),
        groups.join(", "),
        EventType::TaskStatusChanged.name(),
        TypeFilter::NewStatus(StatusType::Done),
    ))
}

/// Names the object of an event. The case of the letters shows if a name is a
/// key or a handle.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "each name is the kind of the name")]
pub enum SubjectReference {
    Id(Uuid),
    Task(TaskKey),
    Lane(LaneKey),
    Actor(Handle),
}

impl SubjectReference {
    pub(crate) fn parse(text: &str) -> Result<Self, Problem> {
        if let Ok(id) = Uuid::try_parse(text) {
            return Ok(Self::Id(id));
        }

        if let Ok(key) = TaskKey::parse(text) {
            return Ok(Self::Task(key));
        }

        if let Ok(key) = LaneKey::new(text) {
            return Ok(Self::Lane(key));
        }

        Handle::new(text).map(Self::Actor).map_err(|_| {
            Problem::new(
                "must be an identifier, the key of a task or a lane, or the handle of an actor",
            )
        })
    }
}

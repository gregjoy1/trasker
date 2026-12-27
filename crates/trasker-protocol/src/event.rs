use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::{Call, Operation, Page, PageRequest};

/// The version of the form of the events in this API.
pub const EVENT_FORMAT_VERSION: u32 = 1;

/// Lists the events that the caller can read, by number. An event must match
/// each kind of filter, and one value of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListEvents {
    /// The keys or the identifiers of the lanes that the events concern.
    pub lane: Vec<String>,
    /// The types of the events, such as `task.created`, or groups of types, such
    /// as `task`.
    #[serde(rename = "type")]
    pub event_type: Vec<String>,
    /// The objects that changed: an identifier, the key of a task or a lane, or
    /// the handle of an actor.
    pub subject: Vec<String>,
    /// Selects only the events after this position.
    pub position: Option<String>,
    /// Reverses the order.
    pub newest_first: bool,
    /// Selects the page.
    #[serde(flatten)]
    pub page: PageRequest,
}

impl Call for ListEvents {
    const OPERATION: Operation = Operation::EventList;

    type Response = Page<Event>;
}

/// A permanent record of one change. It names other objects only by identifier,
/// because the caller cannot always read them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// The version of the form of the event.
    pub format_version: u32,
    /// The place in the event log. Numbers can have gaps.
    pub number: i64,
    /// The permanent identifier. Consumers use it to find repeats.
    pub id: Uuid,
    /// When the change occurred, in UTC.
    pub occurred_at: String,
    /// The actor that caused the change.
    pub actor: ObjectId,
    /// The worker that the caller named. It proves nothing.
    pub session: Option<String>,
    /// The token of the command. An offline command has none.
    pub token: Option<ObjectId>,
    /// The kind of the token: `human` or `agent`.
    pub token_kind: Option<String>,
    /// What occurred, such as `task.created`. It is text, because a newer server
    /// can have more types.
    #[serde(rename = "type")]
    pub event_type: String,
    /// The object that changed.
    pub subject: ObjectId,
    /// The lanes that the change concerns.
    pub lanes: Vec<EventLane>,
    /// The fields of the object that the event gives.
    pub changes: BTreeMap<String, Change>,
    /// The event that made the caller act.
    pub caused_by: Option<ObjectId>,
    /// The value that makes a repeat of the command safe.
    pub request_id: Option<String>,
}

/// An object in an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectId {
    /// The permanent identifier.
    pub id: Uuid,
}

/// A lane that an event concerns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum EventLane {
    /// The caller can know which lane it is.
    Visible(ObjectId),
    /// The caller cannot read the lane.
    Hidden(HiddenValue),
}

/// It is in the place of a value that the caller cannot see. Thus the value is
/// different from an empty one, which is `null`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HiddenValue {
    /// Always true.
    pub hidden: bool,
}

impl HiddenValue {
    /// The only form of a hidden value.
    pub const HIDDEN: Self = Self { hidden: true };
}

/// The values of one field. A new object has no old values. In the events of a
/// task, the fields `lane` and `key` can have a [`HiddenValue`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// The value before the event.
    pub old: Value,
    /// The value after the event.
    pub new: Value,
}

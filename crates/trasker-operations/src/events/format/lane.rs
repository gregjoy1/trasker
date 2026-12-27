//! The format of the events of a lane.

use serde::{Deserialize, Serialize};
use trasker_domain::{
    LaneId, Name, StatusId, Summary,
    events::{EventData, LaneUpdated},
    flow::{Lane, LaneKey, StoredLane},
};
use uuid::Uuid;

use super::{
    FormatError, StoredData, Values, parse, read_optional_text, replaced, replaced_optional,
};

#[derive(Debug, Serialize, Deserialize)]
struct LaneChanges {
    key: Values<String>,
    name: Values<String>,
    description: Values<String>,
    default_status: Values<Uuid>,
}

/// A field that did not change is absent.
#[derive(Debug, Serialize, Deserialize)]
struct LaneContentChanges {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<Values<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<Values<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    default_status: Option<Values<Uuid>>,
}

pub(super) fn encode_created(lane: &Lane) -> serde_json::Result<String> {
    serde_json::to_string(&LaneChanges {
        key: Values::created(lane.key().to_string()),
        name: Values::created(lane.name().to_string()),
        description: Values::created_optional(lane.description().map(ToString::to_string)),
        default_status: Values::created(lane.default_status().as_uuid()),
    })
}

pub(super) fn encode_updated(change: &LaneUpdated) -> serde_json::Result<String> {
    serde_json::to_string(&LaneContentChanges {
        name: change
            .name
            .as_ref()
            .map(|name| replaced(name, ToString::to_string)),
        description: change
            .description
            .as_ref()
            .map(|description| replaced_optional(description, ToString::to_string)),
        default_status: change
            .default_status
            .as_ref()
            .map(|status| replaced(status, |id| id.as_uuid())),
    })
}

pub(super) fn decode_created(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: LaneChanges = parse(stored)?;

    Ok(EventData::LaneCreated(Lane::from_stored(StoredLane {
        id: LaneId::new(stored.subject),
        key: changes.key.read("key", |key| LaneKey::new(key).ok())?,
        name: changes.name.read("name", |name| Name::new(name).ok())?,
        description: read_optional_text(changes.description, "description")?,
        default_status: changes
            .default_status
            .read("default_status", |id| Some(StatusId::new(id)))?,
        is_archived: false,
    })))
}

pub(super) fn decode_updated(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: LaneContentChanges = parse(stored)?;

    Ok(EventData::LaneUpdated(LaneUpdated {
        lane: LaneId::new(stored.subject),
        name: changes
            .name
            .map(|values| values.read_both("name", |name| Name::new(name).ok()))
            .transpose()?,
        description: changes
            .description
            .map(|values| values.read_both_optional("description", |text| Summary::new(text).ok()))
            .transpose()?,
        default_status: changes
            .default_status
            .map(|values| values.read_both("default_status", |id| Some(StatusId::new(id))))
            .transpose()?,
    }))
}

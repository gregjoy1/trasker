//! The format of the events of a status.

use serde::{Deserialize, Serialize};
use trasker_domain::{
    Color, LaneId, Name, StatusId, Summary,
    events::{EventData, StatusArchiving, StatusUpdated},
    flow::{Status, StoredStatus},
};
use uuid::Uuid;

use super::{
    FormatError, StoredData, Values, created_name, only_lane, parse, read_name, read_optional_text,
    replaced, replaced_optional,
};

#[derive(Debug, Serialize, Deserialize)]
struct StatusChanges {
    lane: Values<Uuid>,
    name: Values<String>,
    #[serde(rename = "type")]
    status_type: Values<String>,
    position: Values<u32>,
    color: Values<String>,
    description: Values<String>,
}

/// A field that did not change is absent.
#[derive(Debug, Serialize, Deserialize)]
struct StatusContentChanges {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<Values<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<Values<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<Values<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    position: Option<Values<u32>>,
}

pub(super) fn encode_created(status: &Status) -> serde_json::Result<String> {
    serde_json::to_string(&StatusChanges {
        lane: Values::created(status.lane().as_uuid()),
        name: Values::created(status.name().to_string()),
        status_type: created_name(status.status_type()),
        position: Values::created(status.position()),
        color: Values::created_optional(status.color().map(ToString::to_string)),
        description: Values::created_optional(status.description().map(ToString::to_string)),
    })
}

pub(super) fn encode_updated(change: &StatusUpdated) -> serde_json::Result<String> {
    serde_json::to_string(&StatusContentChanges {
        name: change
            .name
            .as_ref()
            .map(|name| replaced(name, ToString::to_string)),
        color: change
            .color
            .as_ref()
            .map(|color| replaced_optional(color, ToString::to_string)),
        description: change
            .description
            .as_ref()
            .map(|description| replaced_optional(description, ToString::to_string)),
        position: change
            .position
            .as_ref()
            .map(|position| replaced(position, |position| *position)),
    })
}

pub(super) fn decode_created(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: StatusChanges = parse(stored)?;

    Ok(EventData::StatusCreated(Status::from_stored(
        StoredStatus {
            id: StatusId::new(stored.subject),
            lane: changes.lane.read("lane", |id| Some(LaneId::new(id)))?,
            name: changes.name.read("name", |name| Name::new(name).ok())?,
            status_type: read_name(changes.status_type, "type")?,
            position: changes.position.read("position", Some)?,
            color: changes
                .color
                .new
                .map(Color::new)
                .transpose()
                .map_err(|_| FormatError::Field("color"))?,
            description: read_optional_text(changes.description, "description")?,
            is_archived: false,
        },
    )))
}

pub(super) fn decode_updated(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: StatusContentChanges = parse(stored)?;

    Ok(EventData::StatusUpdated(StatusUpdated {
        status: StatusId::new(stored.subject),
        lane: only_lane(stored)?,
        name: changes
            .name
            .map(|values| values.read_both("name", |name| Name::new(name).ok()))
            .transpose()?,
        color: changes
            .color
            .map(|values| values.read_both_optional("color", |color| Color::new(color).ok()))
            .transpose()?,
        description: changes
            .description
            .map(|values| values.read_both_optional("description", |text| Summary::new(text).ok()))
            .transpose()?,
        position: changes
            .position
            .map(|values| values.read_both("position", Some))
            .transpose()?,
    }))
}

/// The type of the event says if the status is archived.
pub(super) fn decode_archiving(stored: &StoredData) -> Result<StatusArchiving, FormatError> {
    Ok(StatusArchiving {
        status: StatusId::new(stored.subject),
        lane: only_lane(stored)?,
    })
}

//! The format of the events of a label.

use serde::{Deserialize, Serialize};
use trasker_domain::{
    Color, LabelId, LaneId, Name, Summary,
    access::Scope,
    events::{EventData, LabelArchiving, LabelUpdated},
    work::{Label, StoredLabel},
};
use uuid::Uuid;

use super::{
    FormatError, StoredData, Values, parse, read_optional_text, replaced, replaced_optional,
};
use crate::stored_name::{scope_name, stored_scope};

#[derive(Debug, Serialize, Deserialize)]
struct LabelChanges {
    name: Values<String>,
    color: Values<String>,
    description: Values<String>,
    scope: Values<String>,
    lane: Values<Uuid>,
}

/// A field that did not change is absent.
#[derive(Debug, Serialize, Deserialize)]
struct LabelContentChanges {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<Values<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<Values<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<Values<String>>,
}

#[derive(Debug, Serialize)]
struct LabelArchivingChanges {
    archived: Values<bool>,
}

pub(super) fn encode_created(label: &Label) -> serde_json::Result<String> {
    serde_json::to_string(&LabelChanges {
        name: Values::created(label.name().to_string()),
        color: Values::created_optional(label.color().map(ToString::to_string)),
        description: Values::created_optional(label.description().map(ToString::to_string)),
        scope: Values::created(scope_name(label.scope()).to_owned()),
        lane: Values::created_optional(label.scope().lane().map(LaneId::as_uuid)),
    })
}

pub(super) fn encode_updated(change: &LabelUpdated) -> serde_json::Result<String> {
    serde_json::to_string(&LabelContentChanges {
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
    })
}

pub(super) fn encode_archiving(is_archived: bool) -> serde_json::Result<String> {
    serde_json::to_string(&LabelArchivingChanges {
        archived: Values {
            old: Some(!is_archived),
            new: Some(is_archived),
        },
    })
}

pub(super) fn decode_created(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: LabelChanges = parse(stored)?;
    let lane = changes.lane.new.map(LaneId::new);

    Ok(EventData::LabelCreated(Label::from_stored(StoredLabel {
        id: LabelId::new(stored.subject),
        scope: changes
            .scope
            .read("scope", |name| stored_scope(&name, lane))?,
        name: changes.name.read("name", |name| Name::new(name).ok())?,
        color: changes
            .color
            .new
            .map(Color::new)
            .transpose()
            .map_err(|_| FormatError::Field("color"))?,
        description: read_optional_text(changes.description, "description")?,
        is_archived: false,
    })))
}

pub(super) fn decode_updated(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: LabelContentChanges = parse(stored)?;

    Ok(EventData::LabelUpdated(LabelUpdated {
        label: LabelId::new(stored.subject),
        scope: scope(stored)?,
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
    }))
}

/// The type of the event says if the label is archived.
pub(super) fn decode_archiving(stored: &StoredData) -> Result<LabelArchiving, FormatError> {
    Ok(LabelArchiving {
        label: LabelId::new(stored.subject),
        scope: scope(stored)?,
    })
}

/// A label never gets a different scope, so the lanes of the event show it.
fn scope(stored: &StoredData) -> Result<Scope, FormatError> {
    match stored.lanes[..] {
        [] => Ok(Scope::Workspace),
        [lane] => Ok(Scope::Lane(LaneId::new(lane))),
        _ => Err(FormatError::Field("lanes")),
    }
}

//! The format of the events of a project.

use serde::{Deserialize, Serialize};
use trasker_domain::{
    LongText, Name, ProjectId, Timestamp,
    events::{EventData, ProjectStatusChanged, ProjectUpdated},
    planning::{Project, ProjectStatus, StoredProject},
};

use super::{
    FormatError, StoredData, Values, created_name, parse, read_name, replaced, replaced_optional,
};
use crate::stored_name::StoredName;

#[derive(Debug, Serialize, Deserialize)]
struct ProjectChanges {
    name: Values<String>,
    description: Values<String>,
    status: Values<String>,
    target_at: Values<i64>,
}

/// A field that did not change is absent.
#[derive(Debug, Serialize, Deserialize)]
struct ProjectContentChanges {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<Values<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<Values<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    target_at: Option<Values<i64>>,
}

#[derive(Debug, Serialize, Deserialize)]
struct StatusChanges {
    status: Values<String>,
}

pub(super) fn encode_created(project: &Project) -> serde_json::Result<String> {
    serde_json::to_string(&ProjectChanges {
        name: Values::created(project.name().to_string()),
        description: Values::created_optional(project.description().map(ToString::to_string)),
        status: created_name(project.status()),
        target_at: Values::created_optional(project.target_at().map(Timestamp::unix_millis)),
    })
}

pub(super) fn encode_updated(change: &ProjectUpdated) -> serde_json::Result<String> {
    serde_json::to_string(&ProjectContentChanges {
        name: change
            .name
            .as_ref()
            .map(|name| replaced(name, ToString::to_string)),
        description: change
            .description
            .as_ref()
            .map(|description| replaced_optional(description, ToString::to_string)),
        target_at: change
            .target_at
            .as_ref()
            .map(|target_at| replaced_optional(target_at, |time| time.unix_millis())),
    })
}

pub(super) fn encode_status_changed(change: &ProjectStatusChanged) -> serde_json::Result<String> {
    serde_json::to_string(&StatusChanges {
        status: replaced(&change.status, |status| status.stored_name().to_owned()),
    })
}

pub(super) fn decode_created(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: ProjectChanges = parse(stored)?;

    Ok(EventData::ProjectCreated(Project::from_stored(
        StoredProject {
            id: ProjectId::new(stored.subject),
            name: changes.name.read("name", |name| Name::new(name).ok())?,
            description: changes
                .description
                .new
                .map(LongText::new)
                .transpose()
                .map_err(|_| FormatError::Field("description"))?,
            status: read_name(changes.status, "status")?,
            target_at: changes.target_at.new.map(Timestamp::from_unix_millis),
            is_archived: false,
        },
    )))
}

pub(super) fn decode_updated(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: ProjectContentChanges = parse(stored)?;

    Ok(EventData::ProjectUpdated(ProjectUpdated {
        project: ProjectId::new(stored.subject),
        name: changes
            .name
            .map(|values| values.read_both("name", |name| Name::new(name).ok()))
            .transpose()?,
        description: changes
            .description
            .map(|values| values.read_both_optional("description", |text| LongText::new(text).ok()))
            .transpose()?,
        target_at: changes
            .target_at
            .map(|values| {
                values.read_both_optional("target_at", |millis| {
                    Some(Timestamp::from_unix_millis(millis))
                })
            })
            .transpose()?,
    }))
}

pub(super) fn decode_status_changed(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: StatusChanges = parse(stored)?;

    Ok(EventData::ProjectStatusChanged(ProjectStatusChanged {
        project: ProjectId::new(stored.subject),
        status: changes
            .status
            .read_both("status", |name| ProjectStatus::from_stored_name(&name))?,
    }))
}

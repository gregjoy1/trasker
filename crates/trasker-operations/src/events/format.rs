//! The format of the events in a store, for all drivers.
//!
//! The names and the form here are permanent. A change that an old program
//! cannot read needs a new `FORMAT_VERSION`, and `decode` must still read each
//! older version.
#![warn(clippy::wildcard_enum_match_arm)]

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use thiserror::Error;
use trasker_domain::{
    ActorId, GrantId, LabelId, LaneId, LongText, Name, ShortText, StatusId, TaskId, Timestamp,
    TokenId, WorkspaceId,
    access::{Actor, Grant, Handle, StoredActor, StoredToken, Token, Workspace, WorkspaceName},
    events::{EventData, Subject},
    flow::{Lane, LaneKey, Status, StoredLane, StoredStatus},
    work::{Label, StoredTask, Task, TaskKey, Title},
};
use uuid::Uuid;

use crate::stored_name::{StoredName, scope_name, stored_scope};

/// The version of the format that this program writes.
pub(crate) const FORMAT_VERSION: i64 = 1;

/// The stored form of what changed.
#[derive(Debug)]
pub(crate) struct StoredData {
    pub(crate) event_type: String,
    pub(crate) subject: Uuid,
    /// A JSON object. It gives each field an `old` and a `new` value.
    pub(crate) changes: String,
}

/// A stored event that this program cannot read.
#[derive(Debug, Error)]
pub(crate) enum FormatError {
    #[error("the event format {0} is not known")]
    Version(i64),
    #[error("the event type {0} is not known")]
    Type(String),
    #[error("the field {0} is missing or wrong")]
    Field(&'static str),
    #[error("the changes are not correct JSON")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Serialize, Deserialize)]
struct Values<T> {
    old: Option<T>,
    new: Option<T>,
}

impl<T> Values<T> {
    fn created(new: T) -> Self {
        Self::created_optional(Some(new))
    }

    fn created_optional(new: Option<T>) -> Self {
        Self { old: None, new }
    }

    /// The new value, changed to its domain type.
    fn read<U>(
        self,
        field: &'static str,
        convert: impl FnOnce(T) -> Option<U>,
    ) -> Result<U, FormatError> {
        self.new.and_then(convert).ok_or(FormatError::Field(field))
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct WorkspaceChanges {
    name: Values<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ActorChanges {
    handle: Values<String>,
    display_name: Values<String>,
    kind: Values<String>,
    origin: Values<String>,
    state: Values<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct GrantChanges {
    actor: Values<Uuid>,
    level: Values<String>,
    scope: Values<String>,
    lane: Values<Uuid>,
}

#[derive(Debug, Serialize, Deserialize)]
struct TokenChanges {
    name: Values<String>,
    actor: Values<Uuid>,
    kind: Values<String>,
    created_at: Values<i64>,
    expires_at: Values<i64>,
    revoked_at: Values<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
struct LabelChanges {
    name: Values<String>,
    description: Values<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct LaneChanges {
    key: Values<String>,
    name: Values<String>,
    description: Values<String>,
    default_status: Values<Uuid>,
}

#[derive(Debug, Serialize, Deserialize)]
struct StatusChanges {
    lane: Values<Uuid>,
    name: Values<String>,
    #[serde(rename = "type")]
    status_type: Values<String>,
    position: Values<u32>,
}

/// It has no `updated_at`, because that is the time of the event, and no version,
/// because that is the number of the event.
#[derive(Debug, Serialize, Deserialize)]
struct TaskChanges {
    key: Values<String>,
    title: Values<String>,
    description: Values<String>,
    lane: Values<Uuid>,
    status: Values<Uuid>,
    status_type: Values<String>,
    priority: Values<String>,
    due_at: Values<i64>,
    created_by: Values<Uuid>,
    created_at: Values<i64>,
}

/// Changes an event to its stored form.
pub(crate) fn encode(data: &EventData) -> Result<StoredData, FormatError> {
    let (event_type, changes) = match data {
        EventData::WorkspaceInitialized(workspace) => (
            "workspace.initialized",
            serde_json::to_string(&WorkspaceChanges {
                name: Values::created(workspace.name().to_string()),
            })?,
        ),
        EventData::ActorCreated(actor) => (
            "actor.created",
            serde_json::to_string(&ActorChanges {
                handle: Values::created(actor.handle().to_string()),
                display_name: Values::created(actor.display_name().to_string()),
                kind: created_name(actor.kind()),
                origin: created_name(actor.origin()),
                state: created_name(actor.state()),
            })?,
        ),
        EventData::GrantGiven(grant) => (
            "grant.given",
            serde_json::to_string(&GrantChanges {
                actor: Values::created(grant.actor().as_uuid()),
                level: created_name(grant.level()),
                scope: Values::created(scope_name(grant.scope()).to_owned()),
                lane: Values::created_optional(grant.scope().lane().map(LaneId::as_uuid)),
            })?,
        ),
        EventData::TokenCreated(token) => (
            "token.created",
            serde_json::to_string(&TokenChanges {
                name: Values::created(token.name().to_string()),
                actor: Values::created(token.actor().as_uuid()),
                kind: created_name(token.kind()),
                created_at: Values::created(token.created_at().unix_millis()),
                expires_at: Values::created_optional(
                    token.expires_at().map(Timestamp::unix_millis),
                ),
                revoked_at: Values::created_optional(
                    token.revoked_at().map(Timestamp::unix_millis),
                ),
            })?,
        ),
        EventData::LabelCreated(label) => (
            "label.created",
            serde_json::to_string(&LabelChanges {
                name: Values::created(label.name().to_string()),
                description: Values::created_optional(label.description().map(ToString::to_string)),
            })?,
        ),
        EventData::LaneCreated(lane) => (
            "lane.created",
            serde_json::to_string(&LaneChanges {
                key: Values::created(lane.key().to_string()),
                name: Values::created(lane.name().to_string()),
                description: Values::created_optional(lane.description().map(ToString::to_string)),
                default_status: Values::created(lane.default_status().as_uuid()),
            })?,
        ),
        EventData::StatusCreated(status) => (
            "status.created",
            serde_json::to_string(&StatusChanges {
                lane: Values::created(status.lane().as_uuid()),
                name: Values::created(status.name().to_string()),
                status_type: created_name(status.status_type()),
                position: Values::created(status.position()),
            })?,
        ),
        EventData::TaskCreated(task) => (
            "task.created",
            serde_json::to_string(&TaskChanges {
                key: Values::created(task.key().to_string()),
                title: Values::created(task.title().to_string()),
                description: Values::created_optional(task.description().map(ToString::to_string)),
                lane: Values::created(task.lane().as_uuid()),
                status: Values::created(task.status().as_uuid()),
                status_type: created_name(task.status_type()),
                priority: created_name(task.priority()),
                due_at: Values::created_optional(task.due_at().map(Timestamp::unix_millis)),
                created_by: Values::created(task.created_by().as_uuid()),
                created_at: Values::created(task.created_at().unix_millis()),
            })?,
        ),
    };

    Ok(StoredData {
        event_type: event_type.to_owned(),
        subject: subject_id(data.subject()),
        changes,
    })
}

/// Reads an event of any known version.
pub(crate) fn decode(version: i64, stored: &StoredData) -> Result<EventData, FormatError> {
    if version != FORMAT_VERSION {
        return Err(FormatError::Version(version));
    }

    let subject = stored.subject;

    match stored.event_type.as_str() {
        "workspace.initialized" => {
            let changes: WorkspaceChanges = parse(stored)?;

            Ok(EventData::WorkspaceInitialized(Workspace::from_stored(
                WorkspaceId::new(subject),
                changes
                    .name
                    .read("name", |name| WorkspaceName::new(name).ok())?,
            )))
        }
        "actor.created" => {
            let changes: ActorChanges = parse(stored)?;

            Ok(EventData::ActorCreated(Actor::from_stored(StoredActor {
                id: ActorId::new(subject),
                handle: changes
                    .handle
                    .read("handle", |handle| Handle::new(handle).ok())?,
                display_name: changes
                    .display_name
                    .read("display_name", |name| Name::new(name).ok())?,
                kind: read_name(changes.kind, "kind")?,
                origin: read_name(changes.origin, "origin")?,
                state: read_name(changes.state, "state")?,
            })))
        }
        "grant.given" => {
            let changes: GrantChanges = parse(stored)?;
            let lane = changes.lane.new.map(LaneId::new);

            Ok(EventData::GrantGiven(Grant::from_stored(
                GrantId::new(subject),
                changes.actor.read("actor", |id| Some(ActorId::new(id)))?,
                read_name(changes.level, "level")?,
                changes
                    .scope
                    .read("scope", |name| stored_scope(&name, lane))?,
            )))
        }
        "token.created" => {
            let changes: TokenChanges = parse(stored)?;

            Ok(EventData::TokenCreated(Token::from_stored(StoredToken {
                id: TokenId::new(subject),
                name: changes.name.read("name", |name| Name::new(name).ok())?,
                actor: changes.actor.read("actor", |id| Some(ActorId::new(id)))?,
                kind: read_name(changes.kind, "kind")?,
                created_at: changes.created_at.read("created_at", |millis| {
                    Some(Timestamp::from_unix_millis(millis))
                })?,
                expires_at: changes.expires_at.new.map(Timestamp::from_unix_millis),
                revoked_at: changes.revoked_at.new.map(Timestamp::from_unix_millis),
            })))
        }
        "label.created" => {
            let changes: LabelChanges = parse(stored)?;

            Ok(EventData::LabelCreated(Label::from_stored(
                LabelId::new(subject),
                changes.name.read("name", |name| Name::new(name).ok())?,
                read_optional_text(changes.description, "description")?,
            )))
        }
        "lane.created" => {
            let changes: LaneChanges = parse(stored)?;

            Ok(EventData::LaneCreated(Lane::from_stored(StoredLane {
                id: LaneId::new(subject),
                key: changes.key.read("key", |key| LaneKey::new(key).ok())?,
                name: changes.name.read("name", |name| Name::new(name).ok())?,
                description: read_optional_text(changes.description, "description")?,
                default_status: changes
                    .default_status
                    .read("default_status", |id| Some(StatusId::new(id)))?,
            })))
        }
        "status.created" => {
            let changes: StatusChanges = parse(stored)?;

            Ok(EventData::StatusCreated(Status::from_stored(
                StoredStatus {
                    id: StatusId::new(subject),
                    lane: changes.lane.read("lane", |id| Some(LaneId::new(id)))?,
                    name: changes.name.read("name", |name| Name::new(name).ok())?,
                    status_type: read_name(changes.status_type, "type")?,
                    position: changes.position.read("position", Some)?,
                },
            )))
        }
        "task.created" => decode_task(stored),
        unknown => Err(FormatError::Type(unknown.to_owned())),
    }
}

fn decode_task(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: TaskChanges = parse(stored)?;
    let created_at = changes.created_at.read("created_at", |millis| {
        Some(Timestamp::from_unix_millis(millis))
    })?;

    Ok(EventData::TaskCreated(Task::from_stored(StoredTask {
        id: TaskId::new(stored.subject),
        key: changes.key.read("key", |key| TaskKey::parse(&key).ok())?,
        title: changes
            .title
            .read("title", |title| Title::new(title).ok())?,
        description: changes
            .description
            .new
            .map(LongText::new)
            .transpose()
            .map_err(|_| FormatError::Field("description"))?,
        lane: changes.lane.read("lane", |id| Some(LaneId::new(id)))?,
        status: changes
            .status
            .read("status", |id| Some(StatusId::new(id)))?,
        status_type: read_name(changes.status_type, "status_type")?,
        priority: read_name(changes.priority, "priority")?,
        due_at: changes.due_at.new.map(Timestamp::from_unix_millis),
        created_by: changes
            .created_by
            .read("created_by", |id| Some(ActorId::new(id)))?,
        created_at,
        updated_at: created_at,
    })))
}

fn parse<T: DeserializeOwned>(stored: &StoredData) -> Result<T, FormatError> {
    Ok(serde_json::from_str(&stored.changes)?)
}

fn created_name(value: impl StoredName) -> Values<String> {
    Values::created(value.stored_name().to_owned())
}

fn read_name<T: StoredName>(values: Values<String>, field: &'static str) -> Result<T, FormatError> {
    values.read(field, |name| T::from_stored_name(&name))
}

fn read_optional_text<const MAX: usize>(
    values: Values<String>,
    field: &'static str,
) -> Result<Option<ShortText<MAX>>, FormatError> {
    values
        .new
        .map(ShortText::new)
        .transpose()
        .map_err(|_| FormatError::Field(field))
}

fn subject_id(subject: Subject) -> Uuid {
    match subject {
        Subject::Workspace(id) => id.as_uuid(),
        Subject::Actor(id) => id.as_uuid(),
        Subject::Grant(id) => id.as_uuid(),
        Subject::Token(id) => id.as_uuid(),
        Subject::Label(id) => id.as_uuid(),
        Subject::Lane(id) => id.as_uuid(),
        Subject::Status(id) => id.as_uuid(),
        Subject::Task(id) => id.as_uuid(),
    }
}

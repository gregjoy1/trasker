//! The format of the events in a store, for all drivers.
//!
//! The names and the form here are permanent. A change that an old program
//! cannot read needs a new `FORMAT_VERSION`, and `decode` must still read each
//! older version.
#![warn(clippy::wildcard_enum_match_arm)]

mod actor;
mod artifact;
mod comment;
mod label;
mod lane;
mod project;
pub(crate) mod relation;
mod status;
mod task;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use thiserror::Error;
use trasker_domain::{
    ActorId, GrantId, LaneId, Name, ProjectId, ShortText, Timestamp, TokenId, WorkspaceId,
    access::{ActorState, Grant, StoredGrant, StoredToken, Token, Workspace, WorkspaceName},
    events::{EventData, EventType, Replaced, Subject, TokenRevoked, WorkspaceUpdated},
};
use uuid::Uuid;

use crate::stored_name::{StoredName, scope_name, stored_scope};

/// The version of the format that this program writes.
pub(crate) const FORMAT_VERSION: i64 = 1;

/// The places of the two status types in the changes of `task.status_changed`. A
/// filter and the summary read them there.
pub(crate) const OLD_STATUS_TYPE: &str = "$.status_type.old";
pub(crate) const NEW_STATUS_TYPE: &str = "$.status_type.new";

/// The places of the two projects in the changes of `task.project_changed`. The
/// access to the event depends on them.
pub(crate) const TASK_PROJECTS: [&str; 2] = ["$.project.old", "$.project.new"];

/// The place of the actor in the changes of `comment.mentioned`. The summary and an
/// index read it there.
pub(crate) const MENTIONED_ACTOR: &str = "$.actor.new";

/// The change of `actor.deactivated`.
pub(crate) const DEACTIVATED: Replaced<ActorState> = Replaced {
    old: ActorState::Active,
    new: ActorState::Deactivated,
};

/// The change of `actor.reactivated`.
pub(crate) const REACTIVATED: Replaced<ActorState> = Replaced {
    old: ActorState::Deactivated,
    new: ActorState::Active,
};

/// The stored form of what changed.
#[derive(Debug)]
pub(crate) struct StoredData {
    pub(crate) event_type: String,
    pub(crate) subject: Uuid,
    /// The lanes that the change concerns.
    pub(crate) lanes: Vec<Uuid>,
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

    fn removed(old: T) -> Self {
        Self::created(old).reversed()
    }

    fn reversed(self) -> Self {
        Self {
            old: self.new,
            new: self.old,
        }
    }

    /// The new value, changed to its domain type.
    fn read<U>(
        self,
        field: &'static str,
        convert: impl FnOnce(T) -> Option<U>,
    ) -> Result<U, FormatError> {
        self.new.and_then(convert).ok_or(FormatError::Field(field))
    }

    /// Both values, changed to their domain type.
    fn read_both<U>(
        self,
        field: &'static str,
        convert: impl Fn(T) -> Option<U>,
    ) -> Result<Replaced<U>, FormatError> {
        let read = |value: Option<T>| value.and_then(&convert).ok_or(FormatError::Field(field));

        Ok(Replaced {
            old: read(self.old)?,
            new: read(self.new)?,
        })
    }

    /// The same for a value that the object does not need.
    fn read_both_optional<U>(
        self,
        field: &'static str,
        convert: impl Fn(T) -> Option<U>,
    ) -> Result<Replaced<Option<U>>, FormatError> {
        let read = |value: Option<T>| {
            value
                .map(|value| convert(value).ok_or(FormatError::Field(field)))
                .transpose()
        };

        Ok(Replaced {
            old: read(self.old)?,
            new: read(self.new)?,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct WorkspaceChanges {
    name: Values<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct GrantChanges {
    actor: Values<Uuid>,
    level: Values<String>,
    scope: Values<String>,
    lane: Values<Uuid>,
    project: Values<Uuid>,
}

impl GrantChanges {
    fn given(grant: &Grant) -> Self {
        Self {
            actor: Values::created(grant.actor().as_uuid()),
            level: created_name(grant.level()),
            scope: Values::created(scope_name(grant.scope()).to_owned()),
            lane: Values::created_optional(grant.scope().lane().map(LaneId::as_uuid)),
            project: Values::created_optional(grant.scope().project().map(ProjectId::as_uuid)),
        }
    }

    /// A revoked grant has only old values.
    fn reversed(self) -> Self {
        Self {
            actor: self.actor.reversed(),
            level: self.level.reversed(),
            scope: self.scope.reversed(),
            lane: self.lane.reversed(),
            project: self.project.reversed(),
        }
    }

    /// Reads the new values.
    fn read(self, id: Uuid, is_revoked: bool) -> Result<Grant, FormatError> {
        let lane = self.lane.new.map(LaneId::new);
        let project = self.project.new.map(ProjectId::new);

        Ok(Grant::from_stored(StoredGrant {
            id: GrantId::new(id),
            actor: self.actor.read("actor", |id| Some(ActorId::new(id)))?,
            level: read_name(self.level, "level")?,
            scope: self
                .scope
                .read("scope", |name| stored_scope(&name, lane, project))?,
            is_revoked,
        }))
    }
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
struct TokenEnd {
    revoked_at: Values<i64>,
}

/// An archive or a restore.
#[derive(Debug, Serialize)]
struct ArchivingChanges {
    archived: Values<bool>,
}

/// Changes an event to its stored form.
pub(crate) fn encode(data: &EventData) -> Result<StoredData, FormatError> {
    let changes = match data {
        EventData::WorkspaceInitialized(workspace) => serde_json::to_string(&WorkspaceChanges {
            name: Values::created(workspace.name().to_string()),
        })?,
        EventData::WorkspaceUpdated(change) => serde_json::to_string(&WorkspaceChanges {
            name: replaced(&change.name, ToString::to_string),
        })?,
        EventData::ActorCreated(actor) => actor::encode_created(actor)?,
        EventData::ActorUpdated(change) => actor::encode_updated(change)?,
        EventData::ActorDeactivated(_) => actor::encode_state(DEACTIVATED)?,
        EventData::ActorReactivated(_) => actor::encode_state(REACTIVATED)?,
        EventData::GrantGiven(grant) => serde_json::to_string(&GrantChanges::given(grant))?,
        EventData::GrantRevoked(grant) => {
            serde_json::to_string(&GrantChanges::given(grant).reversed())?
        }
        EventData::TokenCreated(token) => serde_json::to_string(&TokenChanges {
            name: Values::created(token.name().to_string()),
            actor: Values::created(token.actor().as_uuid()),
            kind: created_name(token.kind()),
            created_at: Values::created(token.created_at().unix_millis()),
            expires_at: Values::created_optional(token.expires_at().map(Timestamp::unix_millis)),
            revoked_at: Values::created_optional(token.revoked_at().map(Timestamp::unix_millis)),
        })?,
        EventData::TokenRevoked(change) => serde_json::to_string(&TokenEnd {
            revoked_at: Values::created(change.revoked_at.unix_millis()),
        })?,
        EventData::LabelCreated(label) => label::encode_created(label)?,
        EventData::LabelUpdated(change) => label::encode_updated(change)?,
        EventData::LabelArchived(_)
        | EventData::LaneArchived(_)
        | EventData::StatusArchived(_)
        | EventData::ProjectArchived(_)
        | EventData::ArtifactArchived(_) => encode_archiving(true)?,
        EventData::LabelRestored(_)
        | EventData::LaneRestored(_)
        | EventData::StatusRestored(_)
        | EventData::ProjectRestored(_)
        | EventData::ArtifactRestored(_) => encode_archiving(false)?,
        EventData::LaneCreated(lane) => lane::encode_created(lane)?,
        EventData::LaneUpdated(change) => lane::encode_updated(change)?,
        EventData::StatusCreated(status) => status::encode_created(status)?,
        EventData::StatusUpdated(change) => status::encode_updated(change)?,
        EventData::ProjectCreated(project) => project::encode_created(project)?,
        EventData::ProjectUpdated(change) => project::encode_updated(change)?,
        EventData::ProjectStatusChanged(change) => project::encode_status_changed(change)?,
        EventData::TaskCreated(task) => task::encode_created(task)?,
        EventData::TaskUpdated(change) => task::encode_updated(change)?,
        EventData::TaskParentChanged(change) => task::encode_parent_changed(change)?,
        EventData::TaskProjectChanged(change) => task::encode_project_changed(change)?,
        EventData::TaskStatusChanged(change) => task::encode_status_changed(change)?,
        EventData::TaskLaneChanged(change) => task::encode_lane_changed(change)?,
        EventData::TaskBlocked(_) => task::encode_blocked(true)?,
        EventData::TaskUnblocked(_) => task::encode_blocked(false)?,
        EventData::TaskSubTasksClosed(_) => task::encode_sub_tasks_closed()?,
        EventData::RelationAdded(change) => relation::encode_added(change)?,
        EventData::RelationRemoved(change) => relation::encode_removed(change)?,
        EventData::CommentAdded(change) => comment::encode_added(change)?,
        EventData::CommentEdited(change) => comment::encode_edited(change)?,
        EventData::CommentMentioned(change) => comment::encode_mentioned(change)?,
        EventData::QuestionAsked(change) => comment::encode_asked(change)?,
        EventData::QuestionReplied(change) => comment::encode_replied(change)?,
        EventData::QuestionAnswered(change) => comment::encode_answered(change)?,
        EventData::QuestionWithdrawn(_) => comment::encode_withdrawn()?,
        EventData::ArtifactAdded(change) => artifact::encode_added(change)?,
        EventData::TaskLabelsChanged(change) => task::encode_labels_changed(change)?,
        EventData::TaskTaken(change) | EventData::TaskAssigned(change) => {
            task::encode_assignment(change)?
        }
        EventData::TaskReleased(change, reason) => task::encode_released(change, reason.as_ref())?,
        EventData::TaskMetadataChanged(change) => task::encode_metadata_changed(change)?,
    };

    Ok(StoredData {
        event_type: data.event_type().name().to_owned(),
        subject: subject_id(data.subject()),
        lanes: data.lanes().into_iter().map(LaneId::as_uuid).collect(),
        changes,
    })
}

/// Reads an event of any known version.
#[expect(
    clippy::too_many_lines,
    reason = "each type of event has one short case here"
)]
pub(crate) fn decode(version: i64, stored: &StoredData) -> Result<EventData, FormatError> {
    if version != FORMAT_VERSION {
        return Err(FormatError::Version(version));
    }

    let subject = stored.subject;

    let event_type = EventType::from_name(&stored.event_type)
        .ok_or_else(|| FormatError::Type(stored.event_type.clone()))?;

    match event_type {
        EventType::WorkspaceInitialized => {
            let changes: WorkspaceChanges = parse(stored)?;

            Ok(EventData::WorkspaceInitialized(Workspace::from_stored(
                WorkspaceId::new(subject),
                changes
                    .name
                    .read("name", |name| WorkspaceName::new(name).ok())?,
            )))
        }
        EventType::WorkspaceUpdated => {
            let changes: WorkspaceChanges = parse(stored)?;

            Ok(EventData::WorkspaceUpdated(WorkspaceUpdated {
                workspace: WorkspaceId::new(subject),
                name: changes
                    .name
                    .read_both("name", |name| WorkspaceName::new(name).ok())?,
            }))
        }
        EventType::ActorCreated => actor::decode_created(stored),
        EventType::ActorUpdated => actor::decode_updated(stored),
        EventType::ActorDeactivated => Ok(EventData::ActorDeactivated(ActorId::new(subject))),
        EventType::ActorReactivated => Ok(EventData::ActorReactivated(ActorId::new(subject))),
        EventType::GrantGiven => {
            let changes: GrantChanges = parse(stored)?;

            changes.read(subject, false).map(EventData::GrantGiven)
        }
        EventType::GrantRevoked => {
            let changes: GrantChanges = parse(stored)?;

            changes
                .reversed()
                .read(subject, true)
                .map(EventData::GrantRevoked)
        }
        EventType::TokenCreated => decode_token(stored),
        EventType::TokenRevoked => {
            let changes: TokenEnd = parse(stored)?;

            Ok(EventData::TokenRevoked(TokenRevoked {
                token: TokenId::new(subject),
                revoked_at: changes.revoked_at.read("revoked_at", |millis| {
                    Some(Timestamp::from_unix_millis(millis))
                })?,
            }))
        }
        EventType::LabelCreated => label::decode_created(stored),
        EventType::LabelUpdated => label::decode_updated(stored),
        EventType::LabelArchived => Ok(EventData::LabelArchived(label::decode_archiving(stored)?)),
        EventType::LabelRestored => Ok(EventData::LabelRestored(label::decode_archiving(stored)?)),
        EventType::LaneCreated => lane::decode_created(stored),
        EventType::LaneUpdated => lane::decode_updated(stored),
        EventType::LaneArchived => Ok(EventData::LaneArchived(LaneId::new(subject))),
        EventType::LaneRestored => Ok(EventData::LaneRestored(LaneId::new(subject))),
        EventType::StatusCreated => status::decode_created(stored),
        EventType::StatusUpdated => status::decode_updated(stored),
        EventType::StatusArchived => {
            status::decode_archiving(stored).map(EventData::StatusArchived)
        }
        EventType::StatusRestored => {
            status::decode_archiving(stored).map(EventData::StatusRestored)
        }
        EventType::ProjectCreated => project::decode_created(stored),
        EventType::ProjectUpdated => project::decode_updated(stored),
        EventType::ProjectStatusChanged => project::decode_status_changed(stored),
        EventType::ProjectArchived => Ok(EventData::ProjectArchived(ProjectId::new(subject))),
        EventType::ProjectRestored => Ok(EventData::ProjectRestored(ProjectId::new(subject))),
        EventType::TaskCreated => task::decode_created(stored),
        EventType::TaskUpdated => task::decode_updated(stored),
        EventType::TaskParentChanged => task::decode_parent_changed(stored),
        EventType::TaskProjectChanged => task::decode_project_changed(stored),
        EventType::TaskStatusChanged => task::decode_status_changed(stored),
        EventType::TaskLaneChanged => task::decode_lane_changed(stored),
        EventType::TaskBlocked => task::decode_task_of_lane(stored).map(EventData::TaskBlocked),
        EventType::TaskUnblocked => task::decode_task_of_lane(stored).map(EventData::TaskUnblocked),
        EventType::TaskSubTasksClosed => {
            task::decode_task_of_lane(stored).map(EventData::TaskSubTasksClosed)
        }
        EventType::RelationAdded => relation::decode_added(stored).map(EventData::RelationAdded),
        EventType::RelationRemoved => {
            relation::decode_removed(stored).map(EventData::RelationRemoved)
        }
        EventType::CommentAdded => comment::decode_added(stored),
        EventType::CommentEdited => comment::decode_edited(stored),
        EventType::CommentMentioned => comment::decode_mentioned(stored),
        EventType::QuestionAsked => comment::decode_asked(stored),
        EventType::QuestionReplied => comment::decode_replied(stored),
        EventType::QuestionAnswered => comment::decode_answered(stored),
        EventType::QuestionWithdrawn => comment::decode_withdrawn(stored),
        EventType::ArtifactAdded => artifact::decode_added(stored),
        EventType::ArtifactArchived => {
            artifact::decode_archiving(stored).map(EventData::ArtifactArchived)
        }
        EventType::ArtifactRestored => {
            artifact::decode_archiving(stored).map(EventData::ArtifactRestored)
        }
        EventType::TaskLabelsChanged => task::decode_labels_changed(stored),
        EventType::TaskTaken => Ok(EventData::TaskTaken(task::decode_assignment(stored)?)),
        EventType::TaskReleased => task::decode_released(stored),
        EventType::TaskAssigned => Ok(EventData::TaskAssigned(task::decode_assignment(stored)?)),
        EventType::TaskMetadataChanged => task::decode_metadata_changed(stored),
    }
}

fn decode_token(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: TokenChanges = parse(stored)?;

    Ok(EventData::TokenCreated(Token::from_stored(StoredToken {
        id: TokenId::new(stored.subject),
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

fn encode_archiving(is_archived: bool) -> serde_json::Result<String> {
    serde_json::to_string(&ArchivingChanges {
        archived: Values {
            old: Some(!is_archived),
            new: Some(is_archived),
        },
    })
}

/// The lane of an event that concerns exactly one.
fn only_lane(stored: &StoredData) -> Result<LaneId, FormatError> {
    match stored.lanes[..] {
        [lane] => Ok(LaneId::new(lane)),
        _ => Err(FormatError::Field("lanes")),
    }
}

fn parse<T: DeserializeOwned>(stored: &StoredData) -> Result<T, FormatError> {
    Ok(serde_json::from_str(&stored.changes)?)
}

fn created_name(value: impl StoredName) -> Values<String> {
    Values::created(value.stored_name().to_owned())
}

fn replaced<T, U>(values: &Replaced<T>, convert: impl Fn(&T) -> U) -> Values<U> {
    Values {
        old: Some(convert(&values.old)),
        new: Some(convert(&values.new)),
    }
}

fn replaced_optional<T, U>(values: &Replaced<Option<T>>, convert: impl Fn(&T) -> U) -> Values<U> {
    Values {
        old: values.old.as_ref().map(&convert),
        new: values.new.as_ref().map(&convert),
    }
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

pub(crate) fn subject_id(subject: Subject) -> Uuid {
    match subject {
        Subject::Workspace(id) => id.as_uuid(),
        Subject::Actor(id) => id.as_uuid(),
        Subject::Grant(id) => id.as_uuid(),
        Subject::Token(id) => id.as_uuid(),
        Subject::Label(id) => id.as_uuid(),
        Subject::Lane(id) => id.as_uuid(),
        Subject::Status(id) => id.as_uuid(),
        Subject::Project(id) => id.as_uuid(),
        Subject::Task(id) => id.as_uuid(),
        Subject::Relation(id) => id.as_uuid(),
        Subject::Comment(id) | Subject::Question(id) => id.as_uuid(),
        Subject::Artifact(id) => id.as_uuid(),
    }
}

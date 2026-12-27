#![warn(clippy::wildcard_enum_match_arm)]

use std::fmt;

use serde_json::{Value, json};
use trasker_domain::{
    ActorId, TaskId, Timestamp,
    access::Handle,
    events::{Event, EventData, EventNumber, TaskUpdated},
    work::{SavedTask, TaskKey, VersionConflict},
};
use trasker_protocol::length_to_text;

use super::task::time_text;
use crate::store::{Reader, StoreError};

/// What happened to a task after the version that a caller read. It never
/// contains a value, because the caller must read the task again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedTask {
    id: TaskId,
    key: TaskKey,
    versions: VersionConflict,
    /// Empty if the task never had the expected version.
    changes: Vec<LaterChange>,
    /// The time of the refused command.
    now: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LaterChange {
    fields: Vec<&'static str>,
    actor: ActorId,
    handle: Handle,
    occurred_at: Timestamp,
    /// The time in the form of a reply.
    time: String,
}

impl ChangedTask {
    pub(super) fn load(
        reader: &dyn Reader,
        task: &SavedTask,
        versions: VersionConflict,
        now: Timestamp,
    ) -> Result<Self, StoreError> {
        let id = task.task.id();
        let before = EventNumber::new(versions.expected.get().saturating_sub(1));
        let events: Vec<_> = reader
            .task_events_after(id, before)?
            .into_iter()
            .filter(|event| event.data.versioned_task() == Some(id))
            .collect();
        let later = match events.split_first() {
            Some((first, later)) if first.number == versions.expected => later,
            // The number belongs to a different object, or to no event.
            _ => &[],
        };
        let changes: Result<_, StoreError> = later
            .iter()
            .map(|event| LaterChange::load(reader, event))
            .collect();

        Ok(Self {
            id,
            key: task.task.key().clone(),
            versions,
            changes: changes?,
            now,
        })
    }

    /// The facts for programs.
    pub(crate) fn details(&self) -> [(&'static str, Value); 4] {
        let changes = self.changes.iter().map(|change| {
            json!({
                "fields": change.fields,
                "actor": {"id": change.actor.as_uuid(), "handle": change.handle.as_str()},
                "occurred_at": change.time,
            })
        });

        [
            (
                "task",
                json!({"id": self.id.as_uuid(), "key": self.key.to_string()}),
            ),
            ("expected_version", self.versions.expected.get().into()),
            ("current_version", self.versions.current.get().into()),
            ("changes", changes.collect()),
        ]
    }
}

impl LaterChange {
    fn load(reader: &dyn Reader, event: &Event) -> Result<Self, StoreError> {
        let actor = event.cause.actor;
        let handle = reader
            .actor(actor)?
            .ok_or_else(|| StoreError::Damaged("an event has no actor".to_owned()))?
            .handle()
            .clone();

        Ok(Self {
            fields: changed_fields(&event.data),
            actor,
            handle,
            occurred_at: event.occurred_at,
            time: time_text(event.occurred_at)?,
        })
    }
}

/// The names of the changed fields in the API.
fn changed_fields(data: &EventData) -> Vec<&'static str> {
    match data {
        EventData::TaskUpdated(TaskUpdated {
            of: _,
            title,
            description,
            priority,
            due_at,
        }) => [
            ("title", title.is_some()),
            ("description", description.is_some()),
            ("priority", priority.is_some()),
            ("due_at", due_at.is_some()),
        ]
        .into_iter()
        .filter_map(|(field, is_changed)| is_changed.then_some(field))
        .collect(),
        EventData::TaskParentChanged(_) => vec!["parent"],
        EventData::TaskStatusChanged(_) => vec!["status"],
        EventData::TaskLaneChanged(change) => {
            // Without a status here, `task.status_changed` gives it.
            let status = change.status.map(|_| "status");

            ["lane"].into_iter().chain(status).collect()
        }
        EventData::TaskLabelsChanged(_) => vec!["labels"],
        EventData::WorkspaceInitialized(_)
        | EventData::WorkspaceUpdated(_)
        | EventData::ActorCreated(_)
        | EventData::ActorUpdated(_)
        | EventData::ActorDeactivated(_)
        | EventData::ActorReactivated(_)
        | EventData::GrantGiven(_)
        | EventData::GrantRevoked(_)
        | EventData::TokenCreated(_)
        | EventData::TokenRevoked(_)
        | EventData::LabelCreated(_)
        | EventData::LabelUpdated(_)
        | EventData::LabelArchived(_)
        | EventData::LabelRestored(_)
        | EventData::LaneCreated(_)
        | EventData::LaneUpdated(_)
        | EventData::LaneArchived(_)
        | EventData::LaneRestored(_)
        | EventData::StatusCreated(_)
        | EventData::StatusUpdated(_)
        | EventData::StatusArchived(_)
        | EventData::StatusRestored(_)
        | EventData::ProjectCreated(_)
        | EventData::ProjectUpdated(_)
        | EventData::ProjectStatusChanged(_)
        | EventData::ProjectArchived(_)
        | EventData::ProjectRestored(_)
        | EventData::TaskCreated(_)
        | EventData::TaskBlocked(_)
        | EventData::TaskUnblocked(_)
        | EventData::TaskSubTasksClosed(_)
        | EventData::CommentAdded(_)
        | EventData::CommentEdited(_)
        | EventData::CommentMentioned(_)
        | EventData::QuestionAsked(_)
        | EventData::QuestionReplied(_)
        | EventData::ArtifactAdded(_)
        | EventData::ArtifactArchived(_)
        | EventData::ArtifactRestored(_)
        | EventData::RelationAdded(_)
        | EventData::RelationRemoved(_)
        // These give no version, so they are never a later change.
        | EventData::TaskTaken(_)
        | EventData::TaskReleased(..)
        | EventData::TaskAssigned(_)
        | EventData::TaskMetadataChanged(_) => Vec::new(),
    }
}

impl fmt::Display for ChangedTask {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            key,
            versions,
            changes,
            now,
            ..
        } = self;
        let VersionConflict { expected, current } = versions;
        let expected = expected.get();

        if changes.is_empty() {
            write!(formatter, "{key} never had the version {expected}.")?;
        } else {
            write!(formatter, "{key} changed after version {expected}.")?;
        }

        writeln!(formatter, " The current version is {}.", current.get())?;

        for change in changes {
            writeln!(
                formatter,
                "  {}, by {}, {} ago",
                change.fields.join(" and "),
                change.handle,
                length_to_text(change.occurred_at, *now)
            )?;
        }

        write!(
            formatter,
            "Read the task again before you change it: trasker task show {key}"
        )
    }
}

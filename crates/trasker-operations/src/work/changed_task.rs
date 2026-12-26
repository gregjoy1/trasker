#![warn(clippy::wildcard_enum_match_arm)]

use std::fmt;

use serde_json::{Value, json};
use trasker_domain::{
    ActorId, TaskId, Timestamp,
    access::Handle,
    events::{Event, EventData, TaskUpdated},
    work::{SavedTask, TaskKey, VersionConflict},
};

use super::task::time_text;
use crate::store::{Reader, StoreError};

/// What happened to a task after the version that a caller read. It never
/// contains a value, because the caller must read the task again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedTask {
    id: TaskId,
    key: TaskKey,
    versions: VersionConflict,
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
        let changes: Result<_, StoreError> = reader
            .task_events_after(id, versions.expected)?
            .iter()
            .filter(|event| event.data.versioned_task() == Some(id))
            .map(|event| LaterChange::load(reader, event))
            // A number from before the task existed is not one of its versions.
            .filter(|change| !matches!(change, Ok(change) if change.fields.is_empty()))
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
            task: _,
            lane: _,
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
        EventData::TaskStatusChanged(_) => vec!["status"],
        EventData::TaskLabelsChanged(_) => vec!["labels"],
        EventData::WorkspaceInitialized(_)
        | EventData::ActorCreated(_)
        | EventData::GrantGiven(_)
        | EventData::TokenCreated(_)
        | EventData::LabelCreated(_)
        | EventData::LabelUpdated(_)
        | EventData::LabelArchived(_)
        | EventData::LabelRestored(_)
        | EventData::LaneCreated(_)
        | EventData::StatusCreated(_)
        | EventData::TaskCreated(_)
        // It gives no version, so it is never a later change.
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
                "  {}, by {}, {}",
                change.fields.join(" and "),
                change.handle,
                age(change.occurred_at, *now)
            )?;
        }

        write!(
            formatter,
            "Read the task again before you change it: trasker task show {key}"
        )
    }
}

/// Says how long ago a time was. The clock of a server can move back, so a later
/// time counts as now.
fn age(time: Timestamp, now: Timestamp) -> String {
    const MINUTE: i64 = 60_000;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;

    let millis = now.unix_millis().saturating_sub(time.unix_millis());
    let (number, unit) = match millis {
        ..MINUTE => return "less than a minute ago".to_owned(),
        MINUTE..HOUR => (millis / MINUTE, "minute"),
        HOUR..DAY => (millis / HOUR, "hour"),
        DAY.. => (millis / DAY, "day"),
    };
    let plural = if number == 1 { "" } else { "s" };

    format!("{number} {unit}{plural} ago")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_age_uses_the_largest_unit_that_fits() {
        const SECOND: i64 = 1_000;

        for (seconds, expected) in [
            (-5, "less than a minute ago"),
            (59, "less than a minute ago"),
            (60, "1 minute ago"),
            (150, "2 minutes ago"),
            (3_600, "1 hour ago"),
            (86_399, "23 hours ago"),
            (172_800, "2 days ago"),
        ] {
            let time = Timestamp::from_unix_millis(0);
            let now = Timestamp::from_unix_millis(seconds * SECOND);

            assert_eq!(age(time, now), expected);
        }
    }
}

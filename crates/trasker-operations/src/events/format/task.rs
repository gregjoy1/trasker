//! The format of the events of a task.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use trasker_domain::{
    ActorId, LabelId, LaneId, LongText, Name, ProjectId, StatusId, TaskId, Timestamp,
    access::Origin,
    events::{
        AssignmentChange, EventData, Replaced, SameTypeStatus, TaskLabelsChanged, TaskLaneChanged,
        TaskMetadataChanged, TaskOfLane, TaskParentChanged, TaskProjectChanged, TaskStatusChanged,
        TaskUpdated,
    },
    flow::StatusType,
    work::{
        Assignment, Description, Hold, MetadataKey, ReleaseReason, StoredTask, Task, TaskKey, Title,
    },
};
use uuid::Uuid;

use super::{
    FormatError, StoredData, Values, created_name, only_lane, parse, read_name, read_optional_text,
    replaced, replaced_optional,
};
use crate::{metadata, stored_name::StoredName};

/// It has no `updated_at`, because that is the time of the event, and no version,
/// because that is the number of the event.
#[derive(Debug, Serialize, Deserialize)]
struct TaskChanges {
    key: Values<String>,
    title: Values<String>,
    description: Values<String>,
    /// It is empty if and only if the description is.
    description_origin: Values<String>,
    lane: Values<Uuid>,
    status: Values<Uuid>,
    status_type: Values<String>,
    parent: Values<Uuid>,
    project: Values<Uuid>,
    priority: Values<String>,
    labels: Values<Vec<Uuid>>,
    due_at: Values<i64>,
    origin: Values<String>,
    external_ref: Values<String>,
    metadata: Values<Map<String, Value>>,
    created_by: Values<Uuid>,
    created_at: Values<i64>,
}

/// A field that did not change is absent.
#[derive(Debug, Serialize, Deserialize)]
struct TaskContentChanges {
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<Values<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<Values<String>>,
    /// It comes with each new description, also if the origin stays the same.
    #[serde(skip_serializing_if = "Option::is_none")]
    description_origin: Option<Values<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    priority: Option<Values<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    due_at: Option<Values<i64>>,
}

#[derive(Debug, Serialize, Deserialize)]
struct TaskParentChanges {
    parent: Values<Uuid>,
}

#[derive(Debug, Serialize, Deserialize)]
struct TaskProjectChanges {
    project: Values<Uuid>,
}

#[derive(Debug, Serialize, Deserialize)]
struct TaskStatusChanges {
    status: Values<Uuid>,
    status_type: Values<String>,
}

/// If the type of the status also changes, `task.status_changed` has the status.
#[derive(Debug, Serialize, Deserialize)]
struct TaskLaneChanges {
    lane: Values<Uuid>,
    key: Values<String>,
    #[serde(flatten)]
    status: Option<TaskStatusChanges>,
}

/// A calculated value of a task. The event type already gives it, but a reader of
/// the changes needs no list of types.
#[derive(Debug, Serialize)]
struct TaskBlockedChanges {
    blocked: Values<bool>,
}

/// The same for the sub-tasks.
#[derive(Debug, Serialize)]
struct TaskSubTasksChanges {
    has_open_sub_tasks: Values<bool>,
}

#[derive(Debug, Serialize, Deserialize)]
struct TaskLabelsChanges {
    labels: Values<Vec<Uuid>>,
}

#[derive(Debug, Serialize, Deserialize)]
struct AssignmentChanges {
    assignee: Values<Uuid>,
    assignee_session: Values<String>,
    taken_at: Values<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ReleaseChanges {
    #[serde(flatten)]
    assignment: AssignmentChanges,
    reason: Values<String>,
}

/// It has only the keys that changed. A value is `null` if the key was or is
/// empty.
#[derive(Debug, Serialize, Deserialize)]
struct TaskMetadataChanges {
    metadata: Values<BTreeMap<String, Value>>,
}

pub(super) fn encode_created(task: &Task) -> serde_json::Result<String> {
    serde_json::to_string(&TaskChanges {
        key: Values::created(task.key().to_string()),
        title: Values::created(task.title().to_string()),
        description: Values::created_optional(
            task.description()
                .map(|description| description.text.to_string()),
        ),
        description_origin: Values::created_optional(
            task.description()
                .map(|description| description.origin.stored_name().to_owned()),
        ),
        lane: Values::created(task.lane().as_uuid()),
        status: Values::created(task.status().as_uuid()),
        status_type: created_name(task.status_type()),
        parent: Values::created_optional(task.parent().map(TaskId::as_uuid)),
        project: Values::created_optional(task.project().map(ProjectId::as_uuid)),
        priority: created_name(task.priority()),
        labels: Values::created(uuids(task.labels())),
        due_at: Values::created_optional(task.due_at().map(Timestamp::unix_millis)),
        origin: created_name(task.origin()),
        external_ref: Values::created_optional(task.external_ref().map(ToString::to_string)),
        metadata: Values::created(metadata::to_json(task.metadata())),
        created_by: Values::created(task.created_by().as_uuid()),
        created_at: Values::created(task.created_at().unix_millis()),
    })
}

pub(super) fn encode_updated(change: &TaskUpdated) -> serde_json::Result<String> {
    serde_json::to_string(&TaskContentChanges {
        title: change
            .title
            .as_ref()
            .map(|title| replaced(title, ToString::to_string)),
        description: change
            .description
            .as_ref()
            .map(|description| replaced_optional(description, |value| value.text.to_string())),
        description_origin: change.description.as_ref().map(|description| {
            replaced_optional(description, |value| value.origin.stored_name().to_owned())
        }),
        priority: change
            .priority
            .as_ref()
            .map(|priority| replaced(priority, |value| value.stored_name().to_owned())),
        due_at: change
            .due_at
            .as_ref()
            .map(|due_at| replaced_optional(due_at, |time| time.unix_millis())),
    })
}

pub(super) fn encode_parent_changed(change: &TaskParentChanged) -> serde_json::Result<String> {
    serde_json::to_string(&TaskParentChanges {
        parent: replaced_optional(&change.parent, |parent| parent.as_uuid()),
    })
}

pub(super) fn encode_project_changed(change: &TaskProjectChanged) -> serde_json::Result<String> {
    serde_json::to_string(&TaskProjectChanges {
        project: replaced_optional(&change.project, |project| project.as_uuid()),
    })
}

pub(super) fn encode_status_changed(change: &TaskStatusChanged) -> serde_json::Result<String> {
    serde_json::to_string(&TaskStatusChanges {
        status: replaced(&change.status, |status| status.as_uuid()),
        status_type: replaced(&change.status_type, |value| value.stored_name().to_owned()),
    })
}

pub(super) fn encode_lane_changed(change: &TaskLaneChanged) -> serde_json::Result<String> {
    serde_json::to_string(&TaskLaneChanges {
        lane: replaced(&change.lane, |lane| lane.as_uuid()),
        key: replaced(&change.key, ToString::to_string),
        status: change.status.map(|change| TaskStatusChanges {
            status: replaced(&change.status, |status| status.as_uuid()),
            status_type: same_type(change.status_type),
        }),
    })
}

fn same_type(status_type: StatusType) -> Values<String> {
    let name = status_type.stored_name().to_owned();

    Values {
        old: Some(name.clone()),
        new: Some(name),
    }
}

pub(super) fn encode_blocked(is_blocked: bool) -> serde_json::Result<String> {
    serde_json::to_string(&TaskBlockedChanges {
        blocked: Values {
            old: Some(!is_blocked),
            new: Some(is_blocked),
        },
    })
}

pub(super) fn encode_labels_changed(change: &TaskLabelsChanged) -> serde_json::Result<String> {
    serde_json::to_string(&TaskLabelsChanges {
        labels: replaced(&change.labels, uuids),
    })
}

fn uuids(labels: &BTreeSet<LabelId>) -> Vec<Uuid> {
    labels.iter().map(|label| label.as_uuid()).collect()
}

fn labels(ids: Vec<Uuid>) -> BTreeSet<LabelId> {
    ids.into_iter().map(LabelId::new).collect()
}

pub(super) fn encode_assignment(change: &AssignmentChange) -> serde_json::Result<String> {
    serde_json::to_string(&assignment_changes(change))
}

pub(super) fn encode_released(
    change: &AssignmentChange,
    reason: Option<&ReleaseReason>,
) -> serde_json::Result<String> {
    serde_json::to_string(&ReleaseChanges {
        assignment: assignment_changes(change),
        reason: Values::created_optional(reason.map(ToString::to_string)),
    })
}

fn assignment_changes(change: &AssignmentChange) -> AssignmentChanges {
    let Replaced { old, new } = &change.assignment;
    let assignee =
        |value: &Option<Assignment>| value.as_ref().map(|value| value.assignee.as_uuid());
    let hold = |value: &Option<Assignment>| value.as_ref().and_then(|value| value.hold.clone());
    let session = |hold: &Option<Hold>| Some(hold.as_ref()?.session.as_ref()?.to_string());
    let taken_at = |hold: &Option<Hold>| hold.as_ref().map(|hold| hold.taken_at.unix_millis());
    let (old_hold, new_hold) = (hold(old), hold(new));

    AssignmentChanges {
        assignee: Values {
            old: assignee(old),
            new: assignee(new),
        },
        assignee_session: Values {
            old: session(&old_hold),
            new: session(&new_hold),
        },
        taken_at: Values {
            old: taken_at(&old_hold),
            new: taken_at(&new_hold),
        },
    }
}

pub(super) fn encode_metadata_changed(change: &TaskMetadataChanged) -> serde_json::Result<String> {
    let Replaced { old, new } = metadata::changes_to_json(&change.changes);

    serde_json::to_string(&TaskMetadataChanges {
        metadata: Values {
            old: Some(old),
            new: Some(new),
        },
    })
}

pub(super) fn encode_sub_tasks_closed() -> serde_json::Result<String> {
    serde_json::to_string(&TaskSubTasksChanges {
        has_open_sub_tasks: Values {
            old: Some(true),
            new: Some(false),
        },
    })
}

/// Reads the task of a calculated event.
pub(super) fn decode_task_of_lane(stored: &StoredData) -> Result<TaskOfLane, FormatError> {
    Ok(TaskOfLane {
        task: TaskId::new(stored.subject),
        lane: only_lane(stored)?,
    })
}

pub(super) fn decode_created(stored: &StoredData) -> Result<EventData, FormatError> {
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
        description: description(changes.description.new, changes.description_origin.new)?,
        lane: changes.lane.read("lane", |id| Some(LaneId::new(id)))?,
        status: changes
            .status
            .read("status", |id| Some(StatusId::new(id)))?,
        status_type: read_name(changes.status_type, "status_type")?,
        parent: changes.parent.new.map(TaskId::new),
        project: changes.project.new.map(ProjectId::new),
        priority: read_name(changes.priority, "priority")?,
        labels: changes.labels.read("labels", |ids| Some(labels(ids)))?,
        due_at: changes.due_at.new.map(Timestamp::from_unix_millis),
        assignment: None,
        origin: read_name(changes.origin, "origin")?,
        external_ref: read_optional_text(changes.external_ref, "external_ref")?,
        metadata: changes.metadata.read("metadata", metadata::from_json)?,
        created_by: changes
            .created_by
            .read("created_by", |id| Some(ActorId::new(id)))?,
        created_at,
        updated_at: created_at,
    })))
}

fn description(
    text: Option<String>,
    origin: Option<String>,
) -> Result<Option<Description>, FormatError> {
    let origin = origin
        .map(|name| Origin::from_stored_name(&name).ok_or(FormatError::Field("description_origin")))
        .transpose()?;

    match (text, origin) {
        (Some(text), Some(origin)) => Ok(Some(Description {
            text: LongText::new(text).map_err(|_| FormatError::Field("description"))?,
            origin,
        })),
        (None, None) => Ok(None),
        (Some(_), None) | (None, Some(_)) => Err(FormatError::Field("description_origin")),
    }
}

pub(super) fn decode_updated(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: TaskContentChanges = parse(stored)?;

    Ok(EventData::TaskUpdated(TaskUpdated {
        of: decode_task_of_lane(stored)?,
        title: changes
            .title
            .map(|values| values.read_both("title", |title| Title::new(title).ok()))
            .transpose()?,
        description: changes
            .description
            .map(|text| {
                let origin = changes
                    .description_origin
                    .ok_or(FormatError::Field("description_origin"))?;

                Ok::<_, FormatError>(Replaced {
                    old: description(text.old, origin.old)?,
                    new: description(text.new, origin.new)?,
                })
            })
            .transpose()?,
        priority: changes
            .priority
            .map(|values| values.read_both("priority", |name| StoredName::from_stored_name(&name)))
            .transpose()?,
        due_at: changes
            .due_at
            .map(|values| {
                values.read_both_optional("due_at", |millis| {
                    Some(Timestamp::from_unix_millis(millis))
                })
            })
            .transpose()?,
    }))
}

pub(super) fn decode_parent_changed(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: TaskParentChanges = parse(stored)?;

    Ok(EventData::TaskParentChanged(TaskParentChanged {
        of: decode_task_of_lane(stored)?,
        parent: changes
            .parent
            .read_both_optional("parent", |id| Some(TaskId::new(id)))?,
    }))
}

pub(super) fn decode_project_changed(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: TaskProjectChanges = parse(stored)?;

    Ok(EventData::TaskProjectChanged(TaskProjectChanged {
        of: decode_task_of_lane(stored)?,
        project: changes
            .project
            .read_both_optional("project", |id| Some(ProjectId::new(id)))?,
    }))
}

pub(super) fn decode_status_changed(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: TaskStatusChanges = parse(stored)?;

    Ok(EventData::TaskStatusChanged(TaskStatusChanged {
        of: decode_task_of_lane(stored)?,
        status: changes
            .status
            .read_both("status", |id| Some(StatusId::new(id)))?,
        status_type: changes
            .status_type
            .read_both("status_type", |name| StoredName::from_stored_name(&name))?,
    }))
}

pub(super) fn decode_lane_changed(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: TaskLaneChanges = parse(stored)?;
    let status = changes
        .status
        .map(|changes| {
            Ok::<_, FormatError>(SameTypeStatus {
                status: changes
                    .status
                    .read_both("status", |id| Some(StatusId::new(id)))?,
                status_type: read_name(changes.status_type, "status_type")?,
            })
        })
        .transpose()?;

    Ok(EventData::TaskLaneChanged(TaskLaneChanged {
        task: TaskId::new(stored.subject),
        lane: changes.lane.read_both("lane", |id| Some(LaneId::new(id)))?,
        key: changes
            .key
            .read_both("key", |key| TaskKey::parse(&key).ok())?,
        status,
    }))
}

pub(super) fn decode_labels_changed(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: TaskLabelsChanges = parse(stored)?;

    Ok(EventData::TaskLabelsChanged(TaskLabelsChanged {
        of: decode_task_of_lane(stored)?,
        labels: changes
            .labels
            .read_both("labels", |ids| Some(labels(ids)))?,
    }))
}

pub(super) fn decode_assignment(stored: &StoredData) -> Result<AssignmentChange, FormatError> {
    assignment_change(stored, parse(stored)?)
}

pub(super) fn decode_released(stored: &StoredData) -> Result<EventData, FormatError> {
    let ReleaseChanges { assignment, reason } = parse(stored)?;

    Ok(EventData::TaskReleased(
        assignment_change(stored, assignment)?,
        read_optional_text(reason, "reason")?,
    ))
}

fn assignment_change(
    stored: &StoredData,
    changes: AssignmentChanges,
) -> Result<AssignmentChange, FormatError> {
    let AssignmentChanges {
        assignee,
        assignee_session,
        taken_at,
    } = changes;

    Ok(AssignmentChange {
        of: decode_task_of_lane(stored)?,
        assignment: Replaced {
            old: assignment(assignee.old, assignee_session.old, taken_at.old)?,
            new: assignment(assignee.new, assignee_session.new, taken_at.new)?,
        },
    })
}

fn assignment(
    assignee: Option<Uuid>,
    session: Option<String>,
    taken_at: Option<i64>,
) -> Result<Option<Assignment>, FormatError> {
    let session = session
        .map(Name::new)
        .transpose()
        .map_err(|_| FormatError::Field("assignee_session"))?;

    Ok(assignee.map(|assignee| Assignment {
        assignee: ActorId::new(assignee),
        hold: taken_at.map(|taken_at| Hold {
            session,
            taken_at: Timestamp::from_unix_millis(taken_at),
        }),
    }))
}

pub(super) fn decode_metadata_changed(stored: &StoredData) -> Result<EventData, FormatError> {
    const FIELD: &str = "metadata";

    let changes: TaskMetadataChanges = parse(stored)?;
    let Replaced { mut old, new } = changes.metadata.read_both(FIELD, Some)?;
    let changes: Option<BTreeMap<_, _>> = new
        .into_iter()
        .map(|(key, new)| {
            let old = old.remove(&key)?;
            let values = Replaced {
                old: metadata::optional_from_json(old)?,
                new: metadata::optional_from_json(new)?,
            };

            Some((MetadataKey::new(key).ok()?, values))
        })
        .collect();

    Ok(EventData::TaskMetadataChanged(TaskMetadataChanged {
        of: decode_task_of_lane(stored)?,
        changes: changes.ok_or(FormatError::Field(FIELD))?,
    }))
}

use trasker_domain::{
    LongText,
    events::EventNumber,
    flow::StatusChoice,
    work::{
        LabelChoice, SavedTask, SetStatusError, TaskUpdate, Title, UpdateTaskError, VersionConflict,
    },
};
use trasker_protocol::{self as protocol, TaskOrKey, time_from_text};

use super::{
    ChangedTask,
    holder::{ExpectedHolder, holder_refused},
    label::{label_choices, label_error, visible_labels},
    relation::{blockers_after, follow_mentions},
    task::{requested_priority, status_choice, status_unknown, task_reference},
};
use crate::{
    Answer, Context, Credentials, OperationError, TaskReference,
    caller::Caller,
    fields::{Fields, FromFields, Problem},
    store::{Change, Reader},
};

/// The checked form of [`protocol::UpdateTask`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct UpdateTask {
    pub task: TaskReference,
    pub version: EventNumber,
    pub values: TaskUpdate,
}

impl FromFields for UpdateTask {
    type Call = protocol::UpdateTask;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        fields.refuse_removal("title");
        fields.refuse_removal("priority");

        let task = task_reference(fields);
        let version = fields.version();
        let title = fields.optional("title", Title::new);
        let description = fields.edit("description", LongText::new);
        let priority = fields.one_of("priority");
        let due_at = fields.edit("due_at", |text| time_from_text(&text));
        let add_labels = label_choices(fields, "add_labels");
        let remove_labels = label_choices(fields, "remove_labels");

        if let (Some(add), Some(remove)) = (&add_labels, &remove_labels)
            && remove.iter().any(|label| is_in(label, add))
        {
            let problem = Problem::new("has a label that add_labels also has, so select one");

            fields.refuse("remove_labels", problem);
        }

        Some(Self {
            task: task?,
            version: version?,
            values: TaskUpdate {
                title: title?,
                description: description?,
                priority: priority?.map(requested_priority),
                due_at: due_at?,
                add_labels: add_labels?,
                remove_labels: remove_labels?,
            },
        })
    }
}

/// It cannot compare a name with an identifier. The domain then removes the
/// label.
fn is_in(label: &LabelChoice, labels: &[LabelChoice]) -> bool {
    labels.iter().any(|other| match (label, other) {
        (LabelChoice::Name(name), LabelChoice::Name(other)) => name.is_same_name(other),
        _ => label == other,
    })
}

/// Changes the content of a task.
pub fn update_task(
    context: Context<'_>,
    credentials: &Credentials,
    request: UpdateTask,
) -> Answer<TaskOrKey> {
    context.command(credentials, request, |reader, caller, request| {
        let (task, permit) = caller.task(reader, &request.task)?;
        let labels = visible_labels(reader, caller)?;
        let new_state = task
            .update(request.version, request.values, &labels, caller.now)
            .map_err(|error| match error {
                UpdateTaskError::VersionConflict(conflict) => {
                    version_conflict(reader, caller, &task, conflict)
                }
                UpdateTaskError::Label(error) => label_error(error),
            })?;

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Task(new_state.clone()));

        if new_state.object().description() != task.task.description() {
            follow_mentions(context, reader, caller, new_state.object(), &mut changes)?;
        }

        Ok((changes, task.task.id()))
    })
}

/// The checked form of [`protocol::SetTaskStatus`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct SetTaskStatus {
    pub task: TaskReference,
    pub version: EventNumber,
    pub status: StatusChoice,
    /// Releases the task too, if it still has this holder.
    pub release: Option<ExpectedHolder>,
}

impl FromFields for SetTaskStatus {
    type Call = protocol::SetTaskStatus;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let task = task_reference(fields);
        let version = fields.version();
        let status = status_choice(fields);
        let release = match fields.choice("release") {
            Some(true) => ExpectedHolder::from_fields(fields).map(Some),
            Some(false) => Some(None),
            None => None,
        };

        if let Some(None) = status {
            fields.refuse("status", Problem::new("or status_type is necessary"));
        }

        Some(Self {
            task: task?,
            version: version?,
            status: status??,
            release: release?,
        })
    }
}

/// Moves a task to a different status of its lane.
pub fn set_task_status(
    context: Context<'_>,
    credentials: &Credentials,
    request: SetTaskStatus,
) -> Answer<TaskOrKey> {
    context.command(credentials, request, |reader, caller, request| {
        let (task, permit) = caller.task(reader, &request.task)?;
        let statuses = reader.lane_statuses(task.task.lane())?;
        let mut blockers = blockers_after(reader, task.task.id())?;
        let SetTaskStatus {
            version,
            status,
            release,
            ..
        } = request;
        let moved = match release {
            Some(expected) => {
                let check = expected.check(reader, caller)?;

                task.set_status_and_release(
                    version,
                    status,
                    &statuses,
                    &mut blockers,
                    &check,
                    caller.now,
                )
            }
            None => task.set_status(version, status, &statuses, &mut blockers, caller.now),
        };
        let new_state = moved.map_err(|error| match error {
            SetStatusError::VersionConflict(conflict) => {
                version_conflict(reader, caller, &task, conflict)
            }
            SetStatusError::StatusUnknown(unknown) => status_unknown(unknown),
            SetStatusError::Holder(error) => holder_refused(reader, caller, &task.task, error),
        })?;

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Task(new_state));

        Ok((changes, task.task.id()))
    })
}

/// The error for a caller that read a different version.
pub(super) fn version_conflict(
    reader: &dyn Reader,
    caller: &Caller,
    task: &SavedTask,
    conflict: VersionConflict,
) -> OperationError {
    match ChangedTask::load(reader, task, conflict, caller.now) {
        Ok(changed) => OperationError::VersionConflict(Box::new(changed)),
        Err(error) => error.into(),
    }
}

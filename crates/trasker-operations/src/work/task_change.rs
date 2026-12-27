use trasker_domain::{
    Edit, LongText,
    events::EventNumber,
    flow::StatusChoice,
    work::{
        SavedTask, SetStatusError, SubTaskChoice, TaskUpdate, Title, UpdateTaskError,
        VersionConflict,
    },
};
use trasker_protocol::{self as protocol, TaskOrKey, time_from_text};

use super::{
    ChangedTask,
    holder::{ExpectedHolder, holder_refused},
    label::{label_choices, label_error, visible_labels},
    relation::{follow_mentions, loop_error},
    sub_tasks::{OpenWork, Refusal, new_parent, open_beside, parent_closed, status_facts},
    task::{requested_priority, status_choice, task_reference},
};
use crate::{
    Answer, Context, OperationError, ProjectReference, Sender, TaskReference,
    caller::Caller,
    collaboration::keys_in_comments,
    fields::{Fields, FromFields, Problem},
    flow::status_error,
    store::{Change, Reader},
};

/// The checked form of [`protocol::UpdateTask`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct UpdateTask {
    pub task: TaskReference,
    pub version: EventNumber,
    /// It has no parent and no project, because the request only names them.
    pub values: TaskUpdate,
    pub parent: Edit<TaskReference>,
    pub project: Edit<ProjectReference>,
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
        let parent = fields.edit("parent", TaskReference::of_task);
        let project = fields.edit("project", ProjectReference::of_project);
        let add_labels = label_choices(fields, "add_labels");
        let remove_labels = label_choices(fields, "remove_labels");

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
                parent: Edit::Keep,
                project: Edit::Keep,
            },
            parent: parent?,
            project: project?,
        })
    }
}

/// Changes the content of a task.
pub fn update_task(
    context: Context<'_>,
    sender: &Sender,
    request: UpdateTask,
) -> Answer<TaskOrKey> {
    context.command(sender, request, |reader, caller, request| {
        let (task, permit) = caller.task(reader, &request.task)?;
        let labels = visible_labels(reader, caller)?;
        let values = TaskUpdate {
            parent: new_parent(reader, caller, &request.parent)?,
            project: match &request.project {
                Edit::Set(project) => Edit::Set(caller.project_for_task(reader, project)?),
                Edit::Clear => Edit::Clear,
                Edit::Keep => Edit::Keep,
            },
            ..request.values
        };
        let open = open_beside(reader, &task.task)?;
        let new_state = task
            .update(
                request.version,
                values,
                caller.origin,
                &labels,
                open,
                caller.now,
            )
            .map_err(|error| match error {
                UpdateTaskError::VersionConflict(conflict) => {
                    version_conflict(reader, caller, &task, conflict)
                }
                UpdateTaskError::Label(error) => label_error(error),
                UpdateTaskError::Loop(found) => loop_error(reader, caller, &found),
                UpdateTaskError::ParentClosed(error) => parent_closed(reader, error),
                UpdateTaskError::ProjectArchived(error) => error.into(),
            })?;

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Task(new_state.clone()));

        if new_state.object().description() != task.task.description() {
            follow_mentions(
                context,
                reader,
                caller,
                new_state.object(),
                &new_state.object().mentioned_keys(),
                &keys_in_comments(reader, task.task.id(), None)?,
                &mut changes,
            )?;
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
    pub sub_tasks: SubTaskChoice,
    /// Releases the task too, if it still has this holder.
    pub release: Option<ExpectedHolder>,
}

impl FromFields for SetTaskStatus {
    type Call = protocol::SetTaskStatus;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let task = task_reference(fields);
        let version = fields.version();
        let status = status_choice(fields);
        let sub_tasks = sub_task_choice(fields);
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
            sub_tasks: sub_tasks?,
            release: release?,
        })
    }
}

pub(super) fn sub_task_choice(fields: &mut Fields) -> Option<SubTaskChoice> {
    let cancels = fields.choice("cancel_sub_tasks")?;

    Some(if cancels {
        SubTaskChoice::Cancel
    } else {
        SubTaskChoice::Keep
    })
}

/// Moves a task to a different status of its lane.
pub fn set_task_status(
    context: Context<'_>,
    sender: &Sender,
    request: SetTaskStatus,
) -> Answer<TaskOrKey> {
    context.command(sender, request, |reader, caller, request| {
        let (task, permit) = caller.task(reader, &request.task)?;
        let open_sub_tasks = reader.open_sub_tasks(task.task.id())?;
        let SetTaskStatus {
            version,
            status,
            sub_tasks,
            release,
            ..
        } = request;
        let lane = task.task.lane();
        // The domain refuses a status that is unknown or archived, so it cancels
        // nothing.
        let sub_tasks = status
            .select(lane, &reader.lane_statuses(lane)?)
            .map_or(SubTaskChoice::Keep, |status| {
                sub_tasks.for_status_type(status.status_type())
            });

        let facts = status_facts(reader, caller, &task.task, &open_sub_tasks, sub_tasks)?;
        let moved = match release {
            Some(expected) => {
                let check = expected.check(reader, caller)?;

                task.set_status_and_release(version, &status, sub_tasks, facts, &check, caller.now)
            }
            None => task.set_status(version, &status, sub_tasks, facts, caller.now),
        };
        let moved =
            moved.map_err(|error| status_refused(reader, caller, &task, &open_sub_tasks, error))?;

        let mut changes = permit.changes();

        changes.add_changed_status(context.ids, moved);

        Ok((changes, task.task.id()))
    })
}

/// The error for a task that does not get a status.
pub(super) fn status_refused(
    reader: &dyn Reader,
    caller: &Caller,
    task: &SavedTask,
    open_sub_tasks: &[SavedTask],
    error: SetStatusError,
) -> OperationError {
    match error {
        SetStatusError::VersionConflict(conflict) => {
            version_conflict(reader, caller, task, conflict)
        }
        SetStatusError::Status(error) => status_error(error),
        SetStatusError::Holder(error) => holder_refused(reader, caller, &task.task, error),
        SetStatusError::ParentClosed(error) => parent_closed(reader, error),
        SetStatusError::SubTasksOpen { can_cancel } => {
            let refusal = if can_cancel {
                Refusal::CanCancel
            } else {
                Refusal::MustClose
            };
            let open = OpenWork::new(caller, &task.task, open_sub_tasks, refusal);

            OperationError::SubTasksOpen(Box::new(open))
        }
        SetStatusError::AlreadyInLane => OperationError::AlreadyInLane(task.task.key().clone()),
    }
}

/// The error for a caller that read a different version.
pub(super) fn version_conflict(
    reader: &dyn Reader,
    caller: &Caller,
    task: &SavedTask,
    conflict: VersionConflict,
) -> OperationError {
    match ChangedTask::load(reader, caller, task, conflict) {
        Ok(changed) => OperationError::VersionConflict(Box::new(changed)),
        Err(error) => error.into(),
    }
}

use std::{
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    fmt,
};

use serde_json::{Value, json};
use trasker_domain::{
    Edit, TaskId,
    access::{Guarded, Level, Scope},
    work::{
        Blockers, NewParent, OpenSubTasks, ParentClosed, SavedTask, StatusFacts, SubTaskChoice,
        Task, TaskKey,
    },
};

use super::relation::know_blockers_after;
use crate::{
    OperationError, TaskReference,
    caller::Caller,
    store::{Reader, StoreError},
};

/// The open sub-tasks that stop a new status of their parent, for a caller that
/// cannot always read them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenWork {
    parent: TaskKey,
    /// A task that the caller cannot read has only its key.
    sub_tasks: Vec<(TaskKey, Option<TaskId>)>,
    /// The sub-tasks of sub-tasks that the caller cannot read. Not even their
    /// keys are here.
    hidden: usize,
    refusal: Refusal,
}

/// What the caller can do about the open sub-tasks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// Close them first.
    MustClose,
    /// Close them first, or cancel them together with their parent.
    CanCancel,
    /// It wants to cancel tasks that it cannot see, and cannot change.
    NeedsWork,
}

impl OpenWork {
    /// `sub_tasks` has the open sub-tasks at all depths.
    pub(super) fn new(
        caller: &Caller,
        parent: &Task,
        sub_tasks: &[SavedTask],
        refusal: Refusal,
    ) -> Self {
        let (shown, hidden): (Vec<_>, Vec<_>) = sub_tasks.iter().partition(|sub_task| {
            sub_task.is_visible(&caller.access) || sub_task.task.parent() == Some(parent.id())
        });

        Self {
            parent: parent.key().clone(),
            sub_tasks: shown
                .into_iter()
                .map(|sub_task| {
                    let id = sub_task
                        .is_visible(&caller.access)
                        .then(|| sub_task.task.id());

                    (sub_task.task.key().clone(), id)
                })
                .collect(),
            hidden: hidden.len(),
            refusal,
        }
    }

    /// The facts for programs.
    pub(crate) fn details(&self) -> [(&'static str, Value); 3] {
        let sub_tasks = self
            .sub_tasks
            .iter()
            .map(|(key, id)| json!({"key": key.to_string(), "id": id.map(TaskId::as_uuid)}));

        [
            ("task", self.parent.to_string().into()),
            ("sub_tasks", sub_tasks.collect()),
            ("hidden_sub_tasks", self.hidden.into()),
        ]
    }
}

impl fmt::Display for OpenWork {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            parent,
            sub_tasks,
            hidden,
            refusal,
        } = self;
        let keys: Vec<_> = sub_tasks.iter().map(|(key, _)| key.to_string()).collect();

        write!(
            formatter,
            "{parent} has open sub-tasks: {}",
            keys.join(", ")
        )?;

        if *hidden > 0 {
            write!(formatter, ", and {hidden} more that you cannot read")?;
        }

        formatter.write_str(match refusal {
            Refusal::MustClose => ". Close the sub-tasks first.",
            Refusal::CanCancel => {
                ". Close the sub-tasks first, or cancel them with the same command: \
                 --cancel-sub-tasks"
            }
            Refusal::NeedsWork => {
                ". To cancel them, you need the level work on each one. Stop, and ask an admin."
            }
        })
    }
}

/// Loads the facts for a new status of a task. Only if the caller chose to cancel
/// the sub-tasks, it checks the access to them, and loads the facts about them.
pub(super) fn status_facts(
    reader: &dyn Reader,
    caller: &Caller,
    task: &Task,
    sub_tasks: &[SavedTask],
    choice: SubTaskChoice,
) -> Result<StatusFacts, OperationError> {
    if choice == SubTaskChoice::Cancel {
        check_cancel(reader, caller, task, sub_tasks)?;
    }

    let sub_tasks: Vec<_> = sub_tasks.iter().map(|saved| saved.task.clone()).collect();
    let parent = task
        .parent()
        .map(|parent| stored_parent(reader, parent))
        .transpose()?;
    let mut open = OpenSubTasks::default();

    if let Some(parent) = &parent {
        open.know(parent, reader.open_sub_task_ids(parent.id())?);
    }

    let to_cancel = match choice {
        SubTaskChoice::Keep => &[],
        SubTaskChoice::Cancel => sub_tasks.as_slice(),
    };
    let mut by_parent = BTreeMap::<_, Vec<_>>::new();

    for sub_task in to_cancel {
        by_parent
            .entry(sub_task.parent())
            .or_default()
            .push(sub_task.id());
    }

    let mut statuses = BTreeMap::new();
    let mut blockers = Blockers::default();

    for moved in to_cancel.iter().chain([task]) {
        let direct = by_parent.remove(&Some(moved.id())).unwrap_or_default();

        open.know(moved, direct);
        know_blockers_after(reader, &mut blockers, moved.id())?;

        if let Entry::Vacant(entry) = statuses.entry(moved.lane()) {
            entry.insert(reader.lane_statuses(moved.lane())?);
        }
    }

    Ok(StatusFacts {
        statuses,
        parent,
        sub_tasks,
        blockers,
        open,
    })
}

/// Checks that the caller has `work` on each sub-task that it wants to cancel.
/// An error names no lane that the caller cannot see.
fn check_cancel(
    reader: &dyn Reader,
    caller: &Caller,
    parent: &Task,
    sub_tasks: &[SavedTask],
) -> Result<(), OperationError> {
    let (visible, hidden): (Vec<_>, Vec<_>) = sub_tasks
        .iter()
        .partition(|sub_task| sub_task.is_visible(&caller.access));
    let lanes: BTreeSet<_> = visible
        .into_iter()
        .map(|sub_task| sub_task.task.lane())
        .collect();

    for lane in lanes {
        let _permit = caller.check_level(reader, Level::Work, Scope::Lane(lane))?;
    }

    if hidden.is_empty() {
        Ok(())
    } else {
        let open = OpenWork::new(caller, parent, sub_tasks, Refusal::NeedsWork);

        Err(OperationError::SubTasksOpen(Box::new(open)))
    }
}

/// Loads the parent that a request names, for a caller with `work` on it.
pub(super) fn requested_parent(
    reader: &dyn Reader,
    caller: &Caller,
    parent: &TaskReference,
) -> Result<Task, OperationError> {
    let parent = caller.readable_task(reader, parent)?;
    let _permit = caller.check_level(reader, Level::Work, parent.scope())?;

    Ok(parent.task)
}

/// The same for a change of a task, together with the facts for its check.
pub(super) fn new_parent(
    reader: &dyn Reader,
    caller: &Caller,
    parent: &Edit<TaskReference>,
) -> Result<Edit<NewParent>, OperationError> {
    Ok(match parent {
        Edit::Keep => Edit::Keep,
        Edit::Clear => Edit::Clear,
        Edit::Set(parent) => {
            let task = requested_parent(reader, caller, parent)?;
            let ancestors = reader.parents_above(task.id())?;

            Edit::Set(NewParent { task, ancestors })
        }
    })
}

/// The open sub-tasks of the parent that a task has now.
pub(super) fn open_beside(reader: &dyn Reader, task: &Task) -> Result<OpenSubTasks, StoreError> {
    let mut open = OpenSubTasks::default();

    if let Some(parent) = task.parent() {
        open.know(
            &stored_parent(reader, parent)?,
            reader.open_sub_task_ids(parent)?,
        );
    }

    Ok(open)
}

/// The error for an open task below a closed parent. A caller that can read a
/// sub-task can always know the key of its parent.
pub(super) fn parent_closed(
    reader: &dyn Reader,
    ParentClosed(parent): ParentClosed,
) -> OperationError {
    match stored_parent(reader, parent) {
        Ok(parent) => OperationError::ParentClosed(parent.key().clone()),
        Err(error) => error.into(),
    }
}

pub(super) fn stored_parent(reader: &dyn Reader, parent: TaskId) -> Result<Task, StoreError> {
    reader
        .task(parent)?
        .map(|saved| saved.task)
        .ok_or_else(|| StoreError::Damaged(format!("the parent {parent} is missing")))
}

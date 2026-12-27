use std::collections::BTreeMap;

use super::Task;
use crate::{
    LaneId, TaskId,
    events::{EventData, TaskOfLane, TaskStatusChanged},
    flow::StatusType,
};

/// The blockers of the tasks that a command can block or unblock. They follow
/// the changes of the command, so that only the first open blocker and the end
/// of the last one give an event.
#[derive(Clone, Debug, Default)]
pub struct Blockers(BTreeMap<TaskId, BlockedTask>);

#[derive(Clone, Debug)]
struct BlockedTask {
    lane: LaneId,
    /// Each task with a `blocks` relation to this one, and whether it is open.
    blockers: BTreeMap<TaskId, bool>,
}

impl BlockedTask {
    fn is_blocked(&self) -> bool {
        self.blockers.values().any(|is_open| *is_open)
    }
}

impl Blockers {
    /// Adds the facts of one task before the command: all its blockers, with the
    /// types of their statuses. For a task that is already known, nothing
    /// changes, because the command can have changed it.
    pub fn know(&mut self, task: &Task, blockers: impl IntoIterator<Item = (TaskId, StatusType)>) {
        let blockers = blockers
            .into_iter()
            .map(|(blocker, status_type)| (blocker, !status_type.is_closed()))
            .collect();
        let lane = task.lane();

        self.0
            .entry(task.id())
            .or_insert(BlockedTask { lane, blockers });
    }

    pub(super) fn add(&mut self, blocker: &Task, task: &Task) -> Option<EventData> {
        let facts = self.0.entry(task.id()).or_insert_with(|| BlockedTask {
            lane: task.lane(),
            blockers: BTreeMap::new(),
        });

        change(task.id(), facts, |blockers| {
            blockers.insert(blocker.id(), !blocker.status_type().is_closed());
        })
    }

    pub(super) fn remove(&mut self, blocker: TaskId, task: TaskId) -> Option<EventData> {
        change(task, self.0.get_mut(&task)?, |blockers| {
            blockers.remove(&blocker);
        })
    }

    /// Follows a new status of a blocker.
    pub(super) fn follow(&mut self, moved: &TaskStatusChanged) -> Vec<EventData> {
        let is_open = !moved.status_type.new.is_closed();

        self.0
            .iter_mut()
            .filter_map(|(task, blocked)| {
                change(*task, blocked, |blockers| {
                    if let Some(blocker) = blockers.get_mut(&moved.of.task) {
                        *blocker = is_open;
                    }
                })
            })
            .collect()
    }
}

/// Changes the blockers of a task, and gives the event if the task is now
/// blocked or no longer blocked.
fn change(
    task: TaskId,
    blocked: &mut BlockedTask,
    edit: impl FnOnce(&mut BTreeMap<TaskId, bool>),
) -> Option<EventData> {
    let was_blocked = blocked.is_blocked();

    edit(&mut blocked.blockers);

    let task = TaskOfLane {
        task,
        lane: blocked.lane,
    };

    match (was_blocked, blocked.is_blocked()) {
        (false, true) => Some(EventData::TaskBlocked(task)),
        (true, false) => Some(EventData::TaskUnblocked(task)),
        _ => None,
    }
}

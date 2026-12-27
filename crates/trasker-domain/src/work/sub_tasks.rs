use std::collections::{BTreeMap, BTreeSet};

use thiserror::Error;

use super::Task;
use crate::{
    LaneId, TaskId,
    events::{EventData, TaskOfLane, TaskParentChanged, TaskStatusChanged},
};

/// An open task would be below a closed one (R6). It gives the closed parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("the parent is closed")]
pub struct ParentClosed(pub TaskId);

/// The open sub-tasks of the parents that a command can affect. They follow the
/// changes of the command, so that only the end of the last one gives an event.
#[derive(Clone, Debug, Default)]
pub struct OpenSubTasks(BTreeMap<TaskId, Parent>);

#[derive(Clone, Debug)]
struct Parent {
    lane: LaneId,
    /// Only the direct ones.
    open: BTreeSet<TaskId>,
}

impl OpenSubTasks {
    /// Adds the facts of one parent before the command: all its direct open
    /// sub-tasks.
    pub fn know(&mut self, parent: &Task, open: impl IntoIterator<Item = TaskId>) {
        let facts = Parent {
            lane: parent.lane(),
            open: open.into_iter().collect(),
        };

        self.0.insert(parent.id(), facts);
    }

    /// Follows a new status of a sub-task of this parent.
    pub(super) fn follow_status(
        &mut self,
        parent: Option<TaskId>,
        moved: &TaskStatusChanged,
    ) -> Option<EventData> {
        let parent = parent?;

        if moved.status_type.new.is_closed() {
            self.remove(parent, moved.of.task)
        } else {
            self.add(parent, moved.of.task);

            None
        }
    }

    /// Follows a new parent of an open task.
    pub(super) fn follow_parent(&mut self, moved: &TaskParentChanged) -> Option<EventData> {
        if let Some(new) = moved.parent.new {
            self.add(new, moved.of.task);
        }

        self.remove(moved.parent.old?, moved.of.task)
    }

    fn add(&mut self, parent: TaskId, task: TaskId) {
        if let Some(facts) = self.0.get_mut(&parent) {
            facts.open.insert(task);
        }
    }

    fn remove(&mut self, parent: TaskId, task: TaskId) -> Option<EventData> {
        let facts = self.0.get_mut(&parent)?;
        let was_open = facts.open.remove(&task);

        (was_open && facts.open.is_empty()).then_some(EventData::TaskSubTasksClosed(TaskOfLane {
            task: parent,
            lane: facts.lane,
        }))
    }
}

/// Refuses an open task below a closed parent.
pub(super) fn refuse_closed(parent: Option<&Task>, is_closed: bool) -> Result<(), ParentClosed> {
    match parent {
        Some(parent) if parent.status_type().is_closed() && !is_closed => {
            Err(ParentClosed(parent.id()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::{
        ActorId, Changed, Edit, Name, StatusId, Timestamp,
        access::Origin,
        events::{EventNumber, Replaced},
        flow::{Status, StatusChoice, StatusType, StoredStatus},
        work::{
            ChangedStatus, Metadata, NewParent, Priority, SavedTask, SetStatusError, StatusFacts,
            StoredTask, SubTaskChoice, TaskKey, TaskUpdate, Title, UpdateTaskError,
        },
    };

    const NOW: Timestamp = Timestamp::from_unix_millis(9);
    const VERSION: EventNumber = EventNumber::new(40);

    const OPEN: StatusType = StatusType::Todo;
    const DONE: StatusType = StatusType::Done;
    const CANCELED: StatusType = StatusType::Canceled;

    fn id(task: u128) -> TaskId {
        TaskId::new(Uuid::from_u128(task))
    }

    /// Each task has a lane of its own.
    fn lane(task: u128) -> LaneId {
        LaneId::new(Uuid::from_u128(100 + task))
    }

    /// In each lane, a second status of the type `canceled` comes later.
    fn statuses(task: u128) -> Vec<Status> {
        [OPEN, DONE, CANCELED, CANCELED]
            .into_iter()
            .zip(1..)
            .map(|(status_type, position)| {
                Status::from_stored(StoredStatus {
                    id: status(task, position),
                    lane: lane(task),
                    name: Name::new(format!("Status {position}")).unwrap(),
                    status_type,
                    position,
                    color: None,
                    description: None,
                    is_archived: false,
                })
            })
            .collect()
    }

    fn status(task: u128, position: u32) -> StatusId {
        StatusId::new(Uuid::from_u128(1_000 * task + u128::from(position)))
    }

    fn task(number: u128, parent: Option<u128>, status_type: StatusType) -> Task {
        let position = match status_type {
            StatusType::Done => 2,
            StatusType::Canceled => 3,
            _ => 1,
        };

        Task::from_stored(StoredTask {
            id: id(number),
            key: TaskKey::parse(&format!("ENG-{number}")).unwrap(),
            title: Title::new("Fix login").unwrap(),
            description: None,
            lane: lane(number),
            status: status(number, position),
            status_type,
            parent: parent.map(id),
            project: None,
            priority: Priority::Medium,
            labels: BTreeSet::new(),
            due_at: None,
            assignment: None,
            origin: Origin::Internal,
            external_ref: None,
            metadata: Metadata::default(),
            created_by: ActorId::new(Uuid::from_u128(200)),
            created_at: NOW,
            updated_at: NOW,
        })
    }

    fn move_to(
        task: Task,
        status_type: StatusType,
        choice: SubTaskChoice,
        facts: StatusFacts,
    ) -> Result<ChangedStatus, SetStatusError> {
        let task = SavedTask {
            task,
            version: VERSION,
        };

        task.set_status(
            VERSION,
            &StatusChoice::Type(status_type),
            choice,
            facts,
            NOW,
        )
    }

    /// Task 2 is in task 1, and the tasks 3 and 4 are in task 2. All are open.
    fn tree() -> (Task, StatusFacts) {
        let root = task(1, None, OPEN);
        let sub_tasks = [(2, 1), (3, 2), (4, 2)]
            .map(|(number, parent)| task(number, Some(parent), OPEN))
            .to_vec();
        let mut open = OpenSubTasks::default();

        open.know(&root, [id(2)]);
        open.know(&sub_tasks[0], [id(3), id(4)]);

        let facts = StatusFacts {
            statuses: (1..=4)
                .map(|number| (lane(number), statuses(number)))
                .collect(),
            sub_tasks,
            open,
            ..StatusFacts::default()
        };

        (root, facts)
    }

    fn closed(parent: u128) -> EventData {
        EventData::TaskSubTasksClosed(TaskOfLane {
            task: id(parent),
            lane: lane(parent),
        })
    }

    fn effects(changed: &Changed<Task>) -> Vec<EventData> {
        changed
            .events_with_effects()
            .flat_map(|(_, effects)| effects)
            .cloned()
            .collect()
    }

    #[test]
    fn a_task_above_open_work_does_not_close() {
        for (status_type, choice) in [
            (DONE, SubTaskChoice::Keep),
            // This choice is only for a task that the caller cancels.
            (DONE, SubTaskChoice::Cancel),
            (CANCELED, SubTaskChoice::Keep),
        ] {
            let (root, facts) = tree();

            assert_eq!(
                move_to(root, status_type, choice, facts),
                Err(SetStatusError::SubTasksOpen {
                    can_cancel: status_type == CANCELED,
                })
            );
        }
    }

    #[test]
    fn a_canceled_task_cancels_its_sub_tasks_from_the_bottom() {
        let (root, facts) = tree();
        let changed = move_to(root, CANCELED, SubTaskChoice::Cancel, facts).unwrap();
        let canceled: Vec<_> = changed
            .canceled
            .iter()
            .map(|task| (task.object().id(), task.object().status(), effects(task)))
            .collect();

        assert_eq!(
            canceled,
            [
                (id(4), status(4, 3), vec![]),
                (id(3), status(3, 3), vec![closed(2)]),
                (id(2), status(2, 3), vec![closed(1)]),
            ]
        );
        assert_eq!(changed.task.object().status_type(), CANCELED);
        assert_eq!(effects(&changed.task), []);
    }

    #[test]
    fn a_task_does_not_open_below_closed_work() {
        for (parent, expected) in [(OPEN, None), (DONE, Some(ParentClosed(id(1))))] {
            let facts = StatusFacts {
                statuses: [(lane(2), statuses(2))].into(),
                parent: Some(task(1, None, parent)),
                ..StatusFacts::default()
            };
            let opened = move_to(task(2, Some(1), DONE), OPEN, SubTaskChoice::Keep, facts);

            assert_eq!(opened.err(), expected.map(SetStatusError::from));
        }
    }

    fn give_parent(
        task: Task,
        parent: Edit<NewParent>,
        open: OpenSubTasks,
    ) -> Result<Changed<Task>, UpdateTaskError> {
        let task = SavedTask {
            task,
            version: VERSION,
        };
        let update = TaskUpdate {
            parent,
            ..TaskUpdate::default()
        };

        task.update(VERSION, update, Origin::Internal, &[], open, NOW)
    }

    #[test]
    fn a_new_parent_can_end_the_open_work_of_the_old_one() {
        for (status_type, others, expected) in [
            (OPEN, vec![], vec![closed(1)]),
            (OPEN, vec![id(9)], vec![]),
            // A closed task was not one of the open sub-tasks.
            (DONE, vec![], vec![]),
        ] {
            let mut open = OpenSubTasks::default();
            let itself = (status_type == OPEN).then_some(id(2));

            open.know(&task(1, None, OPEN), others.into_iter().chain(itself));

            let new = NewParent {
                task: task(3, None, OPEN),
                ancestors: Vec::new(),
            };
            let before = task(2, Some(1), status_type);
            let changed = give_parent(before, Edit::Set(new), open).unwrap();

            assert_eq!(changed.object().parent(), Some(id(3)));
            assert_eq!(effects(&changed), expected);
            assert_eq!(
                changed.events(),
                [EventData::TaskParentChanged(TaskParentChanged {
                    of: TaskOfLane {
                        task: id(2),
                        lane: lane(2)
                    },
                    parent: Replaced {
                        old: Some(id(1)),
                        new: Some(id(3)),
                    },
                })]
            );
        }
    }

    #[test]
    fn a_new_parent_makes_no_loop_and_is_not_closed_above_open_work() {
        let set = |status_type, parent, ancestors: &[(u128, u128)]| {
            let new = NewParent {
                task: parent,
                ancestors: ancestors
                    .iter()
                    .map(|(task, parent)| (id(*task), id(*parent)))
                    .collect(),
            };

            give_parent(
                task(1, None, status_type),
                Edit::Set(new),
                OpenSubTasks::default(),
            )
        };

        assert!(matches!(
            set(OPEN, task(1, None, OPEN), &[]),
            Err(UpdateTaskError::Loop(_))
        ));
        assert!(matches!(
            set(OPEN, task(3, Some(2), OPEN), &[(3, 2), (2, 1)]),
            Err(UpdateTaskError::Loop(_))
        ));
        assert_eq!(
            set(OPEN, task(3, None, CANCELED), &[]),
            Err(ParentClosed(id(3)).into())
        );
        assert!(set(DONE, task(3, None, CANCELED), &[]).is_ok());
    }

    #[test]
    fn a_task_without_a_new_parent_has_no_event() {
        let changed =
            give_parent(task(1, None, OPEN), Edit::Clear, OpenSubTasks::default()).unwrap();

        assert_eq!(changed.events(), []);
    }
}

use std::mem;

use thiserror::Error;

use super::{
    Blockers, HolderCheck, HolderCheckError, Priority, SavedTask, StatusUnknown, Task, Title,
};
use crate::{
    Changed, LongText, Timestamp,
    events::{EventData, EventNumber, Replaced, TaskStatusChanged, TaskUpdated},
    flow::{Status, StatusChoice},
};

/// What a command does with a value that an object does not need.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Edit<T> {
    /// Does not change it.
    #[default]
    Keep,
    /// Gives it this value.
    Set(T),
    /// Removes it.
    Clear,
}

/// The new values of a task. It keeps each value that is `None` or `Keep`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Task` describe the values")]
pub struct TaskUpdate {
    pub title: Option<Title>,
    pub description: Edit<LongText>,
    pub priority: Option<Priority>,
    pub due_at: Edit<Timestamp>,
}

/// The caller read a different version of the task (R3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("the task has the version {}, and not {}", current.get(), expected.get())]
pub struct VersionConflict {
    /// The version that the caller read.
    pub expected: EventNumber,
    /// The version of the task now.
    pub current: EventNumber,
}

/// The reason that a task does not get a different status.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[expect(missing_docs, reason = "each error describes itself")]
pub enum SetStatusError {
    #[error(transparent)]
    VersionConflict(#[from] VersionConflict),
    #[error(transparent)]
    StatusUnknown(#[from] StatusUnknown),
    #[error(transparent)]
    Holder(#[from] HolderCheckError),
}

impl SavedTask {
    /// Changes the content of the task. `expected` is the version that the
    /// caller read.
    ///
    /// # Errors
    ///
    /// Refuses each version except the current one, also if the command changes
    /// nothing.
    pub fn update(
        &self,
        expected: EventNumber,
        update: TaskUpdate,
        now: Timestamp,
    ) -> Result<Changed<Task>, VersionConflict> {
        self.check_version(expected)?;

        let TaskUpdate {
            title,
            description,
            priority,
            due_at,
        } = update;
        let mut task = self.task.clone();
        let values = &mut task.0;
        let event = TaskUpdated {
            task: values.id,
            lane: values.lane,
            title: title.and_then(|title| replace(&mut values.title, title)),
            description: description.apply(&mut values.description),
            priority: priority.and_then(|priority| replace(&mut values.priority, priority)),
            due_at: due_at.apply(&mut values.due_at),
        };

        if task == self.task {
            return Ok(Changed::existing(task, []));
        }

        task.0.updated_at = now;

        Ok(Changed::existing(task, [EventData::TaskUpdated(event)]))
    }

    /// Moves the task to a status of its lane. `expected` is the version that
    /// the caller read, and `statuses` has all statuses of the lane. `blockers`
    /// has the blockers of each task that this one blocks.
    ///
    /// # Errors
    ///
    /// Refuses each version except the current one, and a status that the lane
    /// does not have.
    pub fn set_status(
        &self,
        expected: EventNumber,
        choice: StatusChoice,
        statuses: &[Status],
        blockers: &mut Blockers,
        now: Timestamp,
    ) -> Result<Changed<Task>, SetStatusError> {
        self.check_version(expected)?;

        let status = choice
            .find(statuses)
            .filter(|status| status.lane() == self.task.lane());
        let Some(status) = status else {
            return Err(StatusUnknown(Some(choice)).into());
        };

        Ok(self.task.move_to(status, blockers, now))
    }

    /// Moves the task like `set_status`, and also releases it.
    ///
    /// # Errors
    ///
    /// Refuses what `set_status` and `Task::release` refuse.
    pub fn set_status_and_release(
        &self,
        expected: EventNumber,
        choice: StatusChoice,
        statuses: &[Status],
        blockers: &mut Blockers,
        check: &HolderCheck<'_>,
        now: Timestamp,
    ) -> Result<Changed<Task>, SetStatusError> {
        self.check_version(expected)?;
        self.task.check_holder(check)?;

        let moved = self.set_status(expected, choice, statuses, blockers, now)?;

        Ok(moved.and_then(|task| task.without_assignment(None, now)))
    }

    pub(super) fn check_version(&self, expected: EventNumber) -> Result<(), VersionConflict> {
        if expected != self.version {
            return Err(VersionConflict {
                expected,
                current: self.version,
            });
        }

        Ok(())
    }
}

impl Task {
    /// Decides what a different status changes. Each command that gives a task
    /// a status of the same lane must come here. A task that closes is always
    /// released.
    fn move_to(&self, status: &Status, blockers: &mut Blockers, now: Timestamp) -> Changed<Self> {
        let mut task = self.clone();
        let Some(status_change) = replace(&mut task.0.status, status.id()) else {
            return Changed::existing(task, []);
        };

        let old_type = mem::replace(&mut task.0.status_type, status.status_type());
        let event = TaskStatusChanged {
            task: task.id(),
            lane: task.lane(),
            status: status_change,
            status_type: Replaced {
                old: old_type,
                new: status.status_type(),
            },
        };

        task.0.updated_at = now;

        let moved = Changed::existing(task, [EventData::TaskStatusChanged(event)])
            .calculate(|_| blockers.follow(&event));

        if status.status_type().is_closed() {
            moved.and_then(|task| task.without_assignment(None, now))
        } else {
            moved
        }
    }
}

impl<T: Clone + PartialEq> Edit<T> {
    /// Changes the value, and gives the old and the new one if they are
    /// different.
    fn apply(self, value: &mut Option<T>) -> Option<Replaced<Option<T>>> {
        match self {
            Self::Keep => None,
            Self::Set(new) => replace(value, Some(new)),
            Self::Clear => replace(value, None),
        }
    }
}

fn replace<T: Clone + PartialEq>(value: &mut T, new: T) -> Option<Replaced<T>> {
    if *value == new {
        return None;
    }

    let old = mem::replace(value, new.clone());

    Some(Replaced { old, new })
}

#[cfg(test)]
mod tests {
    use std::slice::from_ref;

    use uuid::Uuid;

    use super::*;
    use crate::{
        ActorId, LaneId, Name, StatusId, TaskId,
        access::Origin,
        flow::{StatusType, StoredStatus},
        work::{Metadata, StoredTask, TaskKey},
    };

    const LANE: LaneId = LaneId::new(Uuid::from_u128(1));
    const VERSION: EventNumber = EventNumber::new(40);
    const CREATED: Timestamp = Timestamp::from_unix_millis(5);
    const NOW: Timestamp = Timestamp::from_unix_millis(9);

    fn status(id: u128, lane: LaneId, name: &str, status_type: StatusType) -> Status {
        Status::from_stored(StoredStatus {
            id: StatusId::new(Uuid::from_u128(id)),
            lane,
            name: Name::new(name).unwrap(),
            status_type,
            position: u32::try_from(id).unwrap(),
        })
    }

    fn statuses() -> [Status; 4] {
        [
            status(10, LANE, "Todo", StatusType::Todo),
            status(11, LANE, "Planning", StatusType::Active),
            status(12, LANE, "Execute", StatusType::Active),
            status(13, LANE, "Done", StatusType::Done),
        ]
    }

    /// A task in Todo.
    fn saved() -> SavedTask {
        SavedTask {
            task: Task::from_stored(StoredTask {
                id: TaskId::new(Uuid::from_u128(2)),
                key: TaskKey::parse("ENG-12").unwrap(),
                title: title("Fix login"),
                description: Some(LongText::new("It fails.").unwrap()),
                lane: LANE,
                status: statuses()[0].id(),
                status_type: StatusType::Todo,
                priority: Priority::Medium,
                due_at: None,
                assignment: None,
                origin: Origin::Internal,
                external_ref: None,
                metadata: Metadata::default(),
                created_by: ActorId::new(Uuid::from_u128(3)),
                created_at: CREATED,
                updated_at: CREATED,
            }),
            version: VERSION,
        }
    }

    fn title(text: &str) -> Title {
        Title::new(text).unwrap()
    }

    fn named(name: &str) -> StatusChoice {
        StatusChoice::Name(Name::new(name).unwrap())
    }

    #[test]
    fn an_update_changes_and_records_only_the_different_values() {
        let before = saved();
        let update = TaskUpdate {
            title: Some(title("Fix the login")),
            description: Edit::Clear,
            // The task has this value already.
            priority: Some(Priority::Medium),
            due_at: Edit::Set(NOW),
        };
        let changed = before.update(VERSION, update, NOW).unwrap();
        let task = changed.object();

        assert_eq!(task.title(), &title("Fix the login"));
        assert_eq!(task.description(), None);
        assert_eq!(task.due_at(), Some(NOW));
        assert_eq!((task.created_at(), task.updated_at()), (CREATED, NOW));
        assert_eq!(
            changed.events(),
            [EventData::TaskUpdated(TaskUpdated {
                task: before.task.id(),
                lane: LANE,
                title: Some(Replaced {
                    old: title("Fix login"),
                    new: title("Fix the login"),
                }),
                description: Some(Replaced {
                    old: Some(LongText::new("It fails.").unwrap()),
                    new: None,
                }),
                priority: None,
                due_at: Some(Replaced {
                    old: None,
                    new: Some(NOW),
                }),
            })]
        );
    }

    #[test]
    fn an_update_to_the_same_values_changes_nothing() {
        let before = saved();

        for update in [
            TaskUpdate::default(),
            TaskUpdate {
                title: Some(title("Fix login")),
                description: Edit::Set(LongText::new("It fails.").unwrap()),
                priority: Some(Priority::Medium),
                due_at: Edit::Clear,
            },
        ] {
            let changed = before.update(VERSION, update, NOW).unwrap();

            assert_eq!(changed.object(), &before.task);
            assert_eq!(changed.events(), []);
        }
    }

    #[test]
    fn a_status_change_records_both_statuses_and_both_types() {
        let before = saved();
        let [todo, planning, ..] = statuses();
        let changed = before
            .set_status(
                VERSION,
                named("planning"),
                &statuses(),
                &mut Blockers::default(),
                NOW,
            )
            .unwrap();
        let task = changed.object();

        assert_eq!(task.status(), planning.id());
        assert_eq!(task.status_type(), StatusType::Active);
        assert_eq!(task.updated_at(), NOW);
        assert_eq!(
            changed.events(),
            [EventData::TaskStatusChanged(TaskStatusChanged {
                task: before.task.id(),
                lane: LANE,
                status: Replaced {
                    old: todo.id(),
                    new: planning.id(),
                },
                status_type: Replaced {
                    old: StatusType::Todo,
                    new: StatusType::Active,
                },
            })]
        );
    }

    /// The type selects a status, and does not only check the type of the task.
    #[test]
    fn a_type_selects_its_first_status_also_for_a_task_with_this_type() {
        let mut task = saved();
        let [_, planning, execute, _] = statuses();
        let mut set = |choice| {
            let changed = task
                .set_status(VERSION, choice, &statuses(), &mut Blockers::default(), NOW)
                .unwrap();

            task.task = changed.object().clone();
            (task.task.status(), changed.events().len())
        };

        assert_eq!(set(named("Execute")), (execute.id(), 1));
        assert_eq!(
            set(StatusChoice::Type(StatusType::Active)),
            (planning.id(), 1)
        );
        assert_eq!(
            set(StatusChoice::Type(StatusType::Active)),
            (planning.id(), 0)
        );
    }

    #[test]
    fn a_status_of_a_different_lane_is_unknown() {
        let other = LaneId::new(Uuid::from_u128(4));
        let elsewhere = status(20, other, "Todo", StatusType::Todo);

        for choice in [named("Doing"), StatusChoice::Id(elsewhere.id())] {
            let refused = saved().set_status(
                VERSION,
                choice.clone(),
                from_ref(&elsewhere),
                &mut Blockers::default(),
                NOW,
            );

            assert_eq!(refused, Err(StatusUnknown(Some(choice)).into()));
        }
    }

    /// The version comes before the rules and before the check for a change.
    #[test]
    fn only_the_current_version_is_accepted() {
        for expected in [39, 41].map(EventNumber::new) {
            let conflict = VersionConflict {
                expected,
                current: VERSION,
            };

            assert_eq!(
                saved().update(expected, TaskUpdate::default(), NOW),
                Err(conflict)
            );

            for name in ["Todo", "Doing"] {
                assert_eq!(
                    saved().set_status(
                        expected,
                        named(name),
                        &statuses(),
                        &mut Blockers::default(),
                        NOW
                    ),
                    Err(conflict.into())
                );
            }
        }
    }
}

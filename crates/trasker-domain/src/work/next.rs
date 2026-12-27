use thiserror::Error;

use super::Task;
use crate::{ActorId, Changed, Name, TaskId, Timestamp, flow::StatusType};

/// The open work in other tasks that stops the work on a task.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Obstacles {
    is_blocked: bool,
    has_open_sub_tasks: bool,
}

impl Obstacles {
    /// Uses all blockers of the task, with the types of their statuses, and its
    /// direct open sub-tasks.
    #[must_use]
    pub fn new(blockers: &[(TaskId, StatusType)], open_sub_tasks: &[TaskId]) -> Self {
        Self {
            is_blocked: blockers
                .iter()
                .any(|(_, status_type)| !status_type.is_closed()),
            has_open_sub_tasks: !open_sub_tasks.is_empty(),
        }
    }
}

/// `next` must not give this task to the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("the task is not ready for the caller")]
pub struct NotReady;

impl Task {
    /// Says if nothing stops this actor from starting to work on the task: it is
    /// open, no one holds it, it is not reserved for a different actor, and no
    /// open work stops it.
    #[must_use]
    pub fn is_free_for(&self, actor: ActorId, obstacles: Obstacles) -> bool {
        let Obstacles {
            is_blocked,
            has_open_sub_tasks,
        } = obstacles;
        let is_stopped_by_holder = self
            .assignment()
            .is_some_and(|assignment| assignment.hold.is_some() || assignment.assignee != actor);

        !(self.status_type().is_closed()
            || is_stopped_by_holder
            || is_blocked
            || has_open_sub_tasks)
    }

    /// Says if the task is planned, and this actor can start to work on it.
    #[must_use]
    pub fn is_ready_for(&self, actor: ActorId, obstacles: Obstacles) -> bool {
        self.status_type() == StatusType::Todo && self.is_free_for(actor, obstacles)
    }

    /// Starts a hold of the caller on the task that the store selected for it.
    ///
    /// # Errors
    ///
    /// Refuses a task that is not ready for the caller. The store must never
    /// select one.
    pub fn take_next(
        &self,
        obstacles: Obstacles,
        caller: ActorId,
        session: Option<Name>,
        now: Timestamp,
    ) -> Result<Changed<Self>, NotReady> {
        if !self.is_ready_for(caller, obstacles) {
            return Err(NotReady);
        }

        self.take(caller, session, now).map_err(|_| NotReady)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use uuid::Uuid;

    use super::*;
    use crate::{
        LaneId, StatusId,
        access::Origin,
        work::{Assignment, Hold, Metadata, Priority, StoredTask, TaskKey, Title},
    };

    const AGENT: ActorId = ActorId::new(Uuid::from_u128(2));
    const OTHER: ActorId = ActorId::new(Uuid::from_u128(3));
    const BLOCKER: TaskId = TaskId::new(Uuid::from_u128(5));
    const OTHER_TASK: TaskId = TaskId::new(Uuid::from_u128(6));
    const NOW: Timestamp = Timestamp::from_unix_millis(9);

    fn task(status_type: StatusType, assignment: Option<Assignment>) -> Task {
        Task::from_stored(StoredTask {
            id: TaskId::new(Uuid::from_u128(4)),
            key: TaskKey::parse("ENG-12").unwrap(),
            title: Title::new("Fix login").unwrap(),
            description: None,
            lane: LaneId::new(Uuid::from_u128(1)),
            status: StatusId::new(Uuid::from_u128(10)),
            status_type,
            parent: None,
            priority: Priority::Medium,
            labels: BTreeSet::new(),
            due_at: None,
            assignment,
            origin: Origin::Internal,
            external_ref: None,
            metadata: Metadata::default(),
            created_by: OTHER,
            created_at: NOW,
            updated_at: NOW,
        })
    }

    fn assigned(assignee: ActorId, session: Option<&str>) -> Assignment {
        let hold = session.map(|session| Hold {
            session: Some(Name::new(session).unwrap()),
            taken_at: NOW,
        });

        Assignment { assignee, hold }
    }

    #[test]
    fn a_task_is_ready_only_for_an_actor_that_no_holder_stops() {
        for (assignment, is_ready) in [
            (None, true),
            (Some(assigned(AGENT, None)), true),
            (Some(assigned(OTHER, None)), false),
            (Some(assigned(OTHER, Some("one"))), false),
            // `take` permits this one, but the session has it already.
            (Some(assigned(AGENT, Some("one"))), false),
        ] {
            let task = task(StatusType::Todo, assignment.clone());

            assert_eq!(
                task.is_ready_for(AGENT, Obstacles::default()),
                is_ready,
                "{assignment:?}"
            );
        }
    }

    #[test]
    fn only_a_planned_task_is_ready() {
        for status_type in StatusType::ALL {
            let task = task(status_type, None);

            assert_eq!(
                (
                    task.is_free_for(AGENT, Obstacles::default()),
                    task.is_ready_for(AGENT, Obstacles::default()),
                ),
                (!status_type.is_closed(), status_type == StatusType::Todo),
                "{status_type:?}"
            );
        }
    }

    #[test]
    fn only_open_work_in_other_tasks_stops_a_task() {
        use StatusType::{Canceled, Done, Triage};

        let task = task(StatusType::Todo, None);

        for (blockers, open_sub_tasks, is_ready) in [
            (
                &[(BLOCKER, Done), (OTHER_TASK, Canceled)][..],
                &[][..],
                true,
            ),
            (&[(BLOCKER, Done), (OTHER_TASK, Triage)], &[], false),
            (&[], &[OTHER_TASK], false),
        ] {
            let obstacles = Obstacles::new(blockers, open_sub_tasks);

            assert_eq!(task.is_ready_for(AGENT, obstacles), is_ready);
        }
    }

    #[test]
    fn next_takes_a_ready_task_and_refuses_each_other_one() {
        let session = Some(Name::new("one").unwrap());
        let next = |assignment| {
            task(StatusType::Todo, assignment).take_next(
                Obstacles::default(),
                AGENT,
                session.clone(),
                NOW,
            )
        };
        let taken = next(None).unwrap();

        assert_eq!(
            taken.object().assignment(),
            Some(&assigned(AGENT, Some("one")))
        );
        assert_eq!(taken.events().len(), 1);
        assert_eq!(next(Some(assigned(AGENT, Some("one")))), Err(NotReady));
    }
}

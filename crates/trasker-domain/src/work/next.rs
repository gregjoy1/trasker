use thiserror::Error;

use super::{Assignment, Task, TaskFacts, TaskFilter};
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

    /// The same facts, for a store that finds them itself.
    #[must_use]
    pub fn from_stored(is_blocked: bool, has_open_sub_tasks: bool) -> Self {
        Self {
            is_blocked,
            has_open_sub_tasks,
        }
    }
}

/// The values that the tracker calculates and never stores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "`docs/design/work.md` describes the values")]
pub struct CalculatedValues {
    /// For the actor that asks.
    pub is_ready: bool,
    pub is_blocked: bool,
    pub waits_for_review: bool,
}

impl CalculatedValues {
    /// Calculates the values of a task for this actor.
    #[must_use]
    pub fn new(
        status_type: StatusType,
        assignment: Option<&Assignment>,
        obstacles: Obstacles,
        actor: ActorId,
    ) -> Self {
        let is_held = assignment.is_some_and(|assignment| assignment.hold.is_some());

        Self {
            is_ready: status_type == StatusType::Todo
                && is_free(status_type, assignment, obstacles, actor),
            is_blocked: obstacles.is_blocked,
            waits_for_review: status_type == StatusType::Review && !is_held,
        }
    }
}

fn is_free(
    status_type: StatusType,
    assignment: Option<&Assignment>,
    obstacles: Obstacles,
    actor: ActorId,
) -> bool {
    let Obstacles {
        is_blocked,
        has_open_sub_tasks,
    } = obstacles;
    let is_stopped_by_holder = assignment
        .is_some_and(|assignment| assignment.hold.is_some() || assignment.assignee != actor);

    !(status_type.is_closed() || is_stopped_by_holder || is_blocked || has_open_sub_tasks)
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
        is_free(self.status_type(), self.assignment(), obstacles, actor)
    }

    /// Says if the task is planned, and this actor can start to work on it.
    #[must_use]
    pub fn is_ready_for(&self, actor: ActorId, obstacles: Obstacles) -> bool {
        self.calculated_values(actor, obstacles).is_ready
    }

    /// The calculated values of the task, for this actor.
    #[must_use]
    pub fn calculated_values(&self, actor: ActorId, obstacles: Obstacles) -> CalculatedValues {
        CalculatedValues::new(self.status_type(), self.assignment(), obstacles, actor)
    }

    /// Starts a hold of the caller on the task that the store selected for it.
    ///
    /// # Errors
    ///
    /// Refuses a task that the caller cannot start, or that the filter does not
    /// select. The store must never select one.
    pub fn take_next(
        &self,
        filter: &TaskFilter,
        facts: &TaskFacts,
        caller: ActorId,
        session: Option<Name>,
        now: Timestamp,
    ) -> Result<Changed<Self>, NotReady> {
        if !(self.is_free_for(caller, facts.obstacles) && filter.selects(self, facts)) {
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
            project: None,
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
    fn a_task_waits_for_review_until_someone_holds_it() {
        for (status_type, assignment, waits) in [
            (StatusType::Review, None, true),
            (StatusType::Review, Some(assigned(OTHER, None)), true),
            (
                StatusType::Review,
                Some(assigned(OTHER, Some("one"))),
                false,
            ),
            (StatusType::Active, None, false),
        ] {
            let values =
                task(status_type, assignment).calculated_values(AGENT, Obstacles::default());

            assert_eq!(values.waits_for_review, waits, "{status_type:?}");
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
    fn next_takes_a_free_task_that_the_filter_selects_and_refuses_each_other_one() {
        let session = Some(Name::new("one").unwrap());
        let filter = TaskFilter {
            status_types: vec![StatusType::Review, StatusType::Done],
            ..TaskFilter::default()
        };
        let next = |status_type, assignment| {
            task(status_type, assignment).take_next(
                &filter,
                &TaskFacts::default(),
                AGENT,
                session.clone(),
                NOW,
            )
        };
        let taken = next(StatusType::Review, None).unwrap();

        assert_eq!(
            taken.object().assignment(),
            Some(&assigned(AGENT, Some("one")))
        );
        assert_eq!(taken.events().len(), 1);

        for (status_type, assignment) in [
            (StatusType::Review, Some(assigned(AGENT, Some("one")))),
            (StatusType::Todo, None),
            (StatusType::Done, None),
        ] {
            assert_eq!(next(status_type, assignment), Err(NotReady));
        }
    }
}

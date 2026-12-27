use std::collections::BTreeMap;

use super::{MetadataKey, MetadataValue, Obstacles, Priority, Task};
use crate::{ActorId, LabelId, Name, ProjectId, StatusId, TaskId, Timestamp, flow::StatusType};

/// What a caller selects from the tasks that it can read. A task must match each
/// part, and an empty part selects all tasks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskFilter {
    /// The status has one of these types.
    pub status_types: Vec<StatusType>,
    /// The status is one of these.
    pub statuses: Vec<StatusId>,
    /// The project is one of these.
    pub projects: Vec<ProjectId>,
    /// The parent is one of these.
    pub parents: Vec<TaskId>,
    /// The task is at any depth below one of these.
    pub ancestors: Vec<TaskId>,
    /// The task has a label from each group. A group has the labels with one
    /// name, because each lane can have its own.
    pub labels: Vec<Vec<LabelId>>,
    /// The task has none of these labels.
    pub without_labels: Vec<LabelId>,
    /// The task is held by or reserved for one of these.
    pub assignees: Vec<ActorId>,
    /// The session of the hold is one of these.
    pub sessions: Vec<Name>,
    /// Someone holds the task, or no one does.
    pub is_held: Option<bool>,
    /// The priority is one of these.
    pub priorities: Vec<Priority>,
    /// When an actor created the task.
    pub created_at: TimeRange,
    /// When the task changed last.
    pub updated_at: TimeRange,
    /// When the task must be complete. A task without a date is in no range.
    pub due_at: TimeRange,
    /// Each key has one of its values.
    pub metadata: BTreeMap<MetadataKey, Vec<MetadataValue>>,
    /// The task is ready for this actor, or it is not.
    pub is_ready: Option<(ActorId, bool)>,
    /// The task is blocked, or it is not.
    pub is_blocked: Option<bool>,
    /// The task waits for a review, or it does not.
    pub waits_for_review: Option<bool>,
}

/// The times between two limits. The limits are not a part of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(missing_docs, reason = "each name is the limit")]
pub struct TimeRange {
    pub after: Option<Timestamp>,
    pub before: Option<Timestamp>,
}

/// What a filter needs to know about other tasks.
#[derive(Clone, Debug, Default)]
pub struct TaskFacts {
    /// The open work that stops the task.
    pub obstacles: Obstacles,
    /// The tasks above it, as far as the caller can know them.
    pub ancestors: Vec<TaskId>,
}

impl TaskFilter {
    /// Says if a task matches each part.
    #[must_use]
    pub fn selects(&self, task: &Task, facts: &TaskFacts) -> bool {
        let Self {
            status_types,
            statuses,
            projects,
            parents,
            ancestors,
            labels,
            without_labels,
            assignees,
            sessions,
            is_held,
            priorities,
            created_at,
            updated_at,
            due_at,
            metadata,
            is_ready,
            is_blocked,
            waits_for_review,
        } = self;
        let assignment = task.assignment();
        let hold = assignment.and_then(|assignment| assignment.hold.as_ref());
        let session = hold.and_then(|hold| hold.session.as_ref());
        // Only `is_ready` depends on the actor.
        let actor = is_ready.map_or(task.created_by(), |(actor, _)| actor);
        let calculated = task.calculated_values(actor, facts.obstacles);

        let matches_place = has_one_of(status_types, Some(&task.status_type()))
            && has_one_of(statuses, Some(&task.status()))
            && has_one_of(projects, task.project().as_ref())
            && has_one_of(parents, task.parent().as_ref())
            && (ancestors.is_empty() || facts.ancestors.iter().any(|id| ancestors.contains(id)));
        let matches_labels = labels
            .iter()
            .all(|group| group.iter().any(|label| task.labels().contains(label)))
            && !without_labels
                .iter()
                .any(|label| task.labels().contains(label));
        let matches_holder =
            has_one_of(assignees, assignment.map(|assignment| &assignment.assignee))
                && has_one_of(sessions, session)
                && is_held.is_none_or(|is_held| is_held == hold.is_some());
        let matches_values = has_one_of(priorities, Some(&task.priority()))
            && created_at.contains(Some(task.created_at()))
            && updated_at.contains(Some(task.updated_at()))
            && due_at.contains(task.due_at())
            && metadata.iter().all(|(key, values)| {
                task.metadata()
                    .get(key)
                    .is_some_and(|value| values.contains(value))
            });
        let matches_calculated = is_ready
            .is_none_or(|(_, is_ready)| is_ready == calculated.is_ready)
            && is_blocked.is_none_or(|is_blocked| is_blocked == calculated.is_blocked)
            && waits_for_review.is_none_or(|waits| waits == calculated.waits_for_review);

        matches_place && matches_labels && matches_holder && matches_values && matches_calculated
    }
}

fn has_one_of<T: PartialEq>(permitted: &[T], value: Option<&T>) -> bool {
    permitted.is_empty() || value.is_some_and(|value| permitted.contains(value))
}

impl TimeRange {
    fn contains(self, time: Option<Timestamp>) -> bool {
        let Self { after, before } = self;

        match time {
            Some(time) => {
                after.is_none_or(|after| time > after) && before.is_none_or(|before| time < before)
            }
            None => after.is_none() && before.is_none(),
        }
    }
}

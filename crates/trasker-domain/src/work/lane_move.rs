use std::collections::BTreeSet;

use super::{
    ChangedStatus, Label, SavedTask, SetStatusError, StatusFacts, SubTaskChoice, Task, TaskKey,
    TaskNumber, task_change::with_status,
};
use crate::{
    Changed, Timestamp,
    access::{Access, Level, Scope},
    edit::replace,
    events::{
        EventData, EventNumber, Replaced, SameTypeStatus, TaskLabelsChanged, TaskLaneChanged,
        TaskOfLane,
    },
    flow::{Lane, Status, StatusChoice, StatusError, StatusType},
};

/// The move of a task to a lane, with the facts for its rules.
#[derive(Clone, Debug)]
pub struct LaneMove {
    /// The new lane.
    pub lane: Lane,
    /// All statuses of the new lane.
    pub statuses: Vec<Status>,
    /// The next number of the new lane.
    pub number: TaskNumber,
    /// Without one, the task gets the first status of its type, or the default
    /// status of the lane.
    pub status: Option<StatusChoice>,
    /// The labels of the task.
    pub labels: Vec<Label>,
    /// What the assignee of the task can do. Without an assignee, it has no
    /// effect.
    pub assignee: Access,
}

impl LaneMove {
    /// The status that a task with a status of this type gets.
    ///
    /// # Errors
    ///
    /// Refuses a choice that the new lane does not have or that is archived.
    pub fn status_for(&self, old: StatusType) -> Result<&Status, StatusError> {
        let select = |choice: &StatusChoice| choice.select(self.lane.id(), &self.statuses);

        if let Some(choice) = &self.status {
            return select(choice);
        }

        select(&StatusChoice::Type(old)).or_else(|_| self.lane.default_among(&self.statuses))
    }

    /// Tells if the task already has what the caller selects. For a type, that is
    /// each status of the type, and not only the first one. `selected` is the
    /// result of `status_for`.
    fn is_status_of(&self, task: &Task, selected: &Status) -> bool {
        match self.status {
            None => true,
            Some(StatusChoice::Type(status_type)) => status_type == task.status_type(),
            Some(StatusChoice::Id(_) | StatusChoice::Name(_)) => selected.id() == task.status(),
        }
    }
}

impl SavedTask {
    /// Moves the task to a different lane, where it gets a new key. It keeps its
    /// project, also if the project is archived. `expected`
    /// is the version that the caller read. A move to the lane that the task has
    /// changes nothing.
    ///
    /// # Errors
    ///
    /// Refuses what `set_status` refuses, and a different status in the lane that
    /// the task has.
    pub fn move_lane(
        &self,
        expected: EventNumber,
        to: &LaneMove,
        sub_tasks: SubTaskChoice,
        facts: StatusFacts,
        now: Timestamp,
    ) -> Result<ChangedStatus, SetStatusError> {
        self.check_version(expected)?;

        let status = to.status_for(self.task.status_type())?;

        if to.lane.id() == self.task.lane() {
            if !to.is_status_of(&self.task, status) {
                return Err(SetStatusError::AlreadyInLane);
            }

            return Ok(ChangedStatus {
                canceled: Vec::new(),
                task: Changed::existing(self.task.clone(), []),
            });
        }

        let moved = self
            .task
            .in_lane(&to.lane, to.number, status, now)
            .and_then(|task| task.without_labels_of_other_lanes(&to.labels, now));
        let ChangedStatus { canceled, task } = with_status(moved, status, sub_tasks, facts, now)?;
        let can_work = to.assignee.permits(Level::Work, Scope::Lane(to.lane.id()));

        Ok(ChangedStatus {
            canceled,
            task: if can_work {
                task
            } else {
                task.and_then(|task| task.without_assignment(None, now))
            },
        })
    }
}

impl Task {
    /// Gives the task its new lane and key. It also gets the new status, unless
    /// that has a different type: the rules for such a change are in `move_to`.
    fn in_lane(
        &self,
        lane: &Lane,
        number: TaskNumber,
        status: &Status,
        now: Timestamp,
    ) -> Changed<Self> {
        let mut task = self.clone();
        let values = &mut task.0;
        let has_same_type = status.status_type() == values.status_type;
        let event = TaskLaneChanged {
            task: values.id,
            lane: Replaced {
                old: values.lane,
                new: lane.id(),
            },
            key: Replaced {
                old: values.key.clone(),
                new: TaskKey::new(lane.key().clone(), number),
            },
            status: has_same_type.then(|| SameTypeStatus {
                status: Replaced {
                    old: values.status,
                    new: status.id(),
                },
                status_type: values.status_type,
            }),
        };

        values.lane = event.lane.new;
        values.key = event.key.new.clone();
        values.updated_at = now;

        if has_same_type {
            values.status = status.id();
        }

        Changed::existing(task, [EventData::TaskLaneChanged(event)])
    }

    /// `labels` has the labels of the task.
    fn without_labels_of_other_lanes(&self, labels: &[Label], now: Timestamp) -> Changed<Self> {
        let mut task = self.clone();
        let scope = Scope::Lane(self.lane());
        let kept: BTreeSet<_> = labels
            .iter()
            .filter(|label| label.scope().covers(scope))
            .map(Label::id)
            .filter(|label| self.labels().contains(label))
            .collect();
        let Some(labels) = replace(&mut task.0.labels, kept) else {
            return Changed::existing(task, []);
        };
        let event = TaskLabelsChanged {
            of: TaskOfLane::of(&task),
            labels,
        };

        task.0.updated_at = now;

        Changed::existing(task, [EventData::TaskLabelsChanged(event)])
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::{
        LaneId, Name, StatusId,
        flow::{LaneKey, StoredStatus},
    };

    fn status(id: u128, status_type: StatusType, is_archived: bool) -> Status {
        Status::from_stored(StoredStatus {
            id: StatusId::new(Uuid::from_u128(id)),
            lane: LaneId::new(Uuid::from_u128(1)),
            name: Name::new(format!("Status {id}")).unwrap(),
            status_type,
            position: u32::try_from(id).unwrap(),
            color: None,
            description: None,
            is_archived,
        })
    }

    #[test]
    fn a_task_keeps_the_type_of_its_status_if_the_new_lane_has_it_in_use() {
        let ids = [10, 11, 12, 13, 14, 15, 16].map(|id| StatusId::new(Uuid::from_u128(id)));
        let new = Lane::create(
            LaneId::new(Uuid::from_u128(1)),
            LaneKey::new("OPS").unwrap(),
            Name::new("Operations").unwrap(),
            None,
            ids,
            false,
        )
        .unwrap();
        let mut to = LaneMove {
            lane: new.lane.object().clone(),
            // The default status of a new lane is its third one.
            statuses: vec![
                status(12, StatusType::Todo, false),
                status(20, StatusType::Active, true),
                status(22, StatusType::Active, false),
                status(21, StatusType::Active, false),
                status(23, StatusType::Review, true),
            ],
            number: TaskNumber::new(1).unwrap(),
            status: None,
            labels: Vec::new(),
            assignee: Access::new(Vec::new()),
        };
        let found = |to: &LaneMove, old| {
            to.status_for(old)
                .map(|status| status.id().as_uuid().as_u128())
        };

        for (old, expected) in [
            (StatusType::Active, 21),
            (StatusType::Review, 12),
            (StatusType::Triage, 12),
        ] {
            assert_eq!(found(&to, old), Ok(expected), "{old:?}");
        }

        // A choice never falls back.
        let review = StatusChoice::Type(StatusType::Review);

        to.status = Some(review.clone());
        assert_eq!(
            found(&to, StatusType::Active),
            Err(StatusError::Unknown(Some(review)))
        );
    }
}

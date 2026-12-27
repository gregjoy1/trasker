use std::{cmp::Reverse, collections::BTreeSet};

use thiserror::Error;

use super::{
    Assignment, Label, LabelChoice, LabelError, Metadata, ParentClosed, TaskKey, TaskNumber,
    sub_tasks,
};
use crate::{
    ActorId, Changed, LabelId, LaneId, LongText, Mentions, ShortText, StatusId, TaskId, Timestamp,
    access::Origin,
    events::{EventData, EventNumber},
    flow::{Lane, Status, StatusChoice, StatusType},
};

/// What a task is about, in one line.
pub type Title = ShortText<200>;

/// The identifier of a task in the system it came from, such as an email message
/// ID. Only one task can have it.
pub type ExternalRef = ShortText<1_000>;

/// How important a task is. A later one is more important.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[expect(missing_docs, reason = "each name is the priority")]
pub enum Priority {
    Low,
    /// A new task has it, so `Low` always means less important than usual.
    #[default]
    Medium,
    High,
    Urgent,
}

/// The place of a task in the default order of a list. The first place has the
/// highest priority, and then the oldest task. The identifier decides between
/// equal tasks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TaskPlace {
    // The derived order compares the fields from the first to the last.
    priority: Reverse<Priority>,
    created_at: Timestamp,
    id: TaskId,
}

impl TaskPlace {
    /// Makes the place of a task with these values.
    #[must_use]
    pub fn new(priority: Priority, created_at: Timestamp, id: TaskId) -> Self {
        Self {
            priority: Reverse(priority),
            created_at,
            id,
        }
    }

    /// The priority of the task.
    #[must_use]
    pub fn priority(self) -> Priority {
        self.priority.0
    }

    /// When an actor created the task.
    #[must_use]
    pub fn created_at(self) -> Timestamp {
        self.created_at
    }

    /// The identifier of the task.
    #[must_use]
    pub fn id(self) -> TaskId {
        self.id
    }
}

/// A unit of work with a status and an end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task(pub(super) StoredTask);

/// The values of a task, for code that loads one.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Task` describe the values")]
pub struct StoredTask {
    pub id: TaskId,
    pub key: TaskKey,
    pub title: Title,
    pub description: Option<LongText>,
    pub lane: LaneId,
    pub status: StatusId,
    pub status_type: StatusType,
    pub parent: Option<TaskId>,
    pub priority: Priority,
    pub labels: BTreeSet<LabelId>,
    pub due_at: Option<Timestamp>,
    pub assignment: Option<Assignment>,
    pub origin: Origin,
    pub external_ref: Option<ExternalRef>,
    pub metadata: Metadata,
    pub created_by: ActorId,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// A task in the store, with its version.
///
/// The version is the number of the last event that changed the task, so only
/// the store can give it. A task that no one saved yet has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedTask {
    /// The task.
    pub task: Task,
    /// Proves which state of the task a caller read.
    pub version: EventNumber,
}

/// The values of a task that does not exist yet.
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the methods of `Task` describe the values")]
pub struct NewTask {
    pub id: TaskId,
    /// The next number of the lane.
    pub number: TaskNumber,
    pub title: Title,
    pub description: Option<LongText>,
    /// Without one, the task gets the default status of the lane.
    pub status: Option<StatusChoice>,
    pub parent: Option<Task>,
    pub priority: Priority,
    pub labels: Vec<LabelChoice>,
    pub due_at: Option<Timestamp>,
    pub origin: Origin,
    pub external_ref: Option<ExternalRef>,
    pub metadata: Metadata,
    pub created_by: ActorId,
    pub created_at: Timestamp,
}

/// The lane has no status that the choice selects. For `None`, the default
/// status is missing.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("the lane does not have the selected status")]
pub struct StatusUnknown(pub Option<StatusChoice>);

/// The reason that a lane does not get a new task.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[expect(missing_docs, reason = "each error describes itself")]
pub enum CreateTaskError {
    #[error(transparent)]
    StatusUnknown(#[from] StatusUnknown),
    #[error(transparent)]
    Label(#[from] LabelError),
    #[error(transparent)]
    ParentClosed(#[from] ParentClosed),
}

impl Task {
    /// Makes a task in a lane. `statuses` has all statuses of the lane, and
    /// `labels` has all labels that the caller can use.
    ///
    /// # Errors
    ///
    /// Refuses a status that the lane does not have, a label that its tasks
    /// cannot get, and an open task below a closed parent.
    pub fn create(
        lane: &Lane,
        statuses: &[Status],
        labels: &[Label],
        new: NewTask,
    ) -> Result<Changed<Self>, CreateTaskError> {
        let default = StatusChoice::Id(lane.default_status());
        let status = new
            .status
            .as_ref()
            .unwrap_or(&default)
            .find(statuses)
            .filter(|status| status.lane() == lane.id());
        let Some(status) = status else {
            return Err(StatusUnknown(new.status).into());
        };
        let mut task_labels = BTreeSet::new();

        for choice in &new.labels {
            choice.add_to(&mut task_labels, lane.id(), labels)?;
        }

        sub_tasks::refuse_closed(new.parent.as_ref(), status.status_type().is_closed())?;

        let task = Self(StoredTask {
            id: new.id,
            key: TaskKey::new(lane.key().clone(), new.number),
            title: new.title,
            description: new.description,
            lane: lane.id(),
            status: status.id(),
            status_type: status.status_type(),
            parent: new.parent.as_ref().map(Self::id),
            priority: new.priority,
            labels: task_labels,
            due_at: new.due_at,
            assignment: None,
            origin: new.origin,
            external_ref: new.external_ref,
            metadata: new.metadata,
            created_by: new.created_by,
            created_at: new.created_at,
            updated_at: new.created_at,
        });

        Ok(Changed::new(task.clone(), EventData::TaskCreated(task)))
    }

    /// Builds a task that a store already contains.
    #[must_use]
    pub fn from_stored(stored: StoredTask) -> Self {
        Self(stored)
    }

    /// The permanent identifier.
    #[must_use]
    pub fn id(&self) -> TaskId {
        self.0.id
    }

    /// The visible name.
    #[must_use]
    pub fn key(&self) -> &TaskKey {
        &self.0.key
    }

    /// What the work is, in one line.
    #[must_use]
    pub fn title(&self) -> &Title {
        &self.0.title
    }

    /// The details, in Markdown.
    #[must_use]
    pub fn description(&self) -> Option<&LongText> {
        self.0.description.as_ref()
    }

    /// The keys that the text of the task mentions. External text mentions
    /// nothing, so that an email cannot connect itself to internal tasks.
    #[must_use]
    pub fn mentioned_keys(&self) -> Vec<TaskKey> {
        match (self.origin(), self.description()) {
            (Origin::Internal, Some(text)) => Mentions::in_text(text).tasks().to_vec(),
            (Origin::Internal, None) | (Origin::External, _) => Vec::new(),
        }
    }

    /// The lane that the task belongs to.
    #[must_use]
    pub fn lane(&self) -> LaneId {
        self.0.lane
    }

    /// The step in the workflow of the lane.
    #[must_use]
    pub fn status(&self) -> StatusId {
        self.0.status
    }

    /// The type of the status. All rules use it.
    #[must_use]
    pub fn status_type(&self) -> StatusType {
        self.0.status_type
    }

    /// The task that this one is a part of. It can be in any lane.
    #[must_use]
    pub fn parent(&self) -> Option<TaskId> {
        self.0.parent
    }

    /// How important the task is.
    #[must_use]
    pub fn priority(&self) -> Priority {
        self.0.priority
    }

    /// The labels of the task.
    #[must_use]
    pub fn labels(&self) -> &BTreeSet<LabelId> {
        &self.0.labels
    }

    /// The place in the default order of a list.
    #[must_use]
    pub fn place(&self) -> TaskPlace {
        TaskPlace::new(self.0.priority, self.0.created_at, self.0.id)
    }

    /// When the task must be complete.
    #[must_use]
    pub fn due_at(&self) -> Option<Timestamp> {
        self.0.due_at
    }

    /// Who must do the task. A closed task has none.
    #[must_use]
    pub fn assignment(&self) -> Option<&Assignment> {
        self.0.assignment.as_ref()
    }

    /// Whether the text of the task came from outside. It never changes.
    #[must_use]
    pub fn origin(&self) -> Origin {
        self.0.origin
    }

    /// The identifier in the system that the task came from.
    #[must_use]
    pub fn external_ref(&self) -> Option<&ExternalRef> {
        self.0.external_ref.as_ref()
    }

    /// The keys and values of other programs.
    #[must_use]
    pub fn metadata(&self) -> &Metadata {
        &self.0.metadata
    }

    /// The actor that created the task.
    #[must_use]
    pub fn created_by(&self) -> ActorId {
        self.0.created_by
    }

    /// When the actor created it.
    #[must_use]
    pub fn created_at(&self) -> Timestamp {
        self.0.created_at
    }

    /// When the task changed last.
    #[must_use]
    pub fn updated_at(&self) -> Timestamp {
        self.0.updated_at
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::{Name, flow::LaneKey};

    fn lane(first_id: u128) -> (Lane, Vec<Status>) {
        let ids = [1, 2, 3, 4, 5, 6, 7].map(|id| StatusId::new(Uuid::from_u128(first_id + id)));
        let new = Lane::create(
            LaneId::new(Uuid::from_u128(first_id)),
            LaneKey::new("ENG").unwrap(),
            Name::new("Engineering").unwrap(),
            None,
            ids,
            false,
        )
        .unwrap();
        let statuses = new
            .statuses
            .iter()
            .map(|status| status.object().clone())
            .collect();

        (new.lane.object().clone(), statuses)
    }

    fn create(
        lane: &Lane,
        statuses: &[Status],
        status: Option<StatusChoice>,
    ) -> Result<Changed<Task>, CreateTaskError> {
        let new = NewTask {
            id: TaskId::new(Uuid::from_u128(1)),
            number: TaskNumber::new(12).unwrap(),
            title: Title::new("Fix login").unwrap(),
            description: None,
            status,
            parent: None,
            priority: Priority::default(),
            labels: Vec::new(),
            due_at: None,
            origin: Origin::Internal,
            external_ref: None,
            metadata: Metadata::default(),
            created_by: ActorId::new(Uuid::from_u128(2)),
            created_at: Timestamp::from_unix_millis(5),
        };

        Task::create(lane, statuses, &[], new)
    }

    #[test]
    fn a_status_can_come_from_its_name_its_type_or_its_id() {
        let (lane, statuses) = lane(100);
        let name = |name| Some(StatusChoice::Name(Name::new(name).unwrap()));

        for (choice, expected) in [
            (None, "Todo"),
            (name("Backlog"), "Backlog"),
            (name("in progress"), "In Progress"),
            (Some(StatusChoice::Type(StatusType::Done)), "Done"),
            (Some(StatusChoice::Id(statuses[0].id())), "Triage"),
        ] {
            let created = create(&lane, &statuses, choice).unwrap();
            let task = created.object();
            let status = statuses.iter().find(|status| status.id() == task.status());
            let status = status.unwrap();

            assert_eq!(status.name().as_str(), expected);
            assert_eq!(task.status_type(), status.status_type());
        }

        let unknown = name("Doing");

        assert_eq!(
            create(&lane, &statuses, unknown.clone()),
            Err(StatusUnknown(unknown).into())
        );
    }

    #[test]
    fn a_type_selects_its_first_status_by_position() {
        let (_, mut statuses) = lane(100);

        statuses.reverse();

        let of_type = StatusChoice::Type(StatusType::Active);
        let first = of_type.find(&statuses).unwrap().clone();
        let earlier = Status::from_stored(crate::flow::StoredStatus {
            id: StatusId::new(Uuid::from_u128(900)),
            lane: first.lane(),
            name: Name::new("Planning").unwrap(),
            status_type: StatusType::Active,
            position: first.position() - 1,
        });

        statuses.push(earlier.clone());
        assert_eq!(of_type.find(&statuses), Some(&earlier));
    }

    #[test]
    fn the_first_place_has_the_highest_priority_then_the_oldest_task() {
        let place = |priority, created_at, id| {
            TaskPlace::new(
                priority,
                Timestamp::from_unix_millis(created_at),
                TaskId::new(Uuid::from_u128(id)),
            )
        };

        assert!(
            [
                place(Priority::Urgent, 3, 9),
                place(Priority::High, 2, 8),
                place(Priority::Medium, 1, 7),
                place(Priority::Medium, 2, 5),
                place(Priority::Medium, 2, 6),
                place(Priority::Low, 0, 1),
            ]
            .is_sorted_by(|one, next| one < next)
        );
    }

    #[test]
    fn the_status_must_belong_to_the_lane() {
        let (lane, _) = lane(100);
        let (_, others) = self::lane(200);

        for choice in [
            None,
            Some(StatusChoice::Id(others[0].id())),
            Some(StatusChoice::Type(StatusType::Todo)),
        ] {
            assert!(create(&lane, &others, choice).is_err());
        }
    }
}

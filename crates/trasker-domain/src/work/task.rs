use std::collections::BTreeSet;

use thiserror::Error;

use super::{
    Assignment, Label, LabelChoice, LabelError, Metadata, ParentClosed, SortValues, TaskKey,
    TaskNumber, TaskOrder, TaskPlace, sub_tasks,
};
use crate::{
    ActorId, Changed, LabelId, LaneId, LongText, Mentions, ProjectId, ShortText, StatusId, TaskId,
    Timestamp,
    access::Origin,
    events::{EventData, EventNumber},
    flow::{Lane, Status, StatusChoice, StatusError, StatusType},
    planning::{Project, ProjectArchived},
};

/// What a task is about, in one line.
pub type Title = ShortText<200>;

/// The identifier of a task in the system it came from, such as an email message
/// ID. Only one task can have it.
pub type ExternalRef = ShortText<1_000>;

/// The details of a task, and where they came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Description {
    /// The text, in Markdown.
    pub text: LongText,
    /// It is external if the task is, or if an external actor wrote the text.
    pub origin: Origin,
}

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

impl Priority {
    /// The place in the usual order: the highest priority is first, so it has
    /// the lowest number. A store sorts by it and keeps it for all time, so these
    /// numbers never change.
    #[must_use]
    pub fn rank(self) -> i64 {
        match self {
            Self::Urgent => 1,
            Self::High => 2,
            Self::Medium => 3,
            Self::Low => 4,
        }
    }

    /// Finds the priority with this rank.
    #[must_use]
    pub fn from_rank(rank: i64) -> Option<Self> {
        [Self::Urgent, Self::High, Self::Medium, Self::Low]
            .into_iter()
            .find(|priority| priority.rank() == rank)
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
    pub description: Option<Description>,
    pub lane: LaneId,
    pub status: StatusId,
    pub status_type: StatusType,
    pub parent: Option<TaskId>,
    pub project: Option<ProjectId>,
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
    pub project: Option<Project>,
    pub priority: Priority,
    pub labels: Vec<LabelChoice>,
    pub due_at: Option<Timestamp>,
    pub origin: Origin,
    pub external_ref: Option<ExternalRef>,
    pub metadata: Metadata,
    pub created_by: ActorId,
    pub created_at: Timestamp,
}

/// The reason that a lane does not get a new task.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[expect(missing_docs, reason = "each error describes itself")]
pub enum CreateTaskError {
    #[error(transparent)]
    Status(#[from] StatusError),
    #[error(transparent)]
    Label(#[from] LabelError),
    #[error(transparent)]
    ParentClosed(#[from] ParentClosed),
    #[error(transparent)]
    ProjectArchived(#[from] ProjectArchived),
}

impl Task {
    /// Makes a task in a lane. `statuses` has all statuses of the lane, and
    /// `labels` has all labels that the caller can use.
    ///
    /// # Errors
    ///
    /// Refuses a status that the lane does not have or that is archived, a label
    /// that its tasks cannot get, an open task below a closed parent, and an
    /// archived project.
    pub fn create(
        lane: &Lane,
        statuses: &[Status],
        labels: &[Label],
        new: NewTask,
    ) -> Result<Changed<Self>, CreateTaskError> {
        let status = match &new.status {
            Some(choice) => choice.select(lane.id(), statuses)?,
            None => lane.default_among(statuses)?,
        };
        let mut task_labels = BTreeSet::new();

        for choice in &new.labels {
            choice.add_to(&mut task_labels, lane.id(), labels)?;
        }

        sub_tasks::refuse_closed(new.parent.as_ref(), status.status_type().is_closed())?;
        new.project
            .as_ref()
            .map_or(Ok(()), Project::check_new_task)?;

        let task = Self(StoredTask {
            id: new.id,
            key: TaskKey::new(lane.key().clone(), new.number),
            title: new.title,
            description: new.description.map(|text| Description {
                text,
                origin: new.origin,
            }),
            lane: lane.id(),
            status: status.id(),
            status_type: status.status_type(),
            parent: new.parent.as_ref().map(Self::id),
            project: new.project.as_ref().map(Project::id),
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

    /// The details, with their origin.
    #[must_use]
    pub fn description(&self) -> Option<&Description> {
        self.0.description.as_ref()
    }

    /// The keys that the text of the task mentions. External text mentions
    /// nothing, so that an email cannot connect itself to internal tasks.
    #[must_use]
    pub fn mentioned_keys(&self) -> Vec<TaskKey> {
        match self.description() {
            Some(Description {
                text,
                origin: Origin::Internal,
            }) => Mentions::in_text(text).tasks().to_vec(),
            Some(Description {
                origin: Origin::External,
                ..
            })
            | None => Vec::new(),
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

    /// The outcome that the task is for. A project can have tasks from many
    /// lanes.
    #[must_use]
    pub fn project(&self) -> Option<ProjectId> {
        self.0.project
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

    /// The place in an order of a list.
    #[must_use]
    pub fn place(&self, order: TaskOrder) -> TaskPlace {
        order.place(SortValues {
            priority: self.0.priority,
            created_at: self.0.created_at,
            updated_at: self.0.updated_at,
            due_at: self.0.due_at,
            id: self.0.id,
        })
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

    /// Whether the task came from outside. It never changes, and it says nothing
    /// about a later description of an internal task.
    #[must_use]
    pub fn origin(&self) -> Origin {
        self.0.origin
    }

    /// Whether the task or its description came from outside. Then a reader must
    /// use its texts as data. An external title does not become internal, also if
    /// someone writes a new description.
    #[must_use]
    pub fn origin_of_texts(&self) -> Origin {
        match self.description() {
            Some(Description {
                origin: Origin::External,
                ..
            }) => Origin::External,
            Some(Description {
                origin: Origin::Internal,
                ..
            })
            | None => self.origin(),
        }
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
            project: None,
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
            Err(StatusError::Unknown(unknown).into())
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
            color: None,
            description: None,
            is_archived: false,
        });

        statuses.push(earlier.clone());
        assert_eq!(of_type.find(&statuses), Some(&earlier));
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

    #[test]
    fn the_texts_are_external_if_the_task_or_its_description_is() {
        use Origin::{External, Internal};

        let (lane, statuses) = lane(100);
        let mut task = create(&lane, &statuses, None).unwrap().object().clone();

        for (origin, of_description, expected) in [
            (Internal, None, Internal),
            (Internal, Some(Internal), Internal),
            (Internal, Some(External), External),
            (External, None, External),
            (External, Some(Internal), External),
            (External, Some(External), External),
        ] {
            task.0.origin = origin;
            task.0.description = of_description.map(|origin| Description {
                text: LongText::new("Text").unwrap(),
                origin,
            });

            assert_eq!(task.origin_of_texts(), expected);
        }
    }
}

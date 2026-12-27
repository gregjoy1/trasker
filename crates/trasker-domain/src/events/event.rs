#![warn(clippy::wildcard_enum_match_arm)]

use std::collections::{BTreeMap, BTreeSet};

use super::EventType;
use crate::{
    ActorId, ArtifactId, Color, CommentId, EventId, GrantId, LabelId, LaneId, LongText, Name,
    ProjectId, RelationId, StatusId, Summary, TaskId, Timestamp, TokenId, WorkspaceId,
    access::{Actor, Grant, Scope, Token, TokenKind, Workspace, WorkspaceName},
    collaboration::{Artifact, Comment},
    flow::{Lane, Status, StatusType},
    planning::{Project, ProjectStatus},
    work::{
        Assignment, Description, Label, MetadataKey, MetadataValue, Priority, Relation,
        ReleaseReason, Task, TaskKey, Title,
    },
};

/// The place of an event in the log. It always increases, and can have gaps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EventNumber(i64);

impl EventNumber {
    /// The place before the first event.
    pub const START: Self = Self(0);

    /// Makes a number that a store or a caller supplies.
    #[must_use]
    pub const fn new(number: i64) -> Self {
        Self(number)
    }

    /// The number without its type.
    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// A permanent record of one change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// The place in the log. The store sets it.
    pub number: EventNumber,
    /// The permanent identifier.
    pub id: EventId,
    /// When the change occurred.
    pub occurred_at: Timestamp,
    /// Who and what caused the change.
    pub cause: Cause,
    /// What changed.
    pub data: EventData,
}

/// Who and what caused a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cause {
    /// The actor.
    pub actor: ActorId,
    /// The session that the caller gave.
    pub session: Option<Name>,
    /// The token of the command. Offline commands and calculated events have
    /// none.
    pub token: Option<(TokenId, TokenKind)>,
    /// The event that made the caller act.
    pub caused_by: Option<EventId>,
    /// The value that makes a repeat of the command safe.
    pub request_id: Option<Name>,
}

impl Cause {
    /// The cause of an offline command.
    #[must_use]
    pub fn system(actor: ActorId) -> Self {
        Self {
            actor,
            session: None,
            token: None,
            caused_by: None,
            request_id: None,
        }
    }
}

/// What changed, with the old and the new values. A new object has no old
/// values, so its event holds the object.
///
/// An event names other objects only by identifier.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "each name is the type of the event")]
pub enum EventData {
    WorkspaceInitialized(Workspace),
    WorkspaceUpdated(WorkspaceUpdated),
    ActorCreated(Actor),
    ActorUpdated(ActorUpdated),
    ActorDeactivated(ActorId),
    ActorReactivated(ActorId),
    GrantGiven(Grant),
    GrantRevoked(Grant),
    TokenCreated(Token),
    TokenRevoked(TokenRevoked),
    LabelCreated(Label),
    LabelUpdated(LabelUpdated),
    LabelArchived(LabelArchiving),
    LabelRestored(LabelArchiving),
    LaneCreated(Lane),
    LaneUpdated(LaneUpdated),
    LaneArchived(LaneId),
    LaneRestored(LaneId),
    StatusCreated(Status),
    StatusUpdated(StatusUpdated),
    StatusArchived(StatusArchiving),
    StatusRestored(StatusArchiving),
    ProjectCreated(Project),
    ProjectUpdated(ProjectUpdated),
    ProjectStatusChanged(ProjectStatusChanged),
    ProjectArchived(ProjectId),
    ProjectRestored(ProjectId),
    TaskCreated(Task),
    TaskUpdated(TaskUpdated),
    TaskParentChanged(TaskParentChanged),
    TaskProjectChanged(TaskProjectChanged),
    TaskStatusChanged(TaskStatusChanged),
    TaskLaneChanged(TaskLaneChanged),
    TaskBlocked(TaskOfLane),
    TaskUnblocked(TaskOfLane),
    TaskSubTasksClosed(TaskOfLane),
    RelationAdded(RelationChanged),
    RelationRemoved(RelationChanged),
    CommentAdded(CommentAdded),
    CommentEdited(CommentEdited),
    CommentMentioned(CommentMentioned),
    QuestionAsked(QuestionAsked),
    QuestionReplied(QuestionReplied),
    QuestionAnswered(QuestionAnswered),
    QuestionWithdrawn(QuestionWithdrawn),
    ArtifactAdded(ArtifactAdded),
    ArtifactArchived(ArtifactArchiving),
    ArtifactRestored(ArtifactArchiving),
    TaskLabelsChanged(TaskLabelsChanged),
    TaskTaken(AssignmentChange),
    TaskReleased(AssignmentChange, Option<ReleaseReason>),
    TaskAssigned(AssignmentChange),
    TaskMetadataChanged(TaskMetadataChanged),
}

/// A value before and after a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the names say which value it is")]
pub struct Replaced<T> {
    pub old: T,
    pub new: T,
}

/// A new name of the workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    missing_docs,
    reason = "the methods of `Workspace` describe the values"
)]
pub struct WorkspaceUpdated {
    pub workspace: WorkspaceId,
    pub name: Replaced<WorkspaceName>,
}

/// A new display name of an actor.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Actor` describe the values")]
pub struct ActorUpdated {
    pub actor: ActorId,
    pub display_name: Replaced<Name>,
}

/// The end of a token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Token` describe the values")]
pub struct TokenRevoked {
    pub token: TokenId,
    pub revoked_at: Timestamp,
}

/// New values of a label. A value that did not change is `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Label` describe the values")]
pub struct LabelUpdated {
    pub label: LabelId,
    pub scope: Scope,
    pub name: Option<Replaced<Name>>,
    pub color: Option<Replaced<Option<Color>>>,
    pub description: Option<Replaced<Option<Summary>>>,
}

/// An archive or a restore of a label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Label` describe the values")]
pub struct LabelArchiving {
    pub label: LabelId,
    pub scope: Scope,
}

/// New values of a lane. A value that did not change is `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Lane` describe the values")]
pub struct LaneUpdated {
    pub lane: LaneId,
    pub name: Option<Replaced<Name>>,
    pub description: Option<Replaced<Option<Summary>>>,
    pub default_status: Option<Replaced<StatusId>>,
}

/// New values of a project. A value that did not change is `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Project` describe the values")]
pub struct ProjectUpdated {
    pub project: ProjectId,
    pub name: Option<Replaced<Name>>,
    pub description: Option<Replaced<Option<LongText>>>,
    pub target_at: Option<Replaced<Option<Timestamp>>>,
}

/// A new status of a project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Project` describe the values")]
pub struct ProjectStatusChanged {
    pub project: ProjectId,
    pub status: Replaced<ProjectStatus>,
}

/// New values of a status. A value that did not change is `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Status` describe the values")]
pub struct StatusUpdated {
    pub status: StatusId,
    pub lane: LaneId,
    pub name: Option<Replaced<Name>>,
    pub color: Option<Replaced<Option<Color>>>,
    pub description: Option<Replaced<Option<Summary>>>,
    pub position: Option<Replaced<u32>>,
}

/// An archive or a restore of a status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Status` describe the values")]
pub struct StatusArchiving {
    pub status: StatusId,
    pub lane: LaneId,
}

/// New content of a task. A value that did not change is `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Task` describe the values")]
pub struct TaskUpdated {
    pub of: TaskOfLane,
    pub title: Option<Replaced<Title>>,
    pub description: Option<Replaced<Option<Description>>>,
    pub priority: Option<Replaced<Priority>>,
    pub due_at: Option<Replaced<Option<Timestamp>>>,
}

/// A task that got a different parent, or has none now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Task` describe the values")]
pub struct TaskParentChanged {
    pub of: TaskOfLane,
    pub parent: Replaced<Option<TaskId>>,
}

/// A task that came into a project, or went out of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Task` describe the values")]
pub struct TaskProjectChanged {
    pub of: TaskOfLane,
    pub project: Replaced<Option<ProjectId>>,
}

/// The move of a task to a different status of its lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Task` describe the values")]
pub struct TaskStatusChanged {
    pub of: TaskOfLane,
    pub status: Replaced<StatusId>,
    /// The two types can be equal, because a lane can have many statuses of one
    /// type.
    pub status_type: Replaced<StatusType>,
}

/// The move of a task to a different lane.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Task` describe the values")]
pub struct TaskLaneChanged {
    pub task: TaskId,
    pub lane: Replaced<LaneId>,
    pub key: Replaced<TaskKey>,
    /// `None` if the status also gets a different type. Then a
    /// `TaskStatusChanged` comes later, and it has the new status.
    pub status: Option<SameTypeStatus>,
}

/// A different status with the same type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Task` describe the values")]
pub struct SameTypeStatus {
    pub status: Replaced<StatusId>,
    pub status_type: StatusType,
}

/// The task of an event. An event has nothing more if it has no old or new
/// values of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Task` describe the values")]
pub struct TaskOfLane {
    pub task: TaskId,
    /// The lane of the task at the time of the event.
    pub lane: LaneId,
}

impl TaskOfLane {
    /// The task with its lane now.
    #[must_use]
    pub fn of(task: &Task) -> Self {
        Self {
            task: task.id(),
            lane: task.lane(),
        }
    }
}

/// A relation that came or went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelationChanged {
    /// The relation, with all its values.
    pub relation: Relation,
    /// The lanes of the source and of the target at the time of the change.
    pub lanes: [LaneId; 2],
}

/// A new comment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommentAdded {
    /// The comment, with all its values.
    pub comment: Comment,
    /// The lane of its task at the time of the event.
    pub lane: LaneId,
}

/// A new text of a comment.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Comment` describe the values")]
pub struct CommentEdited {
    pub comment: CommentId,
    /// The lane of its task at the time of the event.
    pub lane: LaneId,
    pub body: Replaced<LongText>,
    pub edited_at: Replaced<Option<Timestamp>>,
}

/// An actor that the new text of a comment names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommentMentioned {
    /// The comment with the text.
    pub comment: CommentId,
    /// The lane of its task at the time of the event.
    pub lane: LaneId,
    /// The mentioned actor.
    pub actor: ActorId,
}

/// A new question. It has no `CommentAdded`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestionAsked {
    /// The comment that asks, with all its values.
    pub question: Comment,
    /// The lane of its task at the time of the event.
    pub lane: LaneId,
}

/// A new reply to a question. The reply itself has a `CommentAdded` before it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "`Question` describes the values")]
pub struct QuestionReplied {
    pub question: CommentId,
    /// The lane of its task at the time of the event.
    pub lane: LaneId,
    pub last_reply: Replaced<Option<CommentId>>,
}

/// The first answer of a question, or a different one.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "`Question` describes the values")]
pub struct QuestionAnswered {
    pub question: CommentId,
    /// The lane of its task at the time of the event.
    pub lane: LaneId,
    /// Without an old answer, the question was open.
    pub answer: Replaced<Option<CommentId>>,
}

/// An open question that needs no answer now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestionWithdrawn {
    /// The comment that asks.
    pub question: CommentId,
    /// The lane of its task at the time of the event.
    pub lane: LaneId,
}

/// A new artifact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtifactAdded {
    /// The artifact, with all its values.
    pub artifact: Artifact,
    /// The lane of its task at the time of the event. An artifact of a project
    /// has none.
    pub lane: Option<LaneId>,
}

/// An archive or a restore of an artifact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArtifactArchiving {
    /// The artifact.
    pub artifact: ArtifactId,
    /// The lane of its task at the time of the event. An artifact of a project
    /// has none.
    pub lane: Option<LaneId>,
}

/// New labels of a task.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Task` describe the values")]
pub struct TaskLabelsChanged {
    pub of: TaskOfLane,
    /// All labels before and after the change.
    pub labels: Replaced<BTreeSet<LabelId>>,
}

/// A new assignee or hold of a task, or the end of one.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Task` describe the values")]
pub struct AssignmentChange {
    pub of: TaskOfLane,
    pub assignment: Replaced<Option<Assignment>>,
}

/// New values of metadata keys.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Task` describe the values")]
pub struct TaskMetadataChanged {
    pub of: TaskOfLane,
    /// Only the keys that changed. `None` says that the key was or is empty.
    pub changes: BTreeMap<MetadataKey, Replaced<Option<MetadataValue>>>,
}

/// The object that an event changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(missing_docs, reason = "each name is the type of the object")]
pub enum Subject {
    Workspace(WorkspaceId),
    Actor(ActorId),
    Grant(GrantId),
    Token(TokenId),
    Label(LabelId),
    Lane(LaneId),
    Status(StatusId),
    Project(ProjectId),
    Task(TaskId),
    Relation(RelationId),
    Comment(CommentId),
    Question(CommentId),
    Artifact(ArtifactId),
}

impl EventData {
    /// The type of the event.
    #[must_use]
    pub fn event_type(&self) -> EventType {
        match self {
            Self::WorkspaceInitialized(_) => EventType::WorkspaceInitialized,
            Self::WorkspaceUpdated(_) => EventType::WorkspaceUpdated,
            Self::ActorCreated(_) => EventType::ActorCreated,
            Self::ActorUpdated(_) => EventType::ActorUpdated,
            Self::ActorDeactivated(_) => EventType::ActorDeactivated,
            Self::ActorReactivated(_) => EventType::ActorReactivated,
            Self::GrantGiven(_) => EventType::GrantGiven,
            Self::GrantRevoked(_) => EventType::GrantRevoked,
            Self::TokenCreated(_) => EventType::TokenCreated,
            Self::TokenRevoked(_) => EventType::TokenRevoked,
            Self::LabelCreated(_) => EventType::LabelCreated,
            Self::LabelUpdated(_) => EventType::LabelUpdated,
            Self::LabelArchived(_) => EventType::LabelArchived,
            Self::LabelRestored(_) => EventType::LabelRestored,
            Self::LaneCreated(_) => EventType::LaneCreated,
            Self::LaneUpdated(_) => EventType::LaneUpdated,
            Self::LaneArchived(_) => EventType::LaneArchived,
            Self::LaneRestored(_) => EventType::LaneRestored,
            Self::StatusCreated(_) => EventType::StatusCreated,
            Self::StatusUpdated(_) => EventType::StatusUpdated,
            Self::StatusArchived(_) => EventType::StatusArchived,
            Self::StatusRestored(_) => EventType::StatusRestored,
            Self::ProjectCreated(_) => EventType::ProjectCreated,
            Self::ProjectUpdated(_) => EventType::ProjectUpdated,
            Self::ProjectStatusChanged(_) => EventType::ProjectStatusChanged,
            Self::ProjectArchived(_) => EventType::ProjectArchived,
            Self::ProjectRestored(_) => EventType::ProjectRestored,
            Self::TaskCreated(_) => EventType::TaskCreated,
            Self::TaskUpdated(_) => EventType::TaskUpdated,
            Self::TaskParentChanged(_) => EventType::TaskParentChanged,
            Self::TaskProjectChanged(_) => EventType::TaskProjectChanged,
            Self::TaskStatusChanged(_) => EventType::TaskStatusChanged,
            Self::TaskLaneChanged(_) => EventType::TaskLaneChanged,
            Self::TaskBlocked(_) => EventType::TaskBlocked,
            Self::TaskUnblocked(_) => EventType::TaskUnblocked,
            Self::TaskSubTasksClosed(_) => EventType::TaskSubTasksClosed,
            Self::RelationAdded(_) => EventType::RelationAdded,
            Self::RelationRemoved(_) => EventType::RelationRemoved,
            Self::CommentAdded(_) => EventType::CommentAdded,
            Self::CommentEdited(_) => EventType::CommentEdited,
            Self::CommentMentioned(_) => EventType::CommentMentioned,
            Self::QuestionAsked(_) => EventType::QuestionAsked,
            Self::QuestionReplied(_) => EventType::QuestionReplied,
            Self::QuestionAnswered(_) => EventType::QuestionAnswered,
            Self::QuestionWithdrawn(_) => EventType::QuestionWithdrawn,
            Self::ArtifactAdded(_) => EventType::ArtifactAdded,
            Self::ArtifactArchived(_) => EventType::ArtifactArchived,
            Self::ArtifactRestored(_) => EventType::ArtifactRestored,
            Self::TaskLabelsChanged(_) => EventType::TaskLabelsChanged,
            Self::TaskTaken(_) => EventType::TaskTaken,
            Self::TaskReleased(..) => EventType::TaskReleased,
            Self::TaskAssigned(_) => EventType::TaskAssigned,
            Self::TaskMetadataChanged(_) => EventType::TaskMetadataChanged,
        }
    }

    /// The object that changed.
    #[must_use]
    pub fn subject(&self) -> Subject {
        match self {
            Self::WorkspaceInitialized(workspace) => Subject::Workspace(workspace.id()),
            Self::WorkspaceUpdated(change) => Subject::Workspace(change.workspace),
            Self::ActorCreated(actor) => Subject::Actor(actor.id()),
            Self::ActorUpdated(change) => Subject::Actor(change.actor),
            Self::ActorDeactivated(actor) | Self::ActorReactivated(actor) => Subject::Actor(*actor),
            Self::GrantGiven(grant) | Self::GrantRevoked(grant) => Subject::Grant(grant.id()),
            Self::TokenCreated(token) => Subject::Token(token.id()),
            Self::TokenRevoked(change) => Subject::Token(change.token),
            Self::LabelCreated(label) => Subject::Label(label.id()),
            Self::LabelUpdated(change) => Subject::Label(change.label),
            Self::LabelArchived(change) | Self::LabelRestored(change) => {
                Subject::Label(change.label)
            }
            Self::LaneCreated(lane) => Subject::Lane(lane.id()),
            Self::LaneUpdated(change) => Subject::Lane(change.lane),
            Self::LaneArchived(lane) | Self::LaneRestored(lane) => Subject::Lane(*lane),
            Self::StatusCreated(status) => Subject::Status(status.id()),
            Self::StatusUpdated(change) => Subject::Status(change.status),
            Self::StatusArchived(change) | Self::StatusRestored(change) => {
                Subject::Status(change.status)
            }
            Self::ProjectCreated(project) => Subject::Project(project.id()),
            Self::ProjectUpdated(change) => Subject::Project(change.project),
            Self::ProjectStatusChanged(change) => Subject::Project(change.project),
            Self::ProjectArchived(project) | Self::ProjectRestored(project) => {
                Subject::Project(*project)
            }
            Self::TaskCreated(task) => Subject::Task(task.id()),
            Self::TaskLaneChanged(change) => Subject::Task(change.task),
            Self::TaskUpdated(TaskUpdated { of, .. })
            | Self::TaskParentChanged(TaskParentChanged { of, .. })
            | Self::TaskProjectChanged(TaskProjectChanged { of, .. })
            | Self::TaskStatusChanged(TaskStatusChanged { of, .. })
            | Self::TaskLabelsChanged(TaskLabelsChanged { of, .. })
            | Self::TaskTaken(AssignmentChange { of, .. })
            | Self::TaskReleased(AssignmentChange { of, .. }, _)
            | Self::TaskAssigned(AssignmentChange { of, .. })
            | Self::TaskMetadataChanged(TaskMetadataChanged { of, .. })
            | Self::TaskBlocked(of)
            | Self::TaskUnblocked(of)
            | Self::TaskSubTasksClosed(of) => Subject::Task(of.task),
            Self::RelationAdded(change) | Self::RelationRemoved(change) => {
                Subject::Relation(change.relation.id())
            }
            Self::CommentAdded(change) => Subject::Comment(change.comment.id()),
            Self::CommentEdited(change) => Subject::Comment(change.comment),
            Self::CommentMentioned(change) => Subject::Comment(change.comment),
            Self::QuestionAsked(change) => Subject::Question(change.question.id()),
            Self::QuestionReplied(change) => Subject::Question(change.question),
            Self::QuestionAnswered(change) => Subject::Question(change.question),
            Self::QuestionWithdrawn(change) => Subject::Question(change.question),
            Self::ArtifactAdded(change) => Subject::Artifact(change.artifact.id()),
            Self::ArtifactArchived(change) | Self::ArtifactRestored(change) => {
                Subject::Artifact(change.artifact)
            }
        }
    }

    /// The lanes that the change concerns. Filters use them. They do not
    /// control access.
    #[must_use]
    pub fn lanes(&self) -> Vec<LaneId> {
        match self {
            Self::LaneCreated(lane) => vec![lane.id()],
            Self::LaneUpdated(change) => vec![change.lane],
            Self::LaneArchived(lane) | Self::LaneRestored(lane) => vec![*lane],
            Self::StatusCreated(status) => vec![status.lane()],
            Self::StatusUpdated(change) => vec![change.lane],
            Self::StatusArchived(change) | Self::StatusRestored(change) => vec![change.lane],
            Self::TaskCreated(task) => vec![task.lane()],
            Self::TaskLaneChanged(change) => vec![change.lane.old, change.lane.new],
            Self::TaskUpdated(TaskUpdated { of, .. })
            | Self::TaskParentChanged(TaskParentChanged { of, .. })
            | Self::TaskProjectChanged(TaskProjectChanged { of, .. })
            | Self::TaskStatusChanged(TaskStatusChanged { of, .. })
            | Self::TaskLabelsChanged(TaskLabelsChanged { of, .. })
            | Self::TaskTaken(AssignmentChange { of, .. })
            | Self::TaskReleased(AssignmentChange { of, .. }, _)
            | Self::TaskAssigned(AssignmentChange { of, .. })
            | Self::TaskMetadataChanged(TaskMetadataChanged { of, .. })
            | Self::TaskBlocked(of)
            | Self::TaskUnblocked(of)
            | Self::TaskSubTasksClosed(of) => vec![of.lane],
            Self::RelationAdded(change) | Self::RelationRemoved(change) => {
                let [source, target] = change.lanes;

                if source == target {
                    vec![source]
                } else {
                    vec![source, target]
                }
            }
            Self::CommentAdded(change) => vec![change.lane],
            Self::CommentEdited(change) => vec![change.lane],
            Self::CommentMentioned(change) => vec![change.lane],
            Self::QuestionAsked(change) => vec![change.lane],
            Self::QuestionReplied(change) => vec![change.lane],
            Self::QuestionAnswered(change) => vec![change.lane],
            Self::QuestionWithdrawn(change) => vec![change.lane],
            Self::ArtifactAdded(change) => change.lane.into_iter().collect(),
            Self::ArtifactArchived(change) | Self::ArtifactRestored(change) => {
                change.lane.into_iter().collect()
            }
            Self::GrantGiven(grant) | Self::GrantRevoked(grant) => {
                grant.scope().lane().into_iter().collect()
            }
            Self::LabelCreated(label) => label.scope().lane().into_iter().collect(),
            Self::LabelUpdated(change) => change.scope.lane().into_iter().collect(),
            Self::LabelArchived(change) | Self::LabelRestored(change) => {
                change.scope.lane().into_iter().collect()
            }
            Self::WorkspaceInitialized(_)
            | Self::WorkspaceUpdated(_)
            | Self::ActorCreated(_)
            | Self::ActorUpdated(_)
            | Self::ActorDeactivated(_)
            | Self::ActorReactivated(_)
            | Self::TokenCreated(_)
            | Self::TokenRevoked(_)
            | Self::ProjectCreated(_)
            | Self::ProjectUpdated(_)
            | Self::ProjectStatusChanged(_)
            | Self::ProjectArchived(_)
            | Self::ProjectRestored(_) => Vec::new(),
        }
    }

    /// The task that gets a new version from this event (R3). A change to the
    /// holder, the metadata, the relations, the comments or the artifacts of a task
    /// gives none.
    #[must_use]
    pub fn versioned_task(&self) -> Option<TaskId> {
        match self {
            Self::TaskCreated(task) => Some(task.id()),
            Self::TaskLaneChanged(change) => Some(change.task),
            Self::TaskUpdated(TaskUpdated { of, .. })
            | Self::TaskParentChanged(TaskParentChanged { of, .. })
            | Self::TaskProjectChanged(TaskProjectChanged { of, .. })
            | Self::TaskStatusChanged(TaskStatusChanged { of, .. })
            | Self::TaskLabelsChanged(TaskLabelsChanged { of, .. }) => Some(of.task),
            Self::WorkspaceInitialized(_)
            | Self::WorkspaceUpdated(_)
            | Self::ActorCreated(_)
            | Self::ActorUpdated(_)
            | Self::ActorDeactivated(_)
            | Self::ActorReactivated(_)
            | Self::GrantGiven(_)
            | Self::GrantRevoked(_)
            | Self::TokenCreated(_)
            | Self::TokenRevoked(_)
            | Self::LabelCreated(_)
            | Self::LabelUpdated(_)
            | Self::LabelArchived(_)
            | Self::LabelRestored(_)
            | Self::LaneCreated(_)
            | Self::LaneUpdated(_)
            | Self::LaneArchived(_)
            | Self::LaneRestored(_)
            | Self::StatusCreated(_)
            | Self::StatusUpdated(_)
            | Self::StatusArchived(_)
            | Self::StatusRestored(_)
            | Self::ProjectCreated(_)
            | Self::ProjectUpdated(_)
            | Self::ProjectStatusChanged(_)
            | Self::ProjectArchived(_)
            | Self::ProjectRestored(_)
            | Self::TaskBlocked(_)
            | Self::TaskUnblocked(_)
            | Self::TaskSubTasksClosed(_)
            | Self::RelationAdded(_)
            | Self::RelationRemoved(_)
            | Self::CommentAdded(_)
            | Self::CommentEdited(_)
            | Self::CommentMentioned(_)
            | Self::QuestionAsked(_)
            | Self::QuestionReplied(_)
            | Self::QuestionAnswered(_)
            | Self::QuestionWithdrawn(_)
            | Self::ArtifactAdded(_)
            | Self::ArtifactArchived(_)
            | Self::ArtifactRestored(_)
            | Self::TaskTaken(_)
            | Self::TaskReleased(..)
            | Self::TaskAssigned(_)
            | Self::TaskMetadataChanged(_) => None,
        }
    }
}

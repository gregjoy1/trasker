//! The contract of the data store. `docs/design/storage.md` gives its rules.

mod changes;
pub mod sqlite;

pub use changes::{Change, Changes, NewEvent};

use std::error::Error as StdError;

use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use trasker_domain::{
    ActorId, ArtifactId, CommentId, GrantId, HistoryId, LabelId, LaneId, Name, ProjectId,
    SearchText, StatusId, TaskId, Timestamp, TokenId,
    access::{
        Access, Actor, Grant, Guarded, Handle, Level, Origin, Readable, Scope, Token, Workspace,
    },
    collaboration::{Artifact, ArtifactParent, Comment, FileHash},
    events::{Event, EventNumber, EventType, ObjectType, SavedRequest, TaskOfLane},
    flow::{Lane, LaneKey, Status, StatusType},
    planning::Project,
    work::{
        Assignment, CalculatedValues, ExternalRef, Label, Obstacles, Priority, Relation,
        RelationType, SavedTask, SortValues, Task, TaskFilter, TaskKey, TaskNumber, TaskOrder,
        TaskPlace, TaskWait, Title,
    },
};

use uuid::Uuid;

use crate::access::SecretHash;

/// Holds the state and the events of one workspace. A driver only loads and
/// saves: the steps of a command are in the operations.
pub trait Store: Send + Sync {
    /// Opens a view of one fixed state. Writes do not wait for it.
    ///
    /// # Errors
    ///
    /// Fails if the store fails.
    fn reader(&self) -> Result<Box<dyn Reader + '_>, StoreError>;

    /// Starts a write transaction, and waits until no other one is open.
    ///
    /// # Errors
    ///
    /// Fails if the store fails.
    fn writer(&self) -> Result<Box<dyn Writer + '_>, StoreError>;
}

/// Loads objects, facts and lists.
#[expect(
    clippy::missing_errors_doc,
    reason = "each method fails only if the store fails"
)]
pub trait Reader {
    /// The place of this state in the event log.
    fn position(&self) -> Result<Position, StoreError>;

    /// The workspace, if the store has one.
    fn workspace(&self) -> Result<Option<Workspace>, StoreError>;

    /// The actor with this identifier.
    fn actor(&self, id: ActorId) -> Result<Option<Actor>, StoreError>;

    /// The actor with this handle.
    fn actor_by_handle(&self, handle: &Handle) -> Result<Option<Actor>, StoreError>;

    /// The actors with these handles, in the order of the handles. It skips an
    /// unknown handle.
    fn actors_by_handles(&self, handles: &[Handle]) -> Result<Vec<ActorId>, StoreError>;

    /// The actors after a handle, by handle.
    fn actors(&self, after: Option<&str>, limit: u32) -> Result<Vec<Actor>, StoreError>;

    /// The grants of an actor that are not revoked.
    fn grants(&self, actor: ActorId) -> Result<Vec<Grant>, StoreError>;

    /// The grant with this identifier. It can be revoked.
    fn grant(&self, id: GrantId) -> Result<Option<ListedGrant>, StoreError>;

    /// The grants of all actors that are not revoked, by identifier.
    fn all_grants(&self) -> Result<Vec<ListedGrant>, StoreError>;

    /// The token with this hash. It can be expired or revoked.
    fn token_by_hash(&self, hash: &SecretHash) -> Result<Option<Token>, StoreError>;

    /// The token with this identifier.
    fn token(&self, id: TokenId) -> Result<Option<Token>, StoreError>;

    /// The tokens of a selection, from the oldest to the newest.
    fn tokens(&self, selection: &TokenSelection) -> Result<Vec<Token>, StoreError>;

    /// The tokens for `WorkspaceAdmins`: those of each actor that has `admin` on
    /// the workspace, also if they or the actor do not operate.
    fn admin_tokens(&self) -> Result<Vec<Token>, StoreError>;

    /// The label with this identifier.
    fn label(&self, id: LabelId) -> Result<Option<Label>, StoreError>;

    /// All labels of the workspace and its lanes, also the archived ones, by
    /// identifier.
    fn labels(&self) -> Result<Vec<Label>, StoreError>;

    /// The project with this identifier.
    fn project(&self, id: ProjectId) -> Result<Option<Project>, StoreError>;

    /// All projects, also the archived ones, by identifier.
    fn projects(&self) -> Result<Vec<Project>, StoreError>;

    /// The lane with this identifier.
    fn lane(&self, id: LaneId) -> Result<Option<Lane>, StoreError>;

    /// The lane with this key.
    fn lane_by_key(&self, key: &LaneKey) -> Result<Option<Lane>, StoreError>;

    /// All lanes, by key.
    fn lanes(&self) -> Result<Vec<Lane>, StoreError>;

    /// The statuses of a lane, also the archived ones, by position.
    fn lane_statuses(&self, lane: LaneId) -> Result<Vec<Status>, StoreError>;

    /// The status with this identifier.
    fn status(&self, id: StatusId) -> Result<Option<Status>, StoreError>;

    /// The number of open tasks in a status.
    fn open_tasks_with_status(&self, status: StatusId) -> Result<u32, StoreError>;

    /// The number of open tasks in a lane.
    fn open_tasks_in_lane(&self, lane: LaneId) -> Result<u32, StoreError>;

    /// The number for the next task of a lane. No task has or had it. When a
    /// task is saved, the store increases it.
    fn next_task_number(&self, lane: LaneId) -> Result<TaskNumber, StoreError>;

    /// The task with this identifier.
    fn task(&self, id: TaskId) -> Result<Option<SavedTask>, StoreError>;

    /// The task that has or had this key.
    fn task_by_key(&self, key: &TaskKey) -> Result<Option<SavedTask>, StoreError>;

    /// The tasks that have or had these keys, with their lanes now. A key
    /// without a task gives nothing. Two keys of one task give it two times.
    fn tasks_by_keys(&self, keys: &[TaskKey]) -> Result<Vec<TaskOfLane>, StoreError>;

    /// The task with this identifier from another system.
    fn task_by_external_ref(
        &self,
        external_ref: &ExternalRef,
    ) -> Result<Option<TaskId>, StoreError>;

    /// The tasks of a selection.
    fn tasks(&self, selection: &TaskSelection<'_>) -> Result<Vec<ListedTask>, StoreError>;

    /// The tasks of a selection with the longest wait, which is first.
    fn waiting_tasks(&self, selection: &WaitSelection<'_>) -> Result<Vec<WaitingTask>, StoreError>;

    /// The open sub-tasks of a task at all depths. Each one comes after its own
    /// parent. It finds none below a closed one, because there is none (R6).
    fn open_sub_tasks(&self, task: TaskId) -> Result<Vec<SavedTask>, StoreError>;

    /// The direct open sub-tasks of a task.
    fn open_sub_task_ids(&self, task: TaskId) -> Result<Vec<TaskId>, StoreError>;

    /// Each parent link on the path from a task upward, as the sub-task and its
    /// parent.
    fn parents_above(&self, task: TaskId) -> Result<Vec<(TaskId, TaskId)>, StoreError>;

    /// All tasks that are assigned to an actor, in all lanes.
    fn tasks_assigned_to(&self, actor: ActorId) -> Result<Vec<Task>, StoreError>;

    /// The relations of a task, in both directions.
    fn relations(&self, task: TaskId) -> Result<Vec<Relation>, StoreError>;

    /// The `mentions` relations that start at a task, each with the lane of its
    /// target.
    fn mentions_of(&self, task: TaskId) -> Result<Vec<(Relation, LaneId)>, StoreError>;

    /// Each `blocks` relation on a path that starts at a task, as its source and
    /// its target.
    fn blocks_after(&self, task: TaskId) -> Result<Vec<(TaskId, TaskId)>, StoreError>;

    /// The tasks that block a task, or did before they closed. It gives the
    /// types of their statuses.
    fn blockers(&self, task: TaskId) -> Result<Vec<(TaskId, StatusType)>, StoreError>;

    /// The links of a task, from the oldest to the newest. Those to tasks that
    /// the caller cannot read are last.
    fn links(&self, selection: &LinkSelection<'_>) -> Result<Vec<ListedLink>, StoreError>;

    /// The comment with this identifier.
    fn comment(&self, id: CommentId) -> Result<Option<ListedComment>, StoreError>;

    /// The comments and the replies of a task, from the oldest to the newest.
    fn comments(&self, selection: &CommentSelection) -> Result<Vec<ListedComment>, StoreError>;

    /// The replies to a comment, from the oldest to the newest.
    fn replies(&self, comment: CommentId) -> Result<Vec<ListedComment>, StoreError>;

    /// The open questions of a selection, from the oldest to the newest.
    fn questions(
        &self,
        selection: &QuestionSelection<'_>,
    ) -> Result<Vec<ListedComment>, StoreError>;

    /// The open questions with the longest wait for an actor, which is first.
    fn waiting_questions(
        &self,
        selection: &QuestionWaitSelection<'_>,
    ) -> Result<Vec<WaitingQuestion>, StoreError>;

    /// The newest mentions of an actor, on tasks where it did nothing since then.
    /// Each task has a maximum of one, and the newest is first.
    fn waiting_mentions(
        &self,
        selection: &MentionSelection<'_>,
    ) -> Result<Vec<WaitingMention>, StoreError>;

    /// All open questions on a task, from the oldest to the newest.
    fn open_questions(&self, task: TaskId) -> Result<Vec<ListedComment>, StoreError>;

    /// The number of the comments and the replies of a task.
    fn comment_count(&self, task: TaskId) -> Result<u32, StoreError>;

    /// The artifact with this identifier. It can be archived.
    fn artifact(&self, id: ArtifactId) -> Result<Option<ListedArtifact>, StoreError>;

    /// The artifacts of a selection, from the oldest to the newest.
    fn artifacts(&self, selection: &ArtifactSelection) -> Result<Vec<ListedArtifact>, StoreError>;

    /// The number of the artifacts of a task and of its comments, without the
    /// archived ones.
    fn artifact_count(&self, task: TaskId) -> Result<u32, StoreError>;

    /// If an artifact has this file. The artifact can be archived.
    fn uses_file(&self, file: FileHash) -> Result<bool, StoreError>;

    /// The objects that have all words of a selection, with the best match first.
    fn search(&self, selection: &SearchSelection<'_>) -> Result<Vec<SearchResult>, StoreError>;

    /// The command of an actor with this `request_id`. It can be one that the
    /// tracker must forget.
    fn request(&self, actor: ActorId, id: &Name) -> Result<Option<SavedRequest>, StoreError>;

    /// The events after a number, in number order.
    fn events_after(&self, after: EventNumber, limit: u32) -> Result<Vec<Event>, StoreError>;

    /// The events of one task after a number, in number order.
    fn task_events_after(&self, task: TaskId, after: EventNumber)
    -> Result<Vec<Event>, StoreError>;

    /// The events of a selection.
    fn events(&self, selection: &EventSelection<'_>) -> Result<Vec<Event>, StoreError>;
}

/// Selects one page of tokens.
#[derive(Clone, Copy, Debug)]
pub struct TokenSelection {
    /// Selects only the tokens of this actor.
    pub actor: Option<ActorId>,
    /// Selects only the tokens after this one, which is a time of creation and an
    /// identifier.
    pub after: Option<(Timestamp, TokenId)>,
    /// The maximum number of tokens.
    pub limit: u32,
}

/// Selects one page of the comments of a task.
#[derive(Clone, Copy, Debug)]
pub struct CommentSelection {
    /// The task.
    pub task: TaskId,
    /// Selects only the comments after this one, which is a time of creation and
    /// an identifier.
    pub after: Option<(Timestamp, CommentId)>,
    /// The maximum number of comments.
    pub limit: u32,
}

/// Selects one page of the open questions to and from an actor, on open tasks.
#[derive(Clone, Copy, Debug)]
pub struct QuestionSelection<'a> {
    /// The actor that asked or was asked.
    pub actor: ActorId,
    /// The lanes whose tasks the actor can read.
    pub readable_lanes: &'a [LaneId],
    /// Selects only the questions on this task.
    pub task: Option<TaskId>,
    /// Selects only the questions where it is the turn of the actor. The rule is
    /// [`Comment::is_turn_of`].
    pub my_turn: bool,
    /// Selects only the questions that this session of the actor asked.
    pub session: Option<&'a Name>,
    /// Selects only the questions after this one, which is a time of creation
    /// and an identifier.
    pub after: Option<(Timestamp, CommentId)>,
    /// The maximum number of questions.
    pub limit: u32,
}

/// Selects the open questions where it is the turn of an actor, on open tasks. The
/// rule is [`Comment::is_turn_of`].
#[derive(Clone, Copy, Debug)]
pub struct QuestionWaitSelection<'a> {
    /// The actor whose turn it is.
    pub actor: ActorId,
    /// The lanes whose tasks the actor can read.
    pub readable_lanes: &'a [LaneId],
    /// Hides the questions that a different session of the actor asked. The
    /// questions to the actor stay.
    pub session: Option<&'a Name>,
    /// The maximum number of questions.
    pub limit: u32,
}

/// A question that waits for an actor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitingQuestion {
    /// The question.
    pub question: ListedComment,
    /// When a different actor wrote first after the last text of this one.
    pub since: Timestamp,
}

/// Selects the mentions of an actor that it did not react to.
#[derive(Clone, Copy, Debug)]
pub struct MentionSelection<'a> {
    /// The mentioned actor.
    pub actor: ActorId,
    /// The lanes whose tasks the actor can read.
    pub readable_lanes: &'a [LaneId],
    /// The maximum number of mentions.
    pub limit: u32,
}

/// A mention that waits for an actor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitingMention {
    /// The comment whose text mentions the actor.
    pub comment: ListedComment,
    /// When it did. An edit can add a mention later than the comment.
    pub since: Timestamp,
}

/// A comment with the names of its linked objects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedComment {
    /// The comment.
    pub comment: Comment,
    /// The handle of the actor that wrote it.
    pub author: Handle,
    /// The key of its task.
    pub task: TaskKey,
    /// The handle of the asked actor, if the comment is a question.
    pub asked: Option<Handle>,
    /// The handle of the actor that wrote the newest reply to the question.
    pub last_replier: Option<Handle>,
}

/// Selects one page of the artifacts of an object.
#[derive(Clone, Copy, Debug)]
pub struct ArtifactSelection {
    /// The object. A task also selects the artifacts of its comments.
    pub parent: ArtifactParent,
    /// Also selects the archived artifacts.
    pub with_archived: bool,
    /// Selects only the artifacts after this one, which is a time of creation
    /// and an identifier.
    pub after: Option<(Timestamp, ArtifactId)>,
    /// The maximum number of artifacts.
    pub limit: u32,
}

/// An artifact with the names of its linked objects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedArtifact {
    /// The artifact.
    pub artifact: Artifact,
    /// The handle of the actor that added it.
    pub creator: Handle,
    /// The work that it belongs to.
    pub work: ArtifactWork,
}

/// Selects one page of the objects that have all words of a text.
#[derive(Clone, Copy, Debug)]
pub struct SearchSelection<'a> {
    /// The words. Without one, the result is empty.
    pub text: &'a SearchText,
    /// The lanes that the caller can read, because the store does not know the
    /// access.
    pub readable_lanes: &'a [LaneId],
    /// The projects that the caller can read.
    pub readable_projects: &'a [ProjectId],
    /// Selects only the objects after this place.
    pub after: Option<SearchPlace>,
    /// The maximum number of objects.
    pub limit: u32,
}

/// The place of an object in the results: the matches in a title come first, and
/// then the newest object.
///
/// The caller can read it in a cursor. It has no value that depends on how often
/// a word is in the store, because that would tell about hidden objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchPlace {
    /// Says that all words are in the title or in the name.
    pub is_in_title: bool,
    /// The identifier of the object. It starts with the time of its creation.
    pub id: Uuid,
}

/// An object that has all words of a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchResult {
    /// The object.
    pub object: SearchedId,
    /// Its place in the results.
    pub place: SearchPlace,
    /// A few words of the description or of the comment.
    pub excerpt: Option<String>,
}

/// The identifier of an object that search can find.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "each name is the type of the object")]
pub enum SearchedId {
    Task(TaskId),
    /// Also a question.
    Comment(CommentId),
    Project(ProjectId),
    Artifact(ArtifactId),
}

/// The work that an artifact belongs to. It decides the access.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtifactWork {
    /// A task, also for an artifact of one of its comments.
    Task {
        /// The permanent identifier of the task.
        id: TaskId,
        /// The visible name that the task has now.
        key: TaskKey,
        /// The lane of the task now.
        lane: LaneId,
    },
    /// A project.
    Project {
        /// The permanent identifier of the project.
        id: ProjectId,
        /// The name that the project has now.
        name: Name,
    },
}

impl Guarded for ListedArtifact {
    fn scope(&self) -> Scope {
        match self.work {
            ArtifactWork::Task { lane, .. } => Scope::Lane(lane),
            ArtifactWork::Project { id, .. } => Scope::Project(id),
        }
    }

    /// `submit` shows no task and no project.
    fn is_visible(&self, access: &Access) -> bool {
        access.permits(Level::Read, self.scope())
    }
}

/// A grant with the names of its linked objects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedGrant {
    /// The grant.
    pub grant: Grant,
    /// The handle of the actor that has it.
    pub actor: Handle,
    /// The key of the lane, if the scope is a lane.
    pub lane: Option<LaneKey>,
    /// The name of the project, if the scope is a project.
    pub project: Option<Name>,
}

/// Selects one page of events. An event must match each part.
#[derive(Clone, Copy, Debug)]
pub struct EventSelection<'a> {
    /// The types of the events. The store gives no other type.
    pub groups: &'a [EventGroup],
    /// The lanes that the events concern. An event needs only one of them.
    pub lanes: Option<&'a [LaneId]>,
    /// The identifiers of the objects that changed.
    pub subjects: Option<&'a [Uuid]>,
    /// Selects only the events after this number.
    pub after: EventNumber,
    /// Selects only the events before this number.
    pub before: Option<EventNumber>,
    /// Gives the highest number first.
    pub newest_first: bool,
    /// The maximum number of events.
    pub limit: u32,
}

/// Selects events of one type of object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventGroup {
    /// The type of the object that changed.
    pub object: ObjectType,
    /// The objects that the caller can read now. The store does not know the
    /// access.
    pub readable: Readable,
    /// The types of the events.
    pub types: Vec<EventType>,
    /// Also selects each `task.status_changed` to a status of these types.
    pub new_status_types: Vec<StatusType>,
}

/// Selects one page of tasks. Each lane must be one that the caller can read,
/// because the store does not know the access.
#[derive(Clone, Copy, Debug)]
pub struct TaskSelection<'a> {
    /// The lanes of the tasks.
    pub lanes: &'a [LaneId],
    /// The rule of `TaskFilter::selects`.
    pub filter: &'a TaskFilter,
    /// All lanes that the caller can read. `TaskFilter::ancestors` follows a
    /// parent link only if one of its two tasks is in such a lane. Otherwise the
    /// result would show a link between two hidden tasks.
    pub readable_lanes: &'a [LaneId],
    /// Selects only the tasks that this actor can start to work on: the rule of
    /// `Task::is_free_for`.
    pub free_for: Option<ActorId>,
    /// The order of the result.
    pub order: TaskOrder,
    /// Selects only the tasks after this place in the order.
    pub after: Option<TaskPlace>,
    /// The maximum number of tasks.
    pub limit: u32,
}

/// Selects tasks for the summary of an actor. Each lane must be one that it can
/// read.
#[derive(Clone, Copy, Debug)]
pub struct WaitSelection<'a> {
    /// Decides when the wait of each task started.
    pub wait: TaskWait,
    /// The lanes of the tasks.
    pub lanes: &'a [LaneId],
    /// The rule of `TaskFilter::selects`.
    pub filter: &'a TaskFilter,
    /// The maximum number of tasks.
    pub limit: u32,
}

/// A task that waits, or that someone holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitingTask {
    /// The task.
    pub task: ListedTask,
    /// When the wait started. [`TaskWait`] gives the rule.
    pub since: Timestamp,
}

/// Selects one page of the links of a task.
#[derive(Clone, Copy, Debug)]
pub struct LinkSelection<'a> {
    /// The task.
    pub task: TaskId,
    /// The lanes that the caller can read. Links to tasks in other lanes come
    /// last. A mention of or by such a task does not exist for the caller.
    pub readable_lanes: &'a [LaneId],
    /// Selects only the links after this place.
    pub after: Option<&'a LinkPlace>,
    /// The maximum number of links.
    pub limit: u32,
}

/// The place of a link in the list, and the order of the list.
///
/// The caller can read it in a cursor. Thus the place of a link to a hidden task
/// has only values that the row shows too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkPlace {
    /// Says that the caller cannot read the other task. These links come last.
    pub is_hidden: bool,
    /// When someone added the relation, in milliseconds since 1970. A link to a
    /// parent has the time when someone made the sub-task, so that the order
    /// never changes. It is 0 for a hidden task.
    pub time: i64,
    /// The identifier of the relation or of the sub-task. For a hidden task, the
    /// key of the task and the type of the link.
    pub name: String,
}

/// One link of a task. Except for a mention, it also has the values of a task that
/// the caller cannot read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedLink {
    /// Its place in the list.
    pub place: LinkPlace,
    /// What the task of the list is to the other one.
    pub kind: LinkKind,
    /// The task at the other end.
    pub other: OtherTask,
}

/// What the task of a list is to the task at the other end of a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    /// They have a relation.
    Relation {
        /// What the relation says.
        relation_type: RelationType,
        /// Says that the task of the list is the source.
        is_source: bool,
    },
    /// The other one is its sub-task.
    ParentOf,
    /// The other one is its parent.
    SubTaskOf,
}

/// The values of a task that a link shows.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Task` describe the values")]
pub struct OtherTask {
    pub id: TaskId,
    pub key: TaskKey,
    pub title: Title,
    pub status: StatusId,
    pub status_name: Name,
    pub status_type: StatusType,
}

/// The values of a task in a list, together with the names of its linked
/// objects. It has no description, because one can have 64 KB.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Task` describe the values")]
pub struct ListedTask {
    pub id: TaskId,
    pub key: TaskKey,
    pub title: Title,
    pub has_description: bool,
    pub obstacles: Obstacles,
    pub lane: LaneId,
    pub status: StatusId,
    pub status_name: Name,
    pub status_type: StatusType,
    /// The project of the task with its name, also if the caller cannot read it.
    pub project: Option<(ProjectId, Name)>,
    pub priority: Priority,
    /// The labels of the task with their names, in no order.
    pub labels: Vec<(LabelId, Name)>,
    pub due_at: Option<Timestamp>,
    /// Who must do the task, with the handle of the assignee.
    pub assignment: Option<(Handle, Assignment)>,
    pub origin: Origin,
    pub external_ref: Option<ExternalRef>,
    pub created_by: ActorId,
    /// The handle of the actor that created the task.
    pub creator: Handle,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// The last event that changed the task.
    pub version: EventNumber,
}

impl ListedTask {
    /// The place in an order.
    #[must_use]
    pub fn place(&self, order: TaskOrder) -> TaskPlace {
        order.place(SortValues {
            priority: self.priority,
            created_at: self.created_at,
            updated_at: self.updated_at,
            due_at: self.due_at,
            id: self.id,
        })
    }

    /// The calculated values, for this actor.
    #[must_use]
    pub fn calculated_values(&self, actor: ActorId) -> CalculatedValues {
        let assignment = self.assignment.as_ref().map(|(_, assignment)| assignment);

        CalculatedValues::new(self.status_type, assignment, self.obstacles, actor)
    }
}

/// An open write transaction, before the changes of its command. If the caller
/// drops it, it saves nothing.
pub trait Writer: Reader {
    /// Writes the changes into the transaction. No other reader sees them yet.
    /// It also gives each changed task its new version.
    ///
    /// # Errors
    ///
    /// Fails if the store fails. The store then contains none of the changes.
    fn prepare<'a>(self: Box<Self>, changes: Changes) -> Result<Box<dyn Prepared + 'a>, StoreError>
    where
        Self: 'a;
}

/// An open write transaction that contains the changes of its command. It reads
/// the state after them, so the reply can come from here before the commit. If
/// the caller drops it without `commit`, it saves nothing.
pub trait Prepared: Reader {
    /// Saves everything or nothing. It is the only method that saves a command.
    ///
    /// # Errors
    ///
    /// Fails if the store fails. The store then contains none of the changes.
    fn commit(self: Box<Self>) -> Result<Committed, StoreError>;
}

/// The result of a saved command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Committed {
    /// The number of the last event in the log.
    pub last_event: EventNumber,
}

/// A place in one event log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    /// The log.
    pub history: HistoryId,
    /// The last event before this place.
    pub event: EventNumber,
}

impl Position {
    /// Reads a position in the form in which the tracker shows it.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (history, event) = text.split_once(':')?;
        let history = Uuid::try_parse(history).ok()?;
        let event = event.parse().ok().filter(|number| *number >= 0)?;

        Some(Self {
            history: HistoryId::new(history),
            event: EventNumber::new(event),
        })
    }
}

impl fmt::Display for Position {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.history, self.event.get())
    }
}

/// The reason that a store did not operate.
#[derive(Debug, Error)]
pub enum StoreError {
    /// A server or an offline command has the lock of the store.
    #[error("a server or a different command of trasker-server uses the store")]
    InUse,
    /// The file is not a store of trasker.
    #[error("the file is not a trasker store")]
    NotAStore,
    /// A newer program made the store.
    #[error(
        "the store has format {found}, and this program knows only {supported}: use a newer trasker-server"
    )]
    NewerFormat {
        /// The format of the store.
        found: i64,
        /// The newest format that this program knows.
        supported: i64,
    },
    /// The store contains a value that no version of trasker writes.
    #[error("the store is damaged: {0}")]
    Damaged(String),
    /// The database or the disk failed.
    #[error("the store failed")]
    Failed(#[source] Box<dyn StdError + Send + Sync>),
}

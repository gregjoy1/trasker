//! A store with a fault that no correct driver has.

use trasker_domain::{
    ActorId, ArtifactId, CommentId, GrantId, LabelId, LaneId, Name, ProjectId, StatusId, TaskId,
    TokenId,
    access::{Actor, Grant, Handle, Token, Workspace},
    collaboration::FileHash,
    events::{Event, EventNumber, SavedRequest, TaskOfLane},
    flow::{Lane, LaneKey, Status, StatusType},
    planning::Project,
    work::{ExternalRef, Label, Relation, SavedTask, Task, TaskFilter, TaskKey, TaskNumber},
};
use trasker_operations::{
    access::SecretHash,
    store::{
        ArtifactSelection, Changes, CommentSelection, EventSelection, LinkSelection,
        ListedArtifact, ListedComment, ListedGrant, ListedLink, ListedTask, MentionSelection,
        Position, Prepared, QuestionSelection, QuestionWaitSelection, Reader, SearchResult,
        SearchSelection, Store, StoreError, TaskSelection, TokenSelection, WaitSelection,
        WaitingMention, WaitingQuestion, WaitingTask, Writer,
    },
};

/// In a write transaction, each list of tasks has only this task.
pub(crate) struct WrongStore<'a> {
    pub(crate) store: &'a dyn Store,
    pub(crate) selects: TaskKey,
}

struct WrongWriter<'a> {
    writer: Box<dyn Writer + 'a>,
    selects: TaskKey,
}

impl Store for WrongStore<'_> {
    fn reader(&self) -> Result<Box<dyn Reader + '_>, StoreError> {
        self.store.reader()
    }

    fn writer(&self) -> Result<Box<dyn Writer + '_>, StoreError> {
        Ok(Box::new(WrongWriter {
            writer: self.store.writer()?,
            selects: self.selects.clone(),
        }))
    }
}

impl Writer for WrongWriter<'_> {
    fn prepare<'a>(self: Box<Self>, changes: Changes) -> Result<Box<dyn Prepared + 'a>, StoreError>
    where
        Self: 'a,
    {
        self.writer.prepare(changes)
    }
}

/// Gives each of these methods of `Reader` to the correct store.
macro_rules! correct {
    ($($method:ident($($value:ident: $type:ty),*) -> $result:ty;)*) => {
        $(
            fn $method(&self, $($value: $type),*) -> Result<$result, StoreError> {
                self.writer.$method($($value),*)
            }
        )*
    };
}

impl Reader for WrongWriter<'_> {
    fn tasks(&self, selection: &TaskSelection<'_>) -> Result<Vec<ListedTask>, StoreError> {
        let lanes: Vec<_> = self.lanes()?.iter().map(Lane::id).collect();
        let all = TaskSelection {
            lanes: &lanes,
            filter: &TaskFilter::default(),
            free_for: None,
            limit: 1_000,
            ..*selection
        };
        let mut tasks = self.writer.tasks(&all)?;

        tasks.retain(|task| task.key == self.selects);

        Ok(tasks)
    }

    correct! {
        position() -> Position;
        workspace() -> Option<Workspace>;
        actor(id: ActorId) -> Option<Actor>;
        actor_by_handle(handle: &Handle) -> Option<Actor>;
        actors_by_handles(handles: &[Handle]) -> Vec<ActorId>;
        actors(after: Option<&str>, limit: u32) -> Vec<Actor>;
        grants(actor: ActorId) -> Vec<Grant>;
        grant(id: GrantId) -> Option<ListedGrant>;
        all_grants() -> Vec<ListedGrant>;
        token_by_hash(hash: &SecretHash) -> Option<Token>;
        token(id: TokenId) -> Option<Token>;
        tokens(selection: &TokenSelection) -> Vec<Token>;
        admin_tokens() -> Vec<Token>;
        label(id: LabelId) -> Option<Label>;
        labels() -> Vec<Label>;
        project(id: ProjectId) -> Option<Project>;
        projects() -> Vec<Project>;
        lane(id: LaneId) -> Option<Lane>;
        lane_by_key(key: &LaneKey) -> Option<Lane>;
        lanes() -> Vec<Lane>;
        lane_statuses(lane: LaneId) -> Vec<Status>;
        status(id: StatusId) -> Option<Status>;
        open_tasks_with_status(status: StatusId) -> u32;
        open_tasks_in_lane(lane: LaneId) -> u32;
        next_task_number(lane: LaneId) -> TaskNumber;
        task(id: TaskId) -> Option<SavedTask>;
        task_by_key(key: &TaskKey) -> Option<SavedTask>;
        tasks_by_keys(keys: &[TaskKey]) -> Vec<TaskOfLane>;
        task_by_external_ref(external_ref: &ExternalRef) -> Option<TaskId>;
        open_sub_tasks(task: TaskId) -> Vec<SavedTask>;
        open_sub_task_ids(task: TaskId) -> Vec<TaskId>;
        parents_above(task: TaskId) -> Vec<(TaskId, TaskId)>;
        tasks_assigned_to(actor: ActorId) -> Vec<Task>;
        relations(task: TaskId) -> Vec<Relation>;
        mentions_of(task: TaskId) -> Vec<(Relation, LaneId)>;
        blocks_after(task: TaskId) -> Vec<(TaskId, TaskId)>;
        blockers(task: TaskId) -> Vec<(TaskId, StatusType)>;
        links(selection: &LinkSelection<'_>) -> Vec<ListedLink>;
        comment(id: CommentId) -> Option<ListedComment>;
        comments(selection: &CommentSelection) -> Vec<ListedComment>;
        replies(comment: CommentId) -> Vec<ListedComment>;
        questions(selection: &QuestionSelection<'_>) -> Vec<ListedComment>;
        waiting_tasks(selection: &WaitSelection<'_>) -> Vec<WaitingTask>;
        waiting_questions(selection: &QuestionWaitSelection<'_>) -> Vec<WaitingQuestion>;
        waiting_mentions(selection: &MentionSelection<'_>) -> Vec<WaitingMention>;
        open_questions(task: TaskId) -> Vec<ListedComment>;
        comment_count(task: TaskId) -> u32;
        artifact(id: ArtifactId) -> Option<ListedArtifact>;
        artifacts(selection: &ArtifactSelection) -> Vec<ListedArtifact>;
        artifact_count(task: TaskId) -> u32;
        uses_file(file: FileHash) -> bool;
        search(selection: &SearchSelection<'_>) -> Vec<SearchResult>;
        request(actor: ActorId, id: &Name) -> Option<SavedRequest>;
        events_after(after: EventNumber, limit: u32) -> Vec<Event>;
        task_events_after(task: TaskId, after: EventNumber) -> Vec<Event>;
        events(selection: &EventSelection<'_>) -> Vec<Event>;
    }
}

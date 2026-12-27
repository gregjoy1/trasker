use serde_json::json;
use trasker_domain::{
    Changed, RelationId, TaskId,
    access::{Guarded, Level},
    work::{
        AddRelationError, Blockers, LinkLoop, NewRelation, Relation, RelationFacts, RelationType,
        SavedTask, Task, TaskKey,
    },
};
use trasker_protocol::{
    self as protocol, Choice, LinkType, LinkedStatus, LinkedTask, MentionLinkType, Operation, Page,
    ParentLinkType, TaskLink,
};

use super::task::task_reference;
use crate::{
    Answer, Context, OperationError, PageRequest, Sender, TaskReference,
    caller::{Caller, Permit, find_task},
    fields::{Fields, FromFields, Problem},
    flow::reply_type,
    page::ListIdentity,
    reply::Reply,
    store::{
        Change, Changes, LinkKind, LinkPlace, LinkSelection, ListedLink, OtherTask, Reader,
        StoreError,
    },
};

/// A relation in a request: what the task is to the other one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestedRelation {
    /// The type of the relation, from the side of the task.
    pub relation_type: protocol::RelationType,
    /// The other task.
    pub other: TaskReference,
}

impl RequestedRelation {
    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let relation_type = fields.one_of("type");

        if let Some(None) = relation_type {
            fields.refuse("type", Problem::new("is missing"));
        }

        let other = fields.required("other", TaskReference::of_task);

        Some(Self {
            relation_type: relation_type??,
            other: other?,
        })
    }

    /// Reads the relations of a new task. Each type is a list of tasks.
    pub(super) fn all_of_new_task(fields: &mut Fields) -> Option<Vec<Self>> {
        let lists: Vec<_> = protocol::RelationType::ALL
            .iter()
            .map(|relation_type| {
                let others = fields.list(relation_type.name(), TaskReference::of_task)?;

                Some(others.into_iter().map(|other| Self {
                    relation_type: *relation_type,
                    other,
                }))
            })
            .collect();
        let lists: Option<Vec<_>> = lists.into_iter().collect();

        Some(lists?.into_iter().flatten().collect())
    }
}

/// The checked form of [`protocol::AddRelation`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct AddRelation {
    pub task: TaskReference,
    pub relation: RequestedRelation,
}

impl FromFields for AddRelation {
    type Call = protocol::AddRelation;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let task = task_reference(fields);
        let relation = RequestedRelation::from_fields(fields);

        Some(Self {
            task: task?,
            relation: relation?,
        })
    }
}

/// Links two tasks.
pub fn add_relation(
    context: Context<'_>,
    sender: &Sender,
    request: AddRelation,
) -> Answer<Page<TaskLink>> {
    context.command(sender, request, |reader, caller, request| {
        let relation_type = request.relation.relation_type;
        let task = caller.readable_task(reader, &request.task)?;
        let other = caller.readable_task(reader, &request.relation.other)?;
        let permit = match sides(relation_type, &task, &other) {
            (RelationType::Blocks, _, blocked) => caller.check(reader, blocked.scope())?,
            (
                RelationType::Duplicates
                | RelationType::RelatesTo
                | RelationType::SpawnedFrom
                | RelationType::Mentions,
                ..,
            ) => work_on_one_of(reader, caller, &task, &[&other])?,
        };

        let mut changes = permit.changes();
        let mut new = NewRelations::new(context, reader, caller);

        let relation = new.add(relation_type, &task.task, &other.task)?;

        changes.add(context.ids, Change::Relation(relation));

        Ok((changes, task.task.id()))
    })
}

/// The checked form of [`protocol::RemoveRelation`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct RemoveRelation {
    pub task: TaskReference,
    pub relation: RequestedRelation,
}

impl FromFields for RemoveRelation {
    type Call = protocol::RemoveRelation;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let task = task_reference(fields);
        let relation = RequestedRelation::from_fields(fields);

        Some(Self {
            task: task?,
            relation: relation?,
        })
    }
}

/// Ends a relation. The caller needs access to only one of the two tasks, so
/// that an old relation never binds a task forever.
pub fn remove_relation(
    context: Context<'_>,
    sender: &Sender,
    request: RemoveRelation,
) -> Answer<Page<TaskLink>> {
    context.command(sender, request, |reader, caller, request| {
        let RequestedRelation {
            relation_type,
            other,
        } = &request.relation;
        let named = [&request.task, other];
        let [task, other] = named.map(|reference| find_task(reader, reference));
        let found = [task?, other?];
        let relation = match &found {
            [Some(task), Some(other)] => {
                let (relation_type, source, target) = sides(*relation_type, task, other);
                let (source, target) = (&source.task, &target.task);

                reader
                    .relations(source.id())?
                    .into_iter()
                    .find(|relation| relation.is(relation_type, source.id(), target.id()))
                    .map(|relation| (relation, source, target))
            }
            _ => None,
        };
        let readable: Vec<_> = found
            .iter()
            .flatten()
            .filter(|task| task.is_visible(&caller.access))
            .collect();

        // The list of the readable task shows the key of the hidden one, so the
        // caller knows it only if the relation exists.
        if relation.is_none() {
            for reference in named {
                caller.readable_task(reader, reference)?;
            }
        }

        let Some(shown) = readable.first() else {
            return Err(OperationError::NotFound {
                object: "task",
                name: request.task.to_string(),
            });
        };
        let permit = work_on_one_of(reader, caller, shown, &readable)?;
        let mut changes = permit.changes();

        if let Some((relation, source, target)) = relation {
            let mut blockers = Blockers::default();

            know_blockers(reader, &mut blockers, target)?;

            let removed = relation.remove(source, target, &mut blockers);

            changes.add(context.ids, Change::Relation(removed));
        }

        Ok((changes, shown.task.id()))
    })
}

/// The checked form of [`protocol::ListRelations`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ListRelations {
    pub task: TaskReference,
    pub page: PageRequest,
}

impl FromFields for ListRelations {
    type Call = protocol::ListRelations;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let task = task_reference(fields);
        let page = PageRequest::from_fields(fields);

        Some(Self {
            task: task?,
            page: page?,
        })
    }
}

/// Lists the direct links of a task, from the oldest to the newest. Those to
/// hidden tasks come last, by key.
pub fn list_relations(
    context: Context<'_>,
    sender: &Sender,
    request: ListRelations,
) -> Answer<Page<TaskLink>> {
    context.query(sender, request, |reader, caller, request| {
        let (task, _permit) = caller.task(reader, &request.task)?;

        let task = task.task.id();
        let after = request.page.after(&identity(task))?;

        Ok(links(reader, caller, task, &request.page, after.as_ref())?)
    })
}

/// The first page of the list, because a relation that is gone has no form of
/// its own.
impl Reply for Page<TaskLink> {
    type Id = TaskId;

    const OBJECT: &'static str = "task";

    fn read(reader: &dyn Reader, caller: &Caller, id: TaskId) -> Result<Option<Self>, StoreError> {
        match reader.task(id)? {
            Some(task) if task.is_visible(&caller.access) => {
                links(reader, caller, id, &PageRequest::default(), None).map(Some)
            }
            _ => Ok(None),
        }
    }
}

fn identity(task: TaskId) -> ListIdentity {
    ListIdentity::new(Operation::RelationList, &json!({"task": task.to_string()}))
}

/// `after` is the place of the row before the page.
fn links(
    reader: &dyn Reader,
    caller: &Caller,
    task: TaskId,
    page: &PageRequest,
    after: Option<&LinkPlace>,
) -> Result<Page<TaskLink>, StoreError> {
    let readable_lanes = caller.readable_lanes(reader)?;
    let links = reader.links(&LinkSelection {
        task,
        readable_lanes: &readable_lanes,
        after,
        limit: page.rows_to_load(),
    })?;
    let Page { items, next_cursor } = page.page(identity(task), links, |link| link.place.clone());

    Ok(Page {
        items: items.iter().map(row).collect(),
        next_cursor,
    })
}

fn row(link: &ListedLink) -> TaskLink {
    TaskLink {
        link_type: link_type(link.kind),
        task: linked_task(&link.other, !link.place.is_hidden),
    }
}

/// Rule 3 of `docs/design/access.md`: a hidden task shows only its key and
/// whether it is open.
pub(super) fn linked_task(task: &OtherTask, is_readable: bool) -> LinkedTask {
    LinkedTask {
        id: is_readable.then(|| task.id.as_uuid()),
        key: task.key.to_string(),
        is_open: !task.status_type.is_closed(),
        title: is_readable.then(|| task.title.to_string()),
        status: is_readable.then(|| LinkedStatus {
            id: task.status.as_uuid(),
            name: task.status_name.to_string(),
            status_type: reply_type(task.status_type),
        }),
    }
}

/// Loads and checks the other tasks of a new task. The right to make the new
/// task is sufficient for its own side, but a blocked task needs `work`.
pub(super) fn others_of_new_task(
    reader: &dyn Reader,
    caller: &Caller,
    relations: Vec<RequestedRelation>,
) -> Result<Vec<(protocol::RelationType, Task)>, OperationError> {
    relations
        .into_iter()
        .map(|requested| {
            let other = caller.readable_task(reader, &requested.other)?;

            if requested.relation_type == protocol::RelationType::Blocks {
                let _permit = caller.check_level(reader, Level::Work, other.scope())?;
            }

            Ok((requested.relation_type, other.task))
        })
        .collect()
}

/// Adds the relations of one command. Each one sees the ones before it.
pub(super) struct NewRelations<'a> {
    context: Context<'a>,
    reader: &'a dyn Reader,
    caller: &'a Caller,
    facts: RelationFacts,
}

impl<'a> NewRelations<'a> {
    pub(super) fn new(context: Context<'a>, reader: &'a dyn Reader, caller: &'a Caller) -> Self {
        Self {
            context,
            reader,
            caller,
            facts: RelationFacts::default(),
        }
    }

    /// `relation_type` says what the task is to the other one. The caller must
    /// be able to read the other one.
    pub(super) fn add(
        &mut self,
        relation_type: protocol::RelationType,
        task: &Task,
        other: &Task,
    ) -> Result<Changed<Relation>, OperationError> {
        let (relation_type, source, target) = sides(relation_type, task, other);

        self.facts
            .relations
            .extend(self.reader.relations(source.id())?);

        if relation_type == RelationType::Blocks {
            self.facts
                .blocks
                .extend(self.reader.blocks_after(target.id())?);
            know_blockers(self.reader, &mut self.facts.blockers, target)?;
        }

        let new = NewRelation {
            id: RelationId::new(self.context.ids.next()),
            relation_type,
            source,
            target,
            created_at: self.caller.now,
        };

        Relation::add(new, &mut self.facts).map_err(|error| match error {
            AddRelationError::ToItself => OperationError::RelationToSelf(task.key().clone()),
            AddRelationError::Reversed => OperationError::RelationReversed {
                task: task.key().clone(),
                other: other.key().clone(),
            },
            AddRelationError::Loop(found) => loop_error(self.reader, self.caller, &found),
        })
    }
}

/// Adds the `mentions` relations of a new text of a task. `keys` are the ones
/// that the text mentions. The caller needs no access to the mentioned tasks, and
/// the reply must not say if they exist.
pub(crate) fn add_mentions(
    context: Context<'_>,
    reader: &dyn Reader,
    caller: &Caller,
    task: &Task,
    keys: &[TaskKey],
    changes: &mut Changes,
) -> Result<(), StoreError> {
    let relations = Relation::add_mentions(
        task,
        &reader.tasks_by_keys(keys)?,
        &reader.mentions_of(task.id())?,
        || RelationId::new(context.ids.next()),
        caller.now,
    );

    for relation in relations {
        changes.add(context.ids, Change::Relation(relation));
    }

    Ok(())
}

/// Changes the `mentions` relations of a task after an edit of one text.
/// `other_keys` are the ones that all its other texts mention.
pub(crate) fn follow_mentions(
    context: Context<'_>,
    reader: &dyn Reader,
    caller: &Caller,
    task: &Task,
    keys: &[TaskKey],
    other_keys: &[TaskKey],
    changes: &mut Changes,
) -> Result<(), StoreError> {
    let all_keys = [keys, other_keys].concat();
    let removed = Relation::remove_mentions(
        task,
        &reader.tasks_by_keys(&all_keys)?,
        &reader.mentions_of(task.id())?,
    );

    for relation in removed {
        changes.add(context.ids, Change::Relation(relation));
    }

    add_mentions(context, reader, caller, task, keys, changes)
}

/// Names only the tasks of the loop that the caller can read. A new task is not
/// in the store yet, so its error does not name it.
pub(super) fn loop_error(
    reader: &dyn Reader,
    caller: &Caller,
    LinkLoop { tasks }: &LinkLoop,
) -> OperationError {
    let readable: Result<Vec<_>, _> = tasks
        .iter()
        .map(|id| reader.task(*id))
        .filter_map(|task| match task {
            Ok(task) => task
                .filter(|task| task.is_visible(&caller.access))
                .map(|task| Ok((task.task.id(), task.task.key().clone()))),
            Err(error) => Some(Err(error)),
        })
        .collect();

    match readable {
        Ok(tasks) => OperationError::Loop(tasks),
        Err(error) => error.into(),
    }
}

/// Adds the blockers of each task that this one blocks. A new status of this task
/// can change if they are blocked.
pub(super) fn know_blockers_after(
    reader: &dyn Reader,
    blockers: &mut Blockers,
    task: TaskId,
) -> Result<(), StoreError> {
    for relation in reader.relations(task)? {
        if relation.relation_type() != RelationType::Blocks || relation.source() != task {
            continue;
        }

        let blocked = reader
            .task(relation.target())?
            .ok_or_else(|| StoreError::Damaged("a relation has no task".to_owned()))?;

        know_blockers(reader, blockers, &blocked.task)?;
    }

    Ok(())
}

fn know_blockers(
    reader: &dyn Reader,
    blockers: &mut Blockers,
    task: &Task,
) -> Result<(), StoreError> {
    blockers.know(task, reader.blockers(task.id())?);

    Ok(())
}

/// Checks that the caller has `work` on one of the tasks, which it can all read.
/// An archived lane permits no change, so a task in a different one is better.
fn work_on_one_of<'a>(
    reader: &dyn Reader,
    caller: &'a Caller,
    first: &SavedTask,
    others: &[&SavedTask],
) -> Result<Permit<'a>, OperationError> {
    let mut archived = None;

    for task in [first].iter().chain(others) {
        if !caller.access.permits(Level::Work, task.scope()) {
            continue;
        }

        match caller.check(reader, task.scope()) {
            Err(error @ OperationError::LaneArchived(_)) => archived = Some(error),
            checked => return checked,
        }
    }

    match archived {
        Some(error) => Err(error),
        // The error names the first.
        None => caller.check(reader, first.scope()),
    }
}

/// Gives the type of the relation, its source and its target.
fn sides<T>(relation_type: protocol::RelationType, task: T, other: T) -> (RelationType, T, T) {
    match relation_type {
        protocol::RelationType::Blocks => (RelationType::Blocks, task, other),
        protocol::RelationType::BlockedBy => (RelationType::Blocks, other, task),
        protocol::RelationType::Duplicates => (RelationType::Duplicates, task, other),
        protocol::RelationType::DuplicatedBy => (RelationType::Duplicates, other, task),
        protocol::RelationType::RelatesTo => (RelationType::RelatesTo, task, other),
        protocol::RelationType::SpawnedFrom => (RelationType::SpawnedFrom, task, other),
        protocol::RelationType::Spawned => (RelationType::SpawnedFrom, other, task),
    }
}

fn link_type(kind: LinkKind) -> LinkType {
    match kind {
        LinkKind::Relation {
            relation_type,
            is_source,
        } => name(relation_type, is_source),
        LinkKind::ParentOf => LinkType::Parent(ParentLinkType::ParentOf),
        LinkKind::SubTaskOf => LinkType::Parent(ParentLinkType::SubTaskOf),
    }
}

/// The name of a relation from the side of one of its tasks.
fn name(relation_type: RelationType, is_source: bool) -> LinkType {
    use LinkType::{Mention, Relation};

    match (relation_type, is_source) {
        (RelationType::Blocks, true) => Relation(protocol::RelationType::Blocks),
        (RelationType::Blocks, false) => Relation(protocol::RelationType::BlockedBy),
        (RelationType::Duplicates, true) => Relation(protocol::RelationType::Duplicates),
        (RelationType::Duplicates, false) => Relation(protocol::RelationType::DuplicatedBy),
        (RelationType::RelatesTo, _) => Relation(protocol::RelationType::RelatesTo),
        (RelationType::SpawnedFrom, true) => Relation(protocol::RelationType::SpawnedFrom),
        (RelationType::SpawnedFrom, false) => Relation(protocol::RelationType::Spawned),
        (RelationType::Mentions, true) => Mention(MentionLinkType::Mentions),
        (RelationType::Mentions, false) => Mention(MentionLinkType::MentionedBy),
    }
}

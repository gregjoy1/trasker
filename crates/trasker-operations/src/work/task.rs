use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Map;
use trasker_domain::{
    LaneId, LongText, Name, StatusId, TaskId, Timestamp,
    access::{LaneSight, Level, Origin, Scope},
    flow::{LaneKey, StatusChoice, StatusType},
    work::{
        CreateTaskError, ExternalRef, LabelChoice, Metadata, MetadataKey, MetadataValue, NewTask,
        Priority, SavedTask, StatusUnknown, Task, TaskPlace, Title,
    },
};
use trasker_protocol::{
    self as protocol, Choice, ExternalOrigin, LinkedActor, LinkedLane, LinkedStatus, LinkedTask,
    Page, TaskOrKey, time_from_text, time_to_text,
};
use uuid::Uuid;

use super::{
    holder::ReplyAssignment,
    label::{label_choices, label_error, linked_labels, visible_labels},
    metadata::metadata_values,
    relation::{NewRelations, RequestedRelation, follow_mentions, linked_task, others_of_new_task},
    sub_tasks::{parent_closed, requested_parent, stored_parent},
};
use crate::{
    Answer, Context, Credentials, LaneReference, OperationError, PageRequest, Reference,
    TaskReference,
    caller::Caller,
    fields::{Fields, FromFields, Problem},
    flow::{linked_status, reply_type, requested_type},
    metadata,
    page::ListIdentity,
    reply::Reply,
    store::{Change, ListedTask, OtherTask, Reader, StoreError, TaskSelection},
};

/// The checked form of [`protocol::CreateTask`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct CreateTask {
    pub lane: LaneReference,
    pub title: Title,
    pub description: Option<LongText>,
    pub priority: Option<Priority>,
    pub due_at: Option<Timestamp>,
    /// Without one, the task gets the default status of its lane.
    pub status: Option<StatusChoice>,
    pub parent: Option<TaskReference>,
    pub relations: Vec<RequestedRelation>,
    pub labels: Vec<LabelChoice>,
    pub origin: Option<Origin>,
    pub external_ref: Option<ExternalRef>,
    pub metadata: BTreeMap<MetadataKey, MetadataValue>,
}

impl FromFields for CreateTask {
    type Call = protocol::CreateTask;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let lane = fields.required("lane", |text| {
            Reference::parse(text, LaneId::new, LaneKey::new)
        });
        let title = fields.required("title", Title::new);
        let description = fields.optional("description", LongText::new);
        let priority = fields.one_of("priority");
        let due_at = fields.optional("due_at", |text| time_from_text(&text));
        let status = status_choice(fields);
        let parent = fields.optional("parent", TaskReference::of_task);
        let relations = RequestedRelation::all_of_new_task(fields);
        let labels = label_choices(fields, "labels");
        let origin = fields.one_of("origin");
        let external_ref = fields.optional("external_ref", ExternalRef::new);
        let metadata = metadata_values(fields, "metadata");

        Some(Self {
            lane: lane?,
            title: title?,
            description: description?,
            priority: priority?.map(requested_priority),
            due_at: due_at?,
            status: status?,
            parent: parent?,
            relations: relations?,
            labels: labels?,
            origin: origin?.map(requested_origin),
            external_ref: external_ref?,
            // In a new task, `null` is the same as an absent key.
            metadata: metadata?
                .into_iter()
                .filter_map(|(key, value)| Some((key, value?)))
                .collect(),
        })
    }
}

/// Reads the status that a request selects, with its name or with its type.
#[expect(
    clippy::option_option,
    reason = "the same meaning as in `Fields::optional`"
)]
pub(super) fn status_choice(fields: &mut Fields) -> Option<Option<StatusChoice>> {
    let status = fields.optional("status", |text| {
        Reference::parse(text, StatusId::new, Name::new)
    });
    let status_type = fields.one_of("status_type");

    if let (Some(Some(_)), Some(Some(_))) = (&status, &status_type) {
        let problem = Problem::new("cannot come with status, so remove one of them");

        fields.refuse("status_type", problem);
    }

    let status = status?.map(|status| match status {
        Reference::Id(id) => StatusChoice::Id(id),
        Reference::Name(name) => StatusChoice::Name(name),
    });
    let status_type = status_type?.map(requested_type).map(StatusChoice::Type);

    Some(status.or(status_type))
}

/// Makes a task. A caller with only `submit` gets its key and nothing else.
///
/// If a task has the same `external_ref`, this changes nothing, and the reply
/// shows that task (R4).
pub fn create_task(
    context: Context<'_>,
    credentials: &Credentials,
    request: CreateTask,
) -> Answer<TaskOrKey> {
    context.command(credentials, request, |reader, caller, request| {
        let (lane, permit) = caller.lane(reader, &request.lane)?;

        if let Some(external_ref) = &request.external_ref
            && let Some(first) = reader.task_by_external_ref(external_ref)?
        {
            return Ok((permit.changes(), first));
        }

        let parent = match &request.parent {
            Some(parent) => Some(requested_parent(reader, caller, parent)?),
            None => None,
        };
        let others = others_of_new_task(reader, caller, request.relations)?;
        let id = TaskId::new(context.ids.next());
        let new = NewTask {
            id,
            number: reader.next_task_number(lane.id())?,
            title: request.title,
            description: request.description,
            status: request.status,
            parent,
            priority: request.priority.unwrap_or_default(),
            labels: request.labels,
            due_at: request.due_at,
            origin: caller.origin.of_new_object(request.origin),
            external_ref: request.external_ref,
            metadata: Metadata::new(request.metadata)?,
            created_by: caller.actor(),
            created_at: caller.now,
        };
        let statuses = reader.lane_statuses(lane.id())?;
        let labels = visible_labels(reader, caller)?;
        let task = Task::create(&lane, &statuses, &labels, new).map_err(|error| match error {
            CreateTaskError::StatusUnknown(unknown) => status_unknown(unknown),
            CreateTaskError::Label(error) => label_error(error),
            CreateTaskError::ParentClosed(error) => parent_closed(reader, error),
        })?;

        let mut changes = permit.changes();
        let mut relations = NewRelations::new(context, reader, caller);

        changes.add(context.ids, Change::Task(task.clone()));
        follow_mentions(context, reader, caller, task.object(), &mut changes)?;

        for (relation_type, other) in others {
            let relation = relations.add(relation_type, task.object(), &other)?;

            changes.add(context.ids, Change::Relation(relation));
        }

        Ok((changes, id))
    })
}

/// A command can leave the caller without the right to read the task. The caller
/// then gets only the key. The key names the lane, so a caller that cannot see
/// the lane gets nothing.
impl Reply for TaskOrKey {
    type Id = TaskId;

    const OBJECT: &'static str = "task";

    fn read(reader: &dyn Reader, caller: &Caller, id: TaskId) -> Result<Option<Self>, StoreError> {
        let Some(task) = reader.task(id)? else {
            return Ok(None);
        };

        Ok(match caller.access.sight_of(task.task.lane()) {
            Some(LaneSight::Full) => Some(Self::Task(Box::new(reply(reader, caller, &task)?))),
            Some(LaneSight::ForSubmit) => Some(Self::Key {
                key: task.task.key().to_string(),
            }),
            None => None,
        })
    }
}

/// The checked form of [`protocol::ListTasks`].
#[derive(Clone, Debug, Default)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ListTasks {
    pub lanes: Vec<LaneReference>,
    pub closed: bool,
    pub page: PageRequest,
}

impl FromFields for ListTasks {
    type Call = protocol::ListTasks;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let lanes = fields.list("lane", |text| {
            Reference::parse(text, LaneId::new, LaneKey::new)
        });
        let closed = fields.choice("closed");
        let page = PageRequest::from_fields(fields);

        Some(Self {
            lanes: lanes?,
            closed: closed?,
            page: page?,
        })
    }
}

/// Lists the tasks that the caller can read, in their default order.
pub fn list_tasks(
    context: Context<'_>,
    credentials: &Credentials,
    request: ListTasks,
) -> Answer<Page<protocol::TaskRow>> {
    context.query(credentials, request, |reader, caller, request| {
        let ListTasks {
            lanes,
            closed,
            page,
        } = request;
        let named = caller.named_lanes(reader, &lanes)?;
        let list = identity(caller, named.as_deref(), closed);
        let after = page.after::<SavedPlace>(&list)?.map(TaskPlace::from);

        let lanes = match named {
            Some(lanes) => lanes,
            None => caller.readable_lanes(reader)?,
        };
        let status_types: Vec<_> = StatusType::ALL
            .into_iter()
            .filter(|status_type| closed || !status_type.is_closed())
            .collect();
        let tasks = reader.tasks(&TaskSelection {
            lanes: &lanes,
            status_types: &status_types,
            free_for: None,
            after,
            limit: page.rows_to_load(),
        })?;

        let Page { items, next_cursor } =
            page.page(list, tasks, |task| SavedPlace::from(task.place()));
        let items: Result<_, StoreError> = items.iter().map(row).collect();

        Ok(Page {
            items: items?,
            next_cursor,
        })
    })
}

/// Without a named lane, the filter stays the same if the access changes.
fn identity(caller: &Caller, lanes: Option<&[LaneId]>, closed: bool) -> ListIdentity {
    let mut filters = Map::new();

    if let Some(lanes) = lanes {
        let lanes = lanes.iter().map(ToString::to_string).collect();

        filters.insert("lane".to_owned(), lanes);
    }

    if closed {
        filters.insert("closed".to_owned(), true.into());
    }

    ListIdentity::new(caller.operation, &filters.into())
}

/// The form of a place in a cursor.
#[derive(Serialize, Deserialize)]
struct SavedPlace(protocol::Priority, i64, Uuid);

impl From<TaskPlace> for SavedPlace {
    fn from(place: TaskPlace) -> Self {
        Self(
            priority(place.priority()),
            place.created_at().unix_millis(),
            place.id().as_uuid(),
        )
    }
}

impl From<SavedPlace> for TaskPlace {
    fn from(SavedPlace(priority, created_at, id): SavedPlace) -> Self {
        Self::new(
            requested_priority(priority),
            Timestamp::from_unix_millis(created_at),
            TaskId::new(id),
        )
    }
}

fn row(task: &ListedTask) -> Result<protocol::TaskRow, StoreError> {
    let assignment = task
        .assignment
        .as_ref()
        .map(|(handle, assignment)| (handle, assignment));
    let assignment = ReplyAssignment::new(assignment)?;

    Ok(protocol::TaskRow {
        id: task.id.as_uuid(),
        key: task.key.to_string(),
        title: task.title.to_string(),
        lane: LinkedLane {
            id: task.lane.as_uuid(),
            key: task.key.lane().to_string(),
        },
        status: LinkedStatus {
            id: task.status.as_uuid(),
            name: task.status_name.to_string(),
            status_type: reply_type(task.status_type),
        },
        version: task.version.get(),
        priority: priority(task.priority),
        labels: linked_labels(task.labels.clone()),
        due_at: task.due_at.map(time_text).transpose()?,
        assignee: assignment.assignee,
        assignee_session: assignment.session,
        taken_at: assignment.taken_at,
        origin: origin(task.origin),
        external_ref: task.external_ref.as_ref().map(ToString::to_string),
        has_description: task.has_description,
        created_by: LinkedActor {
            id: task.created_by.as_uuid(),
            handle: task.creator.to_string(),
        },
        created_at: time_text(task.created_at)?,
        updated_at: time_text(task.updated_at)?,
    })
}

/// The checked form of [`protocol::ShowTask`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ShowTask {
    pub task: TaskReference,
}

impl FromFields for ShowTask {
    type Call = protocol::ShowTask;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let task = task_reference(fields);

        Some(Self { task: task? })
    }
}

/// Reads the task in the path of a request.
pub(super) fn task_reference(fields: &mut Fields) -> Option<TaskReference> {
    fields.required("task", TaskReference::of_task)
}

/// Reads one task.
pub fn show_task(
    context: Context<'_>,
    credentials: &Credentials,
    request: ShowTask,
) -> Answer<protocol::Task> {
    context.query(credentials, request, |reader, caller, request| {
        let (task, _permit) = caller.task(reader, &request.task)?;

        Ok(reply(reader, caller, &task)?)
    })
}

/// The full task, for a caller that can read it.
fn reply(
    reader: &dyn Reader,
    caller: &Caller,
    saved: &SavedTask,
) -> Result<protocol::Task, StoreError> {
    let SavedTask { task, version } = saved;
    let missing =
        |object| StoreError::Damaged(format!("the {object} of {} is missing", task.key()));
    let statuses = reader.lane_statuses(task.lane())?;
    let status = statuses.iter().find(|status| status.id() == task.status());
    let creator = reader.actor(task.created_by())?;
    let labels: Result<_, StoreError> = task
        .labels()
        .iter()
        .map(|id| {
            let label = reader.label(*id)?.ok_or_else(|| missing("label"))?;

            Ok((*id, label.name().clone()))
        })
        .collect();

    let assignment = ReplyAssignment::load(reader, task)?;
    let parent = task
        .parent()
        .map(|parent| linked_parent(reader, caller, parent))
        .transpose()?;

    Ok(protocol::Task {
        id: task.id().as_uuid(),
        key: task.key().to_string(),
        title: task.title().to_string(),
        lane: LinkedLane {
            id: task.lane().as_uuid(),
            key: task.key().lane().to_string(),
        },
        status: status.map(linked_status).ok_or_else(|| missing("status"))?,
        version: version.get(),
        parent,
        priority: priority(task.priority()),
        labels: linked_labels(labels?),
        due_at: task.due_at().map(time_text).transpose()?,
        assignee: assignment.assignee,
        assignee_session: assignment.session,
        taken_at: assignment.taken_at,
        description: task.description().map(ToString::to_string),
        origin: origin(task.origin()),
        external_ref: task.external_ref().map(ToString::to_string),
        metadata: metadata::to_json(task.metadata()).into_iter().collect(),
        created_by: creator
            .map(|actor| LinkedActor {
                id: actor.id().as_uuid(),
                handle: actor.handle().to_string(),
            })
            .ok_or_else(|| missing("creator"))?,
        created_at: time_text(task.created_at())?,
        updated_at: time_text(task.updated_at())?,
    })
}

fn linked_parent(
    reader: &dyn Reader,
    caller: &Caller,
    parent: TaskId,
) -> Result<LinkedTask, StoreError> {
    let parent = stored_parent(reader, parent)?;
    let status = reader
        .lane_statuses(parent.lane())?
        .into_iter()
        .find(|status| status.id() == parent.status())
        .ok_or_else(|| StoreError::Damaged(format!("the status of {} is missing", parent.key())))?;
    let is_readable = caller
        .access
        .permits(Level::Read, Scope::Lane(parent.lane()));
    let other = OtherTask {
        id: parent.id(),
        key: parent.key().clone(),
        title: parent.title().clone(),
        lane: parent.lane(),
        status: status.id(),
        status_name: status.name().clone(),
        status_type: status.status_type(),
    };

    Ok(linked_task(&other, is_readable))
}

pub(crate) fn time_text(time: Timestamp) -> Result<String, StoreError> {
    time_to_text(time).ok_or_else(|| {
        StoreError::Damaged(format!("no calendar has the time {}", time.unix_millis()))
    })
}

pub(super) fn status_unknown(StatusUnknown(choice): StatusUnknown) -> OperationError {
    let (object, name) = match choice {
        Some(StatusChoice::Id(id)) => ("status", id.to_string()),
        Some(StatusChoice::Name(name)) => ("status", name.to_string()),
        Some(StatusChoice::Type(status_type)) => {
            ("status type", reply_type(status_type).name().to_owned())
        }
        None => return StoreError::Damaged("a lane has no default status".to_owned()).into(),
    };

    OperationError::NotFound { object, name }
}

fn origin(origin: Origin) -> protocol::Origin {
    match origin {
        Origin::Internal => protocol::Origin::Internal,
        Origin::External => protocol::Origin::External,
    }
}

fn requested_origin(origin: ExternalOrigin) -> Origin {
    match origin {
        ExternalOrigin::External => Origin::External,
    }
}

fn priority(priority: Priority) -> protocol::Priority {
    match priority {
        Priority::Low => protocol::Priority::Low,
        Priority::Medium => protocol::Priority::Medium,
        Priority::High => protocol::Priority::High,
        Priority::Urgent => protocol::Priority::Urgent,
    }
}

pub(super) fn requested_priority(priority: protocol::Priority) -> Priority {
    match priority {
        protocol::Priority::Low => Priority::Low,
        protocol::Priority::Medium => Priority::Medium,
        protocol::Priority::High => Priority::High,
        protocol::Priority::Urgent => Priority::Urgent,
    }
}

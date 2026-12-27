use std::collections::BTreeMap;

use trasker_domain::{
    LongText, Name, ProjectId, TaskId, Timestamp,
    access::{LaneSight, Level, Origin, Scope},
    collaboration::NewArtifactParent,
    flow::{StatusChoice, StatusType},
    work::{
        CalculatedValues, CreateTaskError, ExternalRef, LabelChoice, Metadata, MetadataKey,
        MetadataValue, NewTask, Priority, SavedTask, Task, TaskOrder, TaskPlace, TaskSort,
        TimeRange, Title,
    },
};
use trasker_protocol::{
    self as protocol, Choice, LinkedActor, LinkedLane, LinkedProject, LinkedStatus, LinkedTask,
    Page, TaskOrKey, time_from_text, time_to_text,
};

use super::{
    filter::{RequestedFilter, UsedFilters, obstacles},
    holder::ReplyAssignment,
    label::{label_choices, label_error, linked_labels, visible_labels},
    metadata::metadata_values,
    relation::{NewRelations, RequestedRelation, add_mentions, linked_task, others_of_new_task},
    sub_tasks::{parent_closed, requested_parent, stored_parent},
};
use crate::{
    ActorReference, Answer, Context, LaneReference, OperationError, PageRequest, ProjectReference,
    Sender, TaskReference,
    access::{find_actor, reply_origin, requested_origin},
    caller::Caller,
    collaboration::{RequestedArtifact, add_artifacts, open_questions},
    fields::{Fields, FromFields, Problem},
    flow::{linked_status, named_status, reply_type, requested_type, status_error},
    metadata,
    reply::Reply,
    store::{Change, ListedTask, OtherTask, Reader, StoreError, TaskSelection},
    stored_name::StoredName,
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
    pub project: Option<ProjectReference>,
    pub relations: Vec<RequestedRelation>,
    pub labels: Vec<LabelChoice>,
    pub origin: Option<Origin>,
    pub external_ref: Option<ExternalRef>,
    pub metadata: BTreeMap<MetadataKey, MetadataValue>,
    pub artifacts: Vec<RequestedArtifact>,
}

impl FromFields for CreateTask {
    type Call = protocol::CreateTask;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let lane = fields.required("lane", LaneReference::of_lane);
        let title = fields.required("title", Title::new);
        let description = fields.optional("description", LongText::new);
        let priority = fields.one_of("priority");
        let due_at = fields.optional("due_at", |text| time_from_text(&text));
        let status = status_choice(fields);
        let parent = fields.optional("parent", TaskReference::of_task);
        let project = fields.optional("project", ProjectReference::of_project);
        let relations = RequestedRelation::all_of_new_task(fields);
        let labels = label_choices(fields, "labels");
        let origin = fields.one_of("origin");
        let external_ref = fields.optional("external_ref", ExternalRef::new);
        let metadata = metadata_values(fields, "metadata");
        let artifacts = RequestedArtifact::all_of_new_object(fields);

        Some(Self {
            lane: lane?,
            title: title?,
            description: description?,
            priority: priority?.map(requested_priority),
            due_at: due_at?,
            status: status?,
            parent: parent?,
            project: project?,
            relations: relations?,
            labels: labels?,
            origin: origin?.map(requested_origin),
            external_ref: external_ref?,
            // In a new task, `null` is the same as an absent key.
            metadata: metadata?
                .into_iter()
                .filter_map(|(key, value)| Some((key, value?)))
                .collect(),
            artifacts: artifacts?,
        })
    }
}

/// Reads the status that a request selects, with its name or with its type.
#[expect(
    clippy::option_option,
    reason = "the same meaning as in `Fields::optional`"
)]
pub(super) fn status_choice(fields: &mut Fields) -> Option<Option<StatusChoice>> {
    let status = fields.optional("status", named_status);
    let status_type = fields.one_of("status_type");

    if let (Some(Some(_)), Some(Some(_))) = (&status, &status_type) {
        let problem = Problem::new("cannot come with status, so remove one of them");

        fields.refuse("status_type", problem);
    }

    let status_type = status_type?.map(requested_type).map(StatusChoice::Type);

    Some(status?.or(status_type))
}

/// Makes a task. A caller with only `submit` gets its key and nothing else.
///
/// If a task has the same `external_ref`, this changes nothing, and the reply
/// shows that task (R4).
pub fn create_task(
    context: Context<'_>,
    sender: &Sender,
    request: CreateTask,
) -> Answer<TaskOrKey> {
    context.command(sender, request, |reader, caller, request| {
        let (lane, permit) = caller.lane_or_archived(reader, &request.lane)?;

        if let Some(external_ref) = &request.external_ref
            && let Some(first) = reader.task_by_external_ref(external_ref)?
        {
            return Ok((permit.changes(), first));
        }

        lane.check_use(Level::Submit)?;

        let parent = match &request.parent {
            Some(parent) => Some(requested_parent(reader, caller, parent)?),
            None => None,
        };
        let project = match &request.project {
            Some(project) => Some(caller.project_for_task(reader, project)?),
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
            project,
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
            CreateTaskError::Status(error) => status_error(error),
            CreateTaskError::Label(error) => label_error(error),
            CreateTaskError::ParentClosed(error) => parent_closed(reader, error),
            CreateTaskError::ProjectArchived(error) => error.into(),
        })?;

        let mut changes = permit.changes();
        let mut relations = NewRelations::new(context, reader, caller);

        changes.add(context.ids, Change::Task(task.clone()));
        add_mentions(
            context,
            reader,
            caller,
            task.object(),
            &task.object().mentioned_keys(),
            &mut changes,
        )?;

        for (relation_type, other) in others {
            let relation = relations.add(relation_type, task.object(), &other)?;

            changes.add(context.ids, Change::Relation(relation));
        }

        // The right to create the task is sufficient for them.
        add_artifacts(
            context,
            caller,
            NewArtifactParent::Task(task.object()),
            task.object().origin(),
            request.artifacts,
            &mut changes,
        )?;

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
    pub filter: RequestedFilter,
    pub projects: Vec<ProjectReference>,
    pub assignees: Vec<ActorReference>,
    pub sessions: Vec<Name>,
    pub is_held: Option<bool>,
    pub priorities: Vec<Priority>,
    pub created_at: TimeRange,
    pub updated_at: TimeRange,
    pub due_at: TimeRange,
    pub is_ready: Option<bool>,
    pub is_blocked: Option<bool>,
    pub waits_for_review: Option<bool>,
    pub order: TaskOrder,
    pub page: PageRequest,
}

impl FromFields for ListTasks {
    type Call = protocol::ListTasks;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let lanes = fields.list("lane", LaneReference::of_lane);
        let closed = fields.choice("closed");
        let filter = RequestedFilter::from_fields(fields);
        let projects = fields.list("project", ProjectReference::of_project);
        let assignees = fields.list("assignee", ActorReference::of_actor);
        let sessions = fields.list("assignee_session", Name::new);
        let is_held = fields.optional_choice("held");
        let priorities = fields.some_of("priority");
        let created_at = time_range(fields, "created_after", "created_before");
        let updated_at = time_range(fields, "updated_after", "updated_before");
        let due_at = time_range(fields, "due_after", "due_before");
        let is_ready = fields.optional_choice("ready");
        let is_blocked = fields.optional_choice("blocked");
        let waits_for_review = fields.optional_choice("waits_for_review");
        let sort = fields.one_of("sort");
        let is_reversed = fields.choice("reverse");
        let page = PageRequest::from_fields(fields);

        Some(Self {
            lanes: lanes?,
            closed: closed?,
            filter: filter?,
            projects: projects?,
            assignees: assignees?,
            sessions: sessions?,
            is_held: is_held?,
            priorities: priorities?.into_iter().map(requested_priority).collect(),
            created_at: created_at?,
            updated_at: updated_at?,
            due_at: due_at?,
            is_ready: is_ready?,
            is_blocked: is_blocked?,
            waits_for_review: waits_for_review?,
            order: TaskOrder {
                sort: sort?.map_or_default(requested_sort),
                is_reversed: is_reversed?,
            },
            page: page?,
        })
    }
}

fn time_range(fields: &mut Fields, after: &str, before: &str) -> Option<TimeRange> {
    let after = fields.optional(after, |text| time_from_text(&text));
    let before = fields.optional(before, |text| time_from_text(&text));

    Some(TimeRange {
        after: after?,
        before: before?,
    })
}

/// Lists the tasks that the caller can read.
pub fn list_tasks(
    context: Context<'_>,
    sender: &Sender,
    request: ListTasks,
) -> Answer<Page<protocol::TaskRow>> {
    context.query(sender, request, |reader, caller, request| {
        let ListTasks {
            lanes,
            closed,
            filter,
            projects,
            assignees,
            sessions,
            is_held,
            priorities,
            created_at,
            updated_at,
            due_at,
            is_ready,
            is_blocked,
            waits_for_review,
            order,
            page,
        } = request;
        let mut used = UsedFilters::default();
        let named = caller.named_lanes(reader, &lanes)?;
        let readable_lanes = caller.readable_lanes(reader)?;

        // Without a named lane, the filter stays the same if the access changes.
        used.add("lane", named.iter().flatten());
        used.add("closed", closed.then_some(true));

        let selects_statuses = filter.selects_statuses();
        let mut filter = filter.find(reader, caller, &readable_lanes, &mut used)?;

        if !(closed || selects_statuses) {
            filter.status_types = StatusType::ALL
                .into_iter()
                .filter(|status_type| !status_type.is_closed())
                .collect();
        }

        filter.projects = find_projects(reader, caller, &projects)?;
        filter.assignees = assignees
            .iter()
            .map(|actor| Ok(find_actor(reader, actor)?.id()))
            .collect::<Result<_, OperationError>>()?;
        filter.sessions = sessions;
        filter.is_held = is_held;
        filter.priorities = priorities;
        filter.created_at = created_at;
        filter.updated_at = updated_at;
        filter.due_at = due_at;
        filter.is_ready = is_ready.map(|is_ready| (caller.actor(), is_ready));
        filter.is_blocked = is_blocked;
        filter.waits_for_review = waits_for_review;

        used.add("project", &filter.projects);
        used.add("assignee", &filter.assignees);
        used.add("assignee_session", &filter.sessions);
        used.add("held", is_held);
        used.add(
            "priority",
            filter.priorities.iter().map(|named| named.stored_name()),
        );

        use_times(
            &mut used,
            [
                ("created", created_at),
                ("updated", updated_at),
                ("due", due_at),
            ],
        );
        used.add("ready", is_ready);
        used.add("blocked", is_blocked);
        used.add("waits_for_review", waits_for_review);
        // The usual order is the same list with and without its name.
        used.add(
            "sort",
            (order.sort != TaskSort::default()).then(|| reply_sort(order.sort).name()),
        );
        used.add("reverse", order.is_reversed.then_some(true));

        let list = used.identity(caller);
        let after = page.after(&list)?.map(|(rank, created_at, id)| TaskPlace {
            rank,
            created_at: Timestamp::from_unix_millis(created_at),
            id: TaskId::new(id),
        });
        let tasks = reader.tasks(&TaskSelection {
            lanes: named.as_deref().unwrap_or(&readable_lanes),
            filter: &filter,
            readable_lanes: &readable_lanes,
            free_for: None,
            order,
            after,
            limit: page.rows_to_load(),
        })?;

        let Page { items, next_cursor } = page.page(list, tasks, |task| {
            let TaskPlace {
                rank,
                created_at,
                id,
            } = task.place(order);

            (rank, created_at.unix_millis(), id.as_uuid())
        });
        let items: Result<_, StoreError> =
            items.iter().map(|task| task_row(caller, task)).collect();

        Ok(Page {
            items: items?,
            next_cursor,
        })
    })
}

/// Finds the projects that a filter names. The caller must be able to read them.
fn find_projects(
    reader: &dyn Reader,
    caller: &Caller,
    references: &[ProjectReference],
) -> Result<Vec<ProjectId>, OperationError> {
    references
        .iter()
        .map(|reference| Ok(caller.readable_project(reader, reference)?.id()))
        .collect()
}

/// Records the used limits of the times, each with its name.
fn use_times<const N: usize>(used: &mut UsedFilters, ranges: [(&str, TimeRange); N]) {
    for (name, TimeRange { after, before }) in ranges {
        used.add(&format!("{name}_after"), after.map(Timestamp::unix_millis));
        used.add(
            &format!("{name}_before"),
            before.map(Timestamp::unix_millis),
        );
    }
}

fn reply_values(values: CalculatedValues) -> protocol::CalculatedValues {
    let CalculatedValues {
        is_ready,
        is_blocked,
        waits_for_review,
    } = values;

    protocol::CalculatedValues {
        is_ready,
        is_blocked,
        waits_for_review,
    }
}

fn requested_sort(sort: protocol::TaskSort) -> TaskSort {
    match sort {
        protocol::TaskSort::Priority => TaskSort::Priority,
        protocol::TaskSort::CreatedAt => TaskSort::CreatedAt,
        protocol::TaskSort::UpdatedAt => TaskSort::UpdatedAt,
        protocol::TaskSort::DueAt => TaskSort::DueAt,
    }
}

fn reply_sort(sort: TaskSort) -> protocol::TaskSort {
    match sort {
        TaskSort::Priority => protocol::TaskSort::Priority,
        TaskSort::CreatedAt => protocol::TaskSort::CreatedAt,
        TaskSort::UpdatedAt => protocol::TaskSort::UpdatedAt,
        TaskSort::DueAt => protocol::TaskSort::DueAt,
    }
}

pub(crate) fn task_row(
    caller: &Caller,
    task: &ListedTask,
) -> Result<protocol::TaskRow, StoreError> {
    let assignment = task
        .assignment
        .as_ref()
        .map(|(handle, assignment)| (handle, assignment));
    let assignment = ReplyAssignment::new(assignment)?;
    let calculated = task.calculated_values(caller.actor());
    let project = task
        .project
        .as_ref()
        .and_then(|(id, name)| linked_project(caller, *id, name));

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
        project,
        priority: priority(task.priority),
        labels: linked_labels(task.labels.clone()),
        due_at: task.due_at.map(time_text).transpose()?,
        assignee: assignment.assignee,
        assignee_session: assignment.session,
        taken_at: assignment.taken_at,
        origin: reply_origin(task.origin),
        external_ref: task.external_ref.as_ref().map(ToString::to_string),
        has_description: task.has_description,
        calculated: reply_values(calculated),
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
    sender: &Sender,
    request: ShowTask,
) -> Answer<protocol::Task> {
    context.query(sender, request, |reader, caller, request| {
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
    let project = match caller.access.visible_project(task.project()) {
        Some(id) => {
            let project = reader.project(id)?.ok_or_else(|| missing("project"))?;

            linked_project(caller, id, project.name())
        }
        None => None,
    };
    let calculated = task.calculated_values(caller.actor(), obstacles(reader, task)?);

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
        project,
        priority: priority(task.priority()),
        labels: linked_labels(labels?),
        due_at: task.due_at().map(time_text).transpose()?,
        assignee: assignment.assignee,
        assignee_session: assignment.session,
        taken_at: assignment.taken_at,
        description: task
            .description()
            .map(|description| description.text.to_string()),
        description_origin: task
            .description()
            .map(|description| reply_origin(description.origin)),
        origin: reply_origin(task.origin()),
        external_ref: task.external_ref().map(ToString::to_string),
        metadata: metadata::to_json(task.metadata()).into_iter().collect(),
        comment_count: reader.comment_count(task.id())?,
        open_questions: open_questions(reader, caller, task.id())?,
        artifact_count: reader.artifact_count(task.id())?,
        calculated: reply_values(calculated),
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

/// A project that the caller cannot read looks like no project.
fn linked_project(caller: &Caller, id: ProjectId, name: &Name) -> Option<LinkedProject> {
    caller
        .access
        .visible_project(Some(id))
        .map(|id| LinkedProject {
            id: id.as_uuid(),
            name: name.to_string(),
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

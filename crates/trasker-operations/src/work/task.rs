use trasker_domain::{
    LaneId, LongText, Name, StatusId, TaskId, Timestamp,
    access::{Level, Scope},
    flow::{LaneKey, StatusChoice},
    work::{NewTask, Priority, SavedTask, StatusUnknown, Task, TaskKey, Title},
};
use trasker_protocol::{
    self as protocol, Choice, LinkedActor, LinkedLane, Operation, TaskOrKey, time_from_text,
    time_to_text,
};

use crate::{
    Answer, Context, Credentials, LaneReference, OperationError, Reference, TaskReference,
    fields::{Fields, FromFields, Problem},
    flow::{linked_status, reply_type, requested_type},
    store::{Change, Reader, StoreError},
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
}

impl FromFields for CreateTask {
    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let lane = fields.required("lane", |text| {
            Reference::parse(text, LaneId::new, LaneKey::new)
        });
        let title = fields.required("title", Title::new);
        let description = fields.optional("description", LongText::new);
        let priority = fields.one_of("priority");
        let due_at = fields.optional("due_at", |text| time_from_text(&text));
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

        Some(Self {
            lane: lane?,
            title: title?,
            description: description?,
            priority: priority?.map(requested_priority),
            due_at: due_at?,
            status: status.or(status_type),
        })
    }
}

/// Makes a task. A caller with only `submit` gets its key and nothing else.
pub fn create_task(
    context: Context<'_>,
    credentials: &Credentials,
    request: CreateTask,
) -> Answer<TaskOrKey> {
    context.command(credentials, |reader, caller| {
        let (lane, permit) = caller.lane(Operation::TaskCreate, reader, &request.lane)?;

        let id = TaskId::new(context.ids.next());
        let new = NewTask {
            id,
            number: reader.next_task_number(lane.id())?,
            title: request.title,
            description: request.description,
            status: request.status,
            priority: request.priority.unwrap_or_default(),
            due_at: request.due_at,
            created_by: caller.actor(),
            created_at: caller.now,
        };
        let statuses = reader.lane_statuses(lane.id())?;
        let task = Task::create(&lane, &statuses, new).map_err(status_unknown)?;

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Task(task));

        let can_read = caller.access.permits(Level::Read, Scope::Lane(lane.id()));
        let read_reply = move |saved: &dyn Reader| {
            let task = saved
                .task(id)?
                .ok_or_else(|| StoreError::Damaged(format!("the new task {id} is missing")))?;

            if can_read {
                Ok(TaskOrKey::Task(Box::new(reply(saved, &task)?)))
            } else {
                Ok(TaskOrKey::Key {
                    key: task.task.key().to_string(),
                })
            }
        };

        Ok((changes, read_reply))
    })
}

/// The checked form of [`protocol::ShowTask`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ShowTask {
    pub task: TaskReference,
}

impl FromFields for ShowTask {
    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let task = fields.required("task", |text| {
            Reference::parse(text, TaskId::new, |key| TaskKey::parse(&key))
        });

        Some(Self { task: task? })
    }
}

/// Reads one task.
pub fn show_task(
    context: Context<'_>,
    credentials: &Credentials,
    request: ShowTask,
) -> Answer<protocol::Task> {
    context.query(credentials, |reader, caller| {
        let ShowTask { task } = request;
        let (task, _permit) = caller.task(Operation::TaskShow, reader, &task)?;

        Ok(reply(reader, &task)?)
    })
}

/// The full task, for a caller that can read it.
fn reply(reader: &dyn Reader, saved: &SavedTask) -> Result<protocol::Task, StoreError> {
    let SavedTask { task, version } = saved;
    let missing =
        |object| StoreError::Damaged(format!("the {object} of {} is missing", task.key()));
    let statuses = reader.lane_statuses(task.lane())?;
    let status = statuses.iter().find(|status| status.id() == task.status());
    let creator = reader.actor(task.created_by())?;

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
        priority: priority(task.priority()),
        due_at: task.due_at().map(time_text).transpose()?,
        description: task.description().map(ToString::to_string),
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

fn time_text(time: Timestamp) -> Result<String, StoreError> {
    time_to_text(time).ok_or_else(|| {
        StoreError::Damaged(format!("no calendar has the time {}", time.unix_millis()))
    })
}

fn status_unknown(StatusUnknown(choice): StatusUnknown) -> OperationError {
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

fn priority(priority: Priority) -> protocol::Priority {
    match priority {
        Priority::Low => protocol::Priority::Low,
        Priority::Medium => protocol::Priority::Medium,
        Priority::High => protocol::Priority::High,
        Priority::Urgent => protocol::Priority::Urgent,
    }
}

fn requested_priority(priority: protocol::Priority) -> Priority {
    match priority {
        protocol::Priority::Low => Priority::Low,
        protocol::Priority::Medium => Priority::Medium,
        protocol::Priority::High => Priority::High,
        protocol::Priority::Urgent => Priority::Urgent,
    }
}

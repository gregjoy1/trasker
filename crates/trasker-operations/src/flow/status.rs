use trasker_domain::{
    Color, Name, StatusId, Summary, TextError,
    access::Guarded,
    flow::{NewStatus, ReorderError, Status, StatusChoice, StatusError, StatusType, StatusUpdate},
};
use trasker_protocol::{self as protocol, Choice, LinkedLane, StatusOfLane};

use super::lane::{reply_status, reply_type, requested_type};
use crate::{
    Answer, Context, LaneReference, OperationError, Reference, Sender,
    caller::Caller,
    fields::{Fields, FromFields, Mistakes, Problem},
    reply::Reply,
    store::{Change, Reader, StoreError},
};

/// The checked form of [`protocol::CreateStatus`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct CreateStatus {
    pub lane: LaneReference,
    pub name: Name,
    pub status_type: StatusType,
    pub color: Option<Color>,
    pub description: Option<Summary>,
}

impl FromFields for CreateStatus {
    type Call = protocol::CreateStatus;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let lane = fields.required("lane", LaneReference::of_lane);
        let name = fields.required("name", Name::new);
        let status_type = fields.required_one_of("type");
        let color = fields.optional("color", Color::new);
        let description = fields.optional("description", Summary::new);

        Some(Self {
            lane: lane?,
            name: name?,
            status_type: requested_type(status_type?),
            color: color?,
            description: description?,
        })
    }
}

/// Makes a status after all others of its lane.
pub fn create_status(
    context: Context<'_>,
    sender: &Sender,
    request: CreateStatus,
) -> Answer<StatusOfLane> {
    context.command(sender, request, |reader, caller, request| {
        let (lane, permit) = caller.lane(reader, &request.lane)?;
        let id = StatusId::new(context.ids.next());
        let new = NewStatus {
            id,
            lane: lane.id(),
            name: request.name,
            status_type: request.status_type,
            color: request.color,
            description: request.description,
        };
        let status = Status::create(new, &reader.lane_statuses(lane.id())?)?;

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Status(status));

        Ok((changes, id))
    })
}

/// The checked form of [`protocol::UpdateStatus`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct UpdateStatus {
    pub status: StatusId,
    pub values: StatusUpdate,
}

impl FromFields for UpdateStatus {
    type Call = protocol::UpdateStatus;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        fields.refuse_removal("name");

        let status = status_id(fields);
        let name = fields.optional("name", Name::new);
        let color = fields.edit("color", Color::new);
        let description = fields.edit("description", Summary::new);

        Some(Self {
            status: status?,
            values: StatusUpdate {
                name: name?,
                color: color?,
                description: description?,
            },
        })
    }
}

/// Changes the values of a status.
pub fn update_status(
    context: Context<'_>,
    sender: &Sender,
    request: UpdateStatus,
) -> Answer<StatusOfLane> {
    context.command(sender, request, |reader, caller, request| {
        let (status, permit) = caller.status(reader, request.status)?;
        let statuses = reader.lane_statuses(status.lane())?;
        let new_state = status.update(request.values, &statuses)?;

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Status(new_state));

        Ok((changes, status.id()))
    })
}

/// The checked form of [`protocol::ReorderStatuses`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ReorderStatuses {
    pub lane: LaneReference,
    pub statuses: Vec<StatusChoice>,
}

impl FromFields for ReorderStatuses {
    type Call = protocol::ReorderStatuses;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let lane = fields.required("lane", LaneReference::of_lane);
        let statuses = fields.list("statuses", named_status);

        Some(Self {
            lane: lane?,
            statuses: statuses?,
        })
    }
}

/// Gives all statuses of a lane a new order.
pub fn reorder_statuses(
    context: Context<'_>,
    sender: &Sender,
    request: ReorderStatuses,
) -> Answer<protocol::Lane> {
    context.command(sender, request, |reader, caller, request| {
        let (lane, permit) = caller.lane(reader, &request.lane)?;
        let statuses = reader.lane_statuses(lane.id())?;
        let reordered =
            Status::reorder(lane.id(), &request.statuses, &statuses).map_err(reorder_error)?;

        let mut changes = permit.changes();

        for status in reordered {
            changes.add(context.ids, Change::Status(status));
        }

        Ok((changes, lane.id()))
    })
}

fn reorder_error(error: ReorderError) -> OperationError {
    let problem = match error {
        ReorderError::Status(error) => return status_error(error),
        ReorderError::Repeated(name) => format!("has the status {name} two times"),
        ReorderError::Missing(names) => {
            let names: Vec<_> = names.iter().map(ToString::to_string).collect();

            format!(
                "must have each status of the lane that is not archived, and these are missing: {}",
                names.join(", ")
            )
        }
    };

    Mistakes::one("statuses", Problem::new(problem)).into()
}

/// The checked form of [`protocol::ArchiveStatus`].
#[derive(Clone, Copy, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ArchiveStatus {
    pub status: StatusId,
}

impl FromFields for ArchiveStatus {
    type Call = protocol::ArchiveStatus;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            status: status_id(fields)?,
        })
    }
}

/// Stops new uses of a status.
pub fn archive_status(
    context: Context<'_>,
    sender: &Sender,
    request: ArchiveStatus,
) -> Answer<StatusOfLane> {
    context.command(sender, request, |reader, caller, request| {
        let (status, permit) = caller.status(reader, request.status)?;
        let lane = reader
            .lane(status.lane())?
            .ok_or_else(|| lane_missing(&status))?;
        let archived = status.archive(
            lane.default_status(),
            &reader.lane_statuses(lane.id())?,
            reader.open_tasks_with_status(status.id())?,
        )?;

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Status(archived));

        Ok((changes, status.id()))
    })
}

/// The checked form of [`protocol::RestoreStatus`].
#[derive(Clone, Copy, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct RestoreStatus {
    pub status: StatusId,
}

impl FromFields for RestoreStatus {
    type Call = protocol::RestoreStatus;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            status: status_id(fields)?,
        })
    }
}

/// Permits new uses of an archived status again.
pub fn restore_status(
    context: Context<'_>,
    sender: &Sender,
    request: RestoreStatus,
) -> Answer<StatusOfLane> {
    context.command(sender, request, |reader, caller, request| {
        let (status, permit) = caller.status(reader, request.status)?;
        let mut changes = permit.changes();

        changes.add(context.ids, Change::Status(status.restore()));

        Ok((changes, status.id()))
    })
}

/// Reads the status in the path of a request. A path cannot contain each name.
fn status_id(fields: &mut Fields) -> Option<StatusId> {
    fields.identifier("status", StatusId::new)
}

/// Reads the name or the identifier of a status.
pub(crate) fn named_status(text: String) -> Result<StatusChoice, TextError> {
    Ok(match Reference::parse(text, StatusId::new, Name::new)? {
        Reference::Id(id) => StatusChoice::Id(id),
        Reference::Name(name) => StatusChoice::Name(name),
    })
}

/// The error for a status that a lane does not have, or that no task can get.
pub(crate) fn status_error(error: StatusError) -> OperationError {
    const OBJECT: &str = "status";

    let (object, name) = match error {
        StatusError::Archived(name) => {
            return OperationError::Archived {
                object: OBJECT,
                name: name.to_string(),
            };
        }
        StatusError::Unknown(Some(StatusChoice::Id(id))) => (OBJECT, id.to_string()),
        StatusError::Unknown(Some(StatusChoice::Name(name))) => (OBJECT, name.to_string()),
        StatusError::Unknown(Some(StatusChoice::Type(status_type))) => {
            ("status type", reply_type(status_type).name().to_owned())
        }
        StatusError::Unknown(None) => {
            return StoreError::Damaged("a lane has no default status".to_owned()).into();
        }
    };

    OperationError::NotFound { object, name }
}

fn lane_missing(status: &Status) -> StoreError {
    StoreError::Damaged(format!("the lane of the status {} is missing", status.id()))
}

impl Reply for StatusOfLane {
    type Id = StatusId;

    const OBJECT: &'static str = "status";

    fn read(
        reader: &dyn Reader,
        caller: &Caller,
        id: StatusId,
    ) -> Result<Option<Self>, StoreError> {
        let Some(status) = reader.status(id)? else {
            return Ok(None);
        };

        if !status.is_visible(&caller.access) {
            return Ok(None);
        }

        let lane = reader
            .lane(status.lane())?
            .ok_or_else(|| lane_missing(&status))?;

        Ok(Some(Self {
            status: reply_status(&status),
            lane: LinkedLane {
                id: lane.id().as_uuid(),
                key: lane.key().to_string(),
            },
        }))
    }
}

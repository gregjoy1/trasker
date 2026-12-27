use std::array;

use serde_json::json;
use trasker_domain::{
    GrantId, LaneId, Name, StatusId, Summary,
    access::{Grant, Handle, LaneSight, Level, Scope},
    flow::{Lane, LaneKey, LaneUpdate, Status, StatusType, UpdateLaneError},
};
use trasker_protocol::{self as protocol, LinkedStatus, Page};

use super::status::{named_status, status_error};
use crate::{
    Answer, Context, LaneReference, OperationError, PageRequest, Sender,
    caller::Caller,
    fields::{Fields, FromFields, Mistakes, Problem},
    page::ListIdentity,
    reply::Reply,
    store::{Change, Reader, StoreError},
};

/// The checked form of [`protocol::CreateLane`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct CreateLane {
    pub key: LaneKey,
    pub name: Name,
    pub description: Option<Summary>,
    pub local_agent_works: bool,
}

impl FromFields for CreateLane {
    type Call = protocol::CreateLane;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let key = fields.required("key", LaneKey::new);
        let name = fields.required("name", Name::new);
        let description = fields.optional("description", Summary::new);
        let local_agent_works = fields.choice("local_agent_works");

        Some(Self {
            key: key?,
            name: name?,
            description: description?,
            local_agent_works: local_agent_works?,
        })
    }
}

/// Makes a lane with the default statuses.
pub fn create_lane(
    context: Context<'_>,
    sender: &Sender,
    request: CreateLane,
) -> Answer<protocol::Lane> {
    context.command(sender, request, |reader, caller, request| {
        let CreateLane {
            key,
            name,
            description,
            local_agent_works,
        } = request;

        let permit = caller.check(reader, Scope::Workspace)?;

        let key_exists = reader.lane_by_key(&key)?.is_some();
        let local_agent = if local_agent_works {
            let agent = reader.actor_by_handle(&Handle::first_agent())?;

            Some(
                agent
                    .ok_or_else(|| StoreError::Damaged("the first agent is missing".to_owned()))?,
            )
        } else {
            None
        };

        let id = LaneId::new(context.ids.next());
        let new = Lane::create(
            id,
            key,
            name,
            description,
            array::from_fn(|_| StatusId::new(context.ids.next())),
            key_exists,
        )?;

        let mut changes = permit.changes();

        changes.add_new_lane(context.ids, new);

        if let Some(agent) = local_agent {
            let grant = Grant::give(
                GrantId::new(context.ids.next()),
                agent.id(),
                Level::Work,
                Scope::Lane(id),
            );

            changes.add(context.ids, Change::Grant(grant));
        }

        Ok((changes, id))
    })
}

/// The checked form of [`protocol::ShowLane`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ShowLane {
    pub lane: LaneReference,
}

impl FromFields for ShowLane {
    type Call = protocol::ShowLane;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            lane: lane_reference(fields)?,
        })
    }
}

/// Reads one lane. A caller with only `submit` gets a part of it.
pub fn show_lane(
    context: Context<'_>,
    sender: &Sender,
    request: ShowLane,
) -> Answer<protocol::Lane> {
    context.query(sender, request, |reader, caller, request| {
        let (lane, _permit) = caller.lane(reader, &request.lane)?;
        let shown = protocol::Lane::read(reader, caller, lane.id())?;

        shown.ok_or_else(|| OperationError::NotFound {
            object: protocol::Lane::OBJECT,
            name: request.lane.to_string(),
        })
    })
}

/// The checked form of [`protocol::UpdateLane`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct UpdateLane {
    pub lane: LaneReference,
    pub values: LaneUpdate,
}

impl FromFields for UpdateLane {
    type Call = protocol::UpdateLane;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        fields.refuse_removal("name");
        fields.refuse_removal("default_status");

        let lane = lane_reference(fields);
        let name = fields.optional("name", Name::new);
        let description = fields.edit("description", Summary::new);
        let default_status = fields.optional("default_status", named_status);

        Some(Self {
            lane: lane?,
            values: LaneUpdate {
                name: name?,
                description: description?,
                default_status: default_status?,
            },
        })
    }
}

/// Changes the values of a lane.
pub fn update_lane(
    context: Context<'_>,
    sender: &Sender,
    request: UpdateLane,
) -> Answer<protocol::Lane> {
    context.command(sender, request, |reader, caller, request| {
        let (lane, permit) = caller.lane(reader, &request.lane)?;
        let new_state = lane
            .update(request.values, &reader.lane_statuses(lane.id())?)
            .map_err(|error| match error {
                UpdateLaneError::Archived(archived) => archived.into(),
                UpdateLaneError::Status(error) => status_error(error),
                UpdateLaneError::DefaultStatusClosed(_) => {
                    let problem = Problem::new("must be an open status, because new tasks get it");

                    Mistakes::one("default_status", problem).into()
                }
            })?;

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Lane(new_state));

        Ok((changes, lane.id()))
    })
}

/// The checked form of [`protocol::ArchiveLane`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ArchiveLane {
    pub lane: LaneReference,
}

impl FromFields for ArchiveLane {
    type Call = protocol::ArchiveLane;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            lane: lane_reference(fields)?,
        })
    }
}

/// Makes a lane and its contents read-only.
pub fn archive_lane(
    context: Context<'_>,
    sender: &Sender,
    request: ArchiveLane,
) -> Answer<protocol::Lane> {
    context.command(sender, request, |reader, caller, request| {
        let (lane, permit) = caller.lane_or_archived(reader, &request.lane)?;
        let archived = lane.archive(reader.open_tasks_in_lane(lane.id())?)?;

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Lane(archived));

        Ok((changes, lane.id()))
    })
}

/// The checked form of [`protocol::RestoreLane`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct RestoreLane {
    pub lane: LaneReference,
}

impl FromFields for RestoreLane {
    type Call = protocol::RestoreLane;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            lane: lane_reference(fields)?,
        })
    }
}

/// Permits changes to an archived lane again.
pub fn restore_lane(
    context: Context<'_>,
    sender: &Sender,
    request: RestoreLane,
) -> Answer<protocol::Lane> {
    context.command(sender, request, |reader, caller, request| {
        let (lane, permit) = caller.lane_or_archived(reader, &request.lane)?;
        let mut changes = permit.changes();

        changes.add(context.ids, Change::Lane(lane.restore()));

        Ok((changes, lane.id()))
    })
}

/// Reads the lane in the path of a request.
fn lane_reference(fields: &mut Fields) -> Option<LaneReference> {
    fields.required("lane", LaneReference::of_lane)
}

impl Reply for protocol::Lane {
    type Id = LaneId;

    const OBJECT: &'static str = "lane";

    fn read(reader: &dyn Reader, caller: &Caller, id: LaneId) -> Result<Option<Self>, StoreError> {
        match (reader.lane(id)?, caller.access.sight_of(id)) {
            (Some(lane), Some(sight)) => reply(reader, &lane, sight).map(Some),
            _ => Ok(None),
        }
    }
}

/// The checked form of [`protocol::ListLanes`].
#[derive(Clone, Debug, Default)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ListLanes {
    pub archived: bool,
    pub page: PageRequest,
}

impl FromFields for ListLanes {
    type Call = protocol::ListLanes;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let archived = fields.choice("archived");
        let page = PageRequest::from_fields(fields);

        Some(Self {
            archived: archived?,
            page: page?,
        })
    }
}

/// Lists the lanes that the caller can see, by key.
pub fn list_lanes(
    context: Context<'_>,
    sender: &Sender,
    request: ListLanes,
) -> Answer<Page<protocol::Lane>> {
    context.query(sender, request, |reader, caller, request| {
        let ListLanes { archived, page } = request;
        let filters = if archived {
            json!({"archived": true})
        } else {
            json!({})
        };
        let list = ListIdentity::new(caller.operation, &filters);
        let after: Option<String> = page.after(&list)?;
        // Access needs all lanes, and a workspace has few of them.
        let lanes = reader.lanes()?;
        let visible = lanes
            .iter()
            .filter(|lane| archived || !lane.is_archived())
            .filter(|lane| after.as_deref().is_none_or(|key| lane.key().as_str() > key))
            .filter_map(|lane| Some((lane, caller.access.sight_of(lane.id())?)));
        let Page { items, next_cursor } =
            page.page(list, visible, |(lane, _)| lane.key().to_string());
        let items: Result<_, StoreError> = items
            .into_iter()
            .map(|(lane, sight)| reply(reader, lane, sight))
            .collect();

        Ok(Page {
            items: items?,
            next_cursor,
        })
    })
}

fn reply(reader: &dyn Reader, lane: &Lane, sight: LaneSight) -> Result<protocol::Lane, StoreError> {
    let statuses = reader.lane_statuses(lane.id())?;
    let default_status = statuses
        .iter()
        .find(|status| status.id() == lane.default_status())
        .map(linked_status)
        .ok_or_else(|| StoreError::Damaged(format!("{} has no default status", lane.key())))?;
    let (description, default_status, archived) = match sight {
        LaneSight::Full => (
            lane.description().map(ToString::to_string),
            Some(default_status),
            Some(lane.is_archived()),
        ),
        LaneSight::ForSubmit => (None, None, None),
    };

    Ok(protocol::Lane {
        id: lane.id().as_uuid(),
        key: lane.key().to_string(),
        name: lane.name().to_string(),
        description,
        default_status,
        statuses: statuses.iter().map(reply_status).collect(),
        archived,
    })
}

pub(super) fn reply_status(status: &Status) -> protocol::Status {
    protocol::Status {
        id: status.id().as_uuid(),
        name: status.name().to_string(),
        status_type: reply_type(status.status_type()),
        position: status.position(),
        color: status.color().map(ToString::to_string),
        description: status.description().map(ToString::to_string),
        archived: status.is_archived(),
    }
}

pub(crate) fn linked_status(status: &Status) -> LinkedStatus {
    LinkedStatus {
        id: status.id().as_uuid(),
        name: status.name().to_string(),
        status_type: reply_type(status.status_type()),
    }
}

pub(crate) fn reply_type(status_type: StatusType) -> protocol::StatusType {
    match status_type {
        StatusType::Triage => protocol::StatusType::Triage,
        StatusType::Backlog => protocol::StatusType::Backlog,
        StatusType::Todo => protocol::StatusType::Todo,
        StatusType::Active => protocol::StatusType::Active,
        StatusType::Review => protocol::StatusType::Review,
        StatusType::Done => protocol::StatusType::Done,
        StatusType::Canceled => protocol::StatusType::Canceled,
    }
}

pub(crate) fn requested_type(status_type: protocol::StatusType) -> StatusType {
    match status_type {
        protocol::StatusType::Triage => StatusType::Triage,
        protocol::StatusType::Backlog => StatusType::Backlog,
        protocol::StatusType::Todo => StatusType::Todo,
        protocol::StatusType::Active => StatusType::Active,
        protocol::StatusType::Review => StatusType::Review,
        protocol::StatusType::Done => StatusType::Done,
        protocol::StatusType::Canceled => StatusType::Canceled,
    }
}

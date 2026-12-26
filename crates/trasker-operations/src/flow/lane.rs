use std::array;

use serde_json::json;
use trasker_domain::{
    GrantId, LaneId, Name, StatusId, Summary,
    access::{Grant, Handle, LaneSight, Level, Scope},
    flow::{Lane, LaneKey, Status, StatusType},
};
use trasker_protocol::{self as protocol, LinkedStatus, Page};

use crate::{
    Answer, Context, Credentials, PageRequest,
    caller::Caller,
    fields::{Fields, FromFields},
    page::ListIdentity,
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
    credentials: &Credentials,
    request: CreateLane,
) -> Answer<protocol::Lane> {
    context.command(credentials, request, |reader, caller, request| {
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
            key.clone(),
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

        // From the store, and not from memory: each command replies with the
        // saved state, in the same form as the query.
        let read_reply = move |saved: &dyn Reader, _: &Caller| {
            let lane = saved
                .lane_by_key(&key)?
                .ok_or_else(|| StoreError::Damaged(format!("the new lane {key} is missing")))?;

            reply(saved, &lane, LaneSight::Full)
        };

        Ok((changes, read_reply))
    })
}

/// The checked form of [`protocol::ListLanes`].
#[derive(Clone, Debug, Default)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ListLanes {
    pub page: PageRequest,
}

impl FromFields for ListLanes {
    type Call = protocol::ListLanes;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            page: PageRequest::from_fields(fields)?,
        })
    }
}

/// Lists the lanes that the caller can read, by key.
pub fn list_lanes(
    context: Context<'_>,
    credentials: &Credentials,
    request: ListLanes,
) -> Answer<Page<protocol::Lane>> {
    context.query(
        credentials,
        request,
        |reader, caller, ListLanes { page }| {
            let list = ListIdentity::new(caller.operation, &json!({}));
            let after: Option<String> = page.after(&list)?;
            // Access needs all lanes, and a workspace has few of them.
            let lanes = reader.lanes()?;
            let visible = lanes
                .iter()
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
        },
    )
}

fn reply(reader: &dyn Reader, lane: &Lane, sight: LaneSight) -> Result<protocol::Lane, StoreError> {
    let statuses = reader.lane_statuses(lane.id())?;
    let default_status = statuses
        .iter()
        .find(|status| status.id() == lane.default_status())
        .map(linked_status)
        .ok_or_else(|| StoreError::Damaged(format!("{} has no default status", lane.key())))?;
    let (description, default_status) = match sight {
        LaneSight::Full => (
            lane.description().map(ToString::to_string),
            Some(default_status),
        ),
        LaneSight::ForSubmit => (None, None),
    };

    Ok(protocol::Lane {
        id: lane.id().as_uuid(),
        key: lane.key().to_string(),
        name: lane.name().to_string(),
        description,
        default_status,
        statuses: statuses
            .iter()
            .map(|status| protocol::Status {
                id: status.id().as_uuid(),
                name: status.name().to_string(),
                status_type: reply_type(status.status_type()),
                position: status.position(),
            })
            .collect(),
    })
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

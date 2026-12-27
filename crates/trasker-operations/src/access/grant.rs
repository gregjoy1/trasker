use serde_json::json;
use trasker_domain::{
    GrantId,
    access::{Grant, Level, Scope},
};
use trasker_protocol::{self as protocol, GrantScope, LinkedActor, LinkedLane, Page};
use uuid::Uuid;

use super::{find_actor, token::workspace_admins};
use crate::{
    ActorReference, Answer, Context, LaneReference, PageRequest, Sender,
    caller::Caller,
    fields::{Fields, FromFields, Mistakes, Problem},
    page::ListIdentity,
    reply::Reply,
    store::{Change, ListedGrant, Reader, StoreError},
};

/// The checked form of [`protocol::GiveGrant`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct GiveGrant {
    pub actor: ActorReference,
    pub level: Level,
    /// `None` is the whole workspace. The caller asked for it by name.
    pub lane: Option<LaneReference>,
}

impl FromFields for GiveGrant {
    type Call = protocol::GiveGrant;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let actor = fields.required("actor", ActorReference::of_actor);
        let level = fields.required_one_of("level");
        let lane = fields.optional("lane", LaneReference::of_lane);
        let whole_workspace = fields.choice("whole_workspace");

        // A forgotten lane must not give access to everything.
        let problem = match (&lane, whole_workspace) {
            (Some(None), Some(false)) => Some("is missing. Give a lane, or whole_workspace"),
            (Some(Some(_)), Some(true)) => Some("cannot be together with whole_workspace"),
            _ => None,
        };

        if let Some(problem) = problem {
            fields.refuse("lane", Problem::new(problem));
        }

        Some(Self {
            actor: actor?,
            level: requested_level(level?),
            lane: lane?,
        })
    }
}

/// Gives an actor a level in one scope. If it has the same grant, nothing
/// changes.
pub fn give_grant(
    context: Context<'_>,
    sender: &Sender,
    request: GiveGrant,
) -> Answer<protocol::Grant> {
    context.command(sender, request, |reader, caller, request| {
        let GiveGrant { actor, level, lane } = request;
        // Before the access, as in each command that names an actor.
        let actor = find_actor(reader, &actor)?;
        let (scope, permit) = match &lane {
            Some(lane) => {
                let (lane, permit) = caller.lane_or_archived(reader, lane)?;

                (Scope::Lane(lane.id()), permit)
            }
            None => (Scope::Workspace, caller.check(reader, Scope::Workspace)?),
        };

        let held = reader.grants(actor.id())?;
        let id = GrantId::new(context.ids.next());
        let grant = Grant::give_if_missing(id, &actor, level, scope, &held)
            .map_err(|error| Mistakes::one("actor", Problem::new(error.to_string())))?;
        let id = grant.object().id();

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Grant(grant));

        Ok((changes, id))
    })
}

/// The checked form of [`protocol::RevokeGrant`].
#[derive(Clone, Copy, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct RevokeGrant {
    pub grant: GrantId,
}

impl FromFields for RevokeGrant {
    type Call = protocol::RevokeGrant;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let grant = fields.required("grant", |text| {
            Uuid::try_parse(&text)
                .map(GrantId::new)
                .map_err(|_| Problem::new("must be the identifier of a grant"))
        });

        Some(Self { grant: grant? })
    }
}

/// Ends a grant.
pub fn revoke_grant(
    context: Context<'_>,
    sender: &Sender,
    request: RevokeGrant,
) -> Answer<protocol::Grant> {
    context.command(sender, request, |reader, caller, request| {
        let (grant, permit) = caller.grant(reader, request.grant)?;
        let revoked = grant.revoke(&workspace_admins(reader)?, caller.now)?;
        let mut changes = permit.changes();

        changes.add(context.ids, Change::Grant(revoked));

        Ok((changes, grant.id()))
    })
}

/// The checked form of [`protocol::ListGrants`].
#[derive(Clone, Debug, Default)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ListGrants {
    pub page: PageRequest,
}

impl FromFields for ListGrants {
    type Call = protocol::ListGrants;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            page: PageRequest::from_fields(fields)?,
        })
    }
}

/// Lists the grants that the caller can read, by the handle of the actor.
pub fn list_grants(
    context: Context<'_>,
    sender: &Sender,
    request: ListGrants,
) -> Answer<Page<protocol::Grant>> {
    context.query(sender, request, |reader, caller, ListGrants { page }| {
        let list = ListIdentity::new(caller.operation, &json!({}));
        let after: Option<(String, String, Uuid)> = page.after(&list)?;

        // Access needs all grants, and a workspace has few of them.
        let mut grants = reader.all_grants()?;

        grants.retain(|listed| {
            caller.access.shows_grant(caller.actor(), &listed.grant)
                && after.as_ref().is_none_or(|after| place(listed) > *after)
        });
        grants.sort_by_cached_key(place);

        let Page { items, next_cursor } = page.page(list, grants, place);
        let items: Result<_, StoreError> = items.iter().map(reply).collect();

        Ok(Page {
            items: items?,
            next_cursor,
        })
    })
}

/// The sort values of a grant. The workspace comes before the lanes.
fn place(listed: &ListedGrant) -> (String, String, Uuid) {
    let lane = listed.lane.as_ref().map(ToString::to_string);

    (
        listed.actor.to_string(),
        lane.unwrap_or_default(),
        listed.grant.id().as_uuid(),
    )
}

impl Reply for protocol::Grant {
    type Id = GrantId;

    const OBJECT: &'static str = "grant";

    fn read(reader: &dyn Reader, caller: &Caller, id: GrantId) -> Result<Option<Self>, StoreError> {
        reader
            .grant(id)?
            .filter(|listed| caller.access.shows_grant(caller.actor(), &listed.grant))
            .as_ref()
            .map(reply)
            .transpose()
    }
}

fn reply(listed: &ListedGrant) -> Result<protocol::Grant, StoreError> {
    let ListedGrant { grant, actor, lane } = listed;
    let scope = match (grant.scope(), lane) {
        (Scope::Workspace, _) => GrantScope::Workspace,
        (Scope::Lane(id), Some(key)) => GrantScope::Lane(LinkedLane {
            id: id.as_uuid(),
            key: key.to_string(),
        }),
        (Scope::Lane(_), None) => {
            return Err(StoreError::Damaged(format!(
                "the lane of the grant {} is missing",
                grant.id()
            )));
        }
    };

    Ok(protocol::Grant {
        id: grant.id().as_uuid(),
        actor: LinkedActor {
            id: grant.actor().as_uuid(),
            handle: actor.to_string(),
        },
        level: reply_level(grant.level()),
        scope,
        revoked: grant.is_revoked(),
    })
}

fn reply_level(level: Level) -> protocol::Level {
    match level {
        Level::Submit => protocol::Level::Submit,
        Level::Read => protocol::Level::Read,
        Level::Comment => protocol::Level::Comment,
        Level::Work => protocol::Level::Work,
        Level::Admin => protocol::Level::Admin,
    }
}

fn requested_level(level: protocol::Level) -> Level {
    match level {
        protocol::Level::Submit => Level::Submit,
        protocol::Level::Read => Level::Read,
        protocol::Level::Comment => Level::Comment,
        protocol::Level::Work => Level::Work,
        protocol::Level::Admin => Level::Admin,
    }
}

use serde_json::json;
use trasker_domain::{
    GrantId, Name,
    access::{Grant, Level, Scope},
};
use trasker_protocol::{
    self as protocol, GrantScope, LinkedActor, LinkedLane, LinkedProject, Page,
};
use uuid::Uuid;

use super::{find_actor, token::workspace_admins};
use crate::{
    ActorReference, Answer, Context, LaneReference, PageRequest, ProjectReference, Sender,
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
    pub scope: ScopeReference,
}

/// How a request names the scope of a new grant.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "each name is the type of the scope")]
pub enum ScopeReference {
    Workspace,
    Lane(LaneReference),
    Project(ProjectReference),
}

impl FromFields for GiveGrant {
    type Call = protocol::GiveGrant;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let actor = fields.required("actor", ActorReference::of_actor);
        let level = fields.required_one_of("level");
        let scope = requested_scope(fields);

        Some(Self {
            actor: actor?,
            level: requested_level(level?),
            scope: scope?,
        })
    }
}

/// Reads the scope. The request must have exactly one, so that a forgotten lane
/// does not give access to everything.
fn requested_scope(fields: &mut Fields) -> Option<ScopeReference> {
    let lane = fields.optional("lane", LaneReference::of_lane);
    let project = fields.optional("project", ProjectReference::of_project);
    let whole_workspace = fields.choice("whole_workspace");

    let (field, problem) = match (lane?, project?, whole_workspace?) {
        (Some(lane), None, false) => return Some(ScopeReference::Lane(lane)),
        (None, Some(project), false) => return Some(ScopeReference::Project(project)),
        (None, None, true) => return Some(ScopeReference::Workspace),
        (None, None, false) => (
            "lane",
            "is missing. Give a lane, a project or whole_workspace",
        ),
        (Some(_), None, true) => ("lane", "cannot be together with whole_workspace"),
        (Some(_), Some(_), _) => ("lane", "cannot be together with project"),
        (None, Some(_), true) => ("project", "cannot be together with whole_workspace"),
    };

    fields.refuse(field, Problem::new(problem));

    None
}

/// Gives an actor a level in one scope. If it has the same grant, nothing
/// changes.
pub fn give_grant(
    context: Context<'_>,
    sender: &Sender,
    request: GiveGrant,
) -> Answer<protocol::Grant> {
    context.command(sender, request, |reader, caller, request| {
        let GiveGrant {
            actor,
            level,
            scope,
        } = request;
        // Before the access, as in each command that names an actor.
        let actor = find_actor(reader, &actor)?;
        let (scope, permit) = match &scope {
            ScopeReference::Lane(lane) => {
                let (lane, permit) = caller.lane_or_archived(reader, lane)?;

                (Scope::Lane(lane.id()), permit)
            }
            ScopeReference::Project(project) => {
                let (project, permit) = caller.project(reader, project)?;

                (Scope::Project(project.id()), permit)
            }
            ScopeReference::Workspace => {
                (Scope::Workspace, caller.check(reader, Scope::Workspace)?)
            }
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
        Some(Self {
            grant: fields.identifier("grant", GrantId::new)?,
        })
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
        let after: Option<Place> = page.after(&list)?;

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

/// The sort values of a grant: the actor, the scope and the identifier. The
/// workspace comes first, then the lanes, and then the projects.
type Place = (String, (u8, String), Uuid);

fn place(listed: &ListedGrant) -> Place {
    let ListedGrant {
        grant,
        actor,
        lane,
        project,
    } = listed;
    let scope = match grant.scope() {
        Scope::Workspace => (0, String::new()),
        Scope::Lane(_) => (1, lane.as_ref().map_or_default(ToString::to_string)),
        Scope::Project(_) => (2, project.as_ref().map_or_default(Name::without_case)),
    };

    (actor.to_string(), scope, grant.id().as_uuid())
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
    let ListedGrant {
        grant,
        actor,
        lane,
        project,
    } = listed;
    let missing = |object| {
        StoreError::Damaged(format!(
            "the {object} of the grant {} is missing",
            grant.id()
        ))
    };
    let scope = match grant.scope() {
        Scope::Workspace => GrantScope::Workspace,
        Scope::Lane(id) => GrantScope::Lane(LinkedLane {
            id: id.as_uuid(),
            key: lane.as_ref().ok_or_else(|| missing("lane"))?.to_string(),
        }),
        Scope::Project(id) => GrantScope::Project(LinkedProject {
            id: id.as_uuid(),
            name: project
                .as_ref()
                .ok_or_else(|| missing("project"))?
                .to_string(),
        }),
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

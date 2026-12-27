use serde_json::json;
use trasker_domain::{
    ActorId, GrantId, Name,
    access::{
        Actor, ActorKind, ActorState, DeactivateError, Grant, Handle, NewActor, Origin, Scope,
        Scopes,
    },
    events::ObjectType,
};
use trasker_protocol::{self as protocol, ExternalOrigin, NewActorKind, Page};

use super::token::workspace_admins;
use crate::{
    ActorReference, Answer, Context, OperationError, PageRequest, Reference, Sender,
    caller::Caller,
    fields::{Fields, FromFields, Mistakes, Problem},
    page::ListIdentity,
    reply::Reply,
    store::{Change, Reader, StoreError},
};

/// The checked form of [`protocol::CreateActor`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct CreateActor {
    pub handle: Handle,
    pub kind: ActorKind,
    pub display_name: Option<Name>,
    pub origin: Option<Origin>,
}

impl FromFields for CreateActor {
    type Call = protocol::CreateActor;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let handle = fields.required("handle", Handle::new);
        let kind = fields.required_one_of("kind");
        let display_name = fields.optional("display_name", Name::new);
        let origin = fields.one_of("origin");

        Some(Self {
            handle: handle?,
            kind: requested_kind(kind?),
            display_name: display_name?,
            origin: origin?.map(requested_origin),
        })
    }
}

/// Makes an actor, with the first grant of its kind.
pub fn create_actor(
    context: Context<'_>,
    sender: &Sender,
    request: CreateActor,
) -> Answer<protocol::Actor> {
    context.command(sender, request, |reader, caller, request| {
        let CreateActor {
            handle,
            kind,
            display_name,
            origin,
        } = request;

        let permit = caller.check(reader, Scope::Workspace)?;

        let handle_exists = reader.actor_by_handle(&handle)?.is_some();
        let id = ActorId::new(context.ids.next());
        let new = NewActor {
            id,
            display_name: display_name.unwrap_or_else(|| handle.to_name()),
            handle,
            kind,
            origin: caller.origin.of_new_object(origin),
        };
        let actor = Actor::create(new, handle_exists)?;

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Actor(actor));

        if let Some(level) = kind.first_level() {
            let grant = Grant::give(
                GrantId::new(context.ids.next()),
                id,
                level,
                Scope::Workspace,
            );

            changes.add(context.ids, Change::Grant(grant));
        }

        Ok((changes, id))
    })
}

/// The checked form of [`protocol::UpdateActor`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct UpdateActor {
    pub actor: ActorReference,
    pub display_name: Option<Name>,
}

impl FromFields for UpdateActor {
    type Call = protocol::UpdateActor;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        fields.refuse_removal("display_name");

        let actor = fields.required("actor", ActorReference::of_actor);
        let display_name = fields.optional("display_name", Name::new);

        Some(Self {
            actor: actor?,
            display_name: display_name?,
        })
    }
}

/// Changes the display name of an actor.
pub fn update_actor(
    context: Context<'_>,
    sender: &Sender,
    request: UpdateActor,
) -> Answer<protocol::Actor> {
    context.command(sender, request, |reader, caller, request| {
        let (actor, permit) = caller.named_actor(reader, &request.actor)?;
        let mut changes = permit.changes();

        changes.add(
            context.ids,
            Change::Actor(actor.update(request.display_name)),
        );

        Ok((changes, actor.id()))
    })
}

/// The checked form of [`protocol::DeactivateActor`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct DeactivateActor {
    pub actor: ActorReference,
}

impl FromFields for DeactivateActor {
    type Call = protocol::DeactivateActor;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            actor: fields.required("actor", ActorReference::of_actor)?,
        })
    }
}

/// Stops all tokens of an actor, from the next command, and releases its tasks.
pub fn deactivate_actor(
    context: Context<'_>,
    sender: &Sender,
    request: DeactivateActor,
) -> Answer<protocol::Actor> {
    context.command(sender, request, |reader, caller, request| {
        let (actor, permit) = caller.named_actor(reader, &request.actor)?;
        let deactivated = actor
            .deactivate(
                &reader.tasks_assigned_to(actor.id())?,
                &workspace_admins(reader)?,
                caller.now,
            )
            .map_err(|error| match error {
                DeactivateError::System => {
                    Mistakes::one("actor", Problem::new(error.to_string())).into()
                }
                DeactivateError::LastAdmin(error) => OperationError::from(error),
            })?;
        let mut changes = permit.changes();

        changes.add_deactivated(context.ids, deactivated);

        Ok((changes, actor.id()))
    })
}

/// The checked form of [`protocol::ReactivateActor`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ReactivateActor {
    pub actor: ActorReference,
}

impl FromFields for ReactivateActor {
    type Call = protocol::ReactivateActor;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            actor: fields.required("actor", ActorReference::of_actor)?,
        })
    }
}

/// Permits the tokens and the grants of an actor to operate again.
pub fn reactivate_actor(
    context: Context<'_>,
    sender: &Sender,
    request: ReactivateActor,
) -> Answer<protocol::Actor> {
    context.command(sender, request, |reader, caller, request| {
        let (actor, permit) = caller.named_actor(reader, &request.actor)?;
        let reactivated = actor.reactivate();
        let mut changes = permit.changes();

        changes.add(context.ids, Change::Actor(reactivated));

        Ok((changes, actor.id()))
    })
}

/// The checked form of [`protocol::ShowActor`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ShowActor {
    pub actor: ActorReference,
}

impl FromFields for ShowActor {
    type Call = protocol::ShowActor;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            actor: fields.required("actor", ActorReference::of_actor)?,
        })
    }
}

/// Reads one actor.
pub fn show_actor(
    context: Context<'_>,
    sender: &Sender,
    request: ShowActor,
) -> Answer<protocol::Actor> {
    context.query(sender, request, |reader, caller, request| {
        let actor = find_actor(reader, &request.actor)?;

        Ok(reply(caller, &actor))
    })
}

/// The checked form of [`protocol::ListActors`].
#[derive(Clone, Debug, Default)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ListActors {
    pub page: PageRequest,
}

impl FromFields for ListActors {
    type Call = protocol::ListActors;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            page: PageRequest::from_fields(fields)?,
        })
    }
}

/// Lists all actors, by handle.
pub fn list_actors(
    context: Context<'_>,
    sender: &Sender,
    request: ListActors,
) -> Answer<Page<protocol::Actor>> {
    context.query(sender, request, |reader, caller, ListActors { page }| {
        let list = ListIdentity::new(caller.operation, &json!({}));
        let after: Option<String> = page.after(&list)?;
        let actors = reader.actors(after.as_deref(), page.rows_to_load())?;
        let Page { items, next_cursor } =
            page.page(list, actors, |actor| actor.handle().to_string());

        Ok(Page {
            items: items.iter().map(|actor| reply(caller, actor)).collect(),
            next_cursor,
        })
    })
}

/// Each actor with a token can know the handles, so an unknown one shows
/// nothing hidden.
pub(crate) fn find_actor(
    reader: &dyn Reader,
    actor: &ActorReference,
) -> Result<Actor, OperationError> {
    let found = match actor {
        Reference::Id(id) => reader.actor(*id)?,
        Reference::Name(handle) => reader.actor_by_handle(handle)?,
    };

    found.ok_or_else(|| OperationError::NotFound {
        object: protocol::Actor::OBJECT,
        name: actor.to_string(),
    })
}

impl Reply for protocol::Actor {
    type Id = ActorId;

    const OBJECT: &'static str = "actor";

    fn read(reader: &dyn Reader, caller: &Caller, id: ActorId) -> Result<Option<Self>, StoreError> {
        let actor = reader.actor(id)?;

        Ok(actor.map(|actor| reply(caller, &actor)))
    }
}

/// Who can read the events of an actor can also read its other values. No lane
/// has an effect on this.
fn reply(caller: &Caller, actor: &Actor) -> protocol::Actor {
    let is_readable = caller
        .access
        .readable(ObjectType::Actor, caller.actor(), &Scopes::default())
        .has_actor(actor.id());

    protocol::Actor {
        id: actor.id().as_uuid(),
        handle: actor.handle().to_string(),
        display_name: actor.display_name().to_string(),
        kind: reply_kind(actor.kind()),
        origin: is_readable.then(|| reply_origin(actor.origin())),
        state: is_readable.then(|| reply_state(actor.state())),
    }
}

fn reply_kind(kind: ActorKind) -> protocol::ActorKind {
    match kind {
        ActorKind::Human => protocol::ActorKind::Human,
        ActorKind::Agent => protocol::ActorKind::Agent,
        ActorKind::System => protocol::ActorKind::System,
    }
}

fn requested_kind(kind: NewActorKind) -> ActorKind {
    match kind {
        NewActorKind::Human => ActorKind::Human,
        NewActorKind::Agent => ActorKind::Agent,
    }
}

fn reply_state(state: ActorState) -> protocol::ActorState {
    match state {
        ActorState::Active => protocol::ActorState::Active,
        ActorState::Deactivated => protocol::ActorState::Deactivated,
    }
}

pub(crate) fn reply_origin(origin: Origin) -> protocol::Origin {
    match origin {
        Origin::Internal => protocol::Origin::Internal,
        Origin::External => protocol::Origin::External,
    }
}

pub(crate) fn requested_origin(origin: ExternalOrigin) -> Origin {
    match origin {
        ExternalOrigin::External => Origin::External,
    }
}

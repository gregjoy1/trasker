use thiserror::Error;
use trasker_domain::{
    ActorId, GrantId, LabelId, TokenId, WorkspaceId,
    access::{
        Actor, ActorKind, AlreadyInitialized, Grant, Handle, HandleTaken, Level, NewActor,
        NewToken, Origin, Scope, SystemHasNoToken, Token, Workspace, WorkspaceName,
    },
    events::Cause,
    work::{Label, LabelNameTaken, NewLabel},
};
use trasker_protocol as protocol;

use super::{Secret, SecretError};
use crate::{
    Answer, Clock, Context, Identifiers, Sender,
    caller::Caller,
    fields::{Fields, FromFields},
    reply::Reply,
    store::{Change, Changes, Reader, Store, StoreError},
};

/// The secrets of the first two tokens. No one can read them again.
#[derive(Debug)]
pub struct Initialized {
    /// The secret of the token `human`, which is a workspace admin.
    pub human: Secret,
    /// The secret of the token `agent`, which has no grants.
    pub agent: Secret,
}

/// Makes the workspace of an empty store, with its first actors, tokens and
/// labels. The `system` actor causes the events, and they have no token.
///
/// # Errors
///
/// Refuses a store that has a workspace, and a handle that a different first
/// actor has.
pub fn initialize(
    store: &dyn Store,
    clock: &dyn Clock,
    ids: &dyn Identifiers,
    name: WorkspaceName,
    human_handle: Handle,
) -> Result<Initialized, InitializeError> {
    let writer = store.writer()?;
    let now = clock.now();
    let existing = writer.workspace()?;

    human_handle.check_for_first_human()?;

    let workspace = Workspace::initialize(WorkspaceId::new(ids.next()), name, existing.as_ref())?;

    let create_actor = |handle: Handle, kind| {
        let new = NewActor {
            id: ActorId::new(ids.next()),
            display_name: handle.to_name(),
            handle,
            kind,
            origin: Origin::Internal,
        };

        Actor::create(new, false)
    };
    let system = Actor::system(ActorId::new(ids.next()));
    let human = create_actor(human_handle, ActorKind::Human)?;
    let agent = create_actor(Handle::first_agent(), ActorKind::Agent)?;

    let grant = Grant::give(
        GrantId::new(ids.next()),
        human.object().id(),
        Level::Admin,
        Scope::Workspace,
    );

    let create_token = |actor: &Actor| {
        let new = NewToken {
            id: TokenId::new(ids.next()),
            name: None,
            kind: None,
            created_at: now,
            expires_at: None,
        };

        Token::create(new, actor)
    };
    let human_token = create_token(human.object())?;
    let agent_token = create_token(agent.object())?;
    let secrets = Initialized {
        human: Secret::generate()?,
        agent: Secret::generate()?,
    };

    let mut changes = Changes::new(Cause::system(system.object().id()), now);

    changes.add(ids, Change::Workspace(workspace));
    changes.add(ids, Change::Actor(system));
    changes.add(ids, Change::Actor(human));
    changes.add(ids, Change::Actor(agent));
    changes.add(ids, Change::Grant(grant));
    changes.add(ids, Change::NewToken(human_token, secrets.human.hash()));
    changes.add(ids, Change::NewToken(agent_token, secrets.agent.hash()));

    for (name, description) in Label::starters() {
        let new = NewLabel {
            id: LabelId::new(ids.next()),
            scope: Scope::Workspace,
            name,
            color: None,
            description: Some(description),
        };
        // The store is empty, and the starters have different names.
        let label = Label::create(new, &[])?;

        changes.add(ids, Change::Label(label));
    }

    writer.prepare(changes)?.commit()?;

    Ok(secrets)
}

/// The reason that a store did not get its workspace.
#[derive(Debug, Error)]
pub enum InitializeError {
    /// The store already has a workspace.
    #[error(transparent)]
    AlreadyInitialized(#[from] AlreadyInitialized),
    /// The human cannot have the handle.
    #[error(transparent)]
    HandleTaken(#[from] HandleTaken),
    /// One of the first two tokens belongs to the `system` actor.
    #[error(transparent)]
    SystemHasNoToken(#[from] SystemHasNoToken),
    /// Two of the first labels have the same name.
    #[error(transparent)]
    LabelNameTaken(#[from] LabelNameTaken),
    /// The computer cannot make a secret.
    #[error(transparent)]
    Secret(#[from] SecretError),
    /// The store failed.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// The checked form of [`protocol::ShowWorkspace`].
#[derive(Clone, Copy, Debug)]
pub struct ShowWorkspace;

impl FromFields for ShowWorkspace {
    type Call = protocol::ShowWorkspace;

    fn from_fields(_: &mut Fields) -> Option<Self> {
        Some(Self)
    }
}

/// Shows the workspace to each caller with a valid token.
pub fn show_workspace(
    context: Context<'_>,
    sender: &Sender,
    request: ShowWorkspace,
) -> Answer<protocol::Workspace> {
    context.query(sender, request, |reader, _, ShowWorkspace| {
        Ok(reply(&only_workspace(reader)?))
    })
}

/// The checked form of [`protocol::UpdateWorkspace`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct UpdateWorkspace {
    pub name: WorkspaceName,
}

impl FromFields for UpdateWorkspace {
    type Call = protocol::UpdateWorkspace;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            name: fields.required("name", WorkspaceName::new)?,
        })
    }
}

/// Changes the name of the workspace in its store.
pub fn update_workspace(
    context: Context<'_>,
    sender: &Sender,
    request: UpdateWorkspace,
) -> Answer<protocol::Workspace> {
    context.command(sender, request, |reader, caller, request| {
        let permit = caller.check(reader, Scope::Workspace)?;
        let workspace = only_workspace(reader)?;
        let mut changes = permit.changes();

        changes.add(
            context.ids,
            Change::Workspace(workspace.update(request.name)),
        );

        Ok((changes, workspace.id()))
    })
}

impl Reply for protocol::Workspace {
    type Id = WorkspaceId;

    const OBJECT: &'static str = "workspace";

    /// Each caller can read the name.
    fn read(reader: &dyn Reader, _: &Caller, id: WorkspaceId) -> Result<Option<Self>, StoreError> {
        let workspace = reader.workspace()?;

        Ok(workspace
            .filter(|workspace| workspace.id() == id)
            .as_ref()
            .map(reply))
    }
}

fn only_workspace(reader: &dyn Reader) -> Result<Workspace, StoreError> {
    reader
        .workspace()?
        .ok_or_else(|| StoreError::Damaged("the workspace is missing".to_owned()))
}

fn reply(workspace: &Workspace) -> protocol::Workspace {
    protocol::Workspace {
        id: workspace.id().as_uuid(),
        name: workspace.name().to_string(),
    }
}

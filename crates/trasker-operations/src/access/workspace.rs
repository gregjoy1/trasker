use thiserror::Error;
use trasker_domain::{
    ActorId, GrantId, LabelId, TokenId, WorkspaceId,
    access::{
        Actor, ActorKind, AlreadyInitialized, Grant, Handle, HandleTaken, Level, NewActor, Origin,
        Scope, Token, TokenKind, Workspace, WorkspaceName,
    },
    events::Cause,
    work::{Label, LabelNameTaken, NewLabel},
};

use super::{Secret, SecretError};
use crate::{
    Clock, Identifiers,
    store::{Change, Changes, Store, StoreError},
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

    let create_token = |actor: &Actor, kind: TokenKind| {
        Token::create(
            TokenId::new(ids.next()),
            kind.first_name(),
            actor.id(),
            kind,
            now,
        )
    };
    let human_token = create_token(human.object(), TokenKind::Human);
    let agent_token = create_token(agent.object(), TokenKind::Agent);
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
    changes.add(ids, Change::Token(human_token, secrets.human.hash()));
    changes.add(ids, Change::Token(agent_token, secrets.agent.hash()));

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

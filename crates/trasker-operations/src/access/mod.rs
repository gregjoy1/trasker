//! The commands and queries for the workspace, its actors and their access.

mod actor;
mod grant;
mod secret;
mod token;
mod workspace;

pub use actor::{
    CreateActor, DeactivateActor, ListActors, ReactivateActor, ShowActor, UpdateActor,
    create_actor, deactivate_actor, list_actors, reactivate_actor, show_actor, update_actor,
};
pub(crate) use actor::{find_actor, reply_origin, requested_origin};
pub use grant::{
    GiveGrant, ListGrants, RevokeGrant, ScopeReference, give_grant, list_grants, revoke_grant,
};
pub use secret::{Secret, SecretError, SecretHash};
pub use token::{CreateToken, ListTokens, RevokeToken, create_token, list_tokens, revoke_token};
pub use workspace::{
    InitializeError, Initialized, ShowWorkspace, UpdateWorkspace, initialize, show_workspace,
    update_workspace,
};

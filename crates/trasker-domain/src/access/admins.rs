use thiserror::Error;

use super::{Actor, Token};
use crate::Timestamp;

/// The object whose end can take the access of an admin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdminEnd {
    /// The grant that makes the actor an admin.
    Grant,
    /// The actor itself.
    Actor,
    /// A token of the actor.
    Token,
}

/// The tokens of all actors that have `admin` on the workspace, each with its
/// actor. It can also have the tokens that do not operate.
///
/// Without an active admin that has a usable token, no command could give anyone
/// this access again. So each command that can end a grant, an actor or a token
/// of an admin must ask here.
#[derive(Clone, Debug)]
pub struct WorkspaceAdmins(Vec<(Actor, Token)>);

impl WorkspaceAdmins {
    /// Takes the tokens from a store.
    #[must_use]
    pub fn new(tokens: Vec<(Actor, Token)>) -> Self {
        Self(tokens)
    }

    /// Checks that an admin can still use a token after a change. `ended` is the
    /// object that the change ends. `is_lost` says which tokens stop
    /// to operate, or are not those of an admin any more.
    pub(super) fn check_without(
        &self,
        now: Timestamp,
        ended: AdminEnd,
        is_lost: impl Fn(&Actor, &Token) -> bool,
    ) -> Result<(), LastAdmin> {
        let one_remains = self
            .0
            .iter()
            .any(|(actor, token)| token.check(actor, now).is_ok() && !is_lost(actor, token));

        if one_remains {
            Ok(())
        } else {
            Err(LastAdmin(ended))
        }
    }
}

/// The change would leave the workspace without an active admin that has a usable
/// token. It has the object that would end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("no active workspace admin would have a token that operates")]
pub struct LastAdmin(pub AdminEnd);

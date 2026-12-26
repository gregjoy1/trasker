use thiserror::Error;

use super::{Actor, ActorState};
use crate::{ActorId, Changed, Name, Timestamp, TokenId, events::EventData};

/// The label that shows who uses the actor. It gives no access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    /// A human uses the token.
    Human,
    /// An agent uses the token.
    Agent,
}

impl TokenKind {
    /// The name of the first token of this kind in a new workspace.
    #[must_use]
    pub fn first_name(self) -> Name {
        Name::fixed(match self {
            Self::Human => "human",
            Self::Agent => "agent",
        })
    }
}

/// The proof of which actor sends a command.
///
/// It holds neither the secret nor its hash, so an event cannot contain them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token(StoredToken);

/// The values of a token, for code that loads one.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Token` describe the values")]
pub struct StoredToken {
    pub id: TokenId,
    pub name: Name,
    pub actor: ActorId,
    pub kind: TokenKind,
    pub created_at: Timestamp,
    pub expires_at: Option<Timestamp>,
    pub revoked_at: Option<Timestamp>,
}

impl Token {
    /// Makes a token without a time limit.
    #[must_use]
    pub fn create(
        id: TokenId,
        name: Name,
        actor: ActorId,
        kind: TokenKind,
        created_at: Timestamp,
    ) -> Changed<Self> {
        let token = Self(StoredToken {
            id,
            name,
            actor,
            kind,
            created_at,
            expires_at: None,
            revoked_at: None,
        });

        Changed::new(token.clone(), EventData::TokenCreated(token))
    }

    /// Builds a token that a store already contains.
    #[must_use]
    pub fn from_stored(stored: StoredToken) -> Self {
        Self(stored)
    }

    /// Checks that the token operates at this time. `actor` is its actor.
    ///
    /// # Errors
    ///
    /// Refuses an expired or revoked token, and a deactivated actor. The error
    /// does not say which one, because the caller does the same for each.
    pub fn check(&self, actor: &Actor, now: Timestamp) -> Result<(), TokenInvalid> {
        let expired = self.0.expires_at.is_some_and(|end| end <= now);
        let usable = !expired && self.0.revoked_at.is_none();

        if usable && actor.id() == self.0.actor && actor.state() == ActorState::Active {
            Ok(())
        } else {
            Err(TokenInvalid)
        }
    }

    /// The permanent identifier, which is not secret.
    #[must_use]
    pub fn id(&self) -> TokenId {
        self.0.id
    }

    /// The name of the token.
    #[must_use]
    pub fn name(&self) -> &Name {
        &self.0.name
    }

    /// The actor that the token proves.
    #[must_use]
    pub fn actor(&self) -> ActorId {
        self.0.actor
    }

    /// Who uses the token.
    #[must_use]
    pub fn kind(&self) -> TokenKind {
        self.0.kind
    }

    /// When an admin made the token.
    #[must_use]
    pub fn created_at(&self) -> Timestamp {
        self.0.created_at
    }

    /// When the token stops, if it has a limit.
    #[must_use]
    pub fn expires_at(&self) -> Option<Timestamp> {
        self.0.expires_at
    }

    /// When an admin stopped the token.
    #[must_use]
    pub fn revoked_at(&self) -> Option<Timestamp> {
        self.0.revoked_at
    }
}

/// The token does not prove an actor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("the token is unknown, expired or revoked, or its actor is deactivated")]
pub struct TokenInvalid;

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::access::{ActorKind, Handle, Origin, StoredActor};

    const START: Timestamp = Timestamp::from_unix_millis(1_000);
    const NOW: Timestamp = Timestamp::from_unix_millis(2_000);
    const LATER: Timestamp = Timestamp::from_unix_millis(2_001);

    fn actor(id: u128, state: ActorState) -> Actor {
        let handle = Handle::first_agent();

        Actor::from_stored(StoredActor {
            id: ActorId::new(Uuid::from_u128(id)),
            display_name: handle.to_name(),
            handle,
            kind: ActorKind::Agent,
            origin: Origin::Internal,
            state,
        })
    }

    fn token(expires_at: Option<Timestamp>, revoked_at: Option<Timestamp>) -> Token {
        Token::from_stored(StoredToken {
            id: TokenId::new(Uuid::from_u128(1)),
            name: TokenKind::Agent.first_name(),
            actor: ActorId::new(Uuid::from_u128(7)),
            kind: TokenKind::Agent,
            created_at: START,
            expires_at,
            revoked_at,
        })
    }

    #[test]
    fn a_token_operates_until_it_expires_or_someone_stops_it() {
        for (expires_at, revoked_at, operates) in [
            (None, None, true),
            (Some(LATER), None, true),
            (Some(NOW), None, false),
            (None, Some(START), false),
        ] {
            let checked = token(expires_at, revoked_at).check(&actor(7, ActorState::Active), NOW);

            assert_eq!(checked.is_ok(), operates, "{expires_at:?} {revoked_at:?}");
        }
    }

    #[test]
    fn a_token_operates_only_for_its_own_active_actor() {
        let token = token(None, None);

        assert!(token.check(&actor(7, ActorState::Active), NOW).is_ok());
        assert!(token.check(&actor(8, ActorState::Active), NOW).is_err());
        assert!(
            token
                .check(&actor(7, ActorState::Deactivated), NOW)
                .is_err()
        );
    }
}

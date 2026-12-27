use thiserror::Error;

use super::{Actor, ActorKind, ActorState};
use crate::{
    ActorId, Changed, Name, Timestamp, TokenId,
    events::{EventData, TokenRevoked},
};

/// The label that shows who uses the actor. It gives no access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    /// A human uses the token.
    Human,
    /// An agent uses the token.
    Agent,
}

impl TokenKind {
    /// The usual kind of the tokens of an actor. The `system` actor has none.
    fn usual_for(actor: ActorKind) -> Option<Self> {
        match actor {
            ActorKind::Human => Some(Self::Human),
            ActorKind::Agent => Some(Self::Agent),
            ActorKind::System => None,
        }
    }

    /// The name of a token of this kind, if the caller gives none.
    fn usual_name(self) -> Name {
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

/// The values that a caller gives to a new token.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Token` describe the values")]
pub struct NewToken {
    pub id: TokenId,
    /// Without it, the name is that of the kind.
    pub name: Option<Name>,
    /// Without it, the kind is that of the actor.
    pub kind: Option<TokenKind>,
    pub created_at: Timestamp,
    pub expires_at: Option<Timestamp>,
}

impl Token {
    /// Makes a token for an actor.
    ///
    /// # Errors
    ///
    /// Refuses the `system` actor, which is the tracker itself.
    pub fn create(new: NewToken, actor: &Actor) -> Result<Changed<Self>, SystemHasNoToken> {
        let usual_kind = TokenKind::usual_for(actor.kind()).ok_or(SystemHasNoToken)?;
        let NewToken {
            id,
            name,
            kind,
            created_at,
            expires_at,
        } = new;
        let kind = kind.unwrap_or(usual_kind);
        let token = Self(StoredToken {
            id,
            name: name.unwrap_or_else(|| kind.usual_name()),
            actor: actor.id(),
            kind,
            created_at,
            expires_at,
            revoked_at: None,
        });

        Ok(Changed::new(token.clone(), EventData::TokenCreated(token)))
    }

    /// Stops the token. A token that someone stopped before stays as it is.
    ///
    /// # Errors
    ///
    /// Refuses to stop the last token that a workspace admin can use.
    pub fn revoke(
        &self,
        admins: &AdminTokens,
        now: Timestamp,
    ) -> Result<Changed<Self>, LastAdminToken> {
        if self.revoked_at().is_some() {
            return Ok(Changed::existing(self.clone(), []));
        }

        admins.check_without(now, |_, token| token.id() == self.id())?;

        let event = EventData::TokenRevoked(TokenRevoked {
            token: self.id(),
            revoked_at: now,
        });
        let revoked = Self(StoredToken {
            revoked_at: Some(now),
            ..self.0.clone()
        });

        Ok(Changed::existing(revoked, [event]))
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

/// The tokens of all workspace admins, each with its actor. It can also have the
/// tokens that do not operate.
///
/// Without a usable one, no command could give anyone the access of an admin
/// again.
#[derive(Clone, Debug)]
pub struct AdminTokens(Vec<(Actor, Token)>);

impl AdminTokens {
    /// Takes the tokens from a store.
    #[must_use]
    pub fn new(tokens: Vec<(Actor, Token)>) -> Self {
        Self(tokens)
    }

    /// Checks that an admin can still use a token after a change. `is_lost` says
    /// which tokens stop to operate, or are not those of an admin any more.
    ///
    /// # Errors
    ///
    /// Fails if no usable token remains.
    pub fn check_without(
        &self,
        now: Timestamp,
        is_lost: impl Fn(&Actor, &Token) -> bool,
    ) -> Result<(), LastAdminToken> {
        let one_remains = self
            .0
            .iter()
            .any(|(actor, token)| token.check(actor, now).is_ok() && !is_lost(actor, token));

        if one_remains {
            Ok(())
        } else {
            Err(LastAdminToken)
        }
    }
}

/// No workspace admin could use a token after the change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("no workspace admin would have a token that operates")]
pub struct LastAdminToken;

/// The `system` actor is the tracker itself, so no one can act as it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("the system actor cannot have a token")]
pub struct SystemHasNoToken;

/// The token does not prove an actor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("the token is unknown, expired or revoked, or its actor is deactivated")]
pub struct TokenInvalid;

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::access::{Handle, Origin, StoredActor};

    const START: Timestamp = Timestamp::from_unix_millis(1_000);
    const NOW: Timestamp = Timestamp::from_unix_millis(2_000);
    const LATER: Timestamp = Timestamp::from_unix_millis(2_001);

    fn actor(id: u128, state: ActorState) -> Actor {
        actor_of_kind(id, state, ActorKind::Agent)
    }

    fn actor_of_kind(id: u128, state: ActorState, kind: ActorKind) -> Actor {
        let handle = Handle::first_agent();

        Actor::from_stored(StoredActor {
            id: ActorId::new(Uuid::from_u128(id)),
            display_name: handle.to_name(),
            handle,
            kind,
            origin: Origin::Internal,
            state,
        })
    }

    fn token(expires_at: Option<Timestamp>, revoked_at: Option<Timestamp>) -> Token {
        Token::from_stored(StoredToken {
            id: TokenId::new(Uuid::from_u128(1)),
            name: TokenKind::Agent.usual_name(),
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

    fn new_token(name: Option<&str>, kind: Option<TokenKind>) -> NewToken {
        NewToken {
            id: TokenId::new(Uuid::from_u128(1)),
            name: name.map(|name| Name::new(name).unwrap()),
            kind,
            created_at: START,
            expires_at: Some(LATER),
        }
    }

    #[test]
    fn a_new_token_has_the_kind_of_its_actor_unless_the_admin_selects_one() {
        use TokenKind::{Agent, Human};

        for (actor, name, selected, kind, expected_name) in [
            (ActorKind::Human, None, None, Human, "human"),
            (ActorKind::Agent, None, None, Agent, "agent"),
            (ActorKind::Human, None, Some(Agent), Agent, "agent"),
            (ActorKind::Agent, None, Some(Human), Human, "human"),
            (ActorKind::Agent, Some("mail"), None, Agent, "mail"),
        ] {
            let actor = actor_of_kind(7, ActorState::Active, actor);
            let created = Token::create(new_token(name, selected), &actor).unwrap();
            let token = created.object();

            assert!(created.is_new());
            assert_eq!((token.kind(), token.name().as_str()), (kind, expected_name));
            assert_eq!(token.actor(), actor.id());
            assert_eq!(token.expires_at(), Some(LATER));
            assert_eq!(token.revoked_at(), None);
        }
    }

    #[test]
    fn the_system_actor_gets_no_token() {
        let system = actor_of_kind(7, ActorState::Active, ActorKind::System);

        for kind in [None, Some(TokenKind::Human)] {
            assert_eq!(
                Token::create(new_token(None, kind), &system),
                Err(SystemHasNoToken)
            );
        }
    }

    #[test]
    fn a_second_revoke_keeps_the_time_of_the_first_one() {
        let admins = AdminTokens::new(vec![(
            actor(7, ActorState::Active),
            Token::from_stored(StoredToken {
                id: TokenId::new(Uuid::from_u128(2)),
                ..token(None, None).0
            }),
        )]);
        let revoked = token(None, None).revoke(&admins, NOW).unwrap();

        assert_eq!(revoked.object().revoked_at(), Some(NOW));
        assert_eq!(
            revoked.events(),
            [EventData::TokenRevoked(TokenRevoked {
                token: revoked.object().id(),
                revoked_at: NOW,
            })]
        );

        let again = revoked.object().revoke(&admins, LATER).unwrap();

        assert_eq!(again.object(), revoked.object());
        assert_eq!(again.events(), []);
    }

    #[test]
    fn the_last_usable_token_of_the_admins_stays() {
        let with_id = |id, expires_at, revoked_at| {
            Token::from_stored(StoredToken {
                id: TokenId::new(Uuid::from_u128(id)),
                ..token(expires_at, revoked_at).0
            })
        };
        let active = || actor(7, ActorState::Active);

        for (other, permitted) in [
            (None, false),
            (Some((active(), with_id(2, None, None))), true),
            (Some((active(), with_id(2, Some(LATER), None))), true),
            (Some((active(), with_id(2, Some(NOW), None))), false),
            (Some((active(), with_id(2, None, Some(START)))), false),
            (
                Some((actor(7, ActorState::Deactivated), with_id(2, None, None))),
                false,
            ),
        ] {
            let last = with_id(1, None, None);
            let tokens = [(active(), last.clone())].into_iter().chain(other);
            let admins = AdminTokens::new(tokens.collect());

            assert_eq!(last.revoke(&admins, NOW).is_ok(), permitted, "{admins:?}");
        }
    }
}

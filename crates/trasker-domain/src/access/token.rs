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

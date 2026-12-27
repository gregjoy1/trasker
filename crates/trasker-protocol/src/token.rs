use std::fmt;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Call, LinkedActor, Operation, Page, PageRequest, choice::choices};

/// Makes a token for an actor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CreateToken {
    /// The handle or the identifier of the actor that the token proves.
    pub actor: String,
    /// Tells the tokens of an actor apart. Without it, the name of the kind.
    pub name: Option<String>,
    /// Who uses the token. Without it, the kind of the actor.
    pub kind: Option<TokenKind>,
    /// When the token stops to operate, as a time with an offset. Without it,
    /// only a revoke stops the token.
    pub expires_at: Option<String>,
}

impl Call for CreateToken {
    const OPERATION: Operation = Operation::TokenCreate;

    type Response = CreatedToken;
}

/// Lists the tokens of the caller, or all tokens for a workspace admin. The
/// oldest one is first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListTokens {
    /// Selects the page.
    #[serde(flatten)]
    pub page: PageRequest,
}

impl Call for ListTokens {
    const OPERATION: Operation = Operation::TokenList;

    type Response = Page<Token>;
}

/// Stops a token. No one can start it again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RevokeToken {
    /// The identifier. It is a part of the path. Many tokens can have the same
    /// name, so a name is not sufficient.
    pub token: String,
}

impl Call for RevokeToken {
    const OPERATION: Operation = Operation::TokenRevoke;

    type Response = Token;
}

/// The proof of which actor sends a command, without its secret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Token {
    /// The permanent identifier, which is not secret.
    pub id: Uuid,
    /// The name. It is not unique.
    pub name: String,
    /// The actor that the token proves.
    pub actor: LinkedActor,
    /// Who uses the token.
    pub kind: TokenKind,
    /// When an admin made the token.
    pub created_at: String,
    /// When the token stops, if it has a limit.
    pub expires_at: Option<String>,
    /// When an admin stopped the token.
    pub revoked_at: Option<String>,
    /// Says that the token operates now: it is not expired or revoked, and its
    /// actor is active.
    pub is_usable: bool,
}

/// A new token with its secret. Only the reply to `token create` has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatedToken {
    /// The token.
    #[serde(flatten)]
    pub token: Token,
    /// The tracker keeps only its hash, so no one can read it again.
    pub secret: NewSecret,
}

/// The secret of a new token. Its `Debug` form does not show it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NewSecret(String);

impl NewSecret {
    /// Takes the text of a secret.
    #[must_use]
    pub fn new(secret: impl Into<String>) -> Self {
        Self(secret.into())
    }

    /// The secret itself. Do not put it in a log or an error.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for NewSecret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("NewSecret(..)")
    }
}

choices! {
    /// Who uses a token. It gives no access.
    TokenKind {
        /// A human.
        Human = "human",
        /// An agent.
        Agent = "agent",
    }
}

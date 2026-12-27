//! The workspace, its actors, and what they can do.

mod actor;
mod admins;
mod grant;
mod grants;
mod handle;
mod readable;
mod token;
mod workspace;

pub use actor::{
    Actor, ActorKind, ActorState, DeactivateError, Deactivated, NewActor, Origin, StoredActor,
};
pub use admins::{AdminEnd, LastAdmin, WorkspaceAdmins};
pub use grant::{Grant, GrantToSystem, Level, Scope, StoredGrant};
pub use grants::{Access, Guarded, LaneSight};
pub use handle::{Handle, HandleTaken};
pub use readable::{Readable, Scopes};
pub use token::{NewToken, StoredToken, SystemHasNoToken, Token, TokenInvalid, TokenKind};
pub use workspace::{AlreadyInitialized, Workspace, WorkspaceName};

use thiserror::Error;

/// The limit of a handle and of the name of a workspace.
const MAX_CHARACTERS: usize = 32;

/// The rule that a handle or the name of a workspace breaks.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum FormatError {
    /// The text is empty or above its limit.
    #[error("must have 1 to {MAX_CHARACTERS} characters, and it has {actual}")]
    Length {
        /// The number of characters in the text.
        actual: usize,
    },
    /// The text does not start with a lowercase letter.
    #[error("must start with a lowercase letter")]
    Start,
    /// The text has a character that is not permitted.
    #[error("must contain only lowercase letters, digits and single hyphens")]
    Characters,
    /// A handle ends with a hyphen.
    #[error("must not end with a hyphen")]
    End,
}

impl FormatError {
    /// The limit and the actual number of characters, if the text is too long.
    #[must_use]
    pub fn excess(&self) -> Option<(usize, usize)> {
        match self {
            Self::Length { actual } if *actual > MAX_CHARACTERS => Some((MAX_CHARACTERS, *actual)),
            Self::Length { .. } | Self::Start | Self::Characters | Self::End => None,
        }
    }
}

/// Checks the rules that a handle and the name of a workspace share.
fn check_format(text: &str) -> Result<(), FormatError> {
    let actual = text.chars().count();

    if !(1..=MAX_CHARACTERS).contains(&actual) {
        return Err(FormatError::Length { actual });
    }

    if !text.starts_with(|first: char| first.is_ascii_lowercase()) {
        return Err(FormatError::Start);
    }

    let permitted = |character: char| {
        character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
    };

    if !text.chars().all(permitted) || text.contains("--") {
        return Err(FormatError::Characters);
    }

    Ok(())
}

use thiserror::Error;
use uuid::Uuid;

use crate::{ActorId, Name, Timestamp};

/// The time for which the tracker remembers a `request_id`: 7 days.
const MEMORY_MILLIS: i64 = 7 * 24 * 60 * 60 * 1_000;

/// A hash of an operation and all its values. The caller of the domain
/// calculates it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentHash([u8; 32]);

impl ContentHash {
    /// Gives the bytes of a hash their type.
    #[must_use]
    pub const fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The bytes of the hash.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// The `request_id` that came with a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentRequest {
    /// The name that the caller gave to the command. It is unique for each
    /// actor.
    pub id: Name,
    /// What the command must do.
    pub content: ContentHash,
}

/// A command that the tracker did, so that a repeat changes nothing (R8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedRequest {
    /// The actor that sent the command.
    pub actor: ActorId,
    /// What the actor sent.
    pub sent: SentRequest,
    /// The identifier of the object that the command made or changed.
    pub result: Uuid,
    /// The time of the command.
    pub saved_at: Timestamp,
}

impl SavedRequest {
    /// The result, if a new command repeats this one. It is `None` if the
    /// tracker must forget this command, and then the new one is not a repeat.
    ///
    /// # Errors
    ///
    /// Refuses a command with different content.
    pub fn result_for(
        &self,
        content: &ContentHash,
        now: Timestamp,
    ) -> Result<Option<Uuid>, RequestIdReused> {
        if self.saved_at <= Self::forget_until(now) {
            return Ok(None);
        }

        if self.sent.content != *content {
            return Err(RequestIdReused(self.sent.id.clone()));
        }

        Ok(Some(self.result))
    }

    /// The tracker forgets each command of this time or before it.
    #[must_use]
    pub const fn forget_until(now: Timestamp) -> Timestamp {
        Timestamp::from_unix_millis(now.unix_millis().saturating_sub(MEMORY_MILLIS))
    }
}

/// The actor used the `request_id` for a command with different content.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("the request_id {0} belongs to a different command")]
pub struct RequestIdReused(pub Name);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_remembered_for_7_days() {
        let content = ContentHash::new([1; 32]);
        let other = ContentHash::new([2; 32]);
        let id = Name::new("first").unwrap();
        let result = Uuid::from_u128(5);
        let saved = SavedRequest {
            actor: ActorId::new(Uuid::from_u128(1)),
            sent: SentRequest {
                id: id.clone(),
                content,
            },
            result,
            saved_at: Timestamp::from_unix_millis(1_000),
        };
        let last = Timestamp::from_unix_millis(1_000 + 604_800_000 - 1);
        let after = Timestamp::from_unix_millis(1_000 + 604_800_000);

        assert_eq!(saved.result_for(&content, last), Ok(Some(result)));
        assert_eq!(saved.result_for(&other, last), Err(RequestIdReused(id)));
        assert_eq!(saved.result_for(&content, after), Ok(None));
        assert_eq!(saved.result_for(&other, after), Ok(None));
    }
}

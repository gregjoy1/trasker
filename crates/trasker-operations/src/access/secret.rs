use std::fmt;

use sha2::{Digest, Sha256};
use thiserror::Error;

const RANDOM_BYTES: usize = 32;
const HEX_DIGITS: [u8; 16] = *b"0123456789abcdef";

/// The secret of a token. The tracker shows it one time and stores its hash.
pub struct Secret(String);

impl Secret {
    /// Makes a new secret from the random source of the computer.
    ///
    /// # Errors
    ///
    /// Fails if the random source does not operate.
    pub fn generate() -> Result<Self, SecretError> {
        let mut bytes = [0; RANDOM_BYTES];

        getrandom::fill(&mut bytes)?;

        // The prefix lets a person or a scanner recognize a secret that leaked.
        let mut secret = "trasker_".to_owned();

        for byte in bytes {
            secret.push(HEX_DIGITS[usize::from(byte >> 4)].into());
            secret.push(HEX_DIGITS[usize::from(byte & 0xf)].into());
        }

        Ok(Self(secret))
    }

    /// The hash that the store keeps. A secret is long and random, so a fast
    /// hash without a salt is sufficient.
    #[must_use]
    pub fn hash(&self) -> SecretHash {
        SecretHash::of(&self.0)
    }

    /// The secret itself. Do not print it or put it in an error.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret(..)")
    }
}

/// The hash of a secret. The store finds a token with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SecretHash([u8; 32]);

impl SecretHash {
    /// Calculates the hash of a secret that a caller sent.
    #[must_use]
    pub fn of(secret: &str) -> Self {
        Self(Sha256::digest(secret.as_bytes()).into())
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// The random source of the computer does not operate.
#[derive(Clone, Copy, Debug, Error)]
#[error("the random source of the computer does not operate")]
pub struct SecretError(#[from] getrandom::Error);

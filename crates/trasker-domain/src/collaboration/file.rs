use std::fmt;

use thiserror::Error;

use crate::{ShortText, Timestamp};

/// How long an upload waits for its command: one day.
const UPLOAD_LIFETIME_MILLIS: i64 = 24 * 60 * 60 * 1_000;

/// The name that a file had. It can come from outside, so never use it as a path
/// without a check.
pub type FileName = ShortText<255>;

/// The type of the contents, such as `image/png`. No one checks it.
pub type MediaType = ShortText<255>;

/// The attributes of a file that an artifact uses. The artifact store holds its
/// contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtifactFile {
    /// The name that it had.
    pub name: FileName,
    /// The type of the contents.
    pub media_type: MediaType,
    /// The number of bytes.
    pub size: u64,
    /// The hash of the contents.
    pub hash: FileHash,
}

/// The SHA-256 hash of the contents of a file. Files with the same hash are the
/// same file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileHash([u8; 32]);

impl FileHash {
    /// Gives the bytes of a hash their type.
    #[must_use]
    pub const fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Reads the only text form of a hash: 64 hexadecimal digits in lowercase.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let digits: Vec<u8> = text
            .bytes()
            .map(|byte| match byte {
                b'0'..=b'9' => Some(byte - b'0'),
                b'a'..=b'f' => Some(byte - b'a' + 10),
                _ => None,
            })
            .collect::<Option<_>>()?;
        let digits: [u8; 64] = digits.try_into().ok()?;
        let mut bytes = [0; 32];

        for (byte, [high, low]) in bytes.iter_mut().zip(digits.as_chunks().0) {
            *byte = high << 4 | low;
        }

        Some(Self(bytes))
    }
}

impl fmt::Display for FileHash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .iter()
            .try_for_each(|byte| write!(formatter, "{byte:02x}"))
    }
}

/// The maximum number of bytes in a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileLimit(u64);

impl FileLimit {
    /// The limit of the tracker: 100 MB.
    pub const USUAL: Self = Self(100 * 1_024 * 1_024);

    /// A different limit, for a test that must not send 100 MB.
    #[must_use]
    pub const fn new(bytes: u64) -> Self {
        Self(bytes)
    }

    /// Checks the size of a file.
    ///
    /// # Errors
    ///
    /// Refuses a size above the limit.
    pub fn check(self, size: u64) -> Result<(), FileTooLarge> {
        if size > self.0 {
            return Err(FileTooLarge { limit: self.0 });
        }

        Ok(())
    }
}

/// If the tracker can remove a finished upload that no command used.
#[must_use]
pub const fn is_upload_expired(finished_at: Timestamp, now: Timestamp) -> bool {
    now.unix_millis().saturating_sub(finished_at.unix_millis()) >= UPLOAD_LIFETIME_MILLIS
}

/// The file is above its limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("the file is above the limit of {limit} bytes")]
pub struct FileTooLarge {
    /// The maximum number of bytes.
    pub limit: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_has_one_text_form() {
        let text = "00ff10".to_owned() + &"ab".repeat(29);
        let hash = FileHash::parse(&text).unwrap();

        assert_eq!(hash.to_string(), text);

        for wrong in [
            String::new(),
            text.to_uppercase(),
            text[1..].to_owned(),
            format!("{text}0"),
            format!("/{}", &text[1..]),
        ] {
            assert_eq!(FileHash::parse(&wrong), None, "{wrong}");
        }
    }

    #[test]
    fn an_upload_expires_after_one_day() {
        let finished_at = Timestamp::from_unix_millis(1_000_000);

        for (now, is_expired) in [
            // A clock that went back.
            (0, false),
            (1_000_000, false),
            (87_399_999, false),
            (87_400_000, true),
        ] {
            assert_eq!(
                is_upload_expired(finished_at, Timestamp::from_unix_millis(now)),
                is_expired,
                "{now}"
            );
        }
    }

    #[test]
    fn a_file_can_have_exactly_the_limit() {
        assert_eq!(FileLimit::USUAL.check(104_857_600), Ok(()));
        assert_eq!(
            FileLimit::USUAL.check(104_857_601),
            Err(FileTooLarge { limit: 104_857_600 })
        );
    }
}

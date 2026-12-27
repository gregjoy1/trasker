use std::fmt;

use thiserror::Error;

/// The name of an object, such as a label or a token.
pub type Name = ShortText<100>;

/// The short description of a lane, a status or a label.
pub type Summary = ShortText<1_000>;

/// One line of text with a maximum number of Unicode characters. It is never
/// empty: use an `Option` for a text that is not required.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShortText<const MAX: usize>(String);

impl<const MAX: usize> ShortText<MAX> {
    /// Accepts a text that obeys the rules. It never cuts or repairs one.
    ///
    /// # Errors
    ///
    /// Gives the first rule that the text breaks.
    pub fn new(text: impl Into<String>) -> Result<Self, TextError> {
        let text = text.into();
        let actual = text.chars().count();

        if text.is_empty() {
            return Err(TextError::Empty);
        }

        if actual > MAX {
            return Err(TextError::TooLong { limit: MAX, actual });
        }

        if text.chars().any(breaks_line) {
            return Err(TextError::ControlCharacter);
        }

        if text.trim() != text {
            return Err(TextError::OuterSpace);
        }

        Ok(Self(text))
    }

    /// A text of the domain itself. A test checks each one.
    pub(crate) fn fixed(text: &str) -> Self {
        Self(text.to_owned())
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Says if two names are the same name. The tracker ignores the case.
    #[must_use]
    pub fn is_same_name(&self, other: &Self) -> bool {
        self.without_case() == other.without_case()
    }

    /// The form that is equal for each spelling of the same name. Lists of names
    /// also use it for their order.
    #[must_use]
    pub fn without_case(&self) -> String {
        self.0.to_lowercase()
    }
}

impl<const MAX: usize> fmt::Display for ShortText<MAX> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// A text of many lines, such as a description, with a maximum number of bytes
/// of UTF-8. It is never empty: use an `Option` for a text that is not required.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LongText(String);

impl LongText {
    /// The maximum number of bytes.
    pub const MAX_BYTES: usize = 64 * 1_024;

    /// Accepts a text that obeys the rules, and keeps it exactly as it is.
    ///
    /// # Errors
    ///
    /// Gives the first rule that the text breaks.
    pub fn new(text: impl Into<String>) -> Result<Self, TextError> {
        let text = text.into();

        if text.is_empty() {
            return Err(TextError::Empty);
        }

        if text.len() > Self::MAX_BYTES {
            return Err(TextError::TooManyBytes {
                limit: Self::MAX_BYTES,
                actual: text.len(),
            });
        }

        if text.contains('\0') {
            return Err(TextError::Nul);
        }

        Ok(Self(text))
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for LongText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// The words that a caller looks for. It accepts spaces and line ends in each
/// place, because no object stores the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchText(String);

impl SearchText {
    /// The maximum number of characters.
    pub const MAX: usize = 1_000;

    /// Accepts a text that obeys the rules.
    ///
    /// # Errors
    ///
    /// Gives the first rule that the text breaks.
    pub fn new(text: impl Into<String>) -> Result<Self, TextError> {
        let text = text.into();
        let actual = text.chars().count();

        if text.is_empty() {
            return Err(TextError::Empty);
        }

        if actual > Self::MAX {
            return Err(TextError::TooLong {
                limit: Self::MAX,
                actual,
            });
        }

        if text.contains('\0') {
            return Err(TextError::Nul);
        }

        Ok(Self(text))
    }

    /// The parts between the spaces. An object matches if it has all of them.
    pub fn words(&self) -> impl Iterator<Item = &str> {
        self.0.split_whitespace()
    }
}

/// U+2028 and U+2029 are not control characters, but they start a new line.
fn breaks_line(character: char) -> bool {
    character.is_control() || matches!(character, '\u{2028}' | '\u{2029}')
}

/// The rule that a text breaks. The caller adds the name of the field.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum TextError {
    /// A required text has no characters.
    #[error("must not be empty")]
    Empty,
    /// The text is above its limit.
    #[error("has {actual} characters, and the maximum is {limit}")]
    TooLong {
        /// The maximum number of characters.
        limit: usize,
        /// The number of characters in the text.
        actual: usize,
    },
    /// A long text is above its limit.
    #[error("has {actual} bytes, and the maximum is {limit}")]
    TooManyBytes {
        /// The maximum number of bytes.
        limit: usize,
        /// The number of bytes in the text.
        actual: usize,
    },
    /// A long text has the NUL character.
    #[error("must not contain the NUL character")]
    Nul,
    /// The text has a control character, or more than one line.
    #[error("must be one line without control characters")]
    ControlCharacter,
    /// The text starts or ends with a space.
    #[error("must not start or end with a space")]
    OuterSpace,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_counts_characters_and_not_bytes() {
        assert!(ShortText::<3>::new("äöü").is_ok());
        assert_eq!(
            ShortText::<3>::new("äöüß"),
            Err(TextError::TooLong {
                limit: 3,
                actual: 4
            })
        );
    }

    #[test]
    fn a_short_text_is_one_clean_line() {
        for (text, error) in [
            ("", TextError::Empty),
            ("a\nb", TextError::ControlCharacter),
            ("a\0b", TextError::ControlCharacter),
            ("a\u{1b}[31mb", TextError::ControlCharacter),
            ("a\u{2028}b", TextError::ControlCharacter),
            (" a", TextError::OuterSpace),
            ("a ", TextError::OuterSpace),
        ] {
            assert_eq!(Name::new(text), Err(error), "{text:?}");
        }
    }

    #[test]
    fn the_limit_of_a_long_text_counts_bytes() {
        let longest = "ä".repeat(32 * 1_024);

        assert_eq!(LongText::new(&longest).unwrap().as_str(), longest);
        assert_eq!(
            LongText::new(longest + "a"),
            Err(TextError::TooManyBytes {
                limit: 65_536,
                actual: 65_537
            })
        );
    }

    #[test]
    fn a_search_text_has_words_between_any_spaces() {
        let text = SearchText::new(" \"fix\"\n login\t").unwrap();

        assert_eq!(text.words().collect::<Vec<_>>(), ["\"fix\"", "login"]);
        assert_eq!(SearchText::new(" ").unwrap().words().count(), 0);
        assert_eq!(SearchText::new(""), Err(TextError::Empty));
        assert_eq!(SearchText::new("a\0b"), Err(TextError::Nul));
        assert!(SearchText::new("ä".repeat(1_000)).is_ok());
        assert_eq!(
            SearchText::new("ä".repeat(1_001)),
            Err(TextError::TooLong {
                limit: 1_000,
                actual: 1_001
            })
        );
    }

    #[test]
    fn a_long_text_stays_exactly_as_it_is() {
        for text in ["  a\r\n\n\tb \u{1b}[31m\n", "\n", " "] {
            assert_eq!(LongText::new(text).unwrap().as_str(), text);
        }

        assert_eq!(LongText::new(""), Err(TextError::Empty));
        assert_eq!(LongText::new("a\0b"), Err(TextError::Nul));
    }
}

use std::fmt;

use thiserror::Error;

use super::{FormatError, MAX_CHARACTERS, check_format};
use crate::Name;

const SYSTEM: &str = "system";
const FIRST_AGENT: &str = "agent";

/// The permanent, unique short name of an actor, such as `greg`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Handle(String);

impl Handle {
    /// Accepts a handle in the correct format.
    ///
    /// # Errors
    ///
    /// Gives the first rule that the text breaks.
    pub fn new(text: impl Into<String>) -> Result<Self, FormatError> {
        let text = text.into();

        check_format(&text)?;

        if text.ends_with('-') {
            return Err(FormatError::End);
        }

        Ok(Self(text))
    }

    /// Makes a handle from a different name, such as the user name on the
    /// computer. Thus `Greg.Joy` becomes `greg-joy`.
    pub fn suggest(name: &str) -> Option<Self> {
        let words: Vec<String> = name
            .split(|character: char| !character.is_ascii_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_ascii_lowercase)
            .collect();
        let joined = words.join("-");
        let from_letter =
            joined.trim_start_matches(|character: char| !character.is_ascii_lowercase());
        let short: String = from_letter.chars().take(MAX_CHARACTERS).collect();

        Self::new(short.trim_end_matches('-')).ok()
    }

    /// The handle of the `system` actor.
    #[must_use]
    pub fn system() -> Self {
        Self(SYSTEM.to_owned())
    }

    /// The handle of the agent that each new workspace has.
    #[must_use]
    pub fn first_agent() -> Self {
        Self(FIRST_AGENT.to_owned())
    }

    /// Checks that the first human of a workspace can have this handle. The
    /// other actors of a new workspace have their handles already.
    ///
    /// # Errors
    ///
    /// Refuses the handles of those actors.
    pub fn check_for_first_human(&self) -> Result<(), HandleTaken> {
        if [SYSTEM, FIRST_AGENT].contains(&self.as_str()) {
            return Err(HandleTaken(self.clone()));
        }

        Ok(())
    }

    /// The first display name of an actor. Each handle obeys the rules of a
    /// name.
    #[must_use]
    pub fn to_name(&self) -> Name {
        Name::fixed(&self.0)
    }

    /// The handle, without `@`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Handle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// A different actor has the handle.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("the handle {0} belongs to a different actor, so select another one")]
pub struct HandleTaken(pub Handle);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_obeys_the_format() {
        for text in ["g", "greg", "greg-joy", "a1-2", &"a".repeat(32)] {
            assert!(Handle::new(text).is_ok(), "{text}");
        }

        for (text, error) in [
            ("", FormatError::Length { actual: 0 }),
            (&"a".repeat(33), FormatError::Length { actual: 33 }),
            ("1greg", FormatError::Start),
            ("-greg", FormatError::Start),
            ("Greg", FormatError::Start),
            ("greG", FormatError::Characters),
            ("greg.joy", FormatError::Characters),
            ("greg--joy", FormatError::Characters),
            ("grég", FormatError::Characters),
            ("greg-", FormatError::End),
        ] {
            assert_eq!(Handle::new(text), Err(error), "{text}");
        }
    }

    #[test]
    fn a_suggestion_has_the_correct_format() {
        for (name, handle) in [
            ("Greg.Joy", Some("greg-joy")),
            ("greg", Some("greg")),
            ("__greg__joy__", Some("greg-joy")),
            ("42greg", Some("greg")),
            ("1-2-greg", Some("greg")),
            ("山田", None),
            ("123", None),
            ("", None),
            (
                "abcdefghijklmnopqrstuvwxyz-abcd-efgh",
                Some("abcdefghijklmnopqrstuvwxyz-abcd"),
            ),
        ] {
            let suggested = Handle::suggest(name);

            assert_eq!(suggested.as_ref().map(Handle::as_str), handle, "{name}");
        }
    }

    #[test]
    fn the_first_human_cannot_have_the_handle_of_another_first_actor() {
        for (text, permitted) in [("system", false), ("agent", false), ("greg", true)] {
            let handle = Handle::new(text).unwrap();

            assert_eq!(handle.check_for_first_human().is_ok(), permitted, "{text}");
        }
    }
}

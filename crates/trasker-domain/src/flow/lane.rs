use std::fmt;

use thiserror::Error;

use super::{
    Status,
    status::{DEFAULT_STATUS_COUNT, FIRST_DEFAULT},
};
use crate::{Changed, LaneId, Name, StatusId, Summary, events::EventData};

const MIN_CHARACTERS: usize = 2;
const MAX_CHARACTERS: usize = 10;

/// The permanent, unique short name of a lane, such as `ENG`. It comes before
/// the number in the key of a task.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LaneKey(String);

impl LaneKey {
    /// Accepts a key in the correct format.
    ///
    /// # Errors
    ///
    /// Gives the first rule that the text breaks.
    pub fn new(text: impl Into<String>) -> Result<Self, LaneKeyError> {
        let text = text.into();
        let actual = text.chars().count();

        if !(MIN_CHARACTERS..=MAX_CHARACTERS).contains(&actual) {
            return Err(LaneKeyError::Length { actual });
        }

        if !text.starts_with(|first: char| first.is_ascii_uppercase()) {
            return Err(LaneKeyError::Start);
        }

        if !text
            .chars()
            .all(|character| character.is_ascii_uppercase() || character.is_ascii_digit())
        {
            return Err(LaneKeyError::Characters);
        }

        Ok(Self(text))
    }

    /// Makes a key from the name of a lane. Thus `web-shop` becomes `WEBSHOP`.
    #[must_use]
    pub fn suggest(name: &str) -> Option<Self> {
        let characters: String = name
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .skip_while(char::is_ascii_digit)
            .take(MAX_CHARACTERS)
            .collect();

        Self::new(characters.to_ascii_uppercase()).ok()
    }

    /// The key.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for LaneKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// The rule that the key of a lane breaks.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum LaneKeyError {
    /// The key is too short or too long.
    #[error("must have {MIN_CHARACTERS} to {MAX_CHARACTERS} characters, and it has {actual}")]
    Length {
        /// The number of characters in the text.
        actual: usize,
    },
    /// The key does not start with an uppercase letter.
    #[error("must start with an uppercase letter")]
    Start,
    /// The key has a character that is not permitted.
    #[error("must contain only uppercase letters and digits")]
    Characters,
}

/// A different lane has the key.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("the lane key {0} belongs to a different lane, so select another one")]
pub struct LaneKeyTaken(pub LaneKey);

/// A permanent area of work with its own workflow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lane(StoredLane);

/// The values of a lane, for code that loads one.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Lane` describe the values")]
pub struct StoredLane {
    pub id: LaneId,
    pub key: LaneKey,
    pub name: Name,
    pub description: Option<Summary>,
    pub default_status: StatusId,
}

/// A new lane, together with its statuses. Save all of them: a lane without
/// statuses is not correct.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewLane {
    /// The lane.
    pub lane: Changed<Lane>,
    /// The statuses, by position.
    pub statuses: Vec<Changed<Status>>,
}

impl Lane {
    /// Makes a lane with the default statuses. `key_exists` says if the store
    /// already has a lane with this key.
    ///
    /// # Errors
    ///
    /// Refuses a key that a lane has or had.
    pub fn create(
        id: LaneId,
        key: LaneKey,
        name: Name,
        description: Option<Summary>,
        status_ids: [StatusId; DEFAULT_STATUS_COUNT],
        key_exists: bool,
    ) -> Result<NewLane, LaneKeyTaken> {
        if key_exists {
            return Err(LaneKeyTaken(key));
        }

        let lane = Self(StoredLane {
            id,
            key,
            name,
            description,
            default_status: status_ids[FIRST_DEFAULT],
        });

        Ok(NewLane {
            lane: Changed::new(lane.clone(), EventData::LaneCreated(lane)),
            statuses: Status::create_defaults(id, status_ids),
        })
    }

    /// Builds a lane that a store already contains.
    #[must_use]
    pub fn from_stored(stored: StoredLane) -> Self {
        Self(stored)
    }

    /// The permanent identifier.
    #[must_use]
    pub fn id(&self) -> LaneId {
        self.0.id
    }

    /// The permanent short name.
    #[must_use]
    pub fn key(&self) -> &LaneKey {
        &self.0.key
    }

    /// The name for display, which can change.
    #[must_use]
    pub fn name(&self) -> &Name {
        &self.0.name
    }

    /// What the lane is for.
    #[must_use]
    pub fn description(&self) -> Option<&Summary> {
        self.0.description.as_ref()
    }

    /// The status of a new task that names no other one.
    #[must_use]
    pub fn default_status(&self) -> StatusId {
        self.0.default_status
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::flow::StatusType;

    fn create(key_exists: bool) -> Result<NewLane, LaneKeyTaken> {
        Lane::create(
            LaneId::new(Uuid::from_u128(1)),
            LaneKey::new("SHOP").unwrap(),
            Name::new("Shop").unwrap(),
            None,
            [10, 11, 12, 13, 14, 15, 16].map(|id| StatusId::new(Uuid::from_u128(id))),
            key_exists,
        )
    }

    #[test]
    fn a_key_obeys_the_format() {
        for text in ["AB", "ENG", "A1", "WEB2SHOP10"] {
            assert!(LaneKey::new(text).is_ok(), "{text}");
        }

        for (text, error) in [
            ("", LaneKeyError::Length { actual: 0 }),
            ("A", LaneKeyError::Length { actual: 1 }),
            ("ABCDEFGHIJK", LaneKeyError::Length { actual: 11 }),
            ("1AB", LaneKeyError::Start),
            ("eng", LaneKeyError::Start),
            ("ENg", LaneKeyError::Characters),
            ("WEB-2", LaneKeyError::Characters),
            ("MY KEY", LaneKeyError::Characters),
            ("ÄB", LaneKeyError::Start),
            ("BÄ", LaneKeyError::Characters),
        ] {
            assert_eq!(LaneKey::new(text), Err(error), "{text}");
        }
    }

    #[test]
    fn a_suggested_key_has_the_correct_format() {
        for (name, key) in [
            ("shop", Some("SHOP")),
            ("web-shop", Some("WEBSHOP")),
            ("My shop 2", Some("MYSHOP2")),
            ("2nd-shop", Some("NDSHOP")),
            ("customer-support", Some("CUSTOMERSU")),
            ("a", None),
            ("42", None),
            ("山田", None),
            ("", None),
        ] {
            let suggested = LaneKey::suggest(name);

            assert_eq!(suggested.as_ref().map(LaneKey::as_str), key, "{name}");
        }
    }

    #[test]
    fn a_new_lane_has_the_default_statuses_and_starts_in_todo() {
        let new = create(false).unwrap();
        let statuses: Vec<_> = new
            .statuses
            .iter()
            .map(|status| {
                let status = status.object();

                (
                    status.name().as_str(),
                    status.status_type(),
                    status.position(),
                )
            })
            .collect();
        let default = new
            .statuses
            .iter()
            .find(|status| status.object().id() == new.lane.object().default_status())
            .unwrap();

        assert_eq!(
            statuses,
            [
                ("Triage", StatusType::Triage, 1),
                ("Backlog", StatusType::Backlog, 2),
                ("Todo", StatusType::Todo, 3),
                ("In Progress", StatusType::Active, 4),
                ("In Review", StatusType::Review, 5),
                ("Done", StatusType::Done, 6),
                ("Canceled", StatusType::Canceled, 7),
            ]
        );
        assert_eq!(default.object().name().as_str(), "Todo");
    }

    #[test]
    fn a_key_has_one_lane() {
        assert_eq!(
            create(true),
            Err(LaneKeyTaken(LaneKey::new("SHOP").unwrap()))
        );
    }
}

use std::fmt;

use thiserror::Error;

use super::{
    Status, StatusChoice, StatusError,
    status::{DEFAULT_STATUS_COUNT, FIRST_DEFAULT},
};
use crate::{
    Changed, Edit, LaneId, Name, StatusId, Summary,
    access::Level,
    edit::replace,
    events::{EventData, LaneUpdated},
};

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

/// No one can change an archived lane or its contents.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("the lane {0} is archived")]
pub struct LaneArchived(pub LaneKey);

/// The lane has open tasks, so no one can archive it.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("the lane {lane} has {open_tasks} open tasks")]
#[expect(missing_docs, reason = "the names say which value it is")]
pub struct LaneInUse {
    pub lane: LaneKey,
    pub open_tasks: u32,
}

/// The reason that a lane does not get new values.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum UpdateLaneError {
    /// The lane is read-only.
    #[error(transparent)]
    Archived(#[from] LaneArchived),
    /// The lane has no status that matches the choice, or it is archived.
    #[error(transparent)]
    Status(#[from] StatusError),
    /// A new task would be closed.
    #[error("the status {0} is closed, so it cannot be the default status")]
    DefaultStatusClosed(Name),
}

/// The new values of a lane. It keeps each value that is `None` or `Keep`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Lane` describe the values")]
pub struct LaneUpdate {
    pub name: Option<Name>,
    pub description: Edit<Summary>,
    pub default_status: Option<StatusChoice>,
}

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
    pub is_archived: bool,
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
            is_archived: false,
        });

        Ok(NewLane {
            lane: Changed::new(lane.clone(), EventData::LaneCreated(lane)),
            statuses: Status::create_defaults(id, status_ids),
        })
    }

    /// Changes the values of the lane. `statuses` has all its statuses. The key
    /// never changes.
    ///
    /// # Errors
    ///
    /// Refuses an archived lane, and a default status that is unknown, archived
    /// or closed.
    pub fn update(
        &self,
        update: LaneUpdate,
        statuses: &[Status],
    ) -> Result<Changed<Self>, UpdateLaneError> {
        self.check_use(Level::Admin)?;

        let LaneUpdate {
            name,
            description,
            default_status,
        } = update;
        let default_status = default_status
            .map(|choice| open_status(self.id(), &choice, statuses))
            .transpose()?;
        let mut lane = self.clone();
        let values = &mut lane.0;
        let event = LaneUpdated {
            lane: values.id,
            name: name.and_then(|name| replace(&mut values.name, name)),
            description: description.apply(&mut values.description),
            default_status: default_status
                .and_then(|status| replace(&mut values.default_status, status)),
        };

        if lane == *self {
            return Ok(Changed::existing(lane, []));
        }

        Ok(Changed::existing(lane, [EventData::LaneUpdated(event)]))
    }

    /// Makes the lane and its contents read-only.
    ///
    /// # Errors
    ///
    /// Refuses a lane with open tasks, because no one could complete them.
    pub fn archive(&self, open_tasks: u32) -> Result<Changed<Self>, LaneInUse> {
        if open_tasks > 0 {
            return Err(LaneInUse {
                lane: self.key().clone(),
                open_tasks,
            });
        }

        Ok(self.with_archived(true, EventData::LaneArchived))
    }

    /// Permits changes again.
    #[must_use]
    pub fn restore(&self) -> Changed<Self> {
        self.with_archived(false, EventData::LaneRestored)
    }

    fn with_archived(
        &self,
        is_archived: bool,
        event: impl FnOnce(LaneId) -> EventData,
    ) -> Changed<Self> {
        if self.0.is_archived == is_archived {
            return Changed::existing(self.clone(), []);
        }

        let lane = Self(StoredLane {
            is_archived,
            ..self.0.clone()
        });

        Changed::existing(lane, [event(self.id())])
    }

    /// Checks that the lane permits what needs this level in it. Each level above
    /// `read` is for changes, and an archived lane is read-only.
    ///
    /// # Errors
    ///
    /// Refuses a change to an archived lane or to its contents.
    pub fn check_use(&self, level: Level) -> Result<(), LaneArchived> {
        if self.0.is_archived && level != Level::Read {
            return Err(LaneArchived(self.key().clone()));
        }

        Ok(())
    }

    /// Finds the default status among the statuses of the lane.
    ///
    /// # Errors
    ///
    /// Fails without the name of a status, because no caller named one.
    pub(crate) fn default_among<'a>(
        &self,
        statuses: &'a [Status],
    ) -> Result<&'a Status, StatusError> {
        StatusChoice::Id(self.default_status())
            .select(self.id(), statuses)
            .map_err(|_| StatusError::Unknown(None))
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

    /// Says if the lane and its contents are read-only.
    #[must_use]
    pub fn is_archived(&self) -> bool {
        self.0.is_archived
    }
}

fn open_status(
    lane: LaneId,
    choice: &StatusChoice,
    statuses: &[Status],
) -> Result<StatusId, UpdateLaneError> {
    let status = choice.select(lane, statuses)?;

    if status.status_type().is_closed() {
        return Err(UpdateLaneError::DefaultStatusClosed(status.name().clone()));
    }

    Ok(status.id())
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::{events::Replaced, flow::StatusType};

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

    fn update(
        lane: &Lane,
        statuses: &[Status],
        name: &str,
    ) -> Result<Changed<Lane>, UpdateLaneError> {
        let update = LaneUpdate {
            default_status: Some(StatusChoice::Name(Name::new(name).unwrap())),
            ..LaneUpdate::default()
        };

        lane.update(update, statuses)
    }

    #[test]
    fn the_default_status_is_an_open_status_of_the_lane() {
        let new = create(false).unwrap();
        let lane = new.lane.object();
        let statuses: Vec<_> = new
            .statuses
            .iter()
            .map(|status| status.object().clone())
            .collect();

        for (name, is_open) in [
            ("triage", true),
            ("Backlog", true),
            ("In Progress", true),
            ("In Review", true),
            ("Done", false),
            ("Canceled", false),
        ] {
            let updated = update(lane, &statuses, name);

            if is_open {
                let changed = updated.unwrap();
                let status = statuses
                    .iter()
                    .find(|status| status.id() == changed.object().default_status())
                    .unwrap();

                assert!(status.name().is_same_name(&Name::new(name).unwrap()));
                assert_eq!(
                    changed.events(),
                    [EventData::LaneUpdated(LaneUpdated {
                        lane: lane.id(),
                        name: None,
                        description: None,
                        default_status: Some(Replaced {
                            old: lane.default_status(),
                            new: status.id(),
                        }),
                    })]
                );
            } else {
                assert_eq!(
                    updated,
                    Err(UpdateLaneError::DefaultStatusClosed(
                        Name::new(name).unwrap()
                    ))
                );
            }
        }

        assert_eq!(update(lane, &statuses, "Todo").unwrap().events(), []);
        assert!(matches!(
            update(lane, &statuses, "Unknown"),
            Err(UpdateLaneError::Status(StatusError::Unknown(_)))
        ));
    }

    #[test]
    fn only_a_lane_without_open_tasks_can_be_archived() {
        let lane = create(false).unwrap().lane.object().clone();

        assert_eq!(
            lane.archive(2),
            Err(LaneInUse {
                lane: lane.key().clone(),
                open_tasks: 2,
            })
        );
        assert_eq!(
            lane.archive(0).unwrap().events(),
            [EventData::LaneArchived(lane.id())]
        );
    }

    #[test]
    fn an_archived_lane_is_read_only_until_a_restore() {
        let lane = create(false).unwrap().lane.object().clone();
        let archived = lane.archive(0).unwrap().object().clone();

        for level in [Level::Submit, Level::Comment, Level::Work, Level::Admin] {
            assert_eq!(lane.check_use(level), Ok(()));
            assert_eq!(
                archived.check_use(level),
                Err(LaneArchived(lane.key().clone())),
                "{level:?}"
            );
        }

        assert_eq!(archived.check_use(Level::Read), Ok(()));
        assert_eq!(
            archived.update(LaneUpdate::default(), &[]),
            Err(LaneArchived(lane.key().clone()).into())
        );
        assert_eq!(archived.archive(0).unwrap().events(), []);
        assert_eq!(lane.restore().events(), []);
        assert_eq!(archived.restore().object(), &lane);
        assert_eq!(
            archived.restore().events(),
            [EventData::LaneRestored(lane.id())]
        );
    }
}

use std::{collections::BTreeMap, fmt};

use thiserror::Error;

use super::{SavedTask, Task, VersionConflict};
use crate::{
    Changed, Timestamp,
    events::{EventData, EventNumber, Replaced, TaskMetadataChanged},
};

/// The name of a value that a different program keeps on a task. The case
/// matters.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MetadataKey(String);

/// The rule that a metadata key breaks.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[expect(missing_docs, reason = "each error describes itself")]
pub enum MetadataKeyError {
    #[error("must not be empty")]
    Empty,
    #[error("has {actual} characters, and the maximum is {limit}")]
    TooLong { limit: usize, actual: usize },
    #[error("can contain only the letters a to z in any case, digits, '.', '_' and '-'")]
    WrongCharacter,
}

impl MetadataKey {
    /// The maximum number of characters.
    pub const MAX_CHARACTERS: usize = 100;

    /// Accepts a key that obeys the rules.
    ///
    /// # Errors
    ///
    /// Gives the first rule that the key breaks.
    pub fn new(key: impl Into<String>) -> Result<Self, MetadataKeyError> {
        let key = key.into();
        let actual = key.chars().count();

        if key.is_empty() {
            return Err(MetadataKeyError::Empty);
        }

        if actual > Self::MAX_CHARACTERS {
            return Err(MetadataKeyError::TooLong {
                limit: Self::MAX_CHARACTERS,
                actual,
            });
        }

        let is_permitted = |character: char| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        };

        if !key.chars().all(is_permitted) {
            return Err(MetadataKeyError::WrongCharacter);
        }

        Ok(Self(key))
    }

    /// The key as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for MetadataKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// A value that a different program keeps on a task. The tracker never acts on
/// it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetadataValue(Kind);

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Text(String),
    Integer(i64),
    /// It is finite, and it is never a whole number. Thus two equal numbers
    /// always have the same case.
    Decimal(f64),
    Truth(bool),
}

/// Only `NaN` is not equal to itself, and a decimal number is finite.
impl Eq for Kind {}

/// A metadata value, for code that writes one.
#[derive(Clone, Copy, Debug, PartialEq)]
#[expect(missing_docs, reason = "each name is the type of the value")]
pub enum MetadataValueRef<'a> {
    Text(&'a str),
    Integer(i64),
    Decimal(f64),
    Truth(bool),
}

/// The rule that a metadata value breaks.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[expect(missing_docs, reason = "each error describes itself")]
pub enum MetadataValueError {
    #[error("must not be empty")]
    Empty,
    #[error("has {actual} bytes, and the maximum is {limit}")]
    TooManyBytes { limit: usize, actual: usize },
    #[error("must not contain the NUL character")]
    Nul,
    #[error("is a number that is too large to keep exactly, so send it as a text")]
    NotExact,
}

impl MetadataValue {
    /// The maximum number of bytes in a text.
    pub const MAX_BYTES: usize = 4 * 1_024;

    /// Accepts a text that obeys the rules, and keeps it exactly as it is.
    ///
    /// # Errors
    ///
    /// Gives the first rule that the text breaks.
    pub fn text(text: impl Into<String>) -> Result<Self, MetadataValueError> {
        let text = text.into();

        if text.is_empty() {
            return Err(MetadataValueError::Empty);
        }

        if text.len() > Self::MAX_BYTES {
            return Err(MetadataValueError::TooManyBytes {
                limit: Self::MAX_BYTES,
                actual: text.len(),
            });
        }

        if text.contains('\0') {
            return Err(MetadataValueError::Nul);
        }

        Ok(Self(Kind::Text(text)))
    }

    /// Makes a whole number.
    #[must_use]
    pub fn integer(number: i64) -> Self {
        Self(Kind::Integer(number))
    }

    /// Makes a number that can have decimals. `1.0` is the same value as `1`.
    ///
    /// # Errors
    ///
    /// Refuses a whole number that an `f64` cannot hold exactly. A caller would
    /// otherwise read a different number than it wrote.
    pub fn decimal(number: f64) -> Result<Self, MetadataValueError> {
        /// Each whole number up to 2 to the power of 53 is exact.
        const LARGEST_EXACT: f64 = 9_007_199_254_740_992.0;

        // All numbers above the limit are whole.
        if !number.is_finite() || number.abs() >= LARGEST_EXACT {
            return Err(MetadataValueError::NotExact);
        }

        if number.fract() != 0.0 {
            return Ok(Self(Kind::Decimal(number)));
        }

        #[expect(
            clippy::cast_possible_truncation,
            reason = "the number is whole and below the limit"
        )]
        let whole = number as i64;

        Ok(Self(Kind::Integer(whole)))
    }

    /// Makes the value true or false.
    #[must_use]
    pub fn truth(value: bool) -> Self {
        Self(Kind::Truth(value))
    }

    /// The value with its type.
    #[must_use]
    pub fn get(&self) -> MetadataValueRef<'_> {
        match &self.0 {
            Kind::Text(text) => MetadataValueRef::Text(text),
            Kind::Integer(number) => MetadataValueRef::Integer(*number),
            Kind::Decimal(number) => MetadataValueRef::Decimal(*number),
            Kind::Truth(value) => MetadataValueRef::Truth(*value),
        }
    }
}

/// The keys and values that other programs keep on a task.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Metadata(BTreeMap<MetadataKey, MetadataValue>);

/// A task would have too many metadata keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error(
    "a task would have {actual} metadata keys, and the maximum is {}",
    Metadata::MAX_KEYS
)]
pub struct MetadataFull {
    /// The number of keys after the refused command.
    pub actual: usize,
}

impl Metadata {
    /// The maximum number of keys on one task.
    pub const MAX_KEYS: usize = 100;

    /// Collects the metadata of a task.
    ///
    /// # Errors
    ///
    /// Refuses more keys than the maximum.
    pub fn new(values: BTreeMap<MetadataKey, MetadataValue>) -> Result<Self, MetadataFull> {
        if values.len() > Self::MAX_KEYS {
            return Err(MetadataFull {
                actual: values.len(),
            });
        }

        Ok(Self(values))
    }

    /// The value of a key.
    #[must_use]
    pub fn get(&self, key: &MetadataKey) -> Option<&MetadataValue> {
        self.0.get(key)
    }

    /// All keys with their values, by key.
    pub fn iter(&self) -> impl Iterator<Item = (&MetadataKey, &MetadataValue)> {
        self.0.iter()
    }
}

/// A change to some keys of a task. It does not affect the other keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MetadataUpdate {
    /// The new values. `None` removes the key.
    pub values: BTreeMap<MetadataKey, Option<MetadataValue>>,
    /// The values that the task must have before the change. `None` says that
    /// the key must be empty.
    pub expected: BTreeMap<MetadataKey, Option<MetadataValue>>,
}

/// The reason that the metadata of a task does not change.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[expect(missing_docs, reason = "each error describes itself")]
pub enum SetMetadataError {
    #[error(transparent)]
    VersionConflict(#[from] VersionConflict),
    #[error(transparent)]
    MetadataChanged(#[from] MetadataChanged),
    #[error(transparent)]
    MetadataFull(#[from] MetadataFull),
}

/// Some keys do not have the values that the caller expected.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{} metadata keys do not have the expected value", .0.len())]
pub struct MetadataChanged(pub Vec<MetadataKey>);

impl SavedTask {
    /// Sets or removes metadata keys. The version does not change. The caller
    /// needs no version, but the tracker refuses an old one.
    ///
    /// # Errors
    ///
    /// Refuses the complete change if the version is old, if a key does not have
    /// its expected value, or if the task would have too many keys.
    pub fn set_metadata(
        &self,
        version: Option<EventNumber>,
        update: MetadataUpdate,
        now: Timestamp,
    ) -> Result<Changed<Task>, SetMetadataError> {
        if let Some(version) = version {
            self.check_version(version)?;
        }

        let mut task = self.task.clone();
        let mut values = task.0.metadata.0;
        let unexpected: Vec<_> = update
            .expected
            .into_iter()
            .filter(|(key, expected)| values.get(key) != expected.as_ref())
            .map(|(key, _)| key)
            .collect();

        if !unexpected.is_empty() {
            return Err(MetadataChanged(unexpected).into());
        }

        let mut changes = BTreeMap::new();

        for (key, new) in update.values {
            let old = match new.clone() {
                Some(value) => values.insert(key.clone(), value),
                None => values.remove(&key),
            };

            if old != new {
                changes.insert(key, Replaced { old, new });
            }
        }

        task.0.metadata = Metadata::new(values)?;

        if changes.is_empty() {
            return Ok(Changed::existing(task, []));
        }

        task.0.updated_at = now;

        let event = TaskMetadataChanged {
            task: task.id(),
            lane: task.lane(),
            changes,
        };

        Ok(Changed::existing(
            task,
            [EventData::TaskMetadataChanged(event)],
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use uuid::Uuid;

    use super::*;
    use crate::{
        ActorId, LaneId, StatusId, TaskId,
        access::Origin,
        flow::StatusType,
        work::{Priority, StoredTask, TaskKey, Title},
    };

    const VERSION: EventNumber = EventNumber::new(40);
    const NOW: Timestamp = Timestamp::from_unix_millis(9);

    fn key(text: &str) -> MetadataKey {
        MetadataKey::new(text).unwrap()
    }

    fn text(value: &str) -> MetadataValue {
        MetadataValue::text(value).unwrap()
    }

    fn entries<const N: usize>(
        entries: [(&str, Option<MetadataValue>); N],
    ) -> BTreeMap<MetadataKey, Option<MetadataValue>> {
        entries.map(|(name, value)| (key(name), value)).into()
    }

    /// A task with this number of keys: `key.0`, `key.1` and so on. Each value
    /// is `old`.
    fn saved(keys: usize) -> SavedTask {
        let metadata = (0..keys)
            .map(|number| (key(&format!("key.{number}")), text("old")))
            .collect();

        SavedTask {
            task: Task::from_stored(StoredTask {
                id: TaskId::new(Uuid::from_u128(2)),
                key: TaskKey::parse("ENG-12").unwrap(),
                title: Title::new("Fix login").unwrap(),
                description: None,
                lane: LaneId::new(Uuid::from_u128(1)),
                status: StatusId::new(Uuid::from_u128(10)),
                status_type: StatusType::Todo,
                parent: None,
                priority: Priority::Medium,
                labels: BTreeSet::new(),
                due_at: None,
                assignment: None,
                origin: Origin::Internal,
                external_ref: None,
                metadata: Metadata::new(metadata).unwrap(),
                created_by: ActorId::new(Uuid::from_u128(3)),
                created_at: Timestamp::from_unix_millis(5),
                updated_at: Timestamp::from_unix_millis(5),
            }),
            version: VERSION,
        }
    }

    #[test]
    fn a_key_has_letters_digits_and_three_signs() {
        assert!(MetadataKey::new("github.pr_number-2A").is_ok());
        assert!(MetadataKey::new("a".repeat(100)).is_ok());
        assert_ne!(key("a.B"), key("a.b"));

        for wrong in ["a b", "a=b", "é", "a\n", "a/b"] {
            assert_eq!(
                MetadataKey::new(wrong),
                Err(MetadataKeyError::WrongCharacter),
                "{wrong:?}"
            );
        }

        assert_eq!(MetadataKey::new(""), Err(MetadataKeyError::Empty));
        assert_eq!(
            MetadataKey::new("a".repeat(101)),
            Err(MetadataKeyError::TooLong {
                limit: 100,
                actual: 101
            })
        );
    }

    #[test]
    fn a_text_has_a_maximum_of_4_kb() {
        assert!(MetadataValue::text("ä".repeat(2_048)).is_ok());
        assert_eq!(
            MetadataValue::text("a".repeat(4_097)),
            Err(MetadataValueError::TooManyBytes {
                limit: 4_096,
                actual: 4_097
            })
        );
        assert_eq!(MetadataValue::text(""), Err(MetadataValueError::Empty));
        assert_eq!(MetadataValue::text("a\0"), Err(MetadataValueError::Nul));
    }

    #[test]
    fn equal_numbers_are_the_same_value_and_no_number_changes() {
        assert_eq!(MetadataValue::decimal(1.0), Ok(MetadataValue::integer(1)));
        assert_eq!(MetadataValue::decimal(-0.0), Ok(MetadataValue::integer(0)));
        assert_ne!(MetadataValue::text("1").unwrap(), MetadataValue::integer(1));

        for too_large in [9_007_199_254_740_992.0, -1e300, f64::INFINITY, f64::NAN] {
            assert_eq!(
                MetadataValue::decimal(too_large),
                Err(MetadataValueError::NotExact)
            );
        }
    }

    #[test]
    fn a_change_records_only_the_different_keys_and_keeps_the_others() {
        let update = MetadataUpdate {
            values: entries([
                ("key.0", Some(text("new"))),
                ("key.1", None),
                // These two change nothing.
                ("key.2", Some(text("old"))),
                ("absent", None),
            ]),
            expected: BTreeMap::new(),
        };
        let before = saved(4);
        let changed = before.set_metadata(None, update, NOW).unwrap();
        let task = changed.object();
        let value = |name| task.metadata().get(&key(name)).cloned();

        assert_eq!(
            ["key.0", "key.1", "key.2", "key.3", "absent"].map(value),
            [
                Some(text("new")),
                None,
                Some(text("old")),
                Some(text("old")),
                None
            ]
        );
        assert_eq!(task.updated_at(), NOW);
        assert_eq!(
            changed.events(),
            [EventData::TaskMetadataChanged(TaskMetadataChanged {
                task: task.id(),
                lane: task.lane(),
                changes: BTreeMap::from([
                    (
                        key("key.0"),
                        Replaced {
                            old: Some(text("old")),
                            new: Some(text("new"))
                        }
                    ),
                    (
                        key("key.1"),
                        Replaced {
                            old: Some(text("old")),
                            new: None
                        }
                    ),
                ]),
            })]
        );
        assert_eq!(changed.events()[0].versioned_task(), None);
    }

    #[test]
    fn a_change_to_the_same_values_changes_nothing() {
        let before = saved(1);
        let update = MetadataUpdate {
            values: entries([("key.0", Some(text("old"))), ("absent", None)]),
            expected: BTreeMap::new(),
        };
        let changed = before.set_metadata(None, update, NOW).unwrap();

        assert_eq!(changed.object(), &before.task);
        assert_eq!(changed.events(), []);
    }

    #[test]
    fn each_expected_value_must_be_there() {
        let set = |expected| {
            let values = entries([("key.0", Some(text("new")))]);

            saved(2).set_metadata(None, MetadataUpdate { values, expected }, NOW)
        };

        assert!(set(entries([("key.0", Some(text("old"))), ("absent", None)])).is_ok());
        assert_eq!(
            set(entries([
                ("absent", Some(text("old"))),
                ("key.0", None),
                ("key.1", Some(text("old"))),
            ])),
            Err(MetadataChanged(vec![key("absent"), key("key.0")]).into())
        );
    }

    #[test]
    fn the_maximum_counts_the_keys_after_the_change() {
        let set = |values| {
            let expected = BTreeMap::new();

            saved(100).set_metadata(None, MetadataUpdate { values, expected }, NOW)
        };

        assert_eq!(
            set(entries([("one", Some(text("new")))])),
            Err(MetadataFull { actual: 101 }.into())
        );
        assert!(set(entries([("one", Some(text("new"))), ("key.0", None)])).is_ok());
        assert!(set(entries([("key.0", Some(text("new")))])).is_ok());
    }

    /// The version comes before the expected values, and those before the rules.
    #[test]
    fn an_old_version_is_refused_first() {
        let update = MetadataUpdate {
            values: entries([("one", Some(text("new")))]),
            expected: entries([("key.0", None)]),
        };
        let set = |version| saved(100).set_metadata(version, update.clone(), NOW);

        assert_eq!(
            set(Some(EventNumber::new(39))),
            Err(VersionConflict {
                expected: EventNumber::new(39),
                current: VERSION
            }
            .into())
        );
        assert_eq!(
            set(Some(VERSION)),
            Err(MetadataChanged(vec![key("key.0")]).into())
        );
    }
}

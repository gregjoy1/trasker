use std::{fmt, num::NonZeroU32};

use thiserror::Error;

use crate::flow::LaneKey;

/// The number of a task in its lane. The first task has the number 1, and the
/// tracker never uses a number again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TaskNumber(NonZeroU32);

impl TaskNumber {
    /// Makes a number that a store supplies. There is no task with the number 0.
    #[must_use]
    pub fn new(number: u32) -> Option<Self> {
        NonZeroU32::new(number).map(Self)
    }

    /// The number without its type.
    #[must_use]
    pub fn get(self) -> u32 {
        self.0.get()
    }
}

/// The visible name of a task, such as `ENG-12`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TaskKey {
    lane: LaneKey,
    number: TaskNumber,
}

impl TaskKey {
    /// Makes the key of a task from its lane and its number.
    #[must_use]
    pub fn new(lane: LaneKey, number: TaskNumber) -> Self {
        Self { lane, number }
    }

    /// Reads a key in the form in which the tracker shows it.
    ///
    /// # Errors
    ///
    /// Refuses each other text.
    pub fn parse(text: &str) -> Result<Self, TaskKeyError> {
        let (lane, number) = text.split_once('-').ok_or(TaskKeyError)?;

        // `parse` alone also accepts `+1` and `01`, which are not names of a
        // task.
        if !number.starts_with(|first: char| matches!(first, '1'..='9')) {
            return Err(TaskKeyError);
        }

        let number = number.parse().map_err(|_| TaskKeyError)?;
        let number = TaskNumber::new(number).ok_or(TaskKeyError)?;
        let lane = LaneKey::new(lane).map_err(|_| TaskKeyError)?;

        Ok(Self { lane, number })
    }

    /// The key of the lane.
    #[must_use]
    pub fn lane(&self) -> &LaneKey {
        &self.lane
    }

    /// The number in the lane.
    #[must_use]
    pub fn number(&self) -> TaskNumber {
        self.number
    }
}

impl fmt::Display for TaskKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}-{}", self.lane, self.number.get())
    }
}

/// The text is not the key of a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("must be a task key, such as ENG-12")]
pub struct TaskKeyError;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_a_lane_key_and_a_number() {
        for text in ["ENG-1", "WEB2-120", "ENG-4294967295"] {
            assert_eq!(TaskKey::parse(text).unwrap().to_string(), text);
        }

        for text in [
            "",
            "ENG",
            "ENG-",
            "-1",
            "ENG-0",
            "ENG-01",
            "ENG-+1",
            "ENG--1",
            "ENG-1-2",
            "ENG-1 ",
            "eng-1",
            "E-1",
            "ENG-1a",
            "ENG-4294967296",
        ] {
            assert_eq!(TaskKey::parse(text), Err(TaskKeyError), "{text}");
        }
    }
}

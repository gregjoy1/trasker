use std::time::{SystemTime, UNIX_EPOCH};

use trasker_domain::Timestamp;
use uuid::Uuid;

/// Gives the time of a command. An operation reads it one time, after its
/// `Writer` opens, so the times of the events follow their numbers.
pub trait Clock {
    /// The current time.
    fn now(&self) -> Timestamp;
}

/// Gives the identifiers of new objects and events.
pub trait Identifiers {
    /// A UUID version 7 that no object has.
    fn next(&self) -> Uuid;
}

/// The clock of the computer.
#[derive(Clone, Copy, Debug)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        timestamp(SystemTime::now())
    }
}

pub(crate) fn timestamp(time: SystemTime) -> Timestamp {
    // A clock before 1970 is wrong in any case, so 1970 is as good.
    let since_1970 = time.duration_since(UNIX_EPOCH).unwrap_or_default();

    Timestamp::from_unix_millis(i64::try_from(since_1970.as_millis()).unwrap_or(i64::MAX))
}

/// Identifiers from the clock and the random source of the computer.
#[derive(Clone, Copy, Debug)]
pub struct RandomIdentifiers;

impl Identifiers for RandomIdentifiers {
    fn next(&self) -> Uuid {
        Uuid::now_v7()
    }
}

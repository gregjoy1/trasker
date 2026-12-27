use std::cell::Cell;

use thiserror::Error;
use trasker_domain::Timestamp;
use trasker_operations::{Clock, Identifiers};
use uuid::{Builder, Uuid};

const MILLIS_PER_HOUR: i64 = 60 * 60 * 1_000;

/// A length of time.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Span(i64);

impl Span {
    pub(crate) const fn hours(hours: i64) -> Self {
        Self(hours * MILLIS_PER_HOUR)
    }

    pub(crate) const fn days(days: i64) -> Self {
        Self::hours(24 * days)
    }

    pub(crate) const fn less(self, other: Self) -> Self {
        Self(self.0 - other.0)
    }

    pub(crate) const fn millis(self) -> i64 {
        self.0
    }
}

/// A clock that stands still until the sample moves it, and identifiers that
/// come only from this clock and a counter.
pub(crate) struct Past {
    base: Timestamp,
    now: Cell<Timestamp>,
    identifiers: Cell<u64>,
}

impl Past {
    pub(crate) fn new(base: Timestamp, started: Span) -> Self {
        Self {
            base,
            now: Cell::new(before(base, started)),
            identifiers: Cell::new(0),
        }
    }

    /// Moves the clock to a time before the base time.
    pub(crate) fn go_to(&self, before_base: Span) -> Result<(), TimeOrder> {
        let next = before(self.base, before_base);

        if next < self.now.get() || next > self.base {
            return Err(TimeOrder);
        }

        self.now.set(next);

        Ok(())
    }

    /// A time after the base time, or before it for a negative length.
    pub(crate) fn after_base(&self, span: Span) -> Timestamp {
        before(self.base, Span(-span.0))
    }
}

impl Clock for Past {
    fn now(&self) -> Timestamp {
        self.now.get()
    }
}

impl Identifiers for Past {
    fn next(&self) -> Uuid {
        let number = self.identifiers.get();
        // The counter takes the place of the random part, so the order of the
        // identifiers is the order of creation.
        let mut counter = [0; 10];

        counter[2..].copy_from_slice(&number.to_be_bytes());
        self.identifiers.set(number + 1);

        // No sample has a date before 1970.
        let millis = u64::try_from(self.now.get().unix_millis()).unwrap_or_default();

        Builder::from_unix_timestamp_millis(millis, &counter).into_uuid()
    }
}

fn before(base: Timestamp, span: Span) -> Timestamp {
    Timestamp::from_unix_millis(base.unix_millis() - span.0)
}

/// The times of the events in a log follow their numbers.
#[derive(Debug, Error)]
#[error("a sample must do its steps in the order of their times, and none after the base time")]
pub(crate) struct TimeOrder;

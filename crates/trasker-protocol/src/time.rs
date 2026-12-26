use jiff::Timestamp as Instant;
use thiserror::Error;
use trasker_domain::Timestamp;

/// Reads a time in a request. It can have any offset.
///
/// # Errors
///
/// Refuses each other text. It also refuses a time without an offset, because no
/// one can know its time zone, and a time with the name of a zone, because the
/// name can contradict the offset.
pub fn time_from_text(text: &str) -> Result<Timestamp, TimeError> {
    if text.contains('[') {
        return Err(TimeError);
    }

    let instant: Instant = text.parse().map_err(|_| TimeError)?;

    Ok(Timestamp::from_unix_millis(instant.as_millisecond()))
}

/// Writes a time for a reply, in UTC, such as `2026-12-31T16:00:00.000Z`. It
/// gives nothing for a time that no calendar has.
#[must_use]
pub fn time_to_text(time: Timestamp) -> Option<String> {
    let instant = Instant::from_millisecond(time.unix_millis()).ok()?;

    Some(instant.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
}

/// Writes the length of a period, in the largest unit that fits, such as
/// `2 minutes`. The clock of a computer can move back, so an end before the start
/// counts as no time.
#[must_use]
pub fn length_to_text(start: Timestamp, end: Timestamp) -> String {
    const MINUTE: i64 = 60_000;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;

    let millis = end.unix_millis().saturating_sub(start.unix_millis());
    let (number, unit) = match millis {
        ..MINUTE => return "less than a minute".to_owned(),
        MINUTE..HOUR => (millis / MINUTE, "minute"),
        HOUR..DAY => (millis / HOUR, "hour"),
        DAY.. => (millis / DAY, "day"),
    };
    let plural = if number == 1 { "" } else { "s" };

    format!("{number} {unit}{plural}")
}

/// The text is not an exact time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("must be a time with an offset, such as 2026-12-31T17:00:00+01:00")]
pub struct TimeError;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_can_have_any_offset_and_becomes_utc() {
        for (text, utc) in [
            ("2026-12-31T17:00:00+01:00", "2026-12-31T16:00:00.000Z"),
            ("2026-12-31T16:00:00Z", "2026-12-31T16:00:00.000Z"),
            ("2026-12-31T16:00:00.123Z", "2026-12-31T16:00:00.123Z"),
            ("2026-12-31T20:30:00-05:30", "2027-01-01T02:00:00.000Z"),
        ] {
            let time = time_from_text(text).unwrap();

            assert_eq!(time_to_text(time).as_deref(), Some(utc), "{text}");
            assert_eq!(time_from_text(utc), Ok(time));
        }
    }

    #[test]
    fn a_time_that_is_not_exact_is_refused() {
        for text in [
            "",
            "2026-12-31",
            "2026-12-31T17:00:00",
            "2026-12-31 17:00",
            "2026-02-30T17:00:00Z",
            "2026-12-31T17:00:00-05:00[Europe/Paris]",
            "tomorrow",
            "1800000000000",
        ] {
            assert_eq!(time_from_text(text), Err(TimeError), "{text}");
        }
    }

    #[test]
    fn a_length_uses_the_largest_unit_that_fits() {
        for (seconds, expected) in [
            (-5, "less than a minute"),
            (59, "less than a minute"),
            (60, "1 minute"),
            (150, "2 minutes"),
            (3_600, "1 hour"),
            (86_399, "23 hours"),
            (172_800, "2 days"),
        ] {
            let start = Timestamp::from_unix_millis(0);
            let end = Timestamp::from_unix_millis(seconds * 1_000);

            assert_eq!(length_to_text(start, end), expected);
        }
    }

    #[test]
    fn a_time_that_no_calendar_has_gives_no_text() {
        assert_eq!(time_to_text(Timestamp::from_unix_millis(i64::MAX)), None);
    }
}

//! Times in the time zone of the user.

use jiff::{Timestamp as Instant, ZonedDateTime, civil::Date, tz::TimeZone};
use trasker_domain::Timestamp;
use trasker_protocol::{length_to_text, time_from_text, time_to_text};

const PERMITTED: &str = "it must be a date, such as 2026-12-31, or a time with an offset, such as \
                         2026-12-31T17:00:00+01:00";

/// Reads a date or a time in an argument, and gives it in the form of a request.
/// A date becomes the end of that day.
pub(crate) fn time_argument(text: &str) -> Result<String, String> {
    time_or_date(text, ZonedDateTime::end_of_day)
}

/// The same for the end of a period. A date becomes the start of that day, so
/// `before` a date does not include the day.
pub(crate) fn time_before_argument(text: &str) -> Result<String, String> {
    time_or_date(text, ZonedDateTime::start_of_day)
}

fn time_or_date(
    text: &str,
    limit_of_day: fn(&ZonedDateTime) -> Result<ZonedDateTime, jiff::Error>,
) -> Result<String, String> {
    let time = match date(text) {
        Some(date) => time_of_day(date, limit_of_day)?,
        None => time_from_text(text).map_err(|_| PERMITTED)?,
    };

    time_to_text(time).ok_or_else(|| PERMITTED.to_owned())
}

/// The parser of `jiff` also accepts a date with a time, and ignores the time.
fn date(text: &str) -> Option<Date> {
    let date: Date = text.parse().ok()?;

    (date.to_string() == text).then_some(date)
}

fn time_of_day(
    date: Date,
    limit_of_day: fn(&ZonedDateTime) -> Result<ZonedDateTime, jiff::Error>,
) -> Result<Timestamp, String> {
    // A wrong time zone would give a wrong day, so there is no second choice.
    let zone = TimeZone::try_system().map_err(|error| {
        format!("the time zone of this computer is not known ({error}). Give a time with an offset")
    })?;
    let time = date
        .to_zoned_datetime(zone)
        .and_then(|day| limit_of_day(&day))
        .map_err(|_| PERMITTED)?;

    Ok(Timestamp::from_unix_millis(
        time.timestamp().as_millisecond(),
    ))
}

/// Says how much time passed since a time of a reply.
pub(crate) fn length_since(text: &str) -> String {
    match time_from_text(text) {
        Ok(start) => {
            let now = Timestamp::from_unix_millis(Instant::now().as_millisecond());

            length_to_text(start, now)
        }
        // A newer server can send a different form.
        Err(_) => text.to_owned(),
    }
}

/// Writes a time of a reply for a person. `time_argument` can read the result.
pub(crate) fn local_time(text: &str) -> String {
    let instant = time_from_text(text)
        .ok()
        .and_then(|time| Instant::from_millisecond(time.unix_millis()).ok());

    match instant {
        Some(instant) => instant
            .to_zoned_datetime(TimeZone::system())
            .strftime("%Y-%m-%dT%H:%M:%S%:z")
            .to_string(),
        // A newer server can send a different form.
        None => text.to_owned(),
    }
}

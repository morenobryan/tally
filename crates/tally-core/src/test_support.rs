//! Helpers for tests in this crate and in crates that depend on it.

use jiff::tz::TimeZone;

use crate::time::{LocalDate, Timestamp};

/// Builds a calendar date from its year, month, and day.
#[must_use]
pub const fn date(y: i16, m: i8, d: i8) -> LocalDate {
    jiff::civil::date(y, m, d)
}

/// Builds an instant at `hour`:`minute` UTC on `date`.
///
/// # Panics
///
/// Panics only if the conversion to UTC fails, which cannot happen for a valid
/// date with an hour and minute in range.
#[must_use]
#[allow(clippy::expect_used)]
pub fn ts_within(date: LocalDate, hour: i8, minute: i8) -> Timestamp {
    date.at(hour, minute, 0, 0)
        .to_zoned_datetime(TimeZone::UTC)
        .expect("UTC civil datetimes are unambiguous")
        .timestamp()
}

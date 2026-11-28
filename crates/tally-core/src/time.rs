//! Shared instants and calendar dates, plus the clock port.

use jiff::tz::TimeZone;

/// An instant in UTC with nanosecond precision.
pub type Timestamp = jiff::Timestamp;

/// A local calendar date with no timezone attached.
pub type LocalDate = jiff::civil::Date;

/// The source of the current instant and the current local civil date.
///
/// `today` is recomputed on every call so a long-lived clock cannot serve a
/// stale date across midnight.
pub trait Clock: Send + Sync {
    /// Returns the current instant in UTC.
    fn now_utc(&self) -> Timestamp;

    /// Returns the local date and its timezone for an already-sampled instant.
    /// The pair must agree so calendar arithmetic can use the same zone.
    fn local_calendar(&self, instant: Timestamp) -> (LocalDate, TimeZone);

    /// Returns the current civil date in the machine's local timezone.
    fn today(&self) -> LocalDate {
        self.local_calendar(self.now_utc()).0
    }
}

/// A clock backed by the operating system.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_utc(&self) -> Timestamp {
        Timestamp::now()
    }

    fn local_calendar(&self, instant: Timestamp) -> (LocalDate, TimeZone) {
        let zone = TimeZone::system();
        (instant.to_zoned_datetime(zone.clone()).date(), zone)
    }
}

/// A clock frozen at an instant and a local date, for tests.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixedClock {
    /// The instant returned by [`Clock::now_utc`].
    pub now: Timestamp,
    /// The date returned by [`Clock::today`].
    pub date: LocalDate,
}

#[cfg(any(test, feature = "test-support"))]
impl FixedClock {
    /// Creates a clock at 09:00 UTC on `date`, whose local date is also `date`.
    ///
    /// # Panics
    ///
    /// Panics only if `date` cannot form an instant at 09:00 UTC, which no
    /// valid [`LocalDate`] can trigger.
    #[must_use]
    #[allow(clippy::expect_used)]
    pub fn at(date: LocalDate) -> Self {
        let now = date
            .at(9, 0, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .expect("UTC civil datetimes are unambiguous")
            .timestamp();
        Self { now, date }
    }

    /// Moves the clock to `to`, whose local date is `date`.
    pub const fn advance(&mut self, to: Timestamp, date: LocalDate) {
        self.now = to;
        self.date = date;
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Clock for FixedClock {
    fn now_utc(&self) -> Timestamp {
        self.now
    }

    fn local_calendar(&self, _instant: Timestamp) -> (LocalDate, TimeZone) {
        (self.date, TimeZone::UTC)
    }
}

#[cfg(test)]
mod tests {
    use super::{Clock, FixedClock, SystemClock, Timestamp};
    use crate::test_support::{date, ts_within};

    #[test]
    fn today_is_recomputed_across_midnight_and_never_cached() {
        let mut clock = FixedClock {
            now: ts_within(date(2026, 11, 25), 23, 59),
            date: date(2026, 11, 25),
        };
        assert_eq!(clock.today(), date(2026, 11, 25));
        clock.advance(ts_within(date(2026, 11, 26), 0, 1), date(2026, 11, 26));
        assert_eq!(clock.today(), date(2026, 11, 26));
    }

    #[test]
    fn fixed_clock_at_uses_nine_utc_and_the_same_local_date() {
        let clock = FixedClock::at(date(2026, 11, 25));
        assert_eq!(clock.now_utc(), ts_within(date(2026, 11, 25), 9, 0));
        assert_eq!(clock.today(), date(2026, 11, 25));
    }

    #[test]
    fn fixed_clock_advance_updates_both_now_and_date() {
        let mut clock = FixedClock::at(date(2026, 11, 25));
        let to: Timestamp = ts_within(date(2026, 12, 1), 7, 30);
        clock.advance(to, date(2026, 12, 1));
        assert_eq!(clock.now_utc(), to);
        assert_eq!(clock.today(), date(2026, 12, 1));
    }

    #[test]
    fn system_clock_today_is_local_civil_date() {
        let clock = SystemClock;
        let now = ts_within(date(2026, 11, 25), 23, 59);
        let expected = now.to_zoned_datetime(jiff::tz::TimeZone::system()).date();
        assert_eq!(clock.local_calendar(now).0, expected);
    }
}

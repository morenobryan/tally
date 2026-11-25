//! Shared instants and calendar dates, plus the clock port.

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

    /// Returns the current civil date in the machine's local timezone.
    fn today(&self) -> LocalDate;
}

/// A clock backed by the operating system.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_utc(&self) -> Timestamp {
        Timestamp::now()
    }

    fn today(&self) -> LocalDate {
        jiff::ZonedDateTime::now().date()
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

    fn today(&self) -> LocalDate {
        self.date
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
        let now = clock.now_utc();
        let expected = now.to_zoned_datetime(jiff::tz::TimeZone::system()).date();
        let today = clock.today();
        let yesterday = expected.yesterday().unwrap();
        let tomorrow = expected.tomorrow().unwrap();
        assert!(
            today == expected || today == yesterday || today == tomorrow,
            "today {today} is more than one day from the local date {expected} \
             of the sampled instant"
        );
    }
}

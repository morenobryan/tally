//! Shared instants and calendar dates, plus the clock port.

use jiff::ToSpan as _;
use jiff::civil::Weekday;
use jiff::tz::TimeZone;

/// An instant in UTC with nanosecond precision.
pub type Timestamp = jiff::Timestamp;

/// A local calendar date with no timezone attached.
pub type LocalDate = jiff::civil::Date;

/// Returns the Monday that starts the week containing `date`.
///
/// Weeks are Monday-first. The calculation is pure civil-date arithmetic, so a
/// daylight-saving transition cannot shorten or lengthen a week.
#[must_use]
pub fn week_start(date: LocalDate) -> LocalDate {
    let days_since_monday = match date.weekday() {
        Weekday::Monday => 0,
        Weekday::Tuesday => 1,
        Weekday::Wednesday => 2,
        Weekday::Thursday => 3,
        Weekday::Friday => 4,
        Weekday::Saturday => 5,
        Weekday::Sunday => 6,
    };
    date.saturating_sub(days_since_monday.days())
}

/// Returns the seven civil dates from Monday `start` through Sunday.
///
/// `start` is returned as the first element unchanged. The result is a civil
/// calendar sequence; no timezone or daylight-saving rule applies.
#[must_use]
pub fn week_days(start: LocalDate) -> [LocalDate; 7] {
    let mut days = [start; 7];
    let mut date = start;
    for slot in &mut days {
        *slot = date;
        date = date.saturating_add(1.day());
    }
    days
}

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
    use super::{Clock, FixedClock, SystemClock, Timestamp, week_days, week_start};
    use crate::test_support::{date, ts_within};
    use jiff::ToSpan as _;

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

    #[test]
    fn week_start_is_monday_for_a_mid_week_date() {
        // Wednesday 2026-12-02 starts the week on Monday 2026-11-30.
        assert_eq!(week_start(date(2026, 12, 2)), date(2026, 11, 30));
        assert_eq!(week_days(date(2026, 11, 30))[0], date(2026, 11, 30));
        assert_eq!(week_days(date(2026, 11, 30))[6], date(2026, 12, 6));
    }

    #[test]
    fn week_start_keeps_monday_itself() {
        assert_eq!(week_start(date(2026, 11, 30)), date(2026, 11, 30));
    }

    #[test]
    fn week_start_goes_back_six_days_for_sunday() {
        assert_eq!(week_start(date(2026, 11, 29)), date(2026, 11, 23));
    }

    #[test]
    fn week_start_crosses_a_month_and_a_year_boundary() {
        // Tuesday 2026-12-01 belongs to the week starting Monday 2026-11-30.
        assert_eq!(week_start(date(2026, 12, 1)), date(2026, 11, 30));
        // Thursday 2026-01-01 belongs to the week starting Monday 2025-12-29.
        assert_eq!(week_start(date(2026, 1, 1)), date(2025, 12, 29));
        assert_eq!(
            week_days(date(2025, 12, 29)),
            [
                date(2025, 12, 29),
                date(2025, 12, 30),
                date(2025, 12, 31),
                date(2026, 1, 1),
                date(2026, 1, 2),
                date(2026, 1, 3),
                date(2026, 1, 4),
            ]
        );
    }

    #[test]
    fn week_days_span_dst_days_as_plain_civil_dates() {
        // US spring forward 2026-03-08 is a Sunday in this week.
        let spring = week_days(week_start(date(2026, 3, 8)));
        assert_eq!(spring[0], date(2026, 3, 2));
        assert_eq!(spring[6], date(2026, 3, 8));
        for (index, day) in spring.iter().enumerate() {
            let expected =
                date(2026, 3, 2).saturating_add(i64::try_from(index).unwrap_or(0).days());
            assert_eq!(*day, expected);
        }

        // US fall back 2026-11-01 is also a Sunday.
        let fall = week_days(week_start(date(2026, 11, 1)));
        assert_eq!(fall[0], date(2026, 10, 26));
        assert_eq!(fall[6], date(2026, 11, 1));
    }
}

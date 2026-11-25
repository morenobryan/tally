//! Calendar arithmetic over local civil dates.
//!
//! Working days are Monday through Friday. There is no holiday calendar in v1,
//! and every calculation operates on civil dates, never instants, so daylight
//! saving transitions cannot add or remove days.

use jiff::ToSpan;
use jiff::civil::Weekday;

use crate::time::LocalDate;

/// Returns whether `d` is a working day: Monday through Friday.
#[must_use]
pub fn is_working_day(d: LocalDate) -> bool {
    !matches!(d.weekday(), Weekday::Saturday | Weekday::Sunday)
}

/// Returns the date `n` working days after `from`.
///
/// Saturdays and Sundays are skipped; no holiday calendar applies. `n = 0`
/// returns `from` unchanged.
#[must_use]
pub fn add_working_days(from: LocalDate, n: u32) -> LocalDate {
    let mut date = from;
    let mut added = 0;
    while added < n {
        date = date.saturating_add(1.day());
        if is_working_day(date) {
            added += 1;
        }
    }
    date
}

/// Parses a three-letter English weekday abbreviation such as `mon` or `fri`.
///
/// Matching is case-insensitive. Anything else, including a trailing or
/// leading space, is rejected.
#[must_use]
pub fn parse_weekday(s: &str) -> Option<Weekday> {
    match s.to_ascii_lowercase().as_str() {
        "mon" => Some(Weekday::Monday),
        "tue" => Some(Weekday::Tuesday),
        "wed" => Some(Weekday::Wednesday),
        "thu" => Some(Weekday::Thursday),
        "fri" => Some(Weekday::Friday),
        "sat" => Some(Weekday::Saturday),
        "sun" => Some(Weekday::Sunday),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{add_working_days, is_working_day, parse_weekday};
    use crate::test_support::date;
    use jiff::civil::Weekday;

    #[test]
    fn working_days_skip_weekends() {
        let fri = date(2026, 11, 27); // Friday
        assert_eq!(add_working_days(fri, 1), date(2026, 11, 30));
        assert_eq!(add_working_days(fri, 2), date(2026, 12, 1));
        assert!(!is_working_day(date(2026, 11, 28)));
    }

    #[test]
    fn dst_days_are_still_single_civil_days() {
        // US spring forward 2026-03-08 and fall back 2026-11-01
        let spring = date(2026, 3, 7);
        assert_eq!(add_working_days(spring, 1), date(2026, 3, 9));
        let fall = date(2026, 10, 30);
        assert_eq!(add_working_days(fall, 1), date(2026, 11, 2));
    }

    #[test]
    fn zero_working_days_returns_the_input_even_on_a_weekend() {
        let sat = date(2026, 11, 28);
        assert_eq!(add_working_days(sat, 0), sat);
    }

    #[test]
    fn parses_three_letter_weekdays_case_insensitively() {
        assert_eq!(parse_weekday("fri"), Some(Weekday::Friday));
        assert_eq!(parse_weekday("MON"), Some(Weekday::Monday));
        assert_eq!(parse_weekday("sun"), Some(Weekday::Sunday));
        assert!(parse_weekday("friday").is_none());
        assert!(parse_weekday(" fri").is_none());
        assert!(parse_weekday("").is_none());
    }
}

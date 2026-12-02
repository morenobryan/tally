//! The user's preferred interface language.

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use objc2_foundation::{
    NSDate, NSDateFormatter, NSDateFormatterStyle, NSLocale, NSString, NSTimeZone,
};

/// The first entry of `NSLocale.preferredLanguages` (e.g. `"pt-BR"`), or `None`.
#[must_use]
pub fn preferred_language() -> Option<String> {
    NSLocale::preferredLanguages()
        .firstObject()
        .map(|language| language.to_string())
}

/// Formats a civil date using the operating system's regional short-date format.
#[must_use]
pub fn format_date(date: Date) -> String {
    SHORT_FORMATTER.with(|formatter| format_with_formatter(date, formatter))
}

/// Formats the month and year using the system's regional conventions.
#[must_use]
pub fn format_month_year(date: Date) -> String {
    MONTH_FORMATTER.with(|formatter| format_with_formatter(date, formatter))
}

/// Formats a civil date as a full date according to macOS regional settings.
#[must_use]
pub fn format_date_full(date: Date) -> String {
    FULL_FORMATTER.with(|formatter| format_with_formatter(date, formatter))
}

/// Formats a month and day in the system's preferred order.
#[must_use]
pub fn format_month_day(date: Date) -> String {
    MONTH_DAY_FORMATTER.with(|formatter| format_with_formatter(date, formatter))
}

/// Parses a date in the operating system's regional short-date format.
#[must_use]
pub fn parse_date(input: &str) -> Option<Date> {
    SHORT_FORMATTER.with(|formatter| parse_with_formatter(input, formatter))
}

thread_local! {
    static SHORT_FORMATTER: objc2::rc::Retained<NSDateFormatter> = formatter(&NSLocale::autoupdatingCurrentLocale());
    static FULL_FORMATTER: objc2::rc::Retained<NSDateFormatter> = {
        let formatter = formatter(&NSLocale::autoupdatingCurrentLocale());
        formatter.setDateStyle(NSDateFormatterStyle::FullStyle);
        formatter
    };
    static MONTH_DAY_FORMATTER: objc2::rc::Retained<NSDateFormatter> = {
        let formatter = formatter(&NSLocale::autoupdatingCurrentLocale());
        formatter.setLocalizedDateFormatFromTemplate(&NSString::from_str("MMMd"));
        formatter
    };
    static MONTH_FORMATTER: objc2::rc::Retained<NSDateFormatter> = {
        let formatter = formatter(&NSLocale::autoupdatingCurrentLocale());
        formatter.setLocalizedDateFormatFromTemplate(&NSString::from_str("yMMMM"));
        formatter
    };
}

fn formatter(locale: &NSLocale) -> objc2::rc::Retained<NSDateFormatter> {
    let formatter = NSDateFormatter::new();
    formatter.setLocale(Some(locale));
    formatter.setDateStyle(NSDateFormatterStyle::ShortStyle);
    formatter.setTimeStyle(NSDateFormatterStyle::NoStyle);
    formatter.setTimeZone(Some(&NSTimeZone::timeZoneForSecondsFromGMT(0)));
    formatter.setLenient(false);
    formatter
}

fn format_with_formatter(date: Date, formatter: &NSDateFormatter) -> String {
    let Ok(zoned) = date.at(12, 0, 0, 0).to_zoned_datetime(TimeZone::UTC) else {
        return date.to_string();
    };
    #[allow(
        clippy::cast_precision_loss,
        reason = "civil dates are well within the exact integer range of f64"
    )]
    let seconds = zoned.timestamp().as_second() as f64;
    let date = NSDate::dateWithTimeIntervalSince1970(seconds);
    formatter.stringFromDate(&date).to_string()
}

fn parse_with_formatter(input: &str, formatter: &NSDateFormatter) -> Option<Date> {
    let date = formatter.dateFromString(&NSString::from_str(input.trim()))?;
    let instant = date.timeIntervalSince1970();
    if !instant.is_finite() {
        return None;
    }
    #[allow(
        clippy::cast_possible_truncation,
        reason = "NSDate intervals are bounded by Jiff's checked timestamp constructor"
    )]
    let timestamp = Timestamp::from_second(instant as i64).ok()?;
    let result = timestamp.to_zoned_datetime(TimeZone::UTC).date();
    // Reject partial parses and impossible dates; tolerate ordinary padding differences.
    let canonical = formatter.stringFromDate(&date).to_string();
    let actual = normalize_date(input);
    let expected = normalize_date(&canonical);
    if actual != expected && !equivalent_year(&actual, &expected, result.year()) {
        return None;
    }
    Some(result)
}

fn equivalent_year(actual: &[String], expected: &[String], year: i16) -> bool {
    if actual.len() != expected.len() {
        return false;
    }
    let full = year.to_string();
    let short = (year % 100).to_string();
    let mut expanded = false;
    for (given, standard) in actual.iter().zip(expected) {
        if given == standard {
            continue;
        }
        if !expanded && given == &full && standard == &short {
            expanded = true;
        } else {
            return false;
        }
    }
    expanded
}

fn normalize_date(input: &str) -> Vec<String> {
    input
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(|part| {
            part.parse::<u32>()
                .map_or_else(|_| part.to_lowercase(), |n| n.to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn localized_formats_round_trip_and_respect_order() {
        let date = jiff::civil::date(2026, 12, 18);
        for (locale, first) in [("en_US", "12"), ("de_DE", "18"), ("pt_BR", "18")] {
            let locale = NSLocale::localeWithLocaleIdentifier(&NSString::from_str(locale));
            let formatter = formatter(&locale);
            let display = format_with_formatter(date, &formatter);
            assert_eq!(
                parse_with_formatter(&display, &formatter),
                Some(date),
                "{display}"
            );
            assert_eq!(
                normalize_date(&display).first().map(String::as_str),
                Some(first)
            );
            assert!(parse_with_formatter(&format!("{display} extra"), &formatter).is_none());
            let full_year = if normalize_date(&display)
                .last()
                .is_some_and(|part| part == "26")
            {
                format!("{}2026", &display[..display.len() - 2])
            } else {
                display.clone()
            };
            assert_eq!(
                parse_with_formatter(&full_year, &formatter),
                Some(date),
                "short={display}, full={full_year}"
            );
        }
    }
}

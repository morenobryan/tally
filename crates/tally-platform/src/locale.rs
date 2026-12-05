//! Dates in the system's regional formats, and parsing them back.

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use objc2_foundation::{
    NSDate, NSDateFormatter, NSDateFormatterStyle, NSLocale, NSString, NSTimeZone,
};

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

/// Formats a civil date as weekday, day and month in the order and punctuation
/// of the macOS regional settings. The year appears only when `date` is not in
/// the year of `today`; the caller owns the clock.
#[must_use]
pub fn format_weekday_date(date: Date, today: Date) -> String {
    if date.year() == today.year() {
        WEEKDAY_FORMATTER.with(|formatter| format_with_formatter(date, formatter))
    } else {
        WEEKDAY_YEAR_FORMATTER.with(|formatter| format_with_formatter(date, formatter))
    }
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
    static WEEKDAY_FORMATTER: objc2::rc::Retained<NSDateFormatter> = weekday_formatter(&NSLocale::autoupdatingCurrentLocale(), false);
    static WEEKDAY_YEAR_FORMATTER: objc2::rc::Retained<NSDateFormatter> = weekday_formatter(&NSLocale::autoupdatingCurrentLocale(), true);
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

fn weekday_formatter(locale: &NSLocale, with_year: bool) -> objc2::rc::Retained<NSDateFormatter> {
    let formatter = formatter(locale);
    let template = if with_year { "EEEEdMMMMy" } else { "EEEEdMMMM" };
    formatter.setLocalizedDateFormatFromTemplate(&NSString::from_str(template));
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
    if !year_is_written_out(input, &formatter.dateFormat().to_string()) {
        return None;
    }
    // Reject partial parses and impossible dates; tolerate ordinary padding differences.
    let canonical = formatter.stringFromDate(&date).to_string();
    let actual = normalize_date(input);
    let expected = normalize_date(&canonical);
    if actual != expected && !equivalent_year(&actual, &expected, result.year()) {
        return None;
    }
    Some(result)
}

/// Whether `input` writes its year with four digits, or with two where the
/// regional format itself uses a two-digit year (`yy`).
///
/// `NSDateFormatter` reads any digit run as a year, so deleting one digit of
/// `06.12.26` under `dd.MM.yy` gave year 2, and `06/12/202` under `dd/MM/y`
/// gave year 202; both round-trip through the formatter, so only the digit
/// count tells them apart. Input whose parts do not line up with the format's
/// fields is refused too.
fn year_is_written_out(input: &str, format: &str) -> bool {
    let fields = alphanumeric_runs(format);
    let parts = alphanumeric_runs(input);
    if fields.len() != parts.len() {
        return false;
    }
    let mut years = fields
        .iter()
        .zip(&parts)
        .filter(|(field, _)| field.chars().all(|ch| ch == 'y'))
        .peekable();
    if years.peek().is_none() {
        return false;
    }
    years.all(|(field, part)| {
        let digits = part.chars().all(|ch| ch.is_ascii_digit());
        let full = part.len() == 4 && !part.starts_with('0');
        let short = *field == "yy" && part.len() == 2;
        digits && (full || short)
    })
}

/// The runs of letters and digits in `text`, as `normalize_date` splits it.
fn alphanumeric_runs(text: &str) -> Vec<&str> {
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect()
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

    fn parse_in(locale: &str, input: &str) -> Option<Date> {
        let locale = NSLocale::localeWithLocaleIdentifier(&NSString::from_str(locale));
        parse_with_formatter(input, &formatter(&locale))
    }

    fn weekday_in(locale: &str, date: Date, with_year: bool) -> String {
        let locale = NSLocale::localeWithLocaleIdentifier(&NSString::from_str(locale));
        format_with_formatter(date, &weekday_formatter(&locale, with_year))
    }

    #[test]
    fn the_weekday_date_drops_the_year_in_the_current_year() {
        let text = weekday_in("en_US", jiff::civil::date(2026, 12, 5), false);
        assert_eq!(text, "Saturday, December 5");
    }

    #[test]
    fn the_weekday_date_keeps_the_year_in_other_years() {
        let text = weekday_in("en_US", jiff::civil::date(2027, 1, 2), true);
        assert_eq!(text, "Saturday, January 2, 2027");
    }

    #[test]
    fn the_weekday_date_follows_the_region_order() {
        let text = weekday_in("pt_BR", jiff::civil::date(2026, 12, 5), false);
        assert_eq!(text, "sábado, 5 de dezembro");
    }

    #[test]
    fn a_shortened_year_is_refused_in_every_regional_format() {
        // Deleting one digit of the year used to file the task in year 2
        // (`yy` formats) or year 202 (`y` formats).
        for (locale, short) in [
            ("de_DE", "06.12.2"),   // dd.MM.yy
            ("de_CH", "06.12.2"),   // dd.MM.yy
            ("it_IT", "06/12/2"),   // dd/MM/yy
            ("es_ES", "6/12/2"),    // d/M/yy
            ("en_US", "12/6/2"),    // M/d/yy
            ("en_GB", "06/12/202"), // dd/MM/y
            ("pt_BR", "06/12/202"), // dd/MM/y
            ("fr_FR", "06/12/202"), // dd/MM/y
            ("nl_NL", "06-12-202"), // dd-MM-y
            ("ru_RU", "06.12.202"), // dd.MM.y
            ("fi_FI", "6.12.202"),  // d.M.y
            ("pl_PL", "6.12.20"),   // d.MM.y: two digits where the format has a full year
            ("ja_JP", "202/12/06"), // y/MM/dd
            ("sv_SE", "26-12-06"),  // y-MM-dd
            ("en_US", "12/6/0026"),
            ("de_DE", "06.12.026"),
        ] {
            assert_eq!(parse_in(locale, short), None, "{locale}: {short}");
        }
    }

    #[test]
    fn written_out_years_still_parse() {
        let date = jiff::civil::date(2026, 12, 6);
        for (locale, input) in [
            ("de_DE", "06.12.26"),
            ("de_DE", "6.12.2026"),
            ("en_US", "12/6/26"),
            ("en_US", "12/06/2026"),
            ("es_ES", "06/12/26"),
            ("pt_BR", "06/12/2026"),
            ("pt_BR", "6/12/2026"),
            ("fi_FI", "06.12.2026"),
            ("ja_JP", "2026/12/6"),
            ("sv_SE", "2026-12-06"),
            ("ko_KR", "2026. 12. 6."),
        ] {
            assert_eq!(parse_in(locale, input), Some(date), "{locale}: {input}");
        }
    }

    #[test]
    fn the_year_check_follows_the_format_fields() {
        assert!(year_is_written_out("06.12.26", "dd.MM.yy"));
        assert!(year_is_written_out("06.12.2026", "dd.MM.yy"));
        assert!(!year_is_written_out("06.12.2", "dd.MM.yy"));
        assert!(!year_is_written_out("06.12.26", "dd.MM.y"));
        assert!(!year_is_written_out("06.12.0026", "dd.MM.y"));
        assert!(
            !year_is_written_out("06.12", "dd.MM.yy"),
            "parts must line up"
        );
        assert!(year_is_written_out("6 de dez de 2026", "d 'de' MMM 'de' y"));
    }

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

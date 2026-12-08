//! Recurrence rules: a pure value type and the calendar grid it defines.
//!
//! A rule plus an anchor date defines a grid of dates. Completing a recurring
//! task moves it to the first grid date strictly after the later of its due
//! date and today.

use jiff::ToSpan;
use jiff::civil::Weekday;
use serde::{Deserialize, Serialize};

use crate::calendar::parse_weekday;
use crate::day::BlockKind;
use crate::time::{LocalDate, week_start};

const MAX_DAYS_INTERVAL: u16 = 365;
const MAX_WEEKS_INTERVAL: u8 = 52;

/// A set of weekdays stored as a bitset, with Monday as bit 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WeekdaySet(u8);

const ALL_WEEKDAYS: [Weekday; 7] = [
    Weekday::Monday,
    Weekday::Tuesday,
    Weekday::Wednesday,
    Weekday::Thursday,
    Weekday::Friday,
    Weekday::Saturday,
    Weekday::Sunday,
];

const fn bit(day: Weekday) -> u8 {
    1 << day.to_monday_zero_offset()
}

impl WeekdaySet {
    /// Builds a set from a list of weekdays.
    #[must_use]
    pub fn from_days(days: &[Weekday]) -> Self {
        Self(days.iter().fold(0, |bits, d| bits | bit(*d)))
    }

    #[cfg(test)]
    pub(crate) const fn from_bits(bits: u8) -> Self {
        Self(bits & 0x7f)
    }

    /// Whether `day` is in the set.
    #[must_use]
    pub const fn contains(self, day: Weekday) -> bool {
        self.0 & bit(day) != 0
    }

    /// Whether the set has no weekdays.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 << 1 == 0
    }

    /// The weekdays in the set, Monday first.
    pub fn iter(self) -> impl Iterator<Item = Weekday> {
        ALL_WEEKDAYS.into_iter().filter(move |d| self.contains(*d))
    }
}

/// The time of day and kind of block a recurring task usually lands in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PreferredBlock {
    /// Minutes after local midnight at which the block starts.
    pub start_min: u16,
    /// The kind of block.
    pub kind: BlockKind,
}

/// How a task repeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Recurrence {
    /// Every `N` days from the anchor.
    EveryDays(u16),
    /// The listed weekdays, in every `interval`-th week counted from the anchor's week.
    EveryWeeks {
        /// Weeks between occurrences of the pattern.
        interval: u8,
        /// Weekdays that occur within a matching week.
        days: WeekdaySet,
    },
    /// A day of the month, clamped to the month's length.
    Monthly {
        /// Day of the month, 1 through 31.
        day: u8,
    },
}

const fn weekday_code(day: Weekday) -> &'static str {
    match day {
        Weekday::Monday => "mon",
        Weekday::Tuesday => "tue",
        Weekday::Wednesday => "wed",
        Weekday::Thursday => "thu",
        Weekday::Friday => "fri",
        Weekday::Saturday => "sat",
        Weekday::Sunday => "sun",
    }
}

fn weekday_name(token: &str) -> Option<Weekday> {
    let short = match token {
        "monday" => "mon",
        "tuesday" => "tue",
        "wednesday" => "wed",
        "thursday" => "thu",
        "friday" => "fri",
        "saturday" => "sat",
        "sunday" => "sun",
        other => other,
    };
    parse_weekday(short).or_else(|| weekday_name_pt(token))
}

/// A Portuguese weekday, already folded to ASCII: `seg`, `segunda`,
/// `segunda-feira`, `segundas`, … `dom`, `domingo`, `domingos`.
fn weekday_name_pt(token: &str) -> Option<Weekday> {
    let stem = token
        .strip_suffix("-feiras")
        .or_else(|| token.strip_suffix("-feira"))
        .unwrap_or(token);
    let stem = stem.strip_suffix('s').unwrap_or(stem);
    match stem {
        "seg" | "segunda" => Some(Weekday::Monday),
        "ter" | "terca" => Some(Weekday::Tuesday),
        "qua" | "quarta" => Some(Weekday::Wednesday),
        "qui" | "quinta" => Some(Weekday::Thursday),
        "sex" | "sexta" => Some(Weekday::Friday),
        "sab" | "sabado" => Some(Weekday::Saturday),
        "dom" | "domingo" => Some(Weekday::Sunday),
        _ => None,
    }
}

fn weekdays(tokens: &[&str]) -> Option<WeekdaySet> {
    let days = tokens
        .iter()
        .map(|t| weekday_name(t))
        .collect::<Option<Vec<_>>>()?;
    let set = WeekdaySet::from_days(&days);
    (!set.is_empty()).then_some(set)
}

fn ordinal(token: &str) -> Option<u8> {
    let digits = token
        .strip_suffix("st")
        .or_else(|| token.strip_suffix("nd"))
        .or_else(|| token.strip_suffix("rd"))
        .or_else(|| token.strip_suffix("th"))
        .unwrap_or(token);
    let day: u8 = digits.parse().ok()?;
    (1..=31).contains(&day).then_some(day)
}

fn monthly_tail(tokens: &[&str], default_date: LocalDate) -> Option<Recurrence> {
    let day = match tokens {
        [] => u8::try_from(default_date.day()).ok()?,
        ["on", "the", d] | ["on", d] => ordinal(d)?,
        _ => return None,
    };
    Some(Recurrence::Monthly { day })
}

fn days_interval(n: &str) -> Option<Recurrence> {
    let n: u16 = n.parse().ok()?;
    (1..=MAX_DAYS_INTERVAL)
        .contains(&n)
        .then_some(Recurrence::EveryDays(n))
}

fn weeks_interval(n: &str) -> Option<u8> {
    let interval: u8 = n.parse().ok()?;
    (1..=MAX_WEEKS_INTERVAL)
        .contains(&interval)
        .then_some(interval)
}

/// Lowercases, folds Portuguese accents to ASCII, and turns `,` and `:` into
/// spaces, so `Toda semana: sáb, dom` reads as `toda semana  sab  dom`.
fn normalize(input: &str) -> String {
    input
        .to_lowercase()
        .chars()
        .filter(|c| *c != '\u{ba}')
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' => 'a',
            'é' | 'ê' => 'e',
            'í' => 'i',
            'ó' | 'ô' | 'õ' => 'o',
            'ú' | 'ü' => 'u',
            'ç' => 'c',
            ',' | ':' => ' ',
            other => other,
        })
        .collect()
}

/// Portuguese weekdays after a weekly rule, ignoring the `e`, `na`, `no`, …
/// joining words; an empty list gives `default_days`.
fn weekdays_pt(tokens: &[&str], default_days: WeekdaySet) -> Option<WeekdaySet> {
    if tokens.is_empty() {
        return Some(default_days);
    }
    let names: Vec<&str> = tokens
        .iter()
        .copied()
        .filter(|t| {
            !matches!(
                *t,
                "e" | "na" | "no" | "nas" | "nos" | "em" | "as" | "os" | "aos"
            )
        })
        .collect();
    weekdays(&names)
}

fn monthly_tail_pt(tokens: &[&str], default_date: LocalDate) -> Option<Recurrence> {
    let day = match tokens {
        [] => u8::try_from(default_date.day()).ok()?,
        ["no", "dia", d] | ["dia" | "no", d] => ordinal(d)?,
        _ => return None,
    };
    Some(Recurrence::Monthly { day })
}

/// The Portuguese grammar of [`parse_rule`], over normalized tokens.
///
/// `a cada` reads as `cada`, `todos os` / `todas as` / `toda` as `todo`, and
/// `dias` / `semanas` / `meses` as their singular, so each shape has one arm.
fn parse_rule_pt(tokens: &[&str], default_date: LocalDate) -> Option<Recurrence> {
    let (head, rest) = match tokens {
        ["a", "cada", rest @ ..] => (Some("cada"), rest),
        ["todo" | "toda" | "todos" | "todas", "os" | "as", rest @ ..]
        | ["todo" | "toda" | "todos" | "todas", rest @ ..] => (Some("todo"), rest),
        rest => (None, rest),
    };
    let words: Vec<&str> = head
        .into_iter()
        .chain(rest.iter().map(|word| match *word {
            "dias" => "dia",
            "semanas" => "semana",
            "meses" => "mes",
            other => other,
        }))
        .collect();
    let default_days = WeekdaySet::from_days(&[default_date.weekday()]);
    match words.as_slice() {
        ["todo" | "cada", "dia"] | ["diario" | "diariamente"] => Some(Recurrence::EveryDays(1)),
        ["cada", n, "dia"] => days_interval(n),
        ["todo", "dia", d] => ordinal(d).map(|day| Recurrence::Monthly { day }),
        ["mensal" | "mensalmente", rest @ ..] | ["todo" | "cada", "mes", rest @ ..] => {
            monthly_tail_pt(rest, default_date)
        }
        ["semanal" | "semanalmente", rest @ ..] | ["todo" | "cada", "semana", rest @ ..] => {
            Some(Recurrence::EveryWeeks {
                interval: 1,
                days: weekdays_pt(rest, default_days)?,
            })
        }
        ["cada", n, "semana", rest @ ..] => Some(Recurrence::EveryWeeks {
            interval: weeks_interval(n)?,
            days: weekdays_pt(rest, default_days)?,
        }),
        ["todo", names @ ..] if !names.is_empty() => Some(Recurrence::EveryWeeks {
            interval: 1,
            days: weekdays_pt(names, WeekdaySet::default())?,
        }),
        _ => None,
    }
}

/// Parses a repeat rule such as `every 3 days` or `every 2 weeks on fri`, or
/// its Portuguese form (`a cada 3 dias`, `a cada 2 semanas na sex`).
///
/// Rule text is language-independent input, so both grammars are accepted
/// whatever the UI language. Input is case-insensitive, whitespace-tolerant,
/// and accent-insensitive (`mês`/`mes`, `sáb`/`sab`). Anything that is not in
/// the grammar, any out-of-range number, and an empty weekday set give `None`.
#[must_use]
pub fn parse_rule(input: &str, default_date: LocalDate) -> Option<Recurrence> {
    let lower = normalize(input);
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    let default_days = WeekdaySet::from_days(&[default_date.weekday()]);
    match tokens.as_slice() {
        ["daily"] | ["every", "day"] => Some(Recurrence::EveryDays(1)),
        ["weekly"] | ["every", "week"] => Some(Recurrence::EveryWeeks {
            interval: 1,
            days: default_days,
        }),
        ["monthly", rest @ ..] | ["every", "month", rest @ ..] => monthly_tail(rest, default_date),
        ["every", n, "day" | "days"] => days_interval(n),
        ["every", n, "week" | "weeks", rest @ ..] => {
            let interval = weeks_interval(n)?;
            let days = match rest {
                [] => default_days,
                names => weekdays(names.strip_prefix(&["on"]).unwrap_or(names))?,
            };
            Some(Recurrence::EveryWeeks { interval, days })
        }
        ["every", names @ ..] => Some(Recurrence::EveryWeeks {
            interval: 1,
            days: weekdays(names)?,
        }),
        names => parse_rule_pt(names, default_date),
    }
}

fn days_between(from: LocalDate, to: LocalDate) -> i64 {
    i64::from((to - from).get_days())
}

/// The first date on or after `from` whose day-of-month is `day`, clamped.
fn monthly_on_or_after(day: u8, from: LocalDate) -> LocalDate {
    let mut month_start = from.first_of_month();
    // A clamped day can only fall earlier than `from` in its own month, so the
    // next month always contains a hit.
    for _ in 0..2 {
        let target = i8::try_from(day)
            .unwrap_or(31)
            .min(month_start.days_in_month());
        let candidate = month_start
            .with()
            .day(target)
            .build()
            .unwrap_or(month_start);
        if candidate >= from {
            return candidate;
        }
        month_start = month_start.saturating_add(1.month());
    }
    from
}

/// First date on or after `from` whose weekday is in `days`.
fn weekday_on_or_after(days: WeekdaySet, from: LocalDate) -> LocalDate {
    (0..7)
        .map(|n| from.saturating_add(n.days()))
        .find(|d| days.contains(d.weekday()))
        .unwrap_or(from)
}

/// "1st", "2nd", "3rd", "4th", "11th", "21st".
#[must_use]
pub fn english_ordinal(n: u8) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

const fn weekday_short_en(day: Weekday) -> &'static str {
    match day {
        Weekday::Monday => "Mon",
        Weekday::Tuesday => "Tue",
        Weekday::Wednesday => "Wed",
        Weekday::Thursday => "Thu",
        Weekday::Friday => "Fri",
        Weekday::Saturday => "Sat",
        Weekday::Sunday => "Sun",
    }
}

impl Recurrence {
    /// The rule in English: "every day", "every 3 days", "every Mon Thu",
    /// "every 2 weeks on Fri", "monthly on the 1st".
    #[must_use]
    pub fn english_label(self) -> String {
        let names = |days: WeekdaySet| {
            days.iter()
                .map(weekday_short_en)
                .collect::<Vec<_>>()
                .join(" ")
        };
        match self {
            Self::EveryDays(1) => "every day".to_owned(),
            Self::EveryDays(n) => format!("every {n} days"),
            Self::EveryWeeks { interval: 1, days } => format!("every {}", names(days)),
            Self::EveryWeeks { interval, days } => {
                format!("every {interval} weeks on {}", names(days))
            }
            Self::Monthly { day } => format!("monthly on the {}", english_ordinal(day)),
        }
    }

    /// The stable storage form: `d:3`, `w:2:mon,thu`, or `m:15`.
    #[must_use]
    pub fn to_canonical(self) -> String {
        match self {
            Self::EveryDays(n) => format!("d:{n}"),
            Self::EveryWeeks { interval, days } => {
                let names: Vec<&str> = days.iter().map(weekday_code).collect();
                format!("w:{interval}:{}", names.join(","))
            }
            Self::Monthly { day } => format!("m:{day}"),
        }
    }

    /// Reads the storage form written by [`Self::to_canonical`].
    #[must_use]
    pub fn from_canonical(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.split(':').collect();
        match parts.as_slice() {
            ["d", n] => {
                let n: u16 = n.parse().ok()?;
                (1..=MAX_DAYS_INTERVAL)
                    .contains(&n)
                    .then_some(Self::EveryDays(n))
            }
            ["w", n, names] => {
                let interval: u8 = n.parse().ok()?;
                if !(1..=MAX_WEEKS_INTERVAL).contains(&interval) {
                    return None;
                }
                let names: Vec<&str> = names.split(',').collect();
                let days = names
                    .iter()
                    .map(|t| parse_weekday(t))
                    .collect::<Option<Vec<_>>>()?;
                let days = WeekdaySet::from_days(&days);
                (!days.is_empty()).then_some(Self::EveryWeeks { interval, days })
            }
            ["m", d] => {
                let day: u8 = d.parse().ok()?;
                (1..=31).contains(&day).then_some(Self::Monthly { day })
            }
            _ => None,
        }
    }

    /// The first date on or after `from` that fits the rule's shape, ignoring
    /// the interval. This becomes the anchor when a rule is set.
    #[must_use]
    pub fn snap(self, from: LocalDate) -> LocalDate {
        match self {
            Self::EveryDays(_) => from,
            Self::EveryWeeks { days, .. } => weekday_on_or_after(days, from),
            Self::Monthly { day } => monthly_on_or_after(day, from),
        }
    }

    /// The first grid date on or after the later of `from` and `anchor`.
    #[must_use]
    pub fn first_on_or_after(self, anchor: LocalDate, from: LocalDate) -> LocalDate {
        let start = from.max(anchor);
        match self {
            Self::EveryDays(n) => {
                let step = i64::from(n.max(1));
                let steps = (days_between(anchor, start) + step - 1) / step;
                let offset = i32::try_from(steps * step).unwrap_or(i32::MAX);
                anchor.saturating_add(offset.days())
            }
            Self::EveryWeeks { interval, days } => {
                let interval = i64::from(interval.max(1));
                let anchor_week = week_start(anchor);
                // Within one full interval cycle plus a week there is always a hit.
                (0..=interval * 7 + 7)
                    .map(|n| start.saturating_add(i32::try_from(n).unwrap_or(0).days()))
                    .find(|d| {
                        let weeks = days_between(anchor_week, week_start(*d)) / 7;
                        days.contains(d.weekday()) && weeks % interval == 0
                    })
                    .unwrap_or(start)
            }
            Self::Monthly { day } => monthly_on_or_after(day, start),
        }
    }

    /// The first grid date strictly after `after`.
    #[must_use]
    pub fn next_after(self, anchor: LocalDate, after: LocalDate) -> LocalDate {
        self.first_on_or_after(anchor, after.saturating_add(1.day()))
    }
}

#[cfg(test)]
mod tests {
    use super::{Recurrence, WeekdaySet, parse_rule};
    use crate::test_support::date;
    use crate::time::{LocalDate, week_start};
    use jiff::ToSpan;
    use jiff::civil::Weekday::{self, Friday, Monday, Thursday};
    use proptest::prelude::*;

    #[test]
    fn english_labels_cover_every_shape_and_ordinal() {
        assert_eq!(Recurrence::EveryDays(1).english_label(), "every day");
        assert_eq!(Recurrence::EveryDays(3).english_label(), "every 3 days");
        let weekly = Recurrence::EveryWeeks {
            interval: 1,
            days: WeekdaySet::from_days(&[Thursday, Monday]),
        };
        assert_eq!(weekly.english_label(), "every Mon Thu");
        let biweekly = Recurrence::EveryWeeks {
            interval: 2,
            days: WeekdaySet::from_days(&[Friday]),
        };
        assert_eq!(biweekly.english_label(), "every 2 weeks on Fri");
        for (day, ordinal) in [
            (1, "1st"),
            (2, "2nd"),
            (3, "3rd"),
            (4, "4th"),
            (11, "11th"),
            (12, "12th"),
            (13, "13th"),
            (21, "21st"),
            (22, "22nd"),
            (23, "23rd"),
        ] {
            assert_eq!(
                Recurrence::Monthly { day }.english_label(),
                format!("monthly on the {ordinal}")
            );
        }
    }

    fn weeks(interval: u8, days: &[jiff::civil::Weekday]) -> Recurrence {
        Recurrence::EveryWeeks {
            interval,
            days: WeekdaySet::from_days(days),
        }
    }

    fn examples() -> Vec<Recurrence> {
        vec![
            Recurrence::EveryDays(3),
            weeks(1, &[Monday, Thursday]),
            weeks(2, &[Friday]),
            Recurrence::Monthly { day: 1 },
        ]
    }

    #[test]
    fn a_repeated_weekday_is_named_once() {
        let day = date(2026, 12, 8);
        assert_eq!(
            parse_rule("every mon monday", day),
            Some(weeks(1, &[Monday]))
        );
        assert_eq!(
            WeekdaySet::from_days(&[Friday, Friday, Monday]),
            WeekdaySet::from_days(&[Monday, Friday])
        );
    }

    #[test]
    fn parses_the_documented_examples() {
        let d = date(2026, 12, 9);
        assert_eq!(
            parse_rule("every 3 days", d),
            Some(Recurrence::EveryDays(3))
        );
        assert_eq!(
            parse_rule("every mon thu", d),
            Some(weeks(1, &[Monday, Thursday]))
        );
        assert_eq!(
            parse_rule("every 2 weeks on fri", d),
            Some(weeks(2, &[Friday]))
        );
        assert_eq!(
            parse_rule("monthly on the 1st", d),
            Some(Recurrence::Monthly { day: 1 })
        );
        for bad in [
            "every blue moon",
            "every 0 days",
            "every 366 days",
            "every 53 weeks",
            "monthly on the 32nd",
        ] {
            assert_eq!(parse_rule(bad, d), None, "{bad}");
        }
    }

    #[test]
    fn parses_defaults_and_variants() {
        let wed = date(2026, 12, 9);
        assert_eq!(parse_rule("Daily", wed), Some(Recurrence::EveryDays(1)));
        assert_eq!(parse_rule("every day", wed), Some(Recurrence::EveryDays(1)));
        assert_eq!(
            parse_rule("  EVERY   week ", wed),
            Some(weeks(1, &[Weekday::Wednesday]))
        );
        assert_eq!(
            parse_rule("weekly", wed),
            Some(weeks(1, &[Weekday::Wednesday]))
        );
        assert_eq!(
            parse_rule("every Monday, Thursday", wed),
            Some(weeks(1, &[Monday, Thursday]))
        );
        assert_eq!(
            parse_rule("every 2 weeks", wed),
            Some(weeks(2, &[Weekday::Wednesday]))
        );
        assert_eq!(
            parse_rule("monthly", wed),
            Some(Recurrence::Monthly { day: 9 })
        );
        assert_eq!(
            parse_rule("every month on 22nd", wed),
            Some(Recurrence::Monthly { day: 22 })
        );
        assert_eq!(parse_rule("every 2 weeks on", wed), None);
        assert_eq!(parse_rule("", wed), None);
    }

    #[test]
    fn parses_portuguese_rules() {
        use jiff::civil::Weekday::{Saturday, Sunday, Wednesday};
        let wed = date(2026, 12, 9);
        let cases = [
            ("a cada 3 dias", Recurrence::EveryDays(3)),
            ("cada 2 dias", Recurrence::EveryDays(2)),
            ("todo dia", Recurrence::EveryDays(1)),
            ("Todos os dias", Recurrence::EveryDays(1)),
            ("diariamente", Recurrence::EveryDays(1)),
            ("a cada dia", Recurrence::EveryDays(1)),
            ("toda seg qui", weeks(1, &[Monday, Thursday])),
            ("toda seg e qui", weeks(1, &[Monday, Thursday])),
            ("todo sáb", weeks(1, &[Saturday])),
            (
                "toda terça e ter",
                weeks(1, &[jiff::civil::Weekday::Tuesday]),
            ),
            ("todo sab e dom", weeks(1, &[Saturday, Sunday])),
            ("todos os domingos", weeks(1, &[Sunday])),
            ("toda segunda-feira e sexta", weeks(1, &[Monday, Friday])),
            ("toda semana: sáb e dom", weeks(1, &[Saturday, Sunday])),
            ("toda semana", weeks(1, &[Wednesday])),
            ("semanal", weeks(1, &[Wednesday])),
            ("a cada semana na sex", weeks(1, &[Friday])),
            ("a cada 2 semanas na sex", weeks(2, &[Friday])),
            ("a cada 2 semanas: sex", weeks(2, &[Friday])),
            (
                "a cada 3 semanas: seg, qua e sex",
                weeks(3, &[Monday, Wednesday, Friday]),
            ),
            ("a cada 2 semanas", weeks(2, &[Wednesday])),
            ("todo mês no dia 1", Recurrence::Monthly { day: 1 }),
            ("todo mes no dia 15", Recurrence::Monthly { day: 15 }),
            ("TODO MÊS DIA 31", Recurrence::Monthly { day: 31 }),
            ("todo dia 5", Recurrence::Monthly { day: 5 }),
            ("mensal", Recurrence::Monthly { day: 9 }),
            ("todo mês", Recurrence::Monthly { day: 9 }),
            ("mensalmente no dia 20", Recurrence::Monthly { day: 20 }),
        ];
        for (text, rule) in cases {
            assert_eq!(parse_rule(text, wed), Some(rule), "{text}");
        }
        for bad in [
            "a cada 0 dias",
            "a cada 366 dias",
            "a cada 53 semanas",
            "todo mês no dia 32",
            "toda semana: lua",
            "toda",
            "a cada 2 semanas na",
            "todo dia 0",
        ] {
            assert_eq!(parse_rule(bad, wed), None, "{bad}");
        }
    }

    #[test]
    fn canonical_round_trips() {
        for r in examples() {
            assert_eq!(Recurrence::from_canonical(&r.to_canonical()), Some(r));
        }
        assert_eq!(weeks(2, &[Monday, Thursday]).to_canonical(), "w:2:mon,thu");
        assert_eq!(Recurrence::EveryDays(3).to_canonical(), "d:3");
        assert_eq!(Recurrence::Monthly { day: 15 }.to_canonical(), "m:15");
        assert_eq!(Recurrence::from_canonical("w:2:"), None);
        assert_eq!(Recurrence::from_canonical("x:1"), None);
    }

    #[test]
    fn every_three_days_grid() {
        let a = date(2026, 12, 7);
        let r = Recurrence::EveryDays(3);
        assert_eq!(r.next_after(a, date(2026, 12, 7)), date(2026, 12, 10));
        assert_eq!(r.next_after(a, date(2026, 12, 11)), date(2026, 12, 13));
    }

    #[test]
    fn late_completion_skips_to_first_future_date() {
        let a = date(2026, 12, 7);
        let (due, today) = (date(2026, 12, 7), date(2026, 12, 12));
        assert_eq!(
            Recurrence::EveryDays(3).next_after(a, due.max(today)),
            date(2026, 12, 13)
        );
    }

    #[test]
    fn every_two_weeks_crosses_the_year() {
        let a = date(2026, 12, 25);
        assert_eq!(weeks(2, &[Friday]).next_after(a, a), date(2027, 1, 8));
    }

    #[test]
    fn monthly_31st_clamps() {
        let r = Recurrence::Monthly { day: 31 };
        let a = date(2027, 1, 31);
        assert_eq!(r.next_after(a, a), date(2027, 2, 28));
        let leap = date(2028, 1, 31);
        assert_eq!(r.next_after(leap, leap), date(2028, 2, 29));
        assert_eq!(r.next_after(a, date(2027, 2, 28)), date(2027, 3, 31));
    }

    #[test]
    fn snap_moves_to_the_next_listed_weekday() {
        let r = weeks(1, &[Monday]);
        let snapped = r.snap(date(2026, 12, 9));
        assert_eq!(snapped, date(2026, 12, 14));
        let r2 = weeks(2, &[Monday]);
        assert_eq!(r2.next_after(snapped, snapped), date(2026, 12, 28));
    }

    fn arb_rule() -> impl Strategy<Value = Recurrence> {
        prop_oneof![
            (1u16..=365).prop_map(Recurrence::EveryDays),
            (1u8..=52, 1u8..128).prop_map(|(interval, bits)| Recurrence::EveryWeeks {
                interval,
                days: WeekdaySet::from_bits(bits),
            }),
            (1u8..=31).prop_map(|day| Recurrence::Monthly { day }),
        ]
    }

    fn arb_date() -> impl Strategy<Value = LocalDate> {
        (0i32..36_500).prop_map(|n| date(2000, 1, 1).saturating_add(n.days()))
    }

    /// Checks `d` against the rule definition directly, without the grid code.
    fn on_grid(r: Recurrence, a: LocalDate, d: LocalDate) -> bool {
        if d < a {
            return false;
        }
        match r {
            Recurrence::EveryDays(n) => (d - a).get_days() % i32::from(n) == 0,
            Recurrence::EveryWeeks { interval, days } => {
                let weeks = (week_start(d) - week_start(a)).get_days() / 7;
                days.contains(d.weekday()) && weeks % i32::from(interval) == 0
            }
            Recurrence::Monthly { day } => {
                i32::from(d.day()) == i32::from(day).min(i32::from(d.days_in_month()))
            }
        }
    }

    #[test]
    fn weekly_with_mid_week_anchor_and_from_before_it() {
        // Anchor Wed 2026-12-09; every 2 weeks on Mon and Fri.
        let a = date(2026, 12, 9);
        let r = weeks(2, &[Monday, Friday]);
        // Before the anchor: first hit is Fri 12-11 (same week as the anchor).
        assert_eq!(
            r.first_on_or_after(a, date(2026, 11, 1)),
            date(2026, 12, 11)
        );
        // The Monday of the anchor week is before the anchor and never returned.
        assert_eq!(
            r.first_on_or_after(a, date(2026, 12, 7)),
            date(2026, 12, 11)
        );
        // Next week is skipped; the following Monday is two weeks on.
        assert_eq!(r.next_after(a, date(2026, 12, 11)), date(2026, 12, 21));
        assert_eq!(r.next_after(a, date(2026, 12, 21)), date(2026, 12, 25));
    }

    proptest! {
        #[test]
        fn prop_next_after_matches_the_rule_definition(
            r in arb_rule(), a in arb_date(), off in -800i32..800
        ) {
            let n = r.next_after(a, a.saturating_add(off.days()));
            prop_assert!(on_grid(r, a, n), "{r:?} {a} -> {n}");
        }

        #[test]
        fn prop_next_after_is_strictly_later_and_on_grid(
            r in arb_rule(), a in arb_date(), off in -800i32..800
        ) {
            let x = a.saturating_add(off.days());
            let n = r.next_after(a, x);
            prop_assert!(n > x);
            prop_assert!(n >= a);
            prop_assert_eq!(r.first_on_or_after(a, n), n);
        }

        #[test]
        fn prop_no_grid_date_is_skipped(
            r in arb_rule(), a in arb_date(), off in -800i32..800
        ) {
            let x = a.saturating_add(off.days());
            let n = r.next_after(a, x);
            let mut d = x.saturating_add(1.day());
            while d < n {
                prop_assert!(!on_grid(r, a, d), "{r:?} {a}: {d} is on the grid");
                d = d.saturating_add(1.day());
            }
        }

        #[test]
        fn prop_canonical_round_trip(r in arb_rule()) {
            prop_assert_eq!(Recurrence::from_canonical(&r.to_canonical()), Some(r));
        }

        #[test]
        fn prop_snap_is_idempotent(r in arb_rule(), d in arb_date()) {
            let s = r.snap(d);
            prop_assert_eq!(r.snap(s), s);
            prop_assert!(s >= d);
        }
    }
}

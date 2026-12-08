//! Capture grammar: turns one line of typed text into a [`CaptureDraft`].
//!
//! The grammar is deliberately small and deterministic. Eight sigils are
//! recognized:
//!
//! | Token | Meaning |
//! | --- | --- |
//! | `!p1`–`!p4` | priority |
//! | `/deep`, `/reactive`, `/admin` | kind |
//! | `/to:name` | assignee, resolved by person name; the name must be one token |
//! | `@work`, `@deep work` | project, resolved by name |
//! | `#ops`, `#next week` | section, resolved by name |
//! | `~today`, `~tomorrow`, `~fri`, `~2026-12-01` | due date |
//! | `^today`, `^tomorrow`, `^fri`, `^2026-12-01` | deadline |
//! | `*every 3 days`, `*weekly` | repeat rule (longest run of words that parses) |
//!
//! A token is applied only when the whole token parses; otherwise it stays in
//! the title and is reported in [`CaptureParse::rejected`]. Project, section,
//! and person tokens are applied only when [`NameResolver`] finds exactly one
//! active match; unknown and ambiguous names stay in the title. Project and
//! section names may contain spaces: after `@` or `#` the parser takes the
//! longest run of plain words (up to the next sigil) that names an entity, so
//! `@deep work notes` files "notes" in Deep work, and falls back to shorter
//! runs when a longer one names nothing. Text is never
//! silently dropped. A token starting with `~~` is markdown strikethrough: it
//! is never a due date and is never reported as rejected. A person name is a
//! single token, so a name containing whitespace cannot be addressed from
//! capture and must be delegated in triage.

use std::collections::HashSet;

use jiff::ToSpan;
use jiff::civil::Weekday;

use crate::calendar::parse_weekday;
use crate::entities::{PersonId, ProjectId, SectionId};
use crate::error::DomainError;
use crate::recurrence::{Recurrence, parse_rule};
use crate::task::{Kind, Priority};
use crate::time::LocalDate;

/// The outcome of looking up a named entity as capture text is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolved<T> {
    /// Exactly one entity carries the name.
    Unique(T),
    /// No active entity carries the name.
    NotFound,
    /// More than one entity carries the name.
    Ambiguous,
}

/// Resolves `@project`, `#section`, and `/to:person` names while keeping
/// capture pure.
///
/// Implementations compare names the same way the store does: by Unicode
/// lowercase. Anything belonging to an archived project — the project itself or
/// a section inside it — must resolve as absent so capture cannot file work
/// into a retired project.
pub trait NameResolver {
    /// Resolves a project name.
    ///
    /// An archived project resolves as [`Resolved::NotFound`].
    fn project(&self, name: &str) -> Resolved<ProjectId>;

    /// Resolves a section name, optionally scoped to `project`.
    ///
    /// Without a project the name must identify one section across every
    /// project; with a project only that project's sections are considered.
    /// A section owned by an archived project resolves as
    /// [`Resolved::NotFound`].
    fn section(&self, name: &str, project: Option<ProjectId>) -> Resolved<SectionId>;

    /// Resolves the active project owning `id`.
    ///
    /// Returns `None` when `id` is unknown or its project is archived. Capture
    /// uses this when a `#section` token appears without `@project`: the task
    /// still needs its section's project.
    fn section_project(&self, id: SectionId) -> Option<ProjectId>;

    /// Resolves a person name for `/to:name`.
    ///
    /// Unknown and ambiguous names resolve as [`Resolved::NotFound`] and
    /// [`Resolved::Ambiguous`] respectively; capture never invents a person.
    fn person(&self, name: &str) -> Resolved<PersonId>;
}

/// A task as typed, before it is validated and stored.
#[derive(Clone, PartialEq, Eq)]
pub struct CaptureDraft {
    /// The remaining text with every recognized token removed.
    pub title: String,
    /// Parsed `!p1`–`!p4`; defaults to [`Priority::P4`].
    pub priority: Priority,
    /// Parsed `/deep`, `/reactive`, or `/admin`; defaults to [`Kind::Admin`].
    pub kind: Kind,
    /// Parsed `@` project, when the name resolves uniquely.
    pub project_id: Option<ProjectId>,
    /// Parsed `#` section, when the name resolves uniquely.
    pub section_id: Option<SectionId>,
    /// Parsed `~` due date.
    pub due_on: Option<LocalDate>,
    /// Parsed `^` deadline.
    pub deadline_on: Option<LocalDate>,
    /// Parsed `/to:` assignee, when the person name resolves uniquely.
    pub assignee_id: Option<PersonId>,
    /// Parsed `*` repeat rule, e.g. `*every 3 days`.
    pub recurrence: Option<Recurrence>,
}

/// A parsed capture plus any sigil tokens the grammar did not understand.
#[derive(Clone, PartialEq, Eq)]
pub struct CaptureParse {
    /// The draft built from everything the grammar recognized.
    pub draft: CaptureDraft,
    /// Sigil tokens left in the title, in input order.
    pub rejected: Vec<String>,
}

impl core::fmt::Debug for CaptureDraft {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CaptureDraft")
            .field("priority", &self.priority)
            .field("kind", &self.kind)
            .field("project_id", &self.project_id)
            .field("section_id", &self.section_id)
            .field("due_on", &self.due_on)
            .field("deadline_on", &self.deadline_on)
            .field("assignee_id", &self.assignee_id)
            .field("recurrence", &self.recurrence)
            .finish_non_exhaustive()
    }
}

impl core::fmt::Debug for CaptureParse {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CaptureParse")
            .field("draft", &self.draft)
            .field("rejected_count", &self.rejected.len())
            .finish_non_exhaustive()
    }
}

/// Parses one line of capture text against the injected local date.
///
/// Recognized tokens are removed from the title, extra whitespace collapses to
/// single spaces, and the last token of each kind wins. `@project` is resolved
/// before `#section`, so a section token may appear on either side of its
/// project. A section that resolves without a project supplies its owning
/// project. If both dates appear and the deadline is earlier than the due date,
/// the due date is cleared so the two never contradict each other.
///
/// A `@`, `#`, or `/to:` token whose name is unknown or ambiguous stays in the
/// title and is reported in [`CaptureParse::rejected`], like any other
/// unrecognized marker.
///
/// # Errors
///
/// Returns [`DomainError::EmptyTitle`] when nothing is left after recognized
/// tokens are removed.
pub fn parse_capture(
    input: &str,
    today: LocalDate,
    resolver: &dyn NameResolver,
) -> Result<CaptureParse, DomainError> {
    parse_capture_in(input, today, resolver, None)
}

/// Parses one line of capture text, filing it in `default_project` unless the
/// line names a project of its own.
///
/// This is [`parse_capture`] for a composer that already sits inside a
/// project. An `@project` token that resolves still wins, and `#section`
/// tokens resolve against whichever project applies, so `#ops` finds the
/// default project's Ops section without repeating `@project`. The caller is
/// responsible for checking that `default_project` exists and is active.
///
/// # Errors
///
/// Returns [`DomainError::EmptyTitle`] when nothing is left after recognized
/// tokens are removed.
pub fn parse_capture_in(
    input: &str,
    today: LocalDate,
    resolver: &dyn NameResolver,
    default_project: Option<ProjectId>,
) -> Result<CaptureParse, DomainError> {
    let tokens: Vec<&str> = input.split_ascii_whitespace().collect();
    let mut consumed = HashSet::new();
    let mut priority = None;
    let mut kind = None;
    let mut project_id = None;
    let mut due_on = None;
    let mut deadline_on = None;
    let mut assignee_id = None;
    let mut sections = Vec::new();
    let mut rules = Vec::new();

    // Priority, kind, dates, projects, and people are read in one pass.
    // Sections are deferred until the pass ends so a `#section` sees an
    // `@project` token wherever that token appears in the line.
    for (index, token) in tokens.iter().enumerate() {
        match token.chars().next() {
            Some('!') => {
                if let Some(parsed) = token.get(1..).and_then(parse_priority) {
                    priority = Some(parsed);
                    consumed.insert(index);
                }
            }
            Some('/') => {
                let payload = token.get(1..).unwrap_or_default();
                if let Some(name) = parse_person(payload) {
                    // `/to:name` is one token. If a plain word follows, the
                    // token may be the first half of a multi-word name, so
                    // reject it instead of silently eating "Priya" from
                    // "/to:Priya Sharma" and leaving "Sharma" in the title.
                    let next_is_plain = next_token_is_plain(&tokens, index);
                    if !next_is_plain && let Resolved::Unique(id) = resolver.person(name) {
                        assignee_id = Some(id);
                        consumed.insert(index);
                    }
                } else if let Some(parsed) = parse_kind(payload) {
                    kind = Some(parsed);
                    consumed.insert(index);
                }
            }
            // `~~` opens markdown strikethrough, never a due date.
            Some('~') if !token.starts_with("~~") => {
                if let Some(parsed) = token.get(1..).and_then(|s| parse_date(s, today)) {
                    due_on = Some(parsed);
                    consumed.insert(index);
                }
            }
            Some('^') => {
                if let Some(parsed) = token.get(1..).and_then(|s| parse_date(s, today)) {
                    deadline_on = Some(parsed);
                    consumed.insert(index);
                }
            }
            Some('@') => {
                if let Some((last, id)) =
                    longest_name(&tokens, index, |name| resolver.project(name))
                {
                    project_id = Some(id);
                    consumed.extend(index..=last);
                }
            }
            Some('#') => sections.push(index),
            // `*emphasis*` is markdown, never a repeat rule.
            Some('*') if is_marker_token(token) => rules.push(index),
            _ => {}
        }
    }

    let recurrence = resolve_rules(&tokens, &rules, due_on.unwrap_or(today), &mut consumed);

    let project_id = project_id.or(default_project);

    // Every section is resolved against the `@project` token, never against a
    // project inferred from an earlier section. The last section to resolve
    // wins, matching the parser's last-token-wins rule. The resolver must also
    // agree about the section's owner: a missing or mismatched owner would let
    // a section from an archived (or another) project through, so such a
    // token stays in the title and is rejected.
    let (section_id, section_project) =
        resolve_sections(&tokens, &sections, project_id, resolver, &mut consumed);

    let mut words = Vec::new();
    let mut rejected = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if consumed.contains(&index) {
            continue;
        }
        if is_marker_token(token) {
            rejected.push((*token).to_owned());
        }
        words.push(*token);
    }

    if words.is_empty() {
        return Err(DomainError::EmptyTitle);
    }

    if let (Some(due), Some(deadline)) = (due_on, deadline_on)
        && deadline < due
    {
        due_on = None;
    }

    Ok(CaptureParse {
        draft: CaptureDraft {
            title: words.join(" "),
            priority: priority.unwrap_or_default(),
            kind: kind.unwrap_or_default(),
            project_id: project_id.or(section_project),
            section_id,
            due_on,
            deadline_on,
            assignee_id,
            recurrence,
        },
        rejected,
    })
}

/// Resolves the deferred `*` tokens: the longest run of words after each that
/// parses as a repeat rule, marking its tokens consumed. The date defaults to
/// the due date, which may follow the `*` token, so rules are read after the
/// main pass. The last rule wins.
fn resolve_rules(
    tokens: &[&str],
    rules: &[usize],
    default_date: LocalDate,
    consumed: &mut HashSet<usize>,
) -> Option<Recurrence> {
    let mut recurrence = None;
    for &index in rules {
        if let Some((last, rule)) = longest_name(tokens, index, |text| {
            parse_rule(text, default_date).map_or(Resolved::NotFound, Resolved::Unique)
        }) {
            recurrence = Some(rule);
            consumed.extend(index..=last);
        }
    }
    recurrence
}

/// Resolves the deferred `#section` tokens against `project_id`, marking the
/// tokens each resolved name used. The last section to resolve wins; returns
/// it and its owning project.
fn resolve_sections(
    tokens: &[&str],
    sections: &[usize],
    project_id: Option<ProjectId>,
    resolver: &dyn NameResolver,
    consumed: &mut HashSet<usize>,
) -> (Option<SectionId>, Option<ProjectId>) {
    let mut section_id = None;
    let mut section_project = None;
    for &index in sections {
        let found = longest_name(tokens, index, |name| {
            match resolver.section(name, project_id) {
                Resolved::Unique(id) => {
                    let owner = resolver.section_project(id);
                    let consistent =
                        project_id.map_or_else(|| owner.is_some(), |wanted| owner == Some(wanted));
                    if consistent {
                        Resolved::Unique((id, owner))
                    } else {
                        Resolved::NotFound
                    }
                }
                Resolved::NotFound => Resolved::NotFound,
                Resolved::Ambiguous => Resolved::Ambiguous,
            }
        });
        let Some((last, (id, owner))) = found else {
            continue;
        };
        section_id = Some(id);
        consumed.extend(index..=last);
        section_project = owner;
    }
    (section_id, section_project)
}

/// The most words a spaced `@project` or `#section` name is looked up with.
const MAX_NAME_WORDS: usize = 12;

/// Resolves the name that starts with the sigil token at `index`: its payload
/// plus the plain words after it, longest run first. Returns the index of the
/// name's last token and what it resolved to. A run that is ambiguous stops
/// the search (a shorter name would be a guess); one that names nothing falls
/// back to a shorter run.
fn longest_name<T>(
    tokens: &[&str],
    index: usize,
    resolve: impl Fn(&str) -> Resolved<T>,
) -> Option<(usize, T)> {
    let first = tokens.get(index)?.get(1..).unwrap_or_default();
    if first.is_empty() {
        return None;
    }
    let mut end = index;
    while end - index + 1 < MAX_NAME_WORDS && next_token_is_plain(tokens, end) {
        end += 1;
    }
    for last in (index..=end).rev() {
        let mut name = first.to_owned();
        for word in tokens.get(index + 1..=last).unwrap_or_default() {
            name.push(' ');
            name.push_str(word);
        }
        match resolve(&name) {
            Resolved::Unique(found) => return Some((last, found)),
            Resolved::Ambiguous => return None,
            Resolved::NotFound => {}
        }
    }
    None
}

/// Returns person name from a `/to:name` payload, case-insensitively.
fn parse_person(payload: &str) -> Option<&str> {
    let (marker, name) = payload.split_once(':')?;
    (marker.eq_ignore_ascii_case("to") && !name.is_empty()).then_some(name)
}

/// Returns whether the token after `index` is a plain word rather than a sigil.
fn next_token_is_plain(tokens: &[&str], index: usize) -> bool {
    tokens
        .get(index + 1)
        .is_some_and(|next| !is_marker_token(next))
}

/// Returns whether `token` is markdown emphasis (`*x*`, `**x`), not a rule.
fn is_emphasis(token: &str) -> bool {
    token.starts_with("**") || (token.len() > 1 && token.starts_with('*') && token.ends_with('*'))
}

/// Returns whether `token` begins with a token sigil (`!`, `/`, `~`, `^`, `*`)
/// or an entity sigil (`@` for a project, `#` for a section).
fn is_marker_token(token: &str) -> bool {
    // `~~` opens markdown strikethrough, and a `*` token that also ends in `*`
    // (or opens with `**`) is markdown emphasis, so those are plain text.
    !token.starts_with("~~")
        && !is_emphasis(token)
        && token
            .chars()
            .next()
            .is_some_and(|c| matches!(c, '!' | '/' | '~' | '^' | '@' | '#' | '*'))
}

/// Parses a `!p1`–`!p4` payload, case-insensitively.
fn parse_priority(payload: &str) -> Option<Priority> {
    match payload.to_ascii_lowercase().as_str() {
        "p1" => Some(Priority::P1),
        "p2" => Some(Priority::P2),
        "p3" => Some(Priority::P3),
        "p4" => Some(Priority::P4),
        _ => None,
    }
}

/// Parses a `/deep`, `/reactive`, or `/admin` payload, case-insensitively.
fn parse_kind(payload: &str) -> Option<Kind> {
    match payload.to_ascii_lowercase().as_str() {
        "deep" => Some(Kind::Deep),
        "reactive" => Some(Kind::Reactive),
        "admin" => Some(Kind::Admin),
        _ => None,
    }
}

/// Parses a `~` or `^` payload: a relative word, a weekday, or an ISO date.
fn parse_date(payload: &str, today: LocalDate) -> Option<LocalDate> {
    let lower = payload.to_ascii_lowercase();
    if lower == "today" {
        return Some(today);
    }
    if lower == "tomorrow" {
        return Some(today.saturating_add(1.day()));
    }
    if let Some(weekday) = parse_weekday(&lower) {
        return Some(next_weekday_inclusive(today, weekday));
    }
    parse_iso_date(payload)
}

/// Parses user-supplied date text against `today`.
///
/// Supports ISO dates, relative days and weeks, weekdays, and English month
/// names with an optional year. A yearless date resolves to its next occurrence.
/// "Next Friday" refers to Friday of the next Monday-starting calendar week.
#[must_use]
pub fn parse_date_input(input: &str, today: LocalDate) -> Option<LocalDate> {
    let input = input.trim().to_ascii_lowercase();
    if let Some(date) = parse_date(&input, today) {
        return Some(date);
    }
    let cleaned = input.replace(',', " ");
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    match words.as_slice() {
        ["day", "after", "tomorrow"] => return Some(today.saturating_add(2.days())),
        ["next", "week"] => return Some(today.saturating_add(7.days())),
        ["in", count, unit] => {
            let n: i64 = count.parse().ok()?;
            if !(1..=10_000).contains(&n) {
                return None;
            }
            return match *unit {
                "day" | "days" => today.checked_add(n.days()).ok(),
                "week" | "weeks" => today.checked_add((n * 7).days()).ok(),
                _ => None,
            };
        }
        ["next", day] => {
            let weekday = full_weekday(day)?;
            let monday = today
                .checked_sub(i64::from(today.weekday().to_monday_zero_offset()).days())
                .ok()?;
            return monday
                .checked_add((7 + i64::from(weekday.to_monday_zero_offset())).days())
                .ok();
        }
        [day] => return full_weekday(day).map(|weekday| next_weekday_inclusive(today, weekday)),
        _ => {}
    }
    let (month, day, year) = match words.as_slice() {
        [first, second] => {
            if let Some(month) = month_number(first) {
                (month, parse_day(second)?, None)
            } else {
                (month_number(second)?, parse_day(first)?, None)
            }
        }
        [month, day, year] if month_number(month).is_some() => (
            month_number(month)?,
            parse_day(day)?,
            Some(parse_year(year)?),
        ),
        [day, month, year] => (
            month_number(month)?,
            parse_day(day)?,
            Some(parse_year(year)?),
        ),
        _ => return None,
    };
    if let Some(year) = year {
        return LocalDate::new(year, month, day).ok();
    }
    // Leap days can be more than one year away; impossible month/day pairs fail.
    for offset in 0..=8_i16 {
        let year = today.year().checked_add(offset)?;
        if let Ok(date) = LocalDate::new(year, month, day)
            && date >= today
        {
            return Some(date);
        }
    }
    None
}

/// A year written out in four digits. "dec 18 2" or "dec 18 202" is a
/// shortened year, not year 2 or 202, so it is refused.
fn parse_year(word: &str) -> Option<i16> {
    if word.len() != 4 || word.starts_with('0') || !word.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    word.parse().ok()
}

fn full_weekday(word: &str) -> Option<Weekday> {
    match word {
        "monday" => Some(Weekday::Monday),
        "tuesday" => Some(Weekday::Tuesday),
        "wednesday" => Some(Weekday::Wednesday),
        "thursday" => Some(Weekday::Thursday),
        "friday" => Some(Weekday::Friday),
        "saturday" => Some(Weekday::Saturday),
        "sunday" => Some(Weekday::Sunday),
        _ => parse_weekday(word),
    }
}

fn month_number(word: &str) -> Option<i8> {
    match word.trim_end_matches('.') {
        "jan" | "january" => Some(1),
        "feb" | "february" => Some(2),
        "mar" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "may" => Some(5),
        "jun" | "june" => Some(6),
        "jul" | "july" => Some(7),
        "aug" | "august" => Some(8),
        "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "dec" | "december" => Some(12),
        _ => None,
    }
}

fn parse_day(word: &str) -> Option<i8> {
    let number = word.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let suffix = &word[number.len()..];
    if !matches!(suffix, "" | "st" | "nd" | "rd" | "th") {
        return None;
    }
    number.parse().ok()
}

/// Resolves `target` to `today` or the first matching weekday after it.
fn next_weekday_inclusive(today: LocalDate, target: Weekday) -> LocalDate {
    let offset =
        (target.to_monday_zero_offset() - today.weekday().to_monday_zero_offset()).rem_euclid(7);
    today.saturating_add(i64::from(offset).days())
}

/// Parses a strict `YYYY-MM-DD` civil date, rejecting impossible dates.
fn parse_iso_date(s: &str) -> Option<LocalDate> {
    let mut parts = s.split('-');
    let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };

    let shape_ok = year.len() == 4
        && month.len() == 2
        && day.len() == 2
        && year.bytes().all(|b| b.is_ascii_digit())
        && month.bytes().all(|b| b.is_ascii_digit())
        && day.bytes().all(|b| b.is_ascii_digit());
    if !shape_ok {
        return None;
    }

    s.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::{CaptureParse, NameResolver, Resolved, parse_capture, parse_date_input};
    use crate::entities::{PersonId, ProjectId, SectionId};
    use crate::error::DomainError;
    use crate::task::{Kind, Priority};
    use crate::test_support::{FakeResolver, date};
    use proptest::prelude::*;

    /// A resolver that returns a section whose owner does not match the
    /// capture's project, exercising the parser's consistency guard.
    struct FixedSection {
        project: ProjectId,
        section: SectionId,
        owner: Option<ProjectId>,
    }

    impl NameResolver for FixedSection {
        fn project(&self, _name: &str) -> Resolved<ProjectId> {
            Resolved::Unique(self.project)
        }

        fn section(&self, _name: &str, _project: Option<ProjectId>) -> Resolved<SectionId> {
            Resolved::Unique(self.section)
        }

        fn section_project(&self, _id: SectionId) -> Option<ProjectId> {
            self.owner
        }

        fn person(&self, _name: &str) -> Resolved<PersonId> {
            Resolved::NotFound
        }
    }

    fn parsed(input: &str) -> CaptureParse {
        let resolver = FakeResolver::empty();
        parse_capture(input, date(2026, 11, 25), &resolver).unwrap()
    }

    #[test]
    fn date_input_understands_natural_phrases_and_year_rollover() {
        let today = date(2026, 12, 2);
        for (text, expected) in [
            ("next Friday", date(2026, 12, 11)),
            ("Friday", date(2026, 12, 4)),
            ("dec 18", date(2026, 12, 18)),
            ("December 18th, 2027", date(2027, 12, 18)),
            ("18 dec", date(2026, 12, 18)),
            ("jan 5", date(2027, 1, 5)),
            ("in 2 weeks", date(2026, 12, 16)),
            ("day after tomorrow", date(2026, 12, 4)),
            ("feb 29", date(2028, 2, 29)),
        ] {
            assert_eq!(parse_date_input(text, today), Some(expected), "{text}");
        }
        for text in [
            "feb 30",
            "dec 40",
            "in -2 days",
            "dec 18 2026 extra",
            // Shortened or padded years are refused, not filed in year 2.
            "dec 18 2",
            "dec 18 26",
            "dec 18 202",
            "18 dec 2",
            "December 18th, 0026",
            "dec 18 +2026",
            "06.12.2",
        ] {
            assert_eq!(parse_date_input(text, today), None, "{text}");
        }
    }

    #[test]
    fn date_input_accepts_words_and_rejects_garbage() {
        let today = date(2026, 11, 25);
        assert_eq!(parse_date_input("today", today), Some(today));
        assert_eq!(
            parse_date_input("  tomorrow  ", today),
            Some(date(2026, 11, 26))
        );
        assert_eq!(parse_date_input("fri", today), Some(date(2026, 11, 27)));
        assert_eq!(
            parse_date_input("2026-12-01", today),
            Some(date(2026, 12, 1))
        );
        assert_eq!(parse_date_input("notaday", today), None);
        assert_eq!(parse_date_input("2026-02-30", today), None);
        assert_eq!(parse_date_input("", today), None);
    }

    #[test]
    fn parses_priority_kind_and_date() {
        let p = parsed("reply to priya !p1 /deep ~fri");
        assert_eq!(p.draft.title, "reply to priya");
        assert_eq!(p.draft.priority, Priority::P1);
        assert_eq!(p.draft.kind, Kind::Deep);
        assert_eq!(p.draft.due_on, Some(date(2026, 11, 27)));
    }

    #[test]
    fn strikethrough_tokens_are_not_due_dates() {
        let p = parsed("~~buy milk~~ ~tomorrow");
        assert_eq!(p.draft.title, "~~buy milk~~");
        assert_eq!(p.draft.due_on, Some(date(2026, 11, 26)));
        assert_eq!(p.rejected, Vec::<String>::new());

        let p = parsed("~~done~~");
        assert_eq!(p.draft.title, "~~done~~");
        assert_eq!(p.draft.due_on, None);
        assert_eq!(p.rejected, Vec::<String>::new());

        let p = parsed("~notaday");
        assert_eq!(p.rejected, vec!["~notaday".to_string()]);
    }

    #[test]
    fn unknown_tokens_stay_in_the_title() {
        let p = parsed("fix !p9 the ~notaday build");
        assert_eq!(p.draft.title, "fix !p9 the ~notaday build");
        assert_eq!(p.rejected, vec!["!p9".to_string(), "~notaday".to_string()]);
    }

    #[test]
    fn blank_capture_is_rejected() {
        let resolver = FakeResolver::empty();
        assert!(matches!(
            parse_capture(" !p1  ", date(2026, 11, 25), &resolver),
            Err(DomainError::EmptyTitle)
        ));
    }

    #[test]
    fn today_and_tomorrow_resolve_from_the_injected_date() {
        let p = parsed("ship it ~today");
        assert_eq!(p.draft.due_on, Some(date(2026, 11, 25)));
        let p = parsed("ship it ~tomorrow");
        assert_eq!(p.draft.due_on, Some(date(2026, 11, 26)));
    }

    #[test]
    fn bare_weekday_resolves_to_next_occurrence_including_today() {
        // 2026-11-25 is a Wednesday.
        assert_eq!(parsed("go ~wed").draft.due_on, Some(date(2026, 11, 25)));
        assert_eq!(parsed("go ~thu").draft.due_on, Some(date(2026, 11, 26)));
        assert_eq!(parsed("go ~fri").draft.due_on, Some(date(2026, 11, 27)));
        assert_eq!(parsed("go ~mon").draft.due_on, Some(date(2026, 11, 30)));

        // From Thursday, Wednesday is a full week away.
        let resolver = FakeResolver::empty();
        let p = parse_capture("go ~wed", date(2026, 11, 26), &resolver).unwrap();
        assert_eq!(p.draft.due_on, Some(date(2026, 12, 2)));
    }

    #[test]
    fn markers_and_payloads_are_case_insensitive() {
        let p = parsed("plan !P1 /DEEP ~FRI");
        assert_eq!(p.draft.title, "plan");
        assert_eq!(p.draft.priority, Priority::P1);
        assert_eq!(p.draft.kind, Kind::Deep);
        assert_eq!(p.draft.due_on, Some(date(2026, 11, 27)));
    }

    #[test]
    fn explicit_dates_are_taken_as_written_and_invalid_ones_are_rejected() {
        assert_eq!(
            parsed("go ~2026-12-01").draft.due_on,
            Some(date(2026, 12, 1))
        );
        // Past dates are accepted for `~`; they simply become overdue.
        assert_eq!(
            parsed("go ~1999-01-01").draft.due_on,
            Some(date(1999, 1, 1))
        );

        let p = parsed("draft ~2026-02-30");
        assert_eq!(p.draft.title, "draft ~2026-02-30");
        assert_eq!(p.draft.due_on, None);
        assert_eq!(p.rejected, vec!["~2026-02-30".to_string()]);
    }

    #[test]
    fn non_padded_or_malformed_dates_are_rejected() {
        for token in ["~2026-1-2", "~2026/12/01", "~20261201", "~2026-12-01x"] {
            let p = parsed(&format!("go {token}"));
            assert_eq!(p.draft.due_on, None, "{token} should not parse as a date");
            assert_eq!(p.rejected, vec![token.to_string()], "{token}");
        }
    }

    #[test]
    fn deadline_earlier_than_due_clears_the_due_date() {
        // R17: the deadline wins and the contradictory due date is dropped.
        let p = parsed("ship ~fri ^thu");
        assert_eq!(p.draft.due_on, None);
        assert_eq!(p.draft.deadline_on, Some(date(2026, 11, 26)));
    }

    #[test]
    fn deadline_on_the_same_day_as_due_is_kept() {
        let p = parsed("ship ~fri ^fri");
        assert_eq!(p.draft.due_on, Some(date(2026, 11, 27)));
        assert_eq!(p.draft.deadline_on, Some(date(2026, 11, 27)));
    }

    #[test]
    fn deadline_alone_sets_only_the_deadline() {
        let p = parsed("ship ^2026-12-04");
        assert_eq!(p.draft.due_on, None);
        assert_eq!(p.draft.deadline_on, Some(date(2026, 12, 4)));
    }

    #[test]
    fn last_date_token_wins() {
        assert_eq!(
            parsed("go ~mon ~fri").draft.due_on,
            Some(date(2026, 11, 27))
        );
        assert_eq!(
            parsed("go ^mon ^fri").draft.deadline_on,
            Some(date(2026, 11, 27))
        );
        assert_eq!(parsed("go !p1 !p3").draft.priority, Priority::P3);
        assert_eq!(parsed("go /deep /admin").draft.kind, Kind::Admin);
    }

    #[test]
    fn punctuation_attached_to_words_is_preserved() {
        let p = parsed("(call) priya, !p2 about the deck.");
        assert_eq!(p.draft.title, "(call) priya, about the deck.");
        assert_eq!(p.draft.priority, Priority::P2);
    }

    #[test]
    fn extra_whitespace_collapses_to_single_spaces() {
        let p = parsed("  write\t the\n report  ");
        assert_eq!(p.draft.title, "write the report");
    }

    #[test]
    fn out_of_range_and_bare_sigils_are_rejected() {
        let p = parsed("ship !p5 the ^ build !");
        assert_eq!(p.draft.title, "ship !p5 the ^ build !");
        assert_eq!(
            p.rejected,
            vec!["!p5".to_string(), "^".to_string(), "!".to_string()]
        );
    }

    #[test]
    fn unsupported_markers_stay_in_the_title_in_input_order() {
        // Unknown names are not tokens: they stay in the title and are reported.
        let p = parsed("call @priya !p9 about #work now");
        assert_eq!(p.draft.title, "call @priya !p9 about #work now");
        assert_eq!(
            p.rejected,
            vec!["@priya".to_string(), "!p9".to_string(), "#work".to_string()]
        );
    }

    #[test]
    fn recognized_tokens_are_removed_wherever_they_appear() {
        let p = parsed("!p2 reply /admin to ^fri priya ~thu");
        assert_eq!(p.draft.title, "reply to priya");
        assert_eq!(p.draft.priority, Priority::P2);
        assert_eq!(p.draft.kind, Kind::Admin);
        assert_eq!(p.draft.deadline_on, Some(date(2026, 11, 27)));
        assert_eq!(p.draft.due_on, Some(date(2026, 11, 26)));
    }

    #[test]
    fn resolves_project_and_section() {
        let r = FakeResolver::with("Work", "Ops");
        let p = parse_capture("plan q1 @work #ops", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.project_id, Some(r.project_id));
        assert_eq!(p.draft.section_id, Some(r.section_id));
        assert_eq!(p.draft.title, "plan q1");
        assert_eq!(p.rejected, Vec::<String>::new());
    }

    #[test]
    fn spaced_project_and_section_names_resolve_word_by_word() {
        let r = FakeResolver::with("Deep work", "Next week");
        let p = parse_capture(
            "@deep work draft the plan #next week !p1",
            date(2026, 12, 1),
            &r,
        )
        .unwrap();
        assert_eq!(p.draft.project_id, Some(r.project_id));
        assert_eq!(p.draft.section_id, Some(r.section_id));
        assert_eq!(p.draft.title, "draft the plan");
        assert_eq!(p.rejected, Vec::<String>::new());
    }

    #[test]
    fn the_longest_name_wins_and_shorter_ones_are_the_fallback() {
        let mut r = FakeResolver::empty();
        let deep = r.add_project("Deep");
        let deep_work = r.add_project("Deep work");
        let p = parse_capture("@deep work notes", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.project_id, Some(deep_work));
        assert_eq!(p.draft.title, "notes");
        let p = parse_capture("@deep reading notes", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.project_id, Some(deep));
        assert_eq!(p.draft.title, "reading notes");
    }

    #[test]
    fn a_name_never_runs_past_the_next_sigil() {
        let r = FakeResolver::with("Deep work", "Ops");
        let p = parse_capture("@deep !p2 work", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.project_id, None, "\"deep\" alone names nothing");
        assert_eq!(p.draft.title, "@deep work");
        assert_eq!(p.rejected, vec!["@deep".to_string()]);
    }

    #[test]
    fn an_ambiguous_longer_section_does_not_fall_back_to_a_shorter_one() {
        let mut r = FakeResolver::ambiguous_section("Next week");
        let alpha_next = r.add_project("Gamma");
        r.add_section("Next", alpha_next);
        let p = parse_capture("call #next week", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.section_id, None);
        assert_eq!(p.draft.title, "call #next week");
    }

    #[test]
    fn unknown_names_stay_in_the_title() {
        let r = FakeResolver::empty();
        let p = parse_capture("mail @ghost about #nope", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.title, "mail @ghost about #nope");
        assert_eq!(p.rejected, vec!["@ghost".to_string(), "#nope".to_string()]);
        assert_eq!(p.draft.project_id, None);
        assert_eq!(p.draft.section_id, None);
    }

    #[test]
    fn ambiguous_section_across_projects_is_rejected() {
        let r = FakeResolver::ambiguous_section("Ops");
        let p = parse_capture("plan q1 #ops", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.title, "plan q1 #ops");
        assert_eq!(p.draft.project_id, None);
        assert_eq!(p.draft.section_id, None);
        assert_eq!(p.rejected, vec!["#ops".to_string()]);
    }

    #[test]
    fn ambiguous_project_is_rejected() {
        let mut r = FakeResolver::empty();
        r.add_project("Work");
        r.add_project("work");
        let p = parse_capture("plan q1 @work", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.title, "plan q1 @work");
        assert_eq!(p.draft.project_id, None);
        assert_eq!(p.rejected, vec!["@work".to_string()]);
    }

    #[test]
    fn section_in_an_archived_project_is_rejected() {
        let r = FakeResolver::with_archived_project("Old", "Ops");
        // The resolver hides both the archived project and its sections.
        assert_eq!(r.project("Old"), Resolved::NotFound);
        assert_eq!(r.section("Ops", None), Resolved::NotFound);
        assert_eq!(r.section_project(r.section_id), None);

        let p = parse_capture("plan q1 #ops", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.title, "plan q1 #ops");
        assert_eq!(p.draft.project_id, None);
        assert_eq!(p.draft.section_id, None);
        assert_eq!(p.rejected, vec!["#ops".to_string()]);
    }

    #[test]
    fn section_in_another_project_is_rejected_and_the_project_kept() {
        let mut r = FakeResolver::empty();
        let alpha = r.add_project("Alpha");
        let beta = r.add_project("Beta");
        r.add_section("Ops", alpha);

        let p = parse_capture("plan @beta #ops", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.project_id, Some(beta));
        assert_eq!(p.draft.section_id, None);
        assert_eq!(p.draft.title, "plan #ops");
        assert_eq!(p.rejected, vec!["#ops".to_string()]);
    }

    #[test]
    fn section_without_a_consistent_owner_is_rejected() {
        let project = ProjectId::new();
        let section = SectionId::new();

        // An unscoped section must name an owner.
        let r = FixedSection {
            project,
            section,
            owner: None,
        };
        let p = parse_capture("plan #ops", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.project_id, None);
        assert_eq!(p.draft.section_id, None);
        assert_eq!(p.draft.title, "plan #ops");
        assert_eq!(p.rejected, vec!["#ops".to_string()]);

        // A scoped section must be owned by the named project.
        let r = FixedSection {
            project,
            section,
            owner: Some(ProjectId::new()),
        };
        let p = parse_capture("plan @work #ops", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.project_id, Some(project));
        assert_eq!(p.draft.section_id, None);
        assert_eq!(p.draft.title, "plan #ops");
        assert_eq!(p.rejected, vec!["#ops".to_string()]);
    }

    #[test]
    fn section_alone_sets_its_owning_project() {
        let r = FakeResolver::with("Work", "Ops");
        let p = parse_capture("plan q1 #ops", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.project_id, Some(r.project_id));
        assert_eq!(p.draft.section_id, Some(r.section_id));
        assert_eq!(p.draft.title, "plan q1");
    }

    #[test]
    fn section_before_project_still_resolves_within_it() {
        let mut r = FakeResolver::empty();
        let alpha = r.add_project("Alpha");
        let beta = r.add_project("Beta");
        let alpha_ops = r.add_section("Ops", alpha);
        r.add_section("Ops", beta);

        let p = parse_capture("plan #ops @alpha", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.project_id, Some(alpha));
        assert_eq!(p.draft.section_id, Some(alpha_ops));
        assert_eq!(p.draft.title, "plan");
    }

    #[test]
    fn last_resolving_project_token_wins() {
        let mut r = FakeResolver::empty();
        r.add_project("A");
        let b = r.add_project("B");
        let p = parse_capture("x @a @b @ghost", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.project_id, Some(b));
        assert_eq!(p.draft.title, "x @ghost");
        assert_eq!(p.rejected, vec!["@ghost".to_string()]);
    }

    #[test]
    fn last_section_token_wins_across_projects() {
        let mut r = FakeResolver::empty();
        let alpha = r.add_project("Alpha");
        let beta = r.add_project("Beta");
        r.add_section("Ops", alpha);
        let beta_dev = r.add_section("Dev", beta);

        let p = parse_capture("plan #ops #dev", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.project_id, Some(beta));
        assert_eq!(p.draft.section_id, Some(beta_dev));
        assert_eq!(p.draft.title, "plan");
        assert_eq!(p.rejected, Vec::<String>::new());
    }

    #[test]
    fn project_and_section_names_resolve_case_insensitively() {
        let r = FakeResolver::with("Work", "Ops");
        let p = parse_capture("plan Q1 @WORK #oPs", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.project_id, Some(r.project_id));
        assert_eq!(p.draft.section_id, Some(r.section_id));
    }

    #[test]
    fn resolves_a_person_token_and_sets_the_assignee() {
        let mut r = FakeResolver::empty();
        let priya = r.add_person("Priya");
        let p = parse_capture("mail priya /to:PRIYA", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.title, "mail priya");
        assert_eq!(p.draft.assignee_id, Some(priya));
        assert_eq!(p.rejected, Vec::<String>::new());
    }

    #[test]
    fn a_person_token_followed_by_a_plain_word_is_rejected() {
        let mut r = FakeResolver::empty();
        r.add_person("Priya");
        let p = parse_capture("mail /to:Priya Sharma", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.title, "mail /to:Priya Sharma");
        assert_eq!(p.draft.assignee_id, None);
        assert_eq!(p.rejected, vec!["/to:Priya".to_string()]);
    }

    #[test]
    fn a_person_token_before_another_token_still_resolves() {
        let mut r = FakeResolver::empty();
        let priya = r.add_person("Priya");
        let p = parse_capture("mail /to:Priya ~tomorrow", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.title, "mail");
        assert_eq!(p.draft.assignee_id, Some(priya));
        assert_eq!(p.draft.due_on, Some(date(2026, 12, 2)));
    }

    #[test]
    fn an_unknown_person_stays_in_the_title() {
        let r = FakeResolver::empty();
        let p = parse_capture("mail /to:ghost", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.title, "mail /to:ghost");
        assert_eq!(p.draft.assignee_id, None);
        assert_eq!(p.rejected, vec!["/to:ghost".to_string()]);
    }

    #[test]
    fn an_ambiguous_person_stays_in_the_title() {
        let mut r = FakeResolver::empty();
        r.add_person("Priya");
        r.add_person("PRIYA");
        let p = parse_capture("mail /to:priya", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.title, "mail /to:priya");
        assert_eq!(p.draft.assignee_id, None);
        assert_eq!(p.rejected, vec!["/to:priya".to_string()]);
    }

    #[test]
    fn a_person_token_does_not_disturb_kind_tokens() {
        let mut r = FakeResolver::empty();
        let priya = r.add_person("Priya");
        let p = parse_capture("plan /deep /to:priya", date(2026, 12, 1), &r).unwrap();
        assert_eq!(p.draft.title, "plan");
        assert_eq!(p.draft.kind, Kind::Deep);
        assert_eq!(p.draft.assignee_id, Some(priya));
    }

    #[test]
    fn a_capture_of_only_resolved_tokens_is_an_empty_title() {
        let r = FakeResolver::with("Work", "Ops");
        assert!(matches!(
            parse_capture("@work #ops", date(2026, 12, 1), &r),
            Err(DomainError::EmptyTitle)
        ));
    }

    proptest! {
        #[test]
        fn never_loses_words(words in prop::collection::vec("[a-z]{1,8}", 1..12)) {
            let input = words.join(" ");
            let resolver = FakeResolver::empty();
            let p = parse_capture(&input, date(2026, 11, 25), &resolver).unwrap();
            prop_assert_eq!(p.draft.title.split_whitespace().collect::<Vec<_>>(), words);
        }
    }

    fn weeks(interval: u8, days: &[jiff::civil::Weekday]) -> crate::recurrence::Recurrence {
        crate::recurrence::Recurrence::EveryWeeks {
            interval,
            days: crate::recurrence::WeekdaySet::from_days(days),
        }
    }

    #[test]
    fn star_rule_is_parsed_and_removed() {
        let p = parsed("Water the plants *every 3 days @home ~thu");
        assert_eq!(p.draft.title, "Water the plants @home");
        assert_eq!(
            p.draft.recurrence,
            Some(crate::recurrence::Recurrence::EveryDays(3))
        );
        assert_eq!(p.draft.due_on, Some(date(2026, 11, 26)));
    }

    #[test]
    fn star_rule_longest_run_stops_at_next_sigil() {
        use jiff::civil::Weekday::{Monday, Thursday};
        let p = parsed("Review *every mon thu !p2");
        assert_eq!(p.draft.title, "Review");
        assert_eq!(p.draft.recurrence, Some(weeks(1, &[Monday, Thursday])));
        assert_eq!(p.draft.priority, Priority::P2);
    }

    #[test]
    fn pt_br_every_day_does_not_swallow_a_following_number() {
        let p = parsed("Alongar *todo dia 5 min");
        assert_eq!(
            p.draft.recurrence,
            Some(crate::recurrence::Recurrence::EveryDays(1))
        );
        assert_eq!(p.draft.title, "Alongar 5 min");
    }

    #[test]
    fn unparseable_star_stays_in_title() {
        let p = parsed("Plan *every blue moon");
        assert_eq!(p.draft.title, "Plan *every blue moon");
        assert_eq!(p.draft.recurrence, None);
        assert_eq!(p.rejected, vec!["*every".to_owned()]);
    }

    #[test]
    fn star_markdown_is_not_a_rule() {
        for input in ["*urgent* call mom", "**every day**"] {
            let p = parsed(input);
            assert_eq!(p.draft.title, input);
            assert_eq!(p.draft.recurrence, None);
            assert_eq!(p.rejected.len(), 0);
        }
    }

    #[test]
    fn a_bare_star_is_a_rejected_sigil_not_emphasis() {
        // A lone `*` opens no rule and is not `*x*` emphasis, so it is
        // reported like any other sigil without a payload.
        let p = parsed("buy milk *");
        assert_eq!(p.draft.title, "buy milk *");
        assert_eq!(p.draft.recurrence, None);
        assert_eq!(p.rejected, vec!["*".to_owned()]);
    }

    #[test]
    fn draft_debug_names_the_rule_but_not_the_title() {
        let p = parsed("Secret errand *daily");
        let shown = format!("{:?}", p.draft);
        assert!(shown.starts_with("CaptureDraft"), "{shown}");
        assert!(shown.contains("recurrence: Some(EveryDays(1))"), "{shown}");
        assert!(!shown.contains("Secret"), "{shown}");
    }

    #[test]
    fn last_star_rule_wins() {
        let p = parsed("Pay *daily rent *every 2 days");
        assert_eq!(
            p.draft.recurrence,
            Some(crate::recurrence::Recurrence::EveryDays(2))
        );
    }

    proptest! {
        #[test]
        fn emphasis_tokens_are_never_rules(
            words in prop::collection::vec("[a-z]{1,8}", 1..6),
            emphasized in prop::collection::vec("\\*{1,2}[a-z]{1,8}\\*{1,2}", 1..4),
        ) {
            let mut parts: Vec<String> = words;
            parts.extend(emphasized);
            let input = parts.join(" ");
            let p = parse_capture(&input, date(2026, 11, 25), &FakeResolver::empty()).unwrap();
            prop_assert_eq!(p.draft.recurrence, None);
            prop_assert_eq!(p.draft.title, input);
        }

        #[test]
        fn plain_words_never_gain_a_rule(words in prop::collection::vec("[a-z]{1,8}", 1..12)) {
            let input = words.join(" ");
            let p = parse_capture(&input, date(2026, 11, 25), &FakeResolver::empty()).unwrap();
            prop_assert_eq!(p.draft.recurrence, None);
            prop_assert_eq!(p.draft.title, input);
        }
    }
}

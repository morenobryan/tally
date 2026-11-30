//! Capture grammar: turns one line of typed text into a [`CaptureDraft`].
//!
//! The grammar is deliberately small and deterministic. Four sigils are
//! recognized in v0:
//!
//! | Token | Meaning |
//! | --- | --- |
//! | `!p1`–`!p4` | priority |
//! | `/deep`, `/reactive`, `/admin` | kind |
//! | `~today`, `~tomorrow`, `~fri`, `~2026-12-01` | due date |
//! | `^today`, `^tomorrow`, `^fri`, `^2026-12-01` | deadline |
//!
//! A token is applied only when the whole token parses; otherwise it stays in
//! the title and is reported in [`CaptureParse::rejected`]. Marker tokens that
//! belong to later grammar versions (`@person`, `#section`) are reserved and
//! reported the same way, so text is never silently dropped.

use jiff::ToSpan;
use jiff::civil::Weekday;

use crate::calendar::parse_weekday;
use crate::error::DomainError;
use crate::task::{Kind, Priority};
use crate::time::LocalDate;

/// A task as typed, before it is validated and stored.
#[derive(Clone, PartialEq, Eq)]
pub struct CaptureDraft {
    /// The remaining text with every recognized token removed.
    pub title: String,
    /// Parsed `!p1`–`!p4`; defaults to [`Priority::P4`].
    pub priority: Priority,
    /// Parsed `/deep`, `/reactive`, or `/admin`; defaults to [`Kind::Admin`].
    pub kind: Kind,
    /// Parsed `~` due date.
    pub due_on: Option<LocalDate>,
    /// Parsed `^` deadline.
    pub deadline_on: Option<LocalDate>,
}

/// A parsed capture plus any marker tokens the grammar did not understand.
#[derive(Clone, PartialEq, Eq)]
pub struct CaptureParse {
    /// The draft built from everything the grammar recognized.
    pub draft: CaptureDraft,
    /// Marker tokens left in the title, in input order.
    pub rejected: Vec<String>,
}

impl core::fmt::Debug for CaptureDraft {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CaptureDraft")
            .field("priority", &self.priority)
            .field("kind", &self.kind)
            .field("due_on", &self.due_on)
            .field("deadline_on", &self.deadline_on)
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
/// single spaces, and the last token of each kind wins. If both dates appear
/// and the deadline is earlier than the due date, the due date is cleared so
/// the two never contradict each other.
///
/// # Errors
///
/// Returns [`DomainError::EmptyTitle`] when nothing is left after recognized
/// tokens are removed.
pub fn parse_capture(input: &str, today: LocalDate) -> Result<CaptureParse, DomainError> {
    let mut words = Vec::new();
    let mut rejected = Vec::new();
    let mut priority = None;
    let mut kind = None;
    let mut due_on = None;
    let mut deadline_on = None;

    for token in input.split_ascii_whitespace() {
        match token.chars().next() {
            Some('!') => {
                if let Some(parsed) = token.get(1..).and_then(parse_priority) {
                    priority = Some(parsed);
                    continue;
                }
            }
            Some('/') => {
                if let Some(parsed) = token.get(1..).and_then(parse_kind) {
                    kind = Some(parsed);
                    continue;
                }
            }
            Some('~') => {
                if let Some(parsed) = token.get(1..).and_then(|s| parse_date(s, today)) {
                    due_on = Some(parsed);
                    continue;
                }
            }
            Some('^') => {
                if let Some(parsed) = token.get(1..).and_then(|s| parse_date(s, today)) {
                    deadline_on = Some(parsed);
                    continue;
                }
            }
            _ => {}
        }

        if is_marker_token(token) {
            rejected.push(token.to_owned());
        }
        words.push(token);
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
            due_on,
            deadline_on,
        },
        rejected,
    })
}

/// Returns whether `token` begins with a sigil or a reserved marker.
fn is_marker_token(token: &str) -> bool {
    token
        .chars()
        .next()
        .is_some_and(|c| matches!(c, '!' | '/' | '~' | '^' | '@' | '#'))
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
    use super::parse_capture;
    use crate::error::DomainError;
    use crate::task::{Kind, Priority};
    use crate::test_support::date;
    use proptest::prelude::*;

    fn parsed(input: &str) -> super::CaptureParse {
        parse_capture(input, date(2026, 11, 25)).unwrap()
    }

    #[test]
    fn parses_priority_kind_and_date() {
        let p = parse_capture("reply to priya !p1 /deep ~fri", date(2026, 11, 25)).unwrap();
        assert_eq!(p.draft.title, "reply to priya");
        assert_eq!(p.draft.priority, Priority::P1);
        assert_eq!(p.draft.kind, Kind::Deep);
        assert_eq!(p.draft.due_on, Some(date(2026, 11, 27)));
    }

    #[test]
    fn unknown_tokens_stay_in_the_title() {
        let p = parse_capture("fix !p9 the ~notaday build", date(2026, 11, 25)).unwrap();
        assert_eq!(p.draft.title, "fix !p9 the ~notaday build");
        assert_eq!(p.rejected, vec!["!p9".to_string(), "~notaday".to_string()]);
    }

    #[test]
    fn blank_capture_is_rejected() {
        assert!(matches!(
            parse_capture(" !p1  ", date(2026, 11, 25)),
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
        let p = parse_capture("go ~wed", date(2026, 11, 26)).unwrap();
        assert_eq!(p.draft.due_on, Some(date(2026, 12, 2)));
    }

    #[test]
    fn markers_and_payloads_are_case_insensitive() {
        let p = parse_capture("plan !P1 /DEEP ~FRI", date(2026, 11, 25)).unwrap();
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
        // `@person` and `#section` are spec grammar but not v0 tokens.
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

    proptest! {
        #[test]
        fn never_loses_words(words in prop::collection::vec("[a-z]{1,8}", 1..12)) {
            let input = words.join(" ");
            let p = parse_capture(&input, date(2026, 11, 25)).unwrap();
            prop_assert_eq!(p.draft.title.split_whitespace().collect::<Vec<_>>(), words);
        }
    }
}

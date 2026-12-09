//! Substring search over task text.

use crate::task::Task;

/// Returns whether `task` contains `term_lower` in its lowercased title or
/// notes.
///
/// `term_lower` must already be lowercased so callers can normalize the search
/// term once instead of once per task.
#[must_use]
pub fn matches_text(task: &Task, term_lower: &str) -> bool {
    contains_lowercased(&task.title, term_lower)
        || task
            .notes
            .as_deref()
            .is_some_and(|notes| contains_lowercased(notes, term_lower))
}

/// Returns `haystack.to_lowercase().contains(needle)` without building the
/// lowercased copy, except for text with a capital sigma.
///
/// ASCII text lowercases byte for byte and only to ASCII, so it is compared
/// bytewise. Other text lowercases char by char, with one exception:
/// [`str::to_lowercase`] maps 'Σ' to 'ς' at the end of a word, which no
/// per-char mapping can see, so text containing it takes the allocating path.
fn contains_lowercased(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if haystack.is_ascii() {
        let needle = needle.as_bytes();
        return haystack.as_bytes().windows(needle.len()).any(|window| {
            window
                .iter()
                .zip(needle)
                .all(|(byte, wanted)| byte.to_ascii_lowercase() == *wanted)
        });
    }
    if haystack.contains('Σ') {
        return haystack.to_lowercase().contains(needle);
    }
    let mut rest = haystack.chars().flat_map(char::to_lowercase);
    loop {
        let mut candidate = rest.clone();
        if needle
            .chars()
            .all(|wanted| candidate.next() == Some(wanted))
        {
            return true;
        }
        if rest.next().is_none() {
            return false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::contains_lowercased;
    use crate::index::TaskIndex;
    use crate::task::Task;
    use crate::test_support::{date, ts};
    use proptest::prelude::*;

    #[test]
    fn search_is_case_insensitive_and_matches_notes() {
        let mut t = Task::new("Reply to Priya", ts(10)).unwrap();
        t.notes = Some("about the MIGRATION plan".into());
        let idx = TaskIndex::new([t]);
        assert_eq!(idx.search("priya", ts(20), date(1970, 1, 1)).len(), 1);
        assert_eq!(idx.search("migration", ts(20), date(1970, 1, 1)).len(), 1);
    }

    #[test]
    fn search_hides_future_snoozes_and_includes_terminal_states() {
        let mut snoozed = Task::new("snoozed hit", ts(10)).unwrap();
        snoozed.snooze(ts(10), ts(100)).unwrap();

        let mut done = Task::new("done hit", ts(10)).unwrap();
        done.complete(ts(11)).unwrap();

        let idx = TaskIndex::new([snoozed, done]);
        assert_eq!(idx.search("hit", ts(99), date(1970, 1, 1)).len(), 1);
        assert_eq!(idx.search("hit", ts(100), date(1970, 1, 1)).len(), 2);
    }

    #[test]
    fn search_without_a_match_is_empty() {
        let idx = TaskIndex::new([Task::new("Reply to Priya", ts(10)).unwrap()]);
        assert_eq!(idx.search("migration", ts(20), date(1970, 1, 1)).len(), 0);
    }

    /// The definition the fast paths must match.
    fn reference(haystack: &str, needle: &str) -> bool {
        haystack.to_lowercase().contains(needle)
    }

    #[test]
    fn accented_portuguese_matches_ignoring_case() {
        let cases = [
            ("Ação de cobrança", "ação", true),
            ("AÇÃO DE COBRANÇA", "ação", true),
            ("ÉPICO: revisar", "épico", true),
            ("épico", "épico", true),
            ("Revisar o ÉPICO", "co", true),
            ("Revisar o ÉPICO", "epico", false),
            ("Acao sem acento", "ação", false),
            ("Reunião às 10h", "às 10", true),
            ("Straße", "STRASSE", false),
            ("ὈΔΥΣΣΕΎΣ", "ὀδυσσεύς", true),
            ("ΣΑΣ", "σας", true),
            ("İstanbul", "i̇stanbul", true),
            ("İstanbul", "stan", true),
            ("KELVIN \u{212A}", "kelvin k", true),
        ];
        for (haystack, needle, expected) in cases {
            assert_eq!(
                reference(haystack, needle),
                expected,
                "{haystack} / {needle}"
            );
            assert_eq!(
                contains_lowercased(haystack, needle),
                expected,
                "{haystack} / {needle}"
            );
        }
    }

    #[test]
    fn search_finds_accented_titles_and_notes() {
        let mut t = Task::new("ÉPICO de migração", ts(10)).unwrap();
        t.notes = Some("Ação pendente com o João".into());
        let idx = TaskIndex::new([t]);
        assert_eq!(idx.search("Épico", ts(20), date(1970, 1, 1)).len(), 1);
        assert_eq!(idx.search("MIGRAÇÃO", ts(20), date(1970, 1, 1)).len(), 1);
        assert_eq!(idx.search("ação", ts(20), date(1970, 1, 1)).len(), 1);
        assert_eq!(idx.search("joão", ts(20), date(1970, 1, 1)).len(), 1);
        assert_eq!(idx.search("acao", ts(20), date(1970, 1, 1)).len(), 0);
    }

    proptest! {
        #[test]
        fn matches_the_allocating_definition(
            haystack in "[a-zA-Z ÀÉÇÃçãéàΣσςİıK\u{212A}ßẞ]{0,12}",
            needle in "[a-zA-Z ÀÉÇÃçãéàΣσςİıK\u{212A}ßẞ]{0,4}",
        ) {
            let needle = needle.to_lowercase();
            prop_assert_eq!(
                contains_lowercased(&haystack, &needle),
                reference(&haystack, &needle)
            );
        }

        #[test]
        fn matches_the_allocating_definition_on_substrings(
            haystack in "\\PC{0,16}",
            start in 0_usize..16,
            len in 0_usize..6,
        ) {
            let lower = haystack.to_lowercase();
            let chars: Vec<char> = lower.chars().collect();
            let start = start.min(chars.len());
            let end = (start + len).min(chars.len());
            let needle: String = chars[start..end].iter().collect();
            prop_assert!(contains_lowercased(&haystack, &needle));
            prop_assert_eq!(
                contains_lowercased(&haystack, &needle),
                reference(&haystack, &needle)
            );
        }
    }
}

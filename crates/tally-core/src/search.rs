//! Substring search over task text.

use crate::task::Task;

/// Returns whether `task` contains `term_lower` in its lowercased title or
/// notes.
///
/// `term_lower` must already be lowercased so callers can normalize the search
/// term once instead of once per task.
pub(crate) fn matches_text(task: &Task, term_lower: &str) -> bool {
    task.title.to_lowercase().contains(term_lower)
        || task
            .notes
            .as_deref()
            .is_some_and(|notes| notes.to_lowercase().contains(term_lower))
}

#[cfg(test)]
mod tests {
    use crate::index::TaskIndex;
    use crate::task::Task;
    use crate::test_support::{date, ts};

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
}

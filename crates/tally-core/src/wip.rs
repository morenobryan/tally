//! Work-in-progress policy: how many tasks may be started at once.

use crate::error::DomainError;
use crate::task::{State, Task};

/// Number of simultaneously started tasks allowed when nothing else is set.
pub const WIP_CAP_DEFAULT: u8 = 8;

/// Smallest cap a user may choose.
const WIP_CAP_MIN: u8 = 1;

/// Largest cap a user may choose.
const WIP_CAP_MAX: u8 = 32;

/// A validated limit on how many tasks may be started at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WipCap(u8);

impl WipCap {
    /// Creates a cap from `value`, which must be between 1 and 32 inclusive.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::WipCapOutOfRange`] when `value` is 0 or greater
    /// than 32.
    pub fn new(value: u8) -> Result<Self, DomainError> {
        if !(WIP_CAP_MIN..=WIP_CAP_MAX).contains(&value) {
            return Err(DomainError::WipCapOutOfRange { value });
        }
        Ok(Self(value))
    }

    /// Returns the cap as a plain integer.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl Default for WipCap {
    fn default() -> Self {
        Self(WIP_CAP_DEFAULT)
    }
}

/// Counts the tasks that are active and have been started.
///
/// Waiting, delegated, unstarted, and finished tasks never count, even when
/// they carry a [`Task::started_at`] instant from earlier work.
#[must_use]
pub fn started_count<'a>(tasks: impl IntoIterator<Item = &'a Task>) -> u32 {
    tasks.into_iter().fold(0_u32, |count, task| {
        if task.state == State::Active && task.started_at.is_some() {
            count.saturating_add(1)
        } else {
            count
        }
    })
}

/// Checks whether one more task may be started under `cap`.
///
/// # Errors
///
/// Returns [`DomainError::WipLimit`] when the number of started active tasks
/// already equals or exceeds `cap`.
pub fn can_start<'a>(
    tasks: impl IntoIterator<Item = &'a Task>,
    cap: WipCap,
) -> Result<(), DomainError> {
    let started = started_count(tasks);
    if started >= u32::from(cap.get()) {
        return Err(DomainError::WipLimit {
            cap: cap.get(),
            started,
        });
    }
    Ok(())
}

/// Returns the settings key under which the cap is persisted.
#[must_use]
pub const fn settings_key() -> &'static str {
    "wip_cap"
}

/// Parses a stored WIP cap, falling back to the default for a missing,
/// malformed, blank, or out-of-range value.
///
/// Startup and undo both use this rule: a stored value written by another
/// build or edited by hand must never stop Tally from opening or make an undo
/// restore a cap the domain would refuse.
#[must_use]
pub fn parse_stored_cap(stored: Option<&str>) -> WipCap {
    stored
        .and_then(|value| value.trim().parse::<u8>().ok())
        .and_then(|value| WipCap::new(value).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::Task;
    use crate::test_support::{started_task, ts};

    #[test]
    fn cap_bounds() {
        assert!(WipCap::new(0).is_err());
        assert!(WipCap::new(32).is_ok());
        assert!(WipCap::new(33).is_err());
        assert_eq!(WipCap::default().get(), WIP_CAP_DEFAULT);
    }

    #[test]
    fn only_started_active_tasks_count() {
        let mut active = Task::new("a", ts(1)).unwrap();
        active.state = State::Active;
        active.started_at = Some(ts(2));
        let mut waiting = Task::new("b", ts(1)).unwrap();
        waiting.state = State::Waiting;
        waiting.started_at = Some(ts(2));
        let mut unstarted = Task::new("c", ts(1)).unwrap();
        unstarted.state = State::Active;
        assert_eq!(started_count([&active, &waiting, &unstarted]), 1);
    }

    #[test]
    fn start_at_cap_is_refused() {
        let started: Vec<Task> = (0..8).map(|_| started_task()).collect();
        let refs: Vec<&Task> = started.iter().collect();
        assert!(matches!(
            can_start(refs.iter().copied(), WipCap::new(8).unwrap()),
            Err(DomainError::WipLimit { .. })
        ));
    }

    #[test]
    fn start_below_cap_is_allowed() {
        let started: Vec<Task> = (0..7).map(|_| started_task()).collect();
        let refs: Vec<&Task> = started.iter().collect();
        assert_eq!(started_count(refs.iter().copied()), 7);
        assert!(can_start(refs, WipCap::new(8).unwrap()).is_ok());
    }

    #[test]
    fn refusal_reports_the_cap_and_count() {
        let started: Vec<Task> = (0..9).map(|_| started_task()).collect();
        let refs: Vec<&Task> = started.iter().collect();
        assert_eq!(
            can_start(refs, WipCap::new(8).unwrap()),
            Err(DomainError::WipLimit { cap: 8, started: 9 })
        );
    }

    #[test]
    fn settings_key_is_stable() {
        assert_eq!(settings_key(), "wip_cap");
    }

    #[test]
    fn stored_cap_parsing_trims_and_falls_back() {
        assert_eq!(parse_stored_cap(Some(" 12 ")).get(), 12);
        for stored in [None, Some("0"), Some("33"), Some("abc"), Some("  ")] {
            assert_eq!(parse_stored_cap(stored), WipCap::default());
        }
    }
}

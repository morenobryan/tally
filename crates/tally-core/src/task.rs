//! Task entity and its state machine.

use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

use crate::error::DomainError;
use crate::ids::TaskId;
use crate::time::{LocalDate, Timestamp};

/// Maximum number of Unicode grapheme clusters allowed in a task title.
pub const MAX_TITLE_GRAPHEMES: usize = 500;

/// Counts the Unicode grapheme clusters in `text`.
pub(crate) fn grapheme_count(text: &str) -> usize {
    text.graphemes(true).count()
}

/// Where a task sits in its lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Captured but not yet triaged.
    Inbox,
    /// Committed to doing, possibly not started.
    Active,
    /// Delegated and waiting on someone else.
    Waiting,
    /// Finished.
    Done,
    /// Abandoned.
    Dropped,
}

impl State {
    /// Returns whether this is a terminal state.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Done | Self::Dropped)
    }
}

/// Todoist-style urgency and importance quadrant.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[repr(u8)]
pub enum Priority {
    /// Urgent and important.
    P1 = 1,
    /// Important.
    P2 = 2,
    /// Urgent.
    P3 = 3,
    /// Neither urgent nor important; the default.
    #[default]
    P4 = 4,
}

impl Priority {
    /// Returns the storage value, 1 through 4.
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// Converts a storage value of 1 through 4 back to a priority.
    #[must_use]
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::P1),
            2 => Some(Self::P2),
            3 => Some(Self::P3),
            4 => Some(Self::P4),
            _ => None,
        }
    }
}

/// The type of work a task represents.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
#[repr(u8)]
pub enum Kind {
    /// Focused, long-form work.
    Deep = 0,
    /// Interrupt-driven work.
    Reactive = 1,
    /// Routine upkeep; the default.
    #[default]
    Admin = 2,
}

impl Kind {
    /// Returns the storage value, 0 through 2.
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// Converts a storage value of 0 through 2 back to a kind.
    #[must_use]
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Deep),
            1 => Some(Self::Reactive),
            2 => Some(Self::Admin),
            _ => None,
        }
    }

    /// Returns the planner's default effort estimate in minutes for this kind.
    #[must_use]
    pub const fn default_estimate_min(self) -> u16 {
        match self {
            Self::Deep => 90,
            Self::Reactive => 15,
            Self::Admin => 30,
        }
    }
}

/// A single unit of work.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    /// Stable identifier.
    pub id: TaskId,
    /// Required, trimmed title.
    pub title: String,
    /// Optional plain-text notes.
    pub notes: Option<String>,
    /// Position in the task lifecycle.
    pub state: State,
    /// Urgency and importance quadrant.
    pub priority: Priority,
    /// Type of work.
    pub kind: Kind,
    /// Soft intention date.
    pub due_on: Option<LocalDate>,
    /// Hard deadline date.
    pub deadline_on: Option<LocalDate>,
    /// Estimated effort in minutes.
    pub estimate_min: Option<u16>,
    /// Hidden from active views until this instant.
    pub snooze_until: Option<Timestamp>,
    /// Set on the first explicit start.
    pub started_at: Option<Timestamp>,
    /// Set when the task is completed.
    pub completed_at: Option<Timestamp>,
    /// Set when the task is dropped.
    pub dropped_at: Option<Timestamp>,
    /// Audit instant for creation.
    pub created_at: Timestamp,
    /// Audit instant for the most recent change.
    pub updated_at: Timestamp,
}

impl core::fmt::Debug for Task {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Task")
            .field("id", &self.id)
            .field("state", &self.state)
            .field("priority", &self.priority)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl Task {
    /// Creates an inbox task from a title, trimming surrounding whitespace.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::EmptyTitle`] when the trimmed title is empty and
    /// [`DomainError::TitleTooLong`] when it exceeds [`MAX_TITLE_GRAPHEMES`].
    pub fn new(title: &str, now: Timestamp) -> Result<Self, DomainError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(DomainError::EmptyTitle);
        }
        let graphemes = grapheme_count(title);
        if graphemes > MAX_TITLE_GRAPHEMES {
            return Err(DomainError::TitleTooLong {
                graphemes,
                max: MAX_TITLE_GRAPHEMES,
            });
        }
        Ok(Self {
            id: TaskId::new(),
            title: title.to_owned(),
            notes: None,
            state: State::Inbox,
            priority: Priority::P4,
            kind: Kind::Admin,
            due_on: None,
            deadline_on: None,
            estimate_min: None,
            snooze_until: None,
            started_at: None,
            completed_at: None,
            dropped_at: None,
            created_at: now,
            updated_at: now,
        })
    }

    /// Marks the task done at `at`.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::InvalidTransition`] when the task is already terminal.
    pub const fn complete(&mut self, at: Timestamp) -> Result<(), DomainError> {
        if self.is_terminal() {
            return Err(DomainError::InvalidTransition {
                action: "complete",
                state: self.state,
            });
        }
        self.state = State::Done;
        self.completed_at = Some(at);
        self.updated_at = at;
        Ok(())
    }

    /// Marks the task dropped at `at`.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::InvalidTransition`] when the task is already terminal.
    pub const fn drop_task(&mut self, at: Timestamp) -> Result<(), DomainError> {
        if self.is_terminal() {
            return Err(DomainError::InvalidTransition {
                action: "drop",
                state: self.state,
            });
        }
        self.state = State::Dropped;
        self.dropped_at = Some(at);
        self.updated_at = at;
        Ok(())
    }

    /// Hides the task from active views until `until`, without changing its state.
    ///
    /// `until` must be later than `now`. The audit instant [`Task::updated_at`]
    /// records `now`, not the future wake-up time.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::SnoozeNotInFuture`] when `until` is not later than
    /// `now`.
    pub fn snooze(&mut self, now: Timestamp, until: Timestamp) -> Result<(), DomainError> {
        if until <= now {
            return Err(DomainError::SnoozeNotInFuture { until });
        }
        self.snooze_until = Some(until);
        self.updated_at = now;
        Ok(())
    }

    /// Returns whether the task is done or dropped.
    #[must_use]
    pub const fn is_terminal(&self) -> bool {
        self.state.is_terminal()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Timestamp;

    fn ts(millis: i64) -> Timestamp {
        Timestamp::from_millisecond(millis).unwrap()
    }

    #[test]
    fn new_task_defaults_to_inbox_p4_admin() {
        let t = Task::new("reply to priya", ts(1000)).unwrap();
        assert_eq!(t.state, State::Inbox);
        assert_eq!(t.priority, Priority::P4);
        assert_eq!(t.kind, Kind::Admin);
        assert_eq!(t.title, "reply to priya");
    }

    #[test]
    fn title_is_trimmed_and_limited_to_500_graphemes() {
        assert!(Task::new("   ", ts(1)).is_err());
        let ok = "👨‍👩‍👧‍👦".repeat(500);
        assert!(Task::new(&ok, ts(1)).is_ok());
        let too_long = "👨‍👩‍👧‍👦".repeat(501);
        assert!(matches!(
            Task::new(&too_long, ts(1)),
            Err(DomainError::TitleTooLong { .. })
        ));
    }

    #[test]
    fn complete_sets_timestamp_and_is_terminal() {
        let mut t = Task::new("x", ts(10)).unwrap();
        t.complete(ts(20)).unwrap();
        assert_eq!(t.state, State::Done);
        assert_eq!(t.completed_at, Some(ts(20)));
        assert!(t.complete(ts(30)).is_err());
    }

    #[test]
    fn snooze_does_not_change_state() {
        let mut t = Task::new("x", ts(10)).unwrap();
        t.snooze(ts(20), ts(99)).unwrap();
        assert_eq!(t.state, State::Inbox);
        assert_eq!(t.snooze_until, Some(ts(99)));
        assert_eq!(t.updated_at, ts(20));
    }

    #[test]
    fn title_is_trimmed_before_validation() {
        let t = Task::new("  reply to priya  ", ts(1)).unwrap();
        assert_eq!(t.title, "reply to priya");
    }

    #[test]
    fn drop_task_sets_timestamp_and_is_terminal() {
        let mut t = Task::new("x", ts(10)).unwrap();
        t.drop_task(ts(20)).unwrap();
        assert_eq!(t.state, State::Dropped);
        assert_eq!(t.dropped_at, Some(ts(20)));
        assert!(t.is_terminal());
        assert!(t.drop_task(ts(30)).is_err());
    }

    #[test]
    fn snooze_rejects_a_time_that_is_not_in_the_future() {
        let mut t = Task::new("x", ts(10)).unwrap();
        assert!(matches!(
            t.snooze(ts(20), ts(20)),
            Err(DomainError::SnoozeNotInFuture { .. })
        ));
        assert!(t.snooze(ts(20), ts(19)).is_err());
        assert_eq!(t.state, State::Inbox);
        assert_eq!(t.snooze_until, None);
        assert_eq!(t.updated_at, ts(10));
    }

    #[test]
    fn kind_default_estimates_match_the_constraints() {
        assert_eq!(Kind::Deep.default_estimate_min(), 90);
        assert_eq!(Kind::Reactive.default_estimate_min(), 15);
        assert_eq!(Kind::Admin.default_estimate_min(), 30);
    }

    #[test]
    fn a_dropped_task_cannot_be_completed() {
        let mut t = Task::new("x", ts(10)).unwrap();
        t.drop_task(ts(20)).unwrap();
        assert!(t.complete(ts(30)).is_err());
        assert_eq!(t.state, State::Dropped);
        assert_eq!(t.completed_at, None);
    }
}

//! Helpers for tests in this crate and in crates that depend on it.

use jiff::tz::TimeZone;

use crate::controller::Controller;
use crate::ids::TaskId;
use crate::ports::{Event, SinkError, TaskSink};
use crate::query::Query;
use crate::task::{Priority, State, Task};
pub use crate::time::FixedClock;
use crate::time::{LocalDate, Timestamp};

/// Builds a calendar date from its year, month, and day.
#[must_use]
pub const fn date(y: i16, m: i8, d: i8) -> LocalDate {
    jiff::civil::date(y, m, d)
}

/// Builds an instant `millis` milliseconds after the UNIX epoch.
///
/// # Panics
///
/// Panics only when `millis` falls outside the range representable by
/// [`Timestamp`], which no test value does.
#[must_use]
#[allow(clippy::expect_used)]
pub fn ts(millis: i64) -> Timestamp {
    Timestamp::from_millisecond(millis).expect("test instants are representable")
}

/// Builds an instant at `hour`:`minute` UTC on `date`.
///
/// # Panics
///
/// Panics only if the conversion to UTC fails, which cannot happen for a valid
/// date with an hour and minute in range.
#[must_use]
#[allow(clippy::expect_used)]
pub fn ts_within(date: LocalDate, hour: i8, minute: i8) -> Timestamp {
    date.at(hour, minute, 0, 0)
        .to_zoned_datetime(TimeZone::UTC)
        .expect("UTC civil datetimes are unambiguous")
        .timestamp()
}

/// Builds an unfiltered query at `now` that hides future snoozes.
#[must_use]
pub const fn q_at(now: Timestamp) -> Query {
    Query {
        states: Vec::new(),
        text: None,
        include_snoozed: false,
        now,
    }
}

/// Returns the documented ordering key for `task`.
///
/// The third element is the raw due date. The index places `None` after every
/// date, so compare this key only where the due dates are uniform, as the
/// ordering property test does.
#[must_use]
pub const fn sort_key(task: &Task) -> (u8, u8, Option<LocalDate>, Timestamp, TaskId) {
    (
        state_rank(task.state),
        task.priority.as_u8(),
        task.due_on,
        task.created_at,
        task.id,
    )
}

const fn state_rank(state: State) -> u8 {
    match state {
        State::Inbox => 0,
        State::Active => 1,
        State::Waiting => 2,
        State::Done => 3,
        State::Dropped => 4,
    }
}

/// A [`TaskSink`] that keeps every write in memory.
///
/// A commit can be made to fail once, which lets a test prove the controller
/// reports a persistence failure without changing the index or the log.
#[derive(Debug, Default)]
pub struct MemSink {
    inserted: Vec<Task>,
    updated: Vec<Task>,
    events: Vec<Event>,
    fail_insert: bool,
}

impl MemSink {
    /// Returns the task with `id` as the sink last saw it.
    ///
    /// An update wins over the original insert.
    #[must_use]
    pub fn stored(&self, id: TaskId) -> Option<&Task> {
        self.updated
            .iter()
            .rev()
            .find(|task| task.id == id)
            .or_else(|| self.inserted.iter().rev().find(|task| task.id == id))
    }

    /// Returns the events appended so far, oldest first.
    #[must_use]
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// Makes the next [`TaskSink::commit_insert`] fail as a whole.
    pub const fn fail_next_insert(&mut self) {
        self.fail_insert = true;
    }
}

impl TaskSink for MemSink {
    fn commit_insert(&mut self, task: &Task, event: &Event) -> Result<(), SinkError> {
        if self.fail_insert {
            self.fail_insert = false;
            return Err(SinkError::Backend("injected insert failure".into()));
        }
        self.inserted.push(task.clone());
        self.events.push(event.clone());
        Ok(())
    }

    fn commit_update(&mut self, task: &Task, event: &Event) -> Result<(), SinkError> {
        self.updated.push(task.clone());
        self.events.push(event.clone());
        Ok(())
    }
}

/// Builds an active task that has already been started.
///
/// # Panics
///
/// Panics only if the fixed test title is rejected, which cannot happen.
#[must_use]
#[allow(clippy::expect_used)]
pub fn started_task() -> Task {
    let mut task = Task::new("started task", ts(10)).expect("the fixed test title is valid");
    task.state = State::Active;
    task.started_at = Some(ts(20));
    task
}

/// Builds a controller over `tasks` with an in-memory sink and `clock`.
#[must_use]
pub fn controller_with(tasks: Vec<Task>, clock: FixedClock) -> Controller<MemSink> {
    Controller::new(tasks, MemSink::default(), Box::new(clock))
}

/// Builds an inbox task whose priority is `p` counted from zero: 0 is
/// [`Priority::P1`], 1 is P2, 2 is P3, and anything else is P4.
///
/// # Panics
///
/// Panics only if the fixed test title is rejected, which cannot happen.
#[must_use]
#[allow(clippy::expect_used)]
pub fn task_with_priority(p: u8) -> Task {
    let priority = match p {
        0 => Priority::P1,
        1 => Priority::P2,
        2 => Priority::P3,
        _ => Priority::P4,
    };
    let mut task = Task::new("task", ts(10)).expect("the fixed test title is valid");
    task.priority = priority;
    task
}

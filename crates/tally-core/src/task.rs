//! Task entity and its state machine.

use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

use crate::calendar::add_working_days;
use crate::day::BlockId;
use crate::entities::{PersonId, ProjectId, SectionId};
use crate::error::DomainError;
use crate::ids::TaskId;
use crate::recurrence::{PreferredBlock, Recurrence};
use crate::time::{LocalDate, Timestamp};

/// Maximum number of Unicode grapheme clusters allowed in a task title.
pub const MAX_TITLE_GRAPHEMES: usize = 500;

/// Maximum number of Unicode grapheme clusters allowed in task notes.
pub const MAX_NOTES_GRAPHEMES: usize = 10_000;

/// Returns the default chase date: two working days after `today`.
///
/// A task delegated on a Friday is chased on the following Tuesday. There is no
/// holiday calendar, so only Saturdays and Sundays are skipped.
#[must_use]
pub fn default_chase_date(today: LocalDate) -> LocalDate {
    add_working_days(today, 2)
}

/// Counts the Unicode grapheme clusters in `text`.
pub(crate) fn grapheme_count(text: &str) -> usize {
    text.graphemes(true).count()
}

/// Trims a title and checks it is non-empty and within [`MAX_TITLE_GRAPHEMES`].
///
/// # Errors
///
/// Returns [`DomainError::EmptyTitle`] when the trimmed title is empty and
/// [`DomainError::TitleTooLong`] when it exceeds [`MAX_TITLE_GRAPHEMES`].
fn validated_title(title: &str) -> Result<String, DomainError> {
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
    Ok(title.to_owned())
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
    /// Project this task belongs to, if any.
    #[serde(default)]
    pub project_id: Option<ProjectId>,
    /// Section within [`Task::project_id`], if any.
    #[serde(default)]
    pub section_id: Option<SectionId>,
    /// Day block this task is planned into, if any.
    ///
    /// Rows written before this field existed decode as [`None`].
    #[serde(default)]
    pub block_id: Option<BlockId>,
    /// Position within [`Task::block_id`]; [`None`] when the task has no block
    /// or was placed in one without an order.
    #[serde(default)]
    pub planned_order: Option<u16>,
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
    /// Set when the task most recently entered `active`.
    ///
    /// Rows written before this field existed decode as [`None`]; readers that
    /// need an activation instant fall back to [`Task::created_at`].
    #[serde(default)]
    pub activated_at: Option<Timestamp>,
    /// Set when the task is completed.
    pub completed_at: Option<Timestamp>,
    /// Set when the task is dropped.
    pub dropped_at: Option<Timestamp>,
    /// Person the task is waiting on, if it has been delegated.
    ///
    /// Rows written before delegation existed decode as [`None`].
    #[serde(default)]
    pub assignee_id: Option<PersonId>,
    /// Instant the task was most recently delegated.
    ///
    /// Rows written before delegation existed decode as [`None`].
    #[serde(default)]
    pub delegated_at: Option<Timestamp>,
    /// Local civil date on which the delegated task is due to be chased.
    ///
    /// Rows written before delegation existed decode as [`None`].
    #[serde(default)]
    pub chase_on: Option<LocalDate>,
    /// How the task repeats, if it is recurring.
    ///
    /// Rows and undo entries written before recurrence existed decode as [`None`].
    #[serde(default)]
    pub recurrence: Option<Recurrence>,
    /// The date the recurrence pattern is counted from.
    #[serde(default)]
    pub recur_anchor: Option<LocalDate>,
    /// Id of the first copy in the series, shared by every later copy.
    #[serde(default)]
    pub series_id: Option<TaskId>,
    /// The block the series usually lands in.
    #[serde(default)]
    pub pref_block: Option<PreferredBlock>,
    /// Date on which the preferred block was last offered.
    #[serde(default)]
    pub pref_block_offered_on: Option<LocalDate>,
    /// Date on which this recurring copy, once due, was checked against the
    /// auto-hold rule at launch or midnight. Each copy is checked once.
    #[serde(default)]
    pub due_hold_checked_on: Option<LocalDate>,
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
        let title = validated_title(title)?;
        Ok(Self {
            id: TaskId::new(),
            title,
            notes: None,
            state: State::Inbox,
            priority: Priority::P4,
            kind: Kind::Admin,
            project_id: None,
            section_id: None,
            block_id: None,
            planned_order: None,
            due_on: None,
            deadline_on: None,
            estimate_min: None,
            snooze_until: None,
            started_at: None,
            activated_at: None,
            completed_at: None,
            dropped_at: None,
            assignee_id: None,
            delegated_at: None,
            chase_on: None,
            recurrence: None,
            recur_anchor: None,
            series_id: None,
            pref_block: None,
            pref_block_offered_on: None,
            due_hold_checked_on: None,
            created_at: now,
            updated_at: now,
        })
    }

    /// Rewrites the task's editable fields at `now`, validating before assigning.
    ///
    /// The title is trimmed and checked against [`MAX_TITLE_GRAPHEMES`]; notes
    /// are trimmed, an empty string becomes [`None`], and grapheme count is
    /// checked against [`MAX_NOTES_GRAPHEMES`]. Priority, due date, and deadline
    /// are set as supplied, and [`Task::updated_at`] records `now`.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::EmptyTitle`], [`DomainError::TitleTooLong`], or
    /// [`DomainError::NotesTooLong`] when a field is invalid; the task is left
    /// unchanged on any rejection.
    pub fn edit(
        &mut self,
        title: &str,
        notes: Option<&str>,
        priority: Priority,
        due_on: Option<LocalDate>,
        deadline_on: Option<LocalDate>,
        now: Timestamp,
    ) -> Result<(), DomainError> {
        let title = validated_title(title)?;
        let notes = match notes {
            Some(notes) => {
                let trimmed = notes.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    let graphemes = grapheme_count(trimmed);
                    if graphemes > MAX_NOTES_GRAPHEMES {
                        return Err(DomainError::NotesTooLong {
                            graphemes,
                            max: MAX_NOTES_GRAPHEMES,
                        });
                    }
                    Some(trimmed.to_owned())
                }
            }
            None => None,
        };
        self.title = title;
        self.notes = notes;
        self.priority = priority;
        self.due_on = due_on;
        self.deadline_on = deadline_on;
        self.updated_at = now;
        Ok(())
    }

    /// Moves the task to `project`, clearing its section when the project
    /// changes. Assigning the current project keeps the current section.
    ///
    /// # Errors
    ///
    /// This cannot fail today; the result keeps assignment uniform with
    /// [`Task::assign_section`].
    pub fn assign_project(
        &mut self,
        project: Option<ProjectId>,
        now: Timestamp,
    ) -> Result<(), DomainError> {
        let section = if self.project_id == project {
            self.section_id
        } else {
            None
        };
        self.assign_section(section, project, now)
    }

    /// Sets the task's project and section together, recording the change at
    /// `now`.
    ///
    /// A section may only be assigned when its owning project is supplied; the
    /// core cannot look up which project a section belongs to, so the caller
    /// supplies it.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::SectionRequiresProject`] when `section` is set
    /// while `project` is [`None`]; the task is left unchanged.
    pub const fn assign_section(
        &mut self,
        section: Option<SectionId>,
        project: Option<ProjectId>,
        now: Timestamp,
    ) -> Result<(), DomainError> {
        if section.is_some() && project.is_none() {
            return Err(DomainError::SectionRequiresProject);
        }
        self.project_id = project;
        self.section_id = section;
        self.updated_at = now;
        Ok(())
    }

    /// Plans the task into `block` at `order`, or clears its plan when `block`
    /// is [`None`].
    ///
    /// Clearing the block clears the order as well, even when an order is
    /// supplied.
    pub const fn plan(&mut self, block: Option<BlockId>, order: Option<u16>, now: Timestamp) {
        match block {
            None => {
                self.block_id = None;
                self.planned_order = None;
            }
            Some(block) => {
                self.block_id = Some(block);
                self.planned_order = order;
            }
        }
        self.updated_at = now;
    }

    /// Marks the task done at `at`, clearing its block and planned order.
    ///
    /// A terminal task never holds a plan slot, so finishing it frees the
    /// block's minutes for other work.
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
        self.block_id = None;
        self.planned_order = None;
        self.assignee_id = None;
        self.delegated_at = None;
        self.chase_on = None;
        self.updated_at = at;
        Ok(())
    }

    /// Marks the task dropped at `at`, clearing its block and planned order.
    ///
    /// A terminal task never holds a plan slot, so dropping it frees the
    /// block's minutes for other work.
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
        self.block_id = None;
        self.planned_order = None;
        self.assignee_id = None;
        self.delegated_at = None;
        self.chase_on = None;
        self.updated_at = at;
        Ok(())
    }

    /// Clears delegation from a waiting row that predates schema v5.
    ///
    /// A `waiting` task without an assignee, delegation instant, or chase date
    /// cannot be interpreted as delegated work. The v5 migration already
    /// normalizes such stored rows to [`State::Active`], keeping their start
    /// instant; this applies the same rule to legacy `RestoreTask` undo
    /// snapshots before they are written back.
    pub fn normalize_legacy_waiting(&mut self) {
        if self.state == State::Waiting
            && (self.assignee_id.is_none()
                || self.delegated_at.is_none()
                || self.chase_on.is_none())
        {
            self.state = State::Active;
            self.assignee_id = None;
            self.delegated_at = None;
            self.chase_on = None;
        }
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

    /// Clears a future snooze so the task is visible again.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::NotSnoozed`] when no snooze is pending at `now`.
    pub fn wake(&mut self, now: Timestamp) -> Result<(), DomainError> {
        match self.snooze_until {
            Some(until) if until > now => {
                self.snooze_until = None;
                self.updated_at = now;
                Ok(())
            }
            _ => Err(DomainError::NotSnoozed),
        }
    }

    /// Delegates the task to `person` and moves it to `waiting`.
    ///
    /// Only inbox and active tasks can be delegated. The caller supplies
    /// `today` so the domain stays clock-free; `chase_on` must not be before
    /// it. A previously started task keeps [`Task::started_at`]; waiting work
    /// is simply excluded from the WIP count.
    ///
    /// Delegating frees any plan slot and clears the snooze, so a waiting task
    /// cannot occupy a block or hide from the chase lane.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::AlreadyWaiting`] when the task is already waiting,
    /// [`DomainError::InvalidTransition`] when it is terminal, and
    /// [`DomainError::ChaseInPast`] when `chase_on` is before `today`. Every
    /// rejection leaves the task unchanged.
    pub fn delegate(
        &mut self,
        person: PersonId,
        chase_on: LocalDate,
        today: LocalDate,
        now: Timestamp,
    ) -> Result<(), DomainError> {
        match self.state {
            State::Inbox | State::Active => {}
            State::Waiting => return Err(DomainError::AlreadyWaiting),
            State::Done | State::Dropped => {
                return Err(DomainError::InvalidTransition {
                    action: "delegate",
                    state: self.state,
                });
            }
        }
        if chase_on < today {
            return Err(DomainError::ChaseInPast { chase_on });
        }
        self.state = State::Waiting;
        self.assignee_id = Some(person);
        self.delegated_at = Some(now);
        self.chase_on = Some(chase_on);
        self.block_id = None;
        self.planned_order = None;
        self.snooze_until = None;
        self.updated_at = now;
        Ok(())
    }

    /// Resumes a waiting task, returning it to `active`.
    ///
    /// The assignee, delegation instant, and chase date are cleared; the person
    /// survives only in the audit event written by the controller.
    /// [`Task::activated_at`] is set when absent and kept otherwise, and
    /// [`Task::started_at`] is never touched.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::NotWaiting`] when the task is not waiting.
    pub fn resume(&mut self, now: Timestamp) -> Result<(), DomainError> {
        if self.state != State::Waiting {
            return Err(DomainError::NotWaiting);
        }
        self.state = State::Active;
        self.assignee_id = None;
        self.delegated_at = None;
        self.chase_on = None;
        self.activated_at.get_or_insert(now);
        self.updated_at = now;
        Ok(())
    }

    /// Moves a waiting task's chase date to `to`.
    ///
    /// `to` may be today, so a task can be chased again on the day it was
    /// chased.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::NotWaiting`] when the task is not waiting and
    /// [`DomainError::ChaseInPast`] when `to` is before `today`. A rejection
    /// leaves the task unchanged.
    pub fn push_chase(
        &mut self,
        to: LocalDate,
        today: LocalDate,
        now: Timestamp,
    ) -> Result<(), DomainError> {
        if self.state != State::Waiting {
            return Err(DomainError::NotWaiting);
        }
        if to < today {
            return Err(DomainError::ChaseInPast { chase_on: to });
        }
        self.chase_on = Some(to);
        self.updated_at = now;
        Ok(())
    }

    /// Returns whether a waiting task's chase date is `today` or earlier.
    #[must_use]
    pub fn is_chase_due(&self, today: LocalDate) -> bool {
        self.state == State::Waiting && self.chase_on.is_some_and(|chase_on| chase_on <= today)
    }

    /// Returns whether the task is an upcoming copy of a recurring series: an
    /// active task with a rule whose due date is after `today`.
    ///
    /// Upcoming copies stay out of sight until they fall due, like a future
    /// snooze, without touching [`Task::snooze_until`].
    #[must_use]
    pub fn is_upcoming(&self, today: LocalDate) -> bool {
        self.state == State::Active && self.recurrence.is_some() && self.due_on > Some(today)
    }

    /// Returns whether default views show the task at `now` on `today`: it is
    /// neither snoozed past `now` nor an [upcoming](Self::is_upcoming) copy.
    ///
    /// This is the visibility a [`Query`](crate::Query) with `today` set and
    /// `include_snoozed` off applies, for callers that filter tasks outside a
    /// [`TaskIndex`](crate::TaskIndex).
    #[must_use]
    pub fn is_visible(&self, now: Timestamp, today: LocalDate) -> bool {
        self.snooze_until.is_none_or(|until| until <= now) && !self.is_upcoming(today)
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
    use crate::day::BlockId;
    use crate::test_support::date;
    use crate::time::Timestamp;

    fn ts(millis: i64) -> Timestamp {
        Timestamp::from_millisecond(millis).unwrap()
    }

    #[test]
    fn old_json_decodes_without_recurrence() {
        let task = Task::new("old", ts(1)).unwrap();
        let mut value = serde_json::to_value(&task).unwrap();
        let object = value.as_object_mut().unwrap();
        for key in [
            "recurrence",
            "recur_anchor",
            "series_id",
            "pref_block",
            "pref_block_offered_on",
            "due_hold_checked_on",
        ] {
            assert!(object.remove(key).is_some(), "{key} serialized");
        }
        let decoded: Task = serde_json::from_value(value).unwrap();
        assert_eq!(decoded.recurrence, None);
        assert_eq!(decoded.recur_anchor, None);
        assert_eq!(decoded.series_id, None);
        assert_eq!(decoded.pref_block, None);
        assert_eq!(decoded.pref_block_offered_on, None);
        assert_eq!(decoded.due_hold_checked_on, None);
        assert_eq!(decoded, task);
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
    fn editing_notes_keeps_paragraphs_and_clears_whitespace() {
        let mut task = Task::new("draft", ts(1)).unwrap();
        task.edit(
            "  rewrite  ",
            Some("  two paragraphs\n\nwith detail  "),
            Priority::P1,
            Some(date(2026, 12, 2)),
            Some(date(2026, 12, 4)),
            ts(2),
        )
        .unwrap();
        assert_eq!(task.title, "rewrite");
        assert_eq!(task.notes.as_deref(), Some("two paragraphs\n\nwith detail"));
        assert_eq!(task.priority, Priority::P1);
        assert_eq!(task.due_on, Some(date(2026, 12, 2)));
        assert_eq!(task.deadline_on, Some(date(2026, 12, 4)));
        assert_eq!(task.updated_at, ts(2));

        task.edit("rewrite", Some("   "), Priority::P1, None, None, ts(3))
            .unwrap();
        assert_eq!(task.notes, None);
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
    fn completing_and_dropping_clear_the_plan_slot() {
        let block = BlockId::new();
        let mut done = Task::new("done", ts(10)).unwrap();
        done.plan(Some(block), Some(3), ts(15));
        done.complete(ts(20)).unwrap();
        assert_eq!(done.block_id, None);
        assert_eq!(done.planned_order, None);

        let mut dropped = Task::new("dropped", ts(10)).unwrap();
        dropped.plan(Some(block), Some(7), ts(15));
        dropped.drop_task(ts(20)).unwrap();
        assert_eq!(dropped.block_id, None);
        assert_eq!(dropped.planned_order, None);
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
    fn new_task_has_no_project_or_section() {
        let t = Task::new("x", ts(1)).unwrap();
        assert_eq!(t.project_id, None);
        assert_eq!(t.section_id, None);
    }

    #[test]
    fn changing_project_clears_section() {
        let mut t = Task::new("x", ts(1)).unwrap();
        let p1 = ProjectId::new();
        let p2 = ProjectId::new();
        let s = SectionId::new();
        t.assign_project(Some(p1), ts(2)).unwrap();
        t.assign_section(Some(s), Some(p1), ts(3)).unwrap();
        t.assign_project(Some(p2), ts(4)).unwrap();
        assert_eq!(t.project_id, Some(p2));
        assert_eq!(t.section_id, None);
    }

    #[test]
    fn assigning_the_same_project_keeps_the_section() {
        let mut t = Task::new("x", ts(1)).unwrap();
        let p = ProjectId::new();
        let s = SectionId::new();
        t.assign_project(Some(p), ts(2)).unwrap();
        t.assign_section(Some(s), Some(p), ts(3)).unwrap();
        t.assign_project(Some(p), ts(4)).unwrap();
        assert_eq!(t.project_id, Some(p));
        assert_eq!(t.section_id, Some(s));
        assert_eq!(t.updated_at, ts(4));
    }

    #[test]
    fn clearing_the_project_clears_the_section() {
        let mut t = Task::new("x", ts(1)).unwrap();
        let p = ProjectId::new();
        let s = SectionId::new();
        t.assign_project(Some(p), ts(2)).unwrap();
        t.assign_section(Some(s), Some(p), ts(3)).unwrap();
        t.assign_project(None, ts(4)).unwrap();
        assert_eq!(t.project_id, None);
        assert_eq!(t.section_id, None);
        assert_eq!(t.updated_at, ts(4));
    }

    #[test]
    fn assigning_a_section_sets_project_section_and_updated_at() {
        let mut t = Task::new("x", ts(1)).unwrap();
        let p = ProjectId::new();
        let s = SectionId::new();
        t.assign_section(Some(s), Some(p), ts(2)).unwrap();
        assert_eq!(t.project_id, Some(p));
        assert_eq!(t.section_id, Some(s));
        assert_eq!(t.updated_at, ts(2));
    }

    #[test]
    fn assign_section_without_a_project_is_rejected() {
        let mut t = Task::new("x", ts(1)).unwrap();
        let p = ProjectId::new();
        let s1 = SectionId::new();
        let s2 = SectionId::new();
        t.assign_section(Some(s1), Some(p), ts(2)).unwrap();
        assert!(matches!(
            t.assign_section(Some(s2), None, ts(3)),
            Err(DomainError::SectionRequiresProject)
        ));
        assert_eq!(t.project_id, Some(p));
        assert_eq!(t.section_id, Some(s1));
        assert_eq!(t.updated_at, ts(2));
    }

    #[test]
    fn task_json_without_assignment_fields_defaults_them_to_none() {
        let json = r#"{
            "id": "01ARZ3NDEKTSV4RRFFQ69G5FAV",
            "title": "legacy task",
            "notes": null,
            "state": "inbox",
            "priority": "P4",
            "kind": "admin",
            "due_on": null,
            "deadline_on": null,
            "estimate_min": null,
            "snooze_until": null,
            "started_at": null,
            "completed_at": null,
            "dropped_at": null,
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z"
        }"#;
        let task: Task = serde_json::from_str(json).unwrap();
        assert_eq!(task.title, "legacy task");
        assert_eq!(task.project_id, None);
        assert_eq!(task.section_id, None);
        assert_eq!(task.activated_at, None);
        assert_eq!(task.block_id, None);
        assert_eq!(task.planned_order, None);
        assert_eq!(task.assignee_id, None);
        assert_eq!(task.delegated_at, None);
        assert_eq!(task.chase_on, None);
    }

    #[test]
    fn plan_sets_the_block_and_order_together() {
        let mut task = Task::new("planned", ts(1)).unwrap();
        let block = BlockId::new();
        task.plan(Some(block), Some(3), ts(2));
        assert_eq!(task.block_id, Some(block));
        assert_eq!(task.planned_order, Some(3));
        assert_eq!(task.updated_at, ts(2));
    }

    #[test]
    fn planning_without_a_block_clears_both() {
        let mut task = Task::new("planned", ts(1)).unwrap();
        task.plan(Some(BlockId::new()), Some(1), ts(2));
        task.plan(None, Some(4), ts(3));
        assert_eq!(task.block_id, None);
        assert_eq!(task.planned_order, None);
        assert_eq!(task.updated_at, ts(3));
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

    fn inbox() -> Task {
        Task::new("delegate me", ts(1)).unwrap()
    }

    fn active() -> Task {
        let mut task = inbox();
        task.state = State::Active;
        task
    }

    fn waiting() -> Task {
        let mut task = active();
        task.delegate(PersonId::new(), date(2026, 12, 2), date(2026, 12, 1), ts(2))
            .unwrap();
        task
    }

    #[test]
    fn delegate_moves_inbox_to_waiting_and_sets_the_fields() {
        let mut task = inbox();
        let person = PersonId::new();
        task.delegate(person, date(2026, 12, 1), date(2026, 12, 1), ts(2))
            .unwrap();
        assert_eq!(task.state, State::Waiting);
        assert_eq!(task.assignee_id, Some(person));
        assert_eq!(task.delegated_at, Some(ts(2)));
        assert_eq!(task.chase_on, Some(date(2026, 12, 1)));
        assert_eq!(task.updated_at, ts(2));
        assert_eq!(task.started_at, None);
    }

    #[test]
    fn delegate_from_active_keeps_started_and_activated_instants() {
        let mut task = active();
        task.started_at = Some(ts(5));
        task.activated_at = Some(ts(6));
        task.delegate(
            PersonId::new(),
            date(2026, 12, 2),
            date(2026, 12, 1),
            ts(10),
        )
        .unwrap();
        assert_eq!(task.state, State::Waiting);
        assert_eq!(task.started_at, Some(ts(5)));
        assert_eq!(task.activated_at, Some(ts(6)));
    }

    #[test]
    fn delegating_a_planned_task_frees_its_slot() {
        let mut task = active();
        task.plan(Some(BlockId::new()), Some(3), ts(2));
        task.delegate(PersonId::new(), date(2026, 12, 2), date(2026, 12, 1), ts(3))
            .unwrap();
        assert_eq!(task.block_id, None);
        assert_eq!(task.planned_order, None);
    }

    #[test]
    fn delegating_a_snoozed_task_clears_the_snooze() {
        let mut task = active();
        task.snooze(ts(1), ts(99)).unwrap();
        task.delegate(PersonId::new(), date(2026, 12, 2), date(2026, 12, 1), ts(3))
            .unwrap();
        assert_eq!(task.snooze_until, None);
    }

    #[test]
    fn delegate_from_waiting_is_already_waiting() {
        let mut task = waiting();
        let before = task.clone();
        assert_eq!(
            task.delegate(
                PersonId::new(),
                date(2026, 12, 3),
                date(2026, 12, 1),
                ts(20)
            ),
            Err(DomainError::AlreadyWaiting)
        );
        assert_eq!(task, before);
    }

    #[test]
    fn delegate_from_a_terminal_task_is_an_invalid_transition() {
        for terminal in [State::Done, State::Dropped] {
            let mut task = inbox();
            task.state = terminal;
            assert_eq!(
                task.delegate(PersonId::new(), date(2026, 12, 2), date(2026, 12, 1), ts(2)),
                Err(DomainError::InvalidTransition {
                    action: "delegate",
                    state: terminal,
                })
            );
            assert_eq!(task.state, terminal);
            assert_eq!(task.assignee_id, None);
        }
    }

    #[test]
    fn delegate_rejects_a_chase_date_before_today() {
        let mut task = inbox();
        let before = task.clone();
        assert_eq!(
            task.delegate(
                PersonId::new(),
                date(2026, 11, 30),
                date(2026, 12, 1),
                ts(2)
            ),
            Err(DomainError::ChaseInPast {
                chase_on: date(2026, 11, 30),
            })
        );
        assert_eq!(task, before);
    }

    #[test]
    fn resume_returns_to_active_and_clears_delegation() {
        let mut task = active();
        task.started_at = Some(ts(5));
        task.delegate(PersonId::new(), date(2026, 12, 2), date(2026, 12, 1), ts(2))
            .unwrap();
        task.resume(ts(20)).unwrap();
        assert_eq!(task.state, State::Active);
        assert_eq!(task.assignee_id, None);
        assert_eq!(task.delegated_at, None);
        assert_eq!(task.chase_on, None);
        assert_eq!(task.activated_at, Some(ts(20)));
        assert_eq!(task.started_at, Some(ts(5)));
        assert_eq!(task.updated_at, ts(20));
    }

    #[test]
    fn resume_keeps_an_existing_activation_instant() {
        let mut task = waiting();
        task.activated_at = Some(ts(5));
        task.resume(ts(20)).unwrap();
        assert_eq!(task.activated_at, Some(ts(5)));
    }

    #[test]
    fn resume_refuses_a_task_that_is_not_waiting() {
        for task in [inbox(), active(), {
            let mut done = inbox();
            done.state = State::Done;
            done
        }] {
            let mut task = task;
            let before = task.clone();
            assert_eq!(task.resume(ts(20)), Err(DomainError::NotWaiting));
            assert_eq!(task, before);
        }
    }

    #[test]
    fn push_chase_updates_a_waiting_task() {
        let mut task = waiting();
        task.push_chase(date(2026, 12, 4), date(2026, 12, 2), ts(20))
            .unwrap();
        assert_eq!(task.chase_on, Some(date(2026, 12, 4)));
        assert_eq!(task.updated_at, ts(20));
        task.push_chase(date(2026, 12, 2), date(2026, 12, 2), ts(21))
            .unwrap();
        assert_eq!(task.chase_on, Some(date(2026, 12, 2)));
    }

    #[test]
    fn push_chase_refuses_a_task_that_is_not_waiting() {
        let mut task = active();
        assert_eq!(
            task.push_chase(date(2026, 12, 2), date(2026, 12, 1), ts(2)),
            Err(DomainError::NotWaiting)
        );
        assert_eq!(task.chase_on, None);
    }

    #[test]
    fn push_chase_rejects_a_date_before_today() {
        let mut task = waiting();
        let before = task.clone();
        assert_eq!(
            task.push_chase(date(2026, 11, 30), date(2026, 12, 2), ts(20)),
            Err(DomainError::ChaseInPast {
                chase_on: date(2026, 11, 30),
            })
        );
        assert_eq!(task, before);
    }

    #[test]
    fn push_chase_crosses_a_month_and_a_year() {
        let mut task = waiting();
        task.push_chase(date(2027, 1, 4), date(2026, 12, 31), ts(20))
            .unwrap();
        assert_eq!(task.chase_on, Some(date(2027, 1, 4)));
    }

    #[test]
    fn chase_is_due_only_for_a_waiting_task_on_or_after_its_chase_date() {
        let mut task = waiting();
        assert!(!task.is_chase_due(date(2026, 12, 1)));
        assert!(task.is_chase_due(date(2026, 12, 2)));
        assert!(task.is_chase_due(date(2026, 12, 3)));

        task.state = State::Active;
        assert!(!task.is_chase_due(date(2026, 12, 3)));

        let mut no_chase = waiting();
        no_chase.chase_on = None;
        assert!(!no_chase.is_chase_due(date(2026, 12, 3)));
    }

    #[test]
    fn completing_a_waiting_task_clears_delegation() {
        let mut task = waiting();
        task.complete(ts(20)).unwrap();
        assert_eq!(task.assignee_id, None);
        assert_eq!(task.delegated_at, None);
        assert_eq!(task.chase_on, None);
    }

    #[test]
    fn dropping_a_waiting_task_clears_delegation() {
        let mut task = waiting();
        task.drop_task(ts(20)).unwrap();
        assert_eq!(task.assignee_id, None);
        assert_eq!(task.delegated_at, None);
        assert_eq!(task.chase_on, None);
    }

    #[test]
    fn default_chase_date_skips_the_weekend() {
        let friday = date(2026, 11, 27);
        assert_eq!(default_chase_date(friday), date(2026, 12, 1));
    }

    #[test]
    fn default_chase_date_from_a_weekend_is_tuesday() {
        // Saturday 2026-11-28 and Sunday 2026-11-29 both chase on Tuesday.
        assert_eq!(default_chase_date(date(2026, 11, 28)), date(2026, 12, 1));
        assert_eq!(default_chase_date(date(2026, 11, 29)), date(2026, 12, 1));
    }

    #[test]
    fn default_chase_date_crosses_a_month_and_a_year() {
        // Thursday 2026-12-31 plus two working days is Monday 2027-01-04.
        assert_eq!(default_chase_date(date(2026, 12, 31)), date(2027, 1, 4));
        // Friday 2026-11-27 plus two working days is Tuesday 2026-12-01.
        assert_eq!(default_chase_date(date(2026, 11, 27)), date(2026, 12, 1));
    }

    #[test]
    fn is_visible_hides_future_snoozes_and_upcoming_copies_like_the_index() {
        let today = date(2026, 12, 8);
        let mut copy = Task::new("water the plants", ts(1)).unwrap();
        copy.state = State::Active;
        copy.due_on = Some(date(2026, 12, 11));
        copy.recurrence = Some(Recurrence::EveryDays(3));
        let mut snoozed = Task::new("call back", ts(1)).unwrap();
        snoozed.snooze(ts(1), ts(100)).unwrap();
        let plain = Task::new("plain", ts(1)).unwrap();
        let tasks = [copy.clone(), snoozed.clone(), plain.clone()];

        let query = crate::Query {
            today: Some(today),
            ..crate::Query::new(ts(50))
        };
        let index = crate::TaskIndex::new(tasks.clone());
        let mut shown: Vec<TaskId> = index.query(&query).iter().map(|task| task.id).collect();
        shown.sort_unstable();
        let mut visible: Vec<TaskId> = tasks
            .iter()
            .filter(|task| task.is_visible(ts(50), today))
            .map(|task| task.id)
            .collect();
        visible.sort_unstable();
        assert_eq!(visible, shown);
        assert_eq!(visible, [plain.id]);

        assert!(snoozed.is_visible(ts(100), today), "the snooze expired");
        assert!(
            copy.is_visible(ts(50), date(2026, 12, 11)),
            "the copy is due"
        );
    }

    #[test]
    fn delegated_task_round_trips_through_json() {
        let mut task = waiting();
        task.assignee_id = Some(PersonId::new());
        let json = serde_json::to_string(&task).unwrap();
        let decoded: Task = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, task);
    }
}

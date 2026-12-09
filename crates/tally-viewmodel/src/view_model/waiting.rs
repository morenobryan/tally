//! The Waiting screen: delegated work grouped by person.

use std::collections::HashMap;

use jiff::ToSpan as _;
use tally_core::{
    Command, Controller, DomainError, LocalDate, PersonId, ProjectId, Query, State, TaskId,
    TaskSink, Timestamp,
};

use super::shared::repeat_label;
use crate::i18n::{localized_error, t, tf};
use crate::markdown::{InlineSpan, parse_title};

/// One waiting task as the Waiting screen shows it.
///
/// Built once per refresh; rendering reads the cache rather than the
/// controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingRow {
    /// Task this row represents.
    pub task_id: TaskId,
    /// Title, copied once per refresh.
    pub title: String,
    /// Title parsed once as inline markdown, for styled drawing.
    pub title_spans: Vec<InlineSpan>,
    /// Name of the person the task waits on.
    pub person: String,
    /// Whole local days since delegation, never negative.
    pub days_waiting: u32,
    /// The date the task is next chased, or `None` for a legacy row without one.
    pub chase_on: Option<LocalDate>,
    /// Whether `chase_on` is today or earlier.
    pub due: bool,
    /// Priority, 1 (P1) through 4 (P4), for the row's ring.
    pub priority: u8,
    /// The task was started before it was delegated (`started_at` is kept
    /// while waiting): resuming it takes a WIP slot.
    pub started: bool,
    /// The task's project name; empty for Inbox work.
    pub project_name: String,
    /// The repeat rule's short label ("every 3 days"); empty when the task
    /// does not repeat.
    pub repeat_label: String,
}

/// Cached per-person totals for the Waiting screen's headers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WaitingPersonCount {
    /// Tasks waiting on this person.
    pub total: u32,
    /// Chases due today or earlier.
    pub due: u32,
}

/// The Waiting screen's rows and selection, without any GUI types.
///
/// Rows are grouped by person; groups are ordered by their earliest chase and
/// rows within a group by chase, then title.
pub struct WaitingViewModel {
    /// Waiting tasks, in person-group display order.
    pub rows: Vec<WaitingRow>,
    /// Task the keyboard cursor is on, when the list is not empty.
    pub selected: Option<TaskId>,
    /// Per-person totals, built with the rows so headers never rescan.
    counts: HashMap<String, WaitingPersonCount>,
    error: Option<String>,
}

impl core::fmt::Debug for WaitingViewModel {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("WaitingViewModel")
            .field("row_count", &self.rows.len())
            .finish_non_exhaustive()
    }
}

impl Default for WaitingViewModel {
    fn default() -> Self {
        Self::new()
    }
}

impl WaitingViewModel {
    /// Builds an empty Waiting view. Call [`refresh`](Self::refresh) to fill it.
    #[must_use]
    pub fn new() -> Self {
        Self {
            rows: Vec::new(),
            selected: None,
            counts: HashMap::new(),
            error: None,
        }
    }

    /// Clears the last refusal; used when the screen is left.
    pub fn clear_error(&mut self) {
        self.error = None;
    }

    /// Returns the cached total and due count for one person.
    #[must_use]
    pub fn person_count(&self, person: &str) -> WaitingPersonCount {
        self.counts.get(person).copied().unwrap_or_default()
    }

    /// Rebuilds the rows from the controller, keeping a still-visible selection.
    ///
    /// A resumed task leaves the list, so the selection clamps to the row that
    /// moved into its place. Pushing a chase keeps the row and moves it in the
    /// order, with the same task still selected.
    pub fn refresh<S: TaskSink>(&mut self, controller: &Controller<S>, today: LocalDate) {
        let previous = self.selected;
        let previous_index =
            previous.and_then(|id| self.rows.iter().position(|row| row.task_id == id));
        let names: HashMap<PersonId, String> = controller
            .persons()
            .into_iter()
            .map(|person| (person.id, person.name.clone()))
            .collect();
        let project_names: HashMap<ProjectId, String> = controller
            .projects()
            .into_iter()
            .map(|project| (project.id, project.name.clone()))
            .collect();
        let tasks = controller.tasks(&Query {
            states: vec![State::Waiting],
            include_snoozed: false,
            ..Query::new(controller.now())
        });
        let mut rows: Vec<WaitingRow> = tasks
            .into_iter()
            .map(|task| {
                let person = task
                    .assignee_id
                    .and_then(|id| names.get(&id))
                    .cloned()
                    .unwrap_or_default();
                let chase_on = task.chase_on;
                let delegated_date = task.delegated_at.map_or(today, local_date_of);
                let days = (today - delegated_date).get_days().max(0);
                WaitingRow {
                    task_id: task.id,
                    title_spans: parse_title(&task.title),
                    title: task.title.clone(),
                    person,
                    days_waiting: u32::try_from(days).unwrap_or(u32::MAX),
                    chase_on,
                    due: chase_on.is_some_and(|chase_on| chase_on <= today),
                    priority: task.priority as u8,
                    started: task.started_at.is_some(),
                    project_name: task
                        .project_id
                        .and_then(|id| project_names.get(&id))
                        .cloned()
                        .unwrap_or_default(),
                    repeat_label: repeat_label(task),
                }
            })
            .collect();
        // Person groups by their earliest chase, then name; rows inside a group
        // by chase and title. Cached keys lowercase each name and title once,
        // not once per comparison, and the flat list stays ready for headers.
        let earliest = earliest_chase_by_person(&rows);
        rows.sort_by_cached_key(|row| {
            (
                earliest.get(&row.person).copied().unwrap_or(LocalDate::MAX),
                row.person.to_lowercase(),
                row.chase_on.unwrap_or(LocalDate::MAX),
                row.title.to_lowercase(),
                row.task_id,
            )
        });
        let mut counts: HashMap<String, WaitingPersonCount> = HashMap::new();
        for row in &rows {
            let count = counts.entry(row.person.clone()).or_default();
            count.total = count.total.saturating_add(1);
            if row.due {
                count.due = count.due.saturating_add(1);
            }
        }
        self.rows = rows;
        self.counts = counts;
        self.selected = self.selection_after_refresh(previous, previous_index);
    }

    /// Handles one Waiting key, dispatching resume or push-chase through the
    /// controller and returning whether to leave the screen.
    ///
    /// Refusals leave the rows untouched and record the error for the notice.
    pub fn handle<S: TaskSink>(
        &mut self,
        key: WaitingKey,
        controller: &mut Controller<S>,
        today: LocalDate,
    ) -> WaitingAction {
        self.error = None;
        match key {
            WaitingKey::Next => {
                self.move_by(1);
                WaitingAction::Changed
            }
            WaitingKey::Prev => {
                self.move_by(-1);
                WaitingAction::Changed
            }
            WaitingKey::Resume => {
                let Some(id) = self.selected else {
                    return WaitingAction::Changed;
                };
                match controller.dispatch(Command::ResumeWaiting(id)) {
                    Ok(_) => self.refresh(controller, today),
                    Err(error) => {
                        let mut message =
                            tf("Could not resume the task. {}", &[&localized_error(&error)]);
                        if matches!(error, DomainError::WipLimit { .. }) {
                            // T-10: say where the started tasks are.
                            message.push(' ');
                            message.push_str(t(
                                "Press esc for the List: started tasks have a half-filled ring.",
                            ));
                        }
                        self.error = Some(message);
                    }
                }
                WaitingAction::Changed
            }
            WaitingKey::Push | WaitingKey::PushWeek => {
                let Some(id) = self.selected else {
                    return WaitingAction::Changed;
                };
                // `p` takes the default (two working days); `⇧p` chases in a week.
                let chase_on =
                    (key == WaitingKey::PushWeek).then(|| today.saturating_add(7.days()));
                match controller.dispatch(Command::PushChase { id, chase_on }) {
                    Ok(_) => self.refresh(controller, today),
                    Err(error) => {
                        self.error = Some(tf(
                            "Could not push the chase. {}",
                            &[&localized_error(&error)],
                        ));
                    }
                }
                WaitingAction::Changed
            }
            WaitingKey::Escape => {
                self.error = None;
                WaitingAction::Leave
            }
        }
    }

    /// Returns the message from the most recent failed action, if any.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Returns the render index of the selected row, including person headers.
    #[must_use]
    pub fn selected_display_index(&self) -> Option<usize> {
        let selected = self.selected?;
        let mut headers = 0_usize;
        let mut previous_person: Option<&str> = None;
        for (index, row) in self.rows.iter().enumerate() {
            if previous_person != Some(row.person.as_str()) {
                headers += 1;
                previous_person = Some(row.person.as_str());
            }
            if row.task_id == selected {
                return Some(index + headers);
            }
        }
        None
    }

    fn selection_after_refresh(
        &self,
        previous: Option<TaskId>,
        previous_index: Option<usize>,
    ) -> Option<TaskId> {
        if self.rows.is_empty() {
            return None;
        }
        if let Some(id) = previous.filter(|id| self.rows.iter().any(|row| row.task_id == *id)) {
            return Some(id);
        }
        let index = previous_index
            .unwrap_or(0)
            .min(self.rows.len().saturating_sub(1));
        self.rows.get(index).map(|row| row.task_id)
    }

    fn move_by(&mut self, delta: isize) {
        if self.rows.is_empty() {
            self.selected = None;
            return;
        }
        let Some(current) = self
            .selected
            .and_then(|id| self.rows.iter().position(|row| row.task_id == id))
        else {
            let index = if delta < 0 {
                self.rows.len().saturating_sub(1)
            } else {
                0
            };
            self.selected = self.rows.get(index).map(|row| row.task_id);
            return;
        };
        let last = self.rows.len().saturating_sub(1);
        let index = current.saturating_add_signed(delta).min(last);
        self.selected = self.rows.get(index).map(|row| row.task_id);
    }
}

/// Returns the earliest chase date for each person in `rows`.
fn earliest_chase_by_person(rows: &[WaitingRow]) -> HashMap<String, LocalDate> {
    let mut earliest: HashMap<String, LocalDate> = HashMap::new();
    for row in rows {
        let Some(chase_on) = row.chase_on else {
            continue;
        };
        earliest
            .entry(row.person.clone())
            .and_modify(|date| *date = (*date).min(chase_on))
            .or_insert(chase_on);
    }
    earliest
}

/// Returns the local civil date of `instant`.
fn local_date_of(instant: Timestamp) -> LocalDate {
    instant
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .date()
}

/// One keystroke the Waiting screen understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitingKey {
    /// Select the next waiting row.
    Next,
    /// Select the previous waiting row.
    Prev,
    /// Resume the selected task as active work.
    Resume,
    /// Push the selected task's chase by the default two working days.
    Push,
    /// Push the selected task's chase one week ahead (⇧p).
    PushWeek,
    /// Return to the list.
    Escape,
}

impl WaitingKey {
    pub const fn accepts_repeat(self) -> bool {
        matches!(self, Self::Next | Self::Prev)
    }
}

/// What the app must do after a Waiting key was handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitingAction {
    /// The screen changed; repaint it.
    Changed,
    /// Return to the task list.
    Leave,
}

/// Maps a keystroke to a Waiting action.
pub fn waiting_key_for(key: &str, control: bool, alt: bool) -> Option<WaitingKey> {
    if control || alt {
        return None;
    }
    match key {
        "j" | "down" => Some(WaitingKey::Next),
        "k" | "up" => Some(WaitingKey::Prev),
        "r" => Some(WaitingKey::Resume),
        "p" => Some(WaitingKey::Push),
        "shift-p" => Some(WaitingKey::PushWeek),
        "escape" => Some(WaitingKey::Escape),
        _ => None,
    }
}

/// Legend shown at the bottom of the Waiting screen.
pub const WAITING_FOOTER_HINTS: [&str; 5] = [
    "j / k move",
    "r resume",
    "p chase later",
    "↵ details",
    "esc list",
];

#[cfg(test)]
#[path = "waiting_tests.rs"]
mod tests;

//! The triage queue over the bridge (`TriageViewModel`), mirroring the
//! triage half of `TaskListView` in the former Rust UI's `task_list.rs`:
//!
//! - [`triage_handle`](TallySession::triage_handle) is
//!   [`Shell::apply_triage`]: the key, then leaving on Escape, the snooze on
//!   `n` ([`Shell::snooze_from_triage`]) and the Waiting refresh after a
//!   delegation, all in Rust. The step says whether triage was left.
//! - [`triage_type_text`](TallySession::triage_type_text) and
//!   [`triage_backspace`](TallySession::triage_backspace) are
//!   [`Shell::edit_triage_picker`].
//! - [`triage_leave`](TallySession::triage_leave) is [`Shell::leave_triage`];
//!   entering is `shell_show(Triage)` / `shell_toggle_triage`.
//!
//! The snapshot carries everything `triage_screen` looked up while drawing:
//! project and section names, dates as relative labels
//! (`i18n::due_label`), the picker's matches and the default chase date.
//! Its `error` is the screen's notice (`TaskListView::notice` while
//! triaging): the last refusal, including a snooze refusal.

use tally_core::{Priority, Task, default_chase_date};
use tally_shell::Shell;
use tally_viewmodel::i18n::{due_label, hard_due_label, lang, relative_date};
use tally_viewmodel::markdown::parse_title;
use tally_viewmodel::view_model::{Picker, TriageKey};

use crate::common::{BridgeSpan, bridge_spans, parse_task_id};
use crate::error::BridgeError;
use crate::session::{STOPPED, SessionState, TallySession};

/// The task on screen, with the names and dates the card shows.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TriageBridgeTask {
    /// The task's ULID.
    pub id: String,
    /// The title as typed.
    pub title: String,
    /// The title parsed as inline markdown.
    pub title_spans: Vec<BridgeSpan>,
    /// 1 (most urgent) through 4.
    pub priority: u8,
    /// The project's name, when the task has one.
    pub project: Option<String>,
    /// The section's name, when the task has one.
    pub section: Option<String>,
    /// The due date relative to today: "due Fri".
    pub due_label: Option<String>,
    /// The hard deadline relative to today, worded "hard due Mon".
    pub deadline_label: Option<String>,
    /// The task has a hard deadline (marked with a glyph).
    pub hard_deadline: bool,
    /// The first non-blank line of the notes, trimmed and cut to
    /// [`NOTES_LINE_MAX`] characters; `None` without notes.
    pub notes_line: Option<String>,
}

/// The longest notes preview the card carries, in characters.
pub const NOTES_LINE_MAX: usize = 160;

/// The first non-blank line of `notes`, trimmed and cut to [`NOTES_LINE_MAX`].
fn first_notes_line(notes: Option<&str>) -> Option<String> {
    let line = notes?
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    Some(line.chars().take(NOTES_LINE_MAX).collect())
}

/// Which list an open picker chooses from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TriageBridgePickerKind {
    /// Non-archived projects, by name.
    Project,
    /// The task's project's sections, by position.
    Section,
    /// People, by name.
    Person,
}

/// One picker row.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TriageBridgeMatch {
    /// The project's, section's or person's ULID.
    pub id: String,
    /// Its name.
    pub name: String,
}

/// An open picker and its matches for the current filter.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TriageBridgePicker {
    /// What it picks.
    pub kind: TriageBridgePickerKind,
    /// The text typed into the filter.
    pub query: String,
    /// The highlighted match.
    pub selected: u32,
    /// The matching rows, in order.
    pub matches: Vec<TriageBridgeMatch>,
    /// For the person picker: `default_chase_date(today)`, formatted.
    pub default_chase_on: Option<String>,
}

/// Everything the triage screen draws.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TriageBridgeSnapshot {
    /// The oldest visible inbox task, or `None` when the inbox is empty.
    pub current: Option<TriageBridgeTask>,
    /// Tasks still in the queue, including the current one.
    pub remaining: u32,
    /// The open picker.
    pub picker: Option<TriageBridgePicker>,
    /// The screen's notice: the last refusal.
    pub error: Option<String>,
    /// Started tasks (accepting or resuming work consumes a slot).
    pub wip_started: u32,
    /// The WIP cap.
    pub wip_cap: u8,
}

/// A triage keystroke (`TriageKey`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TriageBridgeKey {
    /// Accept the task, or confirm the open picker.
    Accept,
    /// Drop the task.
    Drop,
    /// Snooze the task until tomorrow 09:00.
    Snooze,
    /// Set the due date to today.
    DueToday,
    /// Set the priority, 1 through 4 (anything else is P4).
    Priority {
        /// 1 (most urgent) through 4.
        level: u8,
    },
    /// Open the project picker.
    Project,
    /// Open the section picker.
    Section,
    /// Open the person picker.
    Delegate,
    /// Move the picker highlight down.
    PickerDown,
    /// Move the picker highlight up.
    PickerUp,
    /// Close the picker, or leave triage.
    Escape,
}

impl From<TriageBridgeKey> for TriageKey {
    fn from(key: TriageBridgeKey) -> Self {
        match key {
            TriageBridgeKey::Accept => Self::Accept,
            TriageBridgeKey::Drop => Self::Drop,
            TriageBridgeKey::Snooze => Self::Snooze,
            TriageBridgeKey::DueToday => Self::DueToday,
            TriageBridgeKey::Priority { level } => Self::Priority(match level {
                1 => Priority::P1,
                2 => Priority::P2,
                3 => Priority::P3,
                _ => Priority::P4,
            }),
            TriageBridgeKey::Project => Self::Project,
            TriageBridgeKey::Section => Self::Section,
            TriageBridgeKey::Delegate => Self::Delegate,
            TriageBridgeKey::PickerDown => Self::PickerDown,
            TriageBridgeKey::PickerUp => Self::PickerUp,
            TriageBridgeKey::Escape => Self::Escape,
        }
    }
}

/// What one key did.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TriageBridgeStep {
    /// Triage was left for the list (re-read the shell snapshot).
    pub left: bool,
    /// The screen after the key.
    pub snapshot: TriageBridgeSnapshot,
}

/// Bridge-side state for this screen, kept in
/// [`Screens::triage`](super::Screens::triage): the screen's notice.
#[derive(Debug, Default)]
pub struct TriageBridge {
    notice: Option<String>,
}

impl TriageBridge {
    /// The screen as it stands.
    pub fn build(&self, shell: &Shell) -> TriageBridgeSnapshot {
        let Some(controller) = shell.controller.as_ref() else {
            return stopped_snapshot();
        };
        let triage = &shell.triage;
        let current = triage
            .current_task(controller)
            .map(|task| bridge_task(&task, shell));
        let picker = triage.picker.as_ref().map(|picker| {
            let (kind, matches, default_chase_on) = match picker {
                Picker::Project { .. } => (
                    TriageBridgePickerKind::Project,
                    triage
                        .project_matches(controller)
                        .into_iter()
                        .map(|project| match_row(project.id.to_string(), &project.name))
                        .collect(),
                    None,
                ),
                Picker::Section { .. } => (
                    TriageBridgePickerKind::Section,
                    triage
                        .section_matches(controller)
                        .into_iter()
                        .map(|section| match_row(section.id.to_string(), &section.name))
                        .collect(),
                    None,
                ),
                Picker::Person { .. } => (
                    TriageBridgePickerKind::Person,
                    triage
                        .person_matches(controller)
                        .into_iter()
                        .map(|person| match_row(person.id.to_string(), &person.name))
                        .collect(),
                    Some(relative_date(
                        lang(),
                        default_chase_date(controller.today()),
                        controller.today(),
                    )),
                ),
            };
            TriageBridgePicker {
                kind,
                query: picker.query().to_owned(),
                selected: u32::try_from(picker.selected()).unwrap_or(u32::MAX),
                matches,
                default_chase_on,
            }
        });
        TriageBridgeSnapshot {
            current,
            remaining: triage.remaining,
            picker,
            error: self.notice.clone(),
            wip_started: controller.wip().0,
            wip_cap: controller.wip().1.get(),
        }
    }

    /// `TriageViewModel::refresh`: a fresh queue and no notice.
    fn refresh(&mut self, shell: &mut Shell) {
        if let Some(controller) = shell.controller.as_ref() {
            shell.triage.refresh(controller);
        }
        self.notice = shell.triage.error().map(str::to_owned);
    }

    /// `edit_picker`: the notice follows the triage error only when the
    /// filter changed.
    fn edit(&mut self, shell: &mut Shell, text: Option<&str>) {
        if shell.edit_triage_picker(text) {
            self.notice = shell.triage.error().map(str::to_owned);
        }
    }
}

fn match_row(id: String, name: &str) -> TriageBridgeMatch {
    TriageBridgeMatch {
        id,
        name: name.to_owned(),
    }
}

/// `context_line` and `date_line`'s lookups for one task.
fn bridge_task(task: &Task, shell: &Shell) -> TriageBridgeTask {
    let controller = shell.controller.as_ref();
    let today = shell.today();
    let project = task.project_id.and_then(|id| {
        controller?
            .projects()
            .into_iter()
            .find(|project| project.id == id)
            .map(|project| project.name.clone())
    });
    let section = task.section_id.and_then(|id| {
        controller?
            .sections()
            .into_iter()
            .find(|section| section.id == id)
            .map(|section| section.name.clone())
    });
    TriageBridgeTask {
        id: task.id.to_string(),
        title: task.title.clone(),
        title_spans: bridge_spans(&parse_title(&task.title)),
        priority: match task.priority {
            Priority::P1 => 1,
            Priority::P2 => 2,
            Priority::P3 => 3,
            Priority::P4 => 4,
        },
        project,
        section,
        due_label: task.due_on.map(|date| due_label(lang(), date, today)),
        deadline_label: task
            .deadline_on
            .map(|date| hard_due_label(lang(), date, today)),
        hard_deadline: task.deadline_on.is_some(),
        notes_line: first_notes_line(task.notes.as_deref()),
    }
}

/// The snapshot returned when the worker has stopped or the vault closed.
fn stopped_snapshot() -> TriageBridgeSnapshot {
    TriageBridgeSnapshot {
        current: None,
        remaining: 0,
        picker: None,
        error: Some(STOPPED.to_owned()),
        wip_started: 0,
        wip_cap: tally_core::WIP_CAP_DEFAULT,
    }
}

impl TallySession {
    /// Runs `job` on triage and returns the next snapshot.
    fn triage(&self, job: impl FnOnce(&mut SessionState) + Send + 'static) -> TriageBridgeSnapshot {
        self.run(move |state| {
            job(state);
            state.screens.triage.build(&state.shell)
        })
        .unwrap_or_else(stopped_snapshot)
    }
}

// `UniFFI` passes strings by value; `#[must_use]` means nothing to Swift.
#[allow(clippy::needless_pass_by_value, clippy::must_use_candidate)]
#[uniffi::export]
impl TallySession {
    /// The triage screen as it stands.
    pub fn triage_snapshot(&self) -> TriageBridgeSnapshot {
        self.triage(|_| {})
    }

    /// Rebuilds the queue (the screen calls it on entering; the app also
    /// after a capture or wake while triage shows). Clears the notice.
    pub fn triage_refresh(&self) -> TriageBridgeSnapshot {
        self.triage(|state| state.screens.triage.refresh(&mut state.shell))
    }

    /// Applies one triage key ([`Shell::apply_triage`]).
    pub fn triage_handle(&self, key: TriageBridgeKey) -> TriageBridgeStep {
        self.run(move |state| {
            let step = state.shell.apply_triage(key.into());
            state.screens.triage.notice = step.notice;
            TriageBridgeStep {
                left: step.left,
                snapshot: state.screens.triage.build(&state.shell),
            }
        })
        .unwrap_or_else(|| TriageBridgeStep {
            left: false,
            snapshot: stopped_snapshot(),
        })
    }

    /// Types text into the open picker's filter (control characters are
    /// skipped).
    pub fn triage_type_text(&self, text: String) -> TriageBridgeSnapshot {
        self.triage(move |state| state.screens.triage.edit(&mut state.shell, Some(&text)))
    }

    /// Deletes the last grapheme of the open picker's filter.
    pub fn triage_backspace(&self) -> TriageBridgeSnapshot {
        self.triage(|state| state.screens.triage.edit(&mut state.shell, None))
    }

    /// Snoozes a task until tomorrow 09:00 and rebuilds the list and queue
    /// ([`Shell::snooze_from_triage`]). `triage_handle(Snooze)` already does
    /// this for the task on screen.
    ///
    /// # Errors
    ///
    /// [`BridgeError::Refused`] with the localized refusal sentence.
    pub fn triage_snooze(&self, id: String) -> Result<TriageBridgeSnapshot, BridgeError> {
        self.run(move |state| {
            let result = match parse_task_id(&id) {
                Some(id) => state.shell.snooze_from_triage(id),
                None => Err(tally_viewmodel::i18n::tf("no task with id {}", &[&id])),
            };
            state.screens.triage.notice = result.as_ref().err().cloned();
            result.map(|()| state.screens.triage.build(&state.shell))
        })
        .unwrap_or_else(|| Err(STOPPED.to_owned()))
        .map_err(BridgeError::refused)
    }

    /// Leaves triage for the list ([`Shell::leave_triage`]); nothing in any
    /// other mode. Clears the screen's notice.
    pub fn triage_leave(&self) -> TriageBridgeSnapshot {
        self.triage(|state| {
            state.shell.leave_triage();
            state.screens.triage.notice = None;
        })
    }
}

#[cfg(test)]
#[path = "triage_tests.rs"]
mod tests;

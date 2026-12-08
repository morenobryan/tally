//! The bridge for one project's focus (`FocusViewModel`, `Shell::focus_key`).
//!
//! - [`focus_snapshot`](TallySession::focus_snapshot) reads the cache; the
//!   shell rebuilds it on entry, at block boundaries (`check_wakes` while
//!   Focus shows), after undo and capture.
//! - [`focus_send`](TallySession::focus_send) and
//!   [`focus_type`](TallySession::focus_type) are `on_focus_key`: keys with
//!   the repeat gate, typed picker text, and dropping the list's own notice.
//!   They never navigate; the window applies the outcome (`shell_show(Day)`
//!   without clearing the notice is `focus_open_day`, leaving is
//!   `shell_show(List)`).
//! - [`focus_show_for`](TallySession::focus_show_for) is the Focus picker's choice
//!   (`Shell::show_focus_for`); `shell_show(Focus)` is ⌘3 (`show_focus`: the
//!   list's project filter wins over the last picker choice).
//!
//! Explanations arrive translated (`planning_explanation`).

use tally_core::ProjectId;
use tally_shell::screens::focus::focus_explanation;
use tally_viewmodel::view_model::{FocusAction, FocusBlock, FocusItem, FocusKey};

use crate::common::{BridgeSpan, bridge_spans};
use crate::common::{PlanningBlockKind, PlanningFlexibility};
use crate::session::{SessionState, TallySession};

/// One task in the next list or a section card.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FocusTask {
    /// The task's ULID.
    pub id: String,
    /// The title as typed.
    pub title: String,
    /// The title parsed as inline markdown.
    pub title_spans: Vec<BridgeSpan>,
    /// The planner's explanation in the app language; empty for planned work.
    pub explanation: String,
    /// The task has a hard deadline inside the planner's window (drawn with a flag).
    pub hard_deadline: bool,
    /// Priority, 1 (P1) through 4 (P4), for the row's ring.
    pub priority: u8,
    /// The task is active and started (the ring's half-fill).
    pub started: bool,
    /// Relative due wording ("due Fri"); empty when the task has no due date.
    pub due_label: String,
    /// The repeat rule's short label ("every 3 days"); empty when the task
    /// does not repeat.
    pub repeat_label: String,
}

/// The block containing now, or the next block today.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FocusNowBlock {
    /// The block's ULID.
    pub id: String,
    /// First minute.
    pub start_min: u16,
    /// One past the last minute.
    pub end_min: u16,
    /// Kind of work.
    pub kind: PlanningBlockKind,
    /// Committed or flexible.
    pub flexibility: PlanningFlexibility,
}

/// Planned work for one section of the focused project.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FocusSectionCard {
    /// The section's ULID, or `None` for work with no section.
    pub id: Option<String>,
    /// The section name, or the translated "No section".
    pub name: String,
    /// Planned tasks in day order.
    pub tasks: Vec<FocusTask>,
}

/// One row of the open picker.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FocusPickerRow {
    /// The project's ULID.
    pub id: String,
    /// The project's name.
    pub name: String,
    /// Open tasks in the project.
    pub open_count: u32,
    /// Open tasks of the project planned into today's blocks.
    pub planned_today: u32,
}

/// The open picker's filter and highlight.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FocusPickerState {
    /// The typed filter.
    pub query: String,
    /// Index of the highlighted row.
    pub selected: u32,
}

/// Everything the Focus screen draws.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FocusViewSnapshot {
    /// The focused project's ULID; `None` shows the choose-a-project prompt.
    pub project: Option<String>,
    /// Its name.
    pub project_name: Option<String>,
    /// Open tasks in the focused project.
    pub open_count: u32,
    /// Open tasks of the focused project planned into today's blocks.
    pub planned_count: u32,
    /// The open picker.
    pub picker: Option<FocusPickerState>,
    /// The open picker's matches.
    pub picker_rows: Vec<FocusPickerRow>,
    /// Now / next.
    pub current_block: Option<FocusNowBlock>,
    /// Up to three next priorities.
    pub next: Vec<FocusTask>,
    /// Planned work by section.
    pub sections: Vec<FocusSectionCard>,
    /// Started tasks.
    pub wip_started: u32,
    /// The WIP cap.
    pub wip_cap: u8,
    /// Whether the picker owns the keyboard (Undo/Redo are ignored).
    pub picker_filtering: bool,
}

/// A key Focus understands (`FocusKey` without typed text, which goes
/// through `focus_type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FocusCommand {
    /// ↓ in the picker.
    PickerDown,
    /// ↑ in the picker.
    PickerUp,
    /// p.
    OpenPicker,
    /// d (opens the Day), or ↵ in the picker.
    Confirm,
    /// esc.
    Escape,
    /// ⌫ in the picker.
    Backspace,
}

impl From<FocusCommand> for FocusKey {
    fn from(command: FocusCommand) -> Self {
        match command {
            FocusCommand::PickerDown => Self::PickerDown,
            FocusCommand::PickerUp => Self::PickerUp,
            FocusCommand::OpenPicker => Self::OpenPicker,
            FocusCommand::Confirm => Self::Confirm,
            FocusCommand::Escape => Self::Escape,
            FocusCommand::Backspace => Self::Backspace,
        }
    }
}

/// What the window must do after a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FocusOutcome {
    /// The cache or the picker changed.
    Changed,
    /// Open today's Day (`focus_open_day`); the list filter stays.
    OpenDay,
    /// Return to the list.
    Leave,
    /// A held key that does not repeat: nothing happened.
    Ignored,
}

/// Bridge-side state for this screen, kept in
/// [`Screens::focus`](super::Screens::focus). Empty: the shell holds it all.
#[derive(Debug, Default)]
pub struct FocusBridge;

fn task(item: &FocusItem) -> FocusTask {
    FocusTask {
        id: item.task_id.to_string(),
        title: item.title.clone(),
        title_spans: bridge_spans(&item.title_spans),
        explanation: focus_explanation(item),
        hard_deadline: item.hard_deadline,
        priority: item.priority,
        started: item.started,
        due_label: item.due_label.clone(),
        repeat_label: item.repeat_label.clone(),
    }
}

fn now_block(block: &FocusBlock) -> FocusNowBlock {
    FocusNowBlock {
        id: block.id.to_string(),
        start_min: block.start_min,
        end_min: block.end_min,
        kind: block.kind.into(),
        flexibility: block.flexibility.into(),
    }
}

/// Builds the Focus snapshot from the shell's cache.
pub fn focus_snapshot(state: &SessionState) -> FocusViewSnapshot {
    let shell = &state.shell;
    let focus = &shell.focus;
    FocusViewSnapshot {
        project: focus.project.map(|id| id.to_string()),
        project_name: focus.project_name.clone(),
        open_count: focus.open_count,
        planned_count: focus.planned_count,
        picker: focus.picker.as_ref().map(|picker| FocusPickerState {
            query: picker.query.clone(),
            selected: u32::try_from(picker.selected).unwrap_or(u32::MAX),
        }),
        picker_rows: focus
            .picker_rows
            .iter()
            .map(|row| FocusPickerRow {
                id: row.id.to_string(),
                name: row.name.clone(),
                open_count: row.open_count,
                planned_today: row.planned_today,
            })
            .collect(),
        current_block: focus.current_block.as_ref().map(now_block),
        next: focus.next.iter().map(task).collect(),
        sections: focus
            .sections
            .iter()
            .map(|section| FocusSectionCard {
                id: section.section.map(|id| id.to_string()),
                name: section.name.clone(),
                tasks: section.tasks.iter().map(task).collect(),
            })
            .collect(),
        wip_started: focus.wip.0,
        wip_cap: focus.wip.1,
        picker_filtering: focus.picker.is_some(),
    }
}

const fn empty_snapshot() -> FocusViewSnapshot {
    FocusViewSnapshot {
        project: None,
        project_name: None,
        open_count: 0,
        planned_count: 0,
        picker: None,
        picker_rows: Vec::new(),
        current_block: None,
        next: Vec::new(),
        sections: Vec::new(),
        wip_started: 0,
        wip_cap: tally_core::WIP_CAP_DEFAULT,
        picker_filtering: false,
    }
}

// `UniFFI` passes strings by value; `#[must_use]` means nothing to Swift.
#[allow(clippy::needless_pass_by_value, clippy::must_use_candidate)]
#[uniffi::export]
impl TallySession {
    /// The cached Focus state.
    pub fn focus_snapshot(&self) -> FocusViewSnapshot {
        self.run(|state| focus_snapshot(state))
            .unwrap_or_else(empty_snapshot)
    }

    /// Rebuilds Focus for today.
    pub fn focus_refresh(&self) -> FocusViewSnapshot {
        self.run(|state| {
            if let Some(controller) = &state.shell.controller {
                state.shell.focus.refresh(controller, controller.today());
            }
            focus_snapshot(state)
        })
        .unwrap_or_else(empty_snapshot)
    }

    /// One Focus key. `repeat` is the auto-repeat flag: only the picker's
    /// arrows repeat. Never navigates; see [`FocusOutcome`].
    pub fn focus_send(&self, command: FocusCommand, repeat: bool) -> FocusOutcome {
        self.run(move |state| {
            let action = state.shell.focus_key(command.into(), repeat);
            if action.is_some() {
                state.screens.list.clear_notice();
            }
            match action {
                None => FocusOutcome::Ignored,
                Some(FocusAction::Changed) => FocusOutcome::Changed,
                Some(FocusAction::OpenDay) => FocusOutcome::OpenDay,
                Some(FocusAction::Leave) => FocusOutcome::Leave,
            }
        })
        .unwrap_or(FocusOutcome::Ignored)
    }

    /// Types `text` into the open picker (control characters skipped).
    /// Returns whether anything was typed; false while the picker is closed.
    pub fn focus_type(&self, text: String) -> bool {
        self.run(move |state| {
            let typed = state.shell.focus_type(&text);
            if state.shell.focus.picker.is_some() {
                state.screens.list.clear_notice();
            }
            typed
        })
        .unwrap_or(false)
    }

    /// Shows Focus for `project` (a ULID), or the prompt for `None` or an
    /// unknown id (`Shell::show_focus_for`): the picker's choice.
    pub fn focus_show_for(&self, project: Option<String>) {
        let _ = self.run(move |state| {
            let project = project.and_then(|id| id.parse::<ProjectId>().ok());
            state.shell.show_focus_for(project);
        });
    }

    /// Focus ↵: today's Day, list filter and app notice unchanged
    /// (`Shell::show_day`).
    pub fn focus_open_day(&self) {
        let _ = self.run(|state| state.shell.show_day());
    }

    /// Whether the clock crossed a block boundary (or the date changed)
    /// since Focus last rebuilt. `shell_check_wakes` already acts on it
    /// while Focus shows; exposed for diagnostics and tests.
    pub fn focus_needs_refresh(&self) -> bool {
        self.run(|state| state.shell.focus_needs_refresh())
            .unwrap_or(false)
    }
}

#[cfg(test)]
#[path = "focus_tests.rs"]
mod tests;

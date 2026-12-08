//! Triage logic moved out of the former Rust UI code (wave 3).
//!
//! This is the key handling `TaskListView` kept around [`TriageViewModel`](crate::view_model::TriageViewModel)
//! in the former Rust UI's `task_list.rs` (`apply_triage`, `edit_picker`,
//! and `snooze` as reached from the `n` key).
//!
//! Entering and leaving stay [`Shell::toggle_triage`] and
//! [`Shell::leave_triage`].

use tally_core::TaskId;

use crate::shell::{NoticeKind, Shell};
use crate::view_model::{TriageAction, TriageKey};

/// What one triage key did, for the screen to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriageStep {
    /// Triage was left for the list (Escape with no picker open).
    pub left: bool,
    /// The screen's notice after the key: the triage refusal, a snooze
    /// refusal, or `None`.
    pub notice: Option<String>,
}

impl Shell {
    /// `TaskListView::apply_triage`: one triage command.
    ///
    /// Drops the app notice, sends the key to the triage model, then:
    /// Escape (no picker) leaves triage; Snooze runs
    /// [`Shell::snooze_from_triage`]; any key that moved the queue to another
    /// task (a delegation, an accept, a drop) rebuilds the Waiting cache, so
    /// the Waiting screen and its badge see a triage delegation. Filter moves
    /// also report a change but keep the task, so they never rescan.
    pub fn apply_triage(&mut self, key: TriageKey) -> TriageStep {
        self.clear_notice();
        let before = self.triage.current;
        let action = match self.controller.as_mut() {
            Some(controller) => self.triage.handle(key, controller),
            None => None,
        };
        if let Some(notice) = self.triage.take_notice() {
            self.set_notice(notice, NoticeKind::Info);
        }
        match action {
            Some(TriageAction::Exit) => {
                self.leave_triage();
                TriageStep {
                    left: true,
                    notice: None,
                }
            }
            Some(TriageAction::Snooze(id)) => TriageStep {
                left: false,
                notice: self.snooze_from_triage(id).err(),
            },
            Some(TriageAction::Changed) | None => {
                if self.triage.current != before {
                    self.refresh_waiting();
                }
                TriageStep {
                    left: false,
                    notice: self.triage.error().map(str::to_owned),
                }
            }
        }
    }

    /// `TaskListView::snooze` from triage: snoozes `id` until tomorrow 09:00
    /// ([`Shell::snooze_tomorrow`]), then rebuilds the list rows and the
    /// triage queue.
    ///
    /// # Errors
    ///
    /// The refusal from [`Shell::snooze_tomorrow`]. With the vault closed it
    /// does nothing and reports no error, as before.
    pub fn snooze_from_triage(&mut self, id: TaskId) -> Result<(), String> {
        self.clear_notice();
        if self.snooze_tomorrow(id)? {
            self.refresh_rows();
            self.refresh_triage();
        }
        Ok(())
    }

    /// `TaskListView::edit_picker`: types `text` into the open triage picker,
    /// or deletes its last grapheme when `text` is `None`. Control characters
    /// are skipped. Returns whether the filter changed; only then does the
    /// screen's notice become the triage error.
    pub fn edit_triage_picker(&mut self, text: Option<&str>) -> bool {
        let triage = &mut self.triage;
        let before = triage.picker.as_ref().map(|picker| picker.query().len());
        match text {
            Some(text) => {
                for ch in text.chars().filter(|ch| !ch.is_control()) {
                    triage.type_char(ch);
                }
            }
            None => triage.backspace(),
        }
        triage.picker.as_ref().map(|picker| picker.query().len()) != before
    }
}

#[cfg(test)]
#[path = "triage_tests.rs"]
mod tests;

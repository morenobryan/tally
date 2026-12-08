//! The details modal's app logic, moved out of the former Rust UI code.
//!
//! Sources: the former Rust UI's `details.rs` and the details half of
//! the former Rust UI's `task_list.rs`. Owned by the details integration
//! agent.
//!
//! The editor state (focus, open picker, calendar cursor, raw field text)
//! stays with the window; what lives here is every rule that touches the
//! vault:
//!
//! - [`Shell::open_details`] is `TaskListView::open_details`: it clears the
//!   app notice and returns the task (`None` for a missing task, a no-op).
//! - [`Shell::open_details_person_picker`] is `DetailsEditor::open_person_picker`.
//! - [`person_commands`] is `DetailsEditor::person_commands`.
//! - [`Shell::save_details`] is `TaskListView::save_details`.
//! - [`Shell::delegate_details`] is `TaskListView::delegate_details`.
//!
//! After a save or a delegation the list rows and the Waiting cache are
//! rebuilt, as the former Rust UI did. The list window drops its own notice then; the list
//! notice lives in the bridge (`ListBridge`), so the bridge clears it.

use tally_core::{Command, LocalDate, PersonId, Task, TaskId};
use tally_viewmodel::details::DetailsDraft;
use tally_viewmodel::i18n::{localized_error, t};

use crate::shell::Shell;

/// What [`Shell::save_details`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetailsSave {
    /// The edit was dispatched; rows and Waiting were rebuilt.
    Saved,
    /// The draft changed nothing, so nothing was dispatched; the modal closes.
    Unchanged,
    /// Validation or the dispatch refused; the message stays on the modal.
    Refused(String),
}

/// Builds the commands a person choice must run, in order
/// (`DetailsEditor::person_commands`).
///
/// When the draft is unchanged this is only the [`Command::Delegate`];
/// otherwise the draft is validated and saved first (`DetailsDraft::commands`:
/// the [`Command::EditTask`] and any repeat change), so the delegation is never
/// folded into the edit.
///
/// # Errors
///
/// An invalid draft returns the localized domain message and no commands.
pub fn person_commands(
    draft: &DetailsDraft,
    person: PersonId,
    today: LocalDate,
    task: &Task,
) -> Result<Vec<Command>, String> {
    let delegate = Command::Delegate {
        id: task.id,
        person,
        chase_on: None,
    };
    if draft.is_unchanged(task) {
        return Ok(vec![delegate]);
    }
    let mut commands = draft.commands(today)?;
    commands.push(delegate);
    Ok(commands)
}

impl Shell {
    /// The task as it stands, or `None` when it no longer exists.
    #[must_use]
    pub fn details_task(&self, id: TaskId) -> Option<Task> {
        self.controller
            .as_ref()
            .and_then(|controller| controller.get(id))
    }

    /// Opens the details modal on `id` (`TaskListView::open_details`): drops
    /// the app notice and returns the task. A missing task opens nothing.
    pub fn open_details(&mut self, id: TaskId) -> Option<Task> {
        self.clear_notice();
        self.details_task(id)
    }

    /// Whether the person picker may open
    /// (`DetailsEditor::open_person_picker`).
    ///
    /// # Errors
    ///
    /// "There is no one to delegate to. Add someone in People first." when there is nobody to delegate to.
    pub fn open_details_person_picker(&self) -> Result<(), String> {
        let anyone = self
            .controller
            .as_ref()
            .is_some_and(|controller| !controller.persons().is_empty());
        if anyone {
            Ok(())
        } else {
            Err(t("There is no one to delegate to. Add someone in People first.").to_owned())
        }
    }

    /// Validates and dispatches the draft (`TaskListView::save_details`).
    ///
    /// An unchanged draft dispatches nothing. A `DetailsDraft::commands`
    /// refusal or a dispatch error comes back localized; the commands go out
    /// as one journal entry. A save rebuilds the
    /// list rows and the Waiting cache.
    pub fn save_details(&mut self, draft: &DetailsDraft) -> DetailsSave {
        let Some(task) = self.details_task(draft.id()) else {
            return DetailsSave::Refused(localized_error(&tally_core::DomainError::NotFound(
                draft.id(),
            )));
        };
        if draft.is_unchanged(&task) {
            return DetailsSave::Unchanged;
        }
        let commands = match draft.commands(self.today()) {
            Ok(commands) => commands,
            Err(message) => return DetailsSave::Refused(message),
        };
        match self.dispatch_details(commands) {
            Ok(()) => DetailsSave::Saved,
            Err(message) => DetailsSave::Refused(message),
        }
    }

    /// Delegates the draft's task to `person`, saving a changed draft first
    /// (`TaskListView::delegate_details`).
    ///
    /// # Errors
    ///
    /// A refused edit returns its message and never delegates; a refused
    /// delegation returns its localized message.
    pub fn delegate_details(
        &mut self,
        draft: &DetailsDraft,
        person: PersonId,
    ) -> Result<(), String> {
        let Some(task) = self.details_task(draft.id()) else {
            return Err(localized_error(&tally_core::DomainError::NotFound(
                draft.id(),
            )));
        };
        let commands = person_commands(draft, person, self.today(), &task)?;
        self.dispatch_details(commands)
    }

    /// Dispatches `commands` in order as one undo entry, stopping at the first refusal, then
    /// rebuilds the list rows and Waiting either way.
    fn dispatch_details(&mut self, commands: Vec<Command>) -> Result<(), String> {
        let Some(controller) = self.controller.as_mut() else {
            return Err(t("Tally is quitting").to_owned());
        };
        // One journal entry, so one ⌘Z restores the row however many commands
        // the save needed.
        let result = controller.dispatch_group(commands);
        // Rebuild even after a refusal: an earlier command may have committed.
        self.refresh_rows();
        self.refresh_waiting();
        result.map(|_| ()).map_err(|error| localized_error(&error))
    }
}

#[cfg(test)]
#[path = "details_tests.rs"]
mod tests;

//! The list column's orchestration, moved out of `TaskListView` in
//! the former Rust UI's `task_list.rs` so the definition lives
//! once, in Rust.
//!
//! Each method names the former Rust UI method it replaces. The window keeps only what
//! is view state there too: which field owns the keyboard, the field text,
//! the completion timer, and its own notice (these methods return the text to
//! show instead of storing it).
//!
//! Every method that the app routes through `clear_app_notice` drops the app
//! notice ([`Shell::notice`]) first, as the former Rust UI did.

use tally_core::{
    Command, FolderId, LocalDate, PersonId, ProjectId, SectionId, TaskId, default_chase_date,
};
use tally_viewmodel::drag::{DropTarget, drop_command, inbox_drop_notice};
use tally_viewmodel::view_model::{
    DelegatePickerKey, SidebarKind, ViewAction, ViewKey, recurred_notice,
};

use crate::i18n::{localized_error, numeric_date, t};
use crate::shell::{AppMode, NoticeKind, Shell};

/// What a drop of a dragged task onto a sidebar row did (`drop_task`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropOutcome {
    /// A command ran. `notice` is [`inbox_drop_notice`] for a drop on Inbox
    /// out of a project; it is also the app notice now.
    Moved {
        /// The notice the drop set, if any.
        notice: Option<String>,
    },
    /// The task is gone or already there; nothing ran.
    Unchanged,
    /// The command was refused; the localized reason is the app notice.
    Refused(String),
}

/// The project a project view shows, for the list header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectHeader {
    /// The project.
    pub id: ProjectId,
    /// Its name.
    pub name: String,
    /// `#RRGGBB`, if set.
    pub color: Option<String>,
    /// The stored icon reference, if any.
    pub icon: Option<String>,
    /// The name of the folder it is filed in, if any.
    pub folder: Option<String>,
}

/// The open delegate picker as the list draws it (`delegate_picker_element`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegatePickerView {
    /// The filter text.
    pub query: String,
    /// The highlighted match.
    pub selected: usize,
    /// People matching `query`, in the order the picker offers them.
    pub matches: Vec<(PersonId, String)>,
    /// The default chase date, formatted (`numeric_date`).
    pub chase_on: String,
}

impl Shell {
    /// `TaskListView::apply` without its view state: one key through
    /// `handle_key_in_mode`, then the rows rebuilt after Complete, Drop,
    /// Filter and `ClearSearch` (only the rows for `ClearSearch`, which
    /// changes nothing but the query).
    ///
    /// A [`ViewAction::Snooze`] is returned undone: the caller runs
    /// [`list_snooze`](Self::list_snooze), as the former Rust UI's `apply` did. Afterwards
    /// the window shows `view_model.error()` for any other action.
    pub fn list_handle_key(&mut self, key: ViewKey, search_focused: bool) -> Option<ViewAction> {
        self.clear_notice();
        let controller = self.controller.as_mut()?;
        let action = self
            .view_model
            .handle_key_in_mode(key, search_focused, controller);
        match action {
            Some(ViewAction::Complete(_) | ViewAction::Drop(_) | ViewAction::Filter(_)) => {
                self.refresh_rows();
            }
            Some(ViewAction::ClearSearch) => self.refresh_query_rows(),
            _ => {}
        }
        if let Some(notice) = self.view_model.take_notice() {
            self.set_notice(notice, NoticeKind::Info);
        }
        action
    }

    /// The one snooze-until-tomorrow write, shared by the list
    /// ([`list_snooze`](Self::list_snooze)) and triage
    /// ([`snooze_from_triage`](Self::snooze_from_triage)), which each apply
    /// their own refresh afterwards.
    ///
    /// Returns `Ok(true)` when the task was snoozed and `Ok(false)` when the
    /// vault is closed (nothing happens and nothing is reported).
    ///
    /// # Errors
    ///
    /// The localized refusal sentence (a waiting task keeps its chase date).
    /// Nothing changes then.
    pub fn snooze_tomorrow(&mut self, id: TaskId) -> Result<bool, String> {
        let Some(controller) = self.controller.as_mut() else {
            return Ok(false);
        };
        match controller.dispatch(Command::SnoozeTomorrow(id)) {
            Ok(_) => Ok(true),
            Err(error) => Err(localized_error(&error)),
        }
    }

    /// `TaskListView::snooze`: until tomorrow at 09:00
    /// ([`snooze_tomorrow`](Self::snooze_tomorrow)), then the list and the
    /// triage queue are rebuilt.
    ///
    /// Returns the notice to show, or `None` on success.
    pub fn list_snooze(&mut self, id: TaskId) -> Option<String> {
        self.clear_notice();
        match self.snooze_tomorrow(id) {
            Ok(true) => {
                self.refresh_rows();
                self.refresh_triage();
                None
            }
            Ok(false) => None,
            Err(notice) => Some(notice),
        }
    }

    /// `TaskListView::act_on_task`: one context-menu command, then the rows
    /// rebuilt. Refusals are silent, as in the former Rust UI. Completing or
    /// dropping a recurring copy posts the next-on notice. Returns whether it
    /// ran.
    pub fn list_act_on_task(&mut self, command: Command) -> bool {
        let Some(controller) = self.controller.as_mut() else {
            return false;
        };
        let Ok(change) = controller.dispatch(command) else {
            return false;
        };
        if let Some(notice) = recurred_notice(&change, controller) {
            self.set_notice(notice, NoticeKind::Info);
        }
        self.refresh_rows();
        true
    }

    /// `TaskListView::select`: a click selects a visible row only. Returns
    /// whether it did.
    pub fn list_select(&mut self, id: TaskId) -> bool {
        self.clear_notice();
        if !self.view_model.rows.contains(&id) {
            return false;
        }
        self.view_model.selected = Some(id);
        true
    }

    /// `TaskListView::select_sidebar`: from another screen this returns to
    /// the list first. Returns whether the screen switched or the filter
    /// changed (the window then drops its notice and leaves search).
    pub fn list_choose_sidebar(&mut self, kind: SidebarKind) -> bool {
        self.clear_notice();
        let switched = self.mode != AppMode::List;
        if switched {
            self.show_list();
        }
        let action = match self.controller.as_ref() {
            Some(controller) => self.view_model.handle_sidebar(kind, controller),
            None => None,
        };
        switched || matches!(action, Some(ViewAction::Filter(_)))
    }

    /// `TaskListView::sync_search_input`: a new query refilters the rows;
    /// the sidebar and the counts are kept ([`Shell::refresh_query_rows`]).
    /// Returns whether the query changed.
    pub fn list_set_query(&mut self, query: &str) -> bool {
        if self.view_model.query == query {
            return false;
        }
        query.clone_into(&mut self.view_model.query);
        self.refresh_query_rows();
        true
    }

    /// View ▸ Show Snoozed: lists snoozed rows after the awake ones, or hides
    /// them, and rebuilds the rows. Returns whether the toggle changed.
    pub fn list_set_show_snoozed(&mut self, on: bool) -> bool {
        if self.view_model.show_snoozed() == on {
            return false;
        }
        self.view_model.set_show_snoozed(on);
        self.refresh_rows();
        true
    }

    /// `TaskListView::adjust_cap`: the WIP meter's − and +, clamped to 1…32.
    /// A refused write leaves `view_model.error()` for the notice. Returns
    /// whether the cap changed.
    pub fn list_adjust_wip_cap(&mut self, delta: i8) -> bool {
        self.clear_notice();
        let Some(controller) = self.controller.as_mut() else {
            return false;
        };
        self.view_model.adjust_wip_cap(delta, controller)
    }

    /// `TaskListView::on_delegate_picker_key` for one key: returns whether a
    /// task was delegated, in which case Waiting is rebuilt too. Refusals
    /// leave `view_model.error()` for the notice.
    pub fn list_delegate_picker_key(&mut self, key: DelegatePickerKey) -> bool {
        self.clear_notice();
        let Some(controller) = self.controller.as_mut() else {
            return false;
        };
        let delegated = self.view_model.handle_delegate_picker(key, controller);
        if delegated {
            // The delegate path also changed the Waiting cache and its badge.
            self.refresh_waiting();
        }
        delegated
    }

    /// Typed text for the delegate picker's filter; control characters are
    /// skipped, as the former Rust UI did.
    pub fn list_delegate_picker_text(&mut self, text: &str) {
        self.clear_notice();
        let Some(controller) = self.controller.as_mut() else {
            return;
        };
        for ch in text.chars().filter(|ch| !ch.is_control()) {
            self.view_model
                .handle_delegate_picker(DelegatePickerKey::Char(ch), controller);
        }
    }

    /// The open delegate picker with its matches and the chase date it will
    /// use, or `None` when it is closed.
    pub fn list_delegate_picker(&self) -> Option<DelegatePickerView> {
        let picker = self.view_model.delegate_picker.as_ref()?;
        let controller = self.controller.as_ref()?;
        Some(DelegatePickerView {
            query: picker.query().to_owned(),
            selected: picker.selected(),
            matches: self
                .view_model
                .delegate_matches(controller)
                .into_iter()
                .map(|person| (person.id, person.name.clone()))
                .collect(),
            chase_on: numeric_date(default_chase_date(controller.today())),
        })
    }

    /// `TaskListView::drop_task`: files a dragged task into `target`.
    ///
    /// On success the list, sidebar and visible screen are rebuilt
    /// ([`Shell::refresh_after_write`]), and a drop on Inbox out of a
    /// project sets "Removed from {project}; still open under All" as the app
    /// notice. A refusal becomes the app notice. The window drops its own
    /// notice either way.
    pub fn list_drop_task(&mut self, id: TaskId, target: DropTarget) -> DropOutcome {
        self.clear_notice();
        let Some(controller) = self.controller.as_mut() else {
            let message = t("Tally is quitting").to_owned();
            self.set_notice(message.clone(), NoticeKind::Error);
            return DropOutcome::Refused(message);
        };
        let previous = controller.get(id).and_then(|task| {
            let project = task.project_id?;
            controller
                .projects()
                .into_iter()
                .find(|candidate| candidate.id == project)
                .map(|found| found.name.clone())
        });
        match apply_drop(controller, id, target) {
            Ok(true) => {
                self.refresh_after_write();
                let notice = match target {
                    DropTarget::Inbox => previous.as_deref().map(inbox_drop_notice),
                    DropTarget::Project(_) => None,
                };
                self.notice.clone_from(&notice);
                self.notice_kind = NoticeKind::Info;
                DropOutcome::Moved { notice }
            }
            Ok(false) => DropOutcome::Unchanged,
            Err(message) => {
                self.set_notice(message.clone(), NoticeKind::Error);
                DropOutcome::Refused(message)
            }
        }
    }

    /// `manage_edit(ManagementEdit::SetProjectColor)`, the project menu's
    /// colour row: on success the rows (and so the sidebar) are rebuilt.
    ///
    /// # Errors
    ///
    /// The localized refusal, which is also left in `management.error` as
    /// the former Rust UI did.
    pub fn list_set_project_color(
        &mut self,
        project: ProjectId,
        color: Option<String>,
    ) -> Result<(), String> {
        let Some(controller) = self.controller.as_mut() else {
            return Err(t("Tally is quitting").to_owned());
        };
        match controller.dispatch(Command::SetProjectColor { id: project, color }) {
            Ok(_) => {
                self.refresh_rows();
                self.management.error = None;
                Ok(())
            }
            Err(error) => {
                let message = localized_error(&error);
                self.management.error = Some(message.clone());
                Err(message)
            }
        }
    }

    /// The list's inline "Add section": creates `name` in `project` right
    /// after `after` (or first), then rebuilds the rows so its heading shows.
    ///
    /// # Errors
    ///
    /// The localized refusal (an empty or spaced name, a duplicate).
    pub fn list_insert_section(
        &mut self,
        project: ProjectId,
        name: &str,
        after: Option<SectionId>,
    ) -> Result<(), String> {
        self.list_dispatch(Command::InsertSection {
            project,
            name: name.to_owned(),
            after,
        })
    }

    /// The sidebar's inline rename (a double-click on a project row): the
    /// rows, header and sidebar are rebuilt with the new name.
    ///
    /// # Errors
    ///
    /// The localized refusal (an empty or spaced name, a duplicate).
    pub fn list_rename_project(&mut self, project: ProjectId, name: &str) -> Result<(), String> {
        self.list_dispatch(Command::RenameProject {
            id: project,
            name: name.to_owned(),
        })
    }

    /// A sidebar project dragged onto another project or a folder: files it
    /// into `folder`, right before `before` (or last in the folder).
    ///
    /// # Errors
    ///
    /// The localized refusal.
    pub fn list_move_project(
        &mut self,
        project: ProjectId,
        folder: Option<FolderId>,
        before: Option<ProjectId>,
    ) -> Result<(), String> {
        self.list_dispatch(Command::MoveProject {
            id: project,
            folder,
            before,
        })
    }

    /// A section heading dragged to a new place in its project.
    ///
    /// # Errors
    ///
    /// The localized refusal.
    pub fn list_move_section(&mut self, section: SectionId, position: u32) -> Result<(), String> {
        self.list_dispatch(Command::MoveSectionTo {
            id: section,
            position,
        })
    }

    /// A task dropped on a section in a project view (`None`: "No section").
    ///
    /// # Errors
    ///
    /// The localized refusal.
    pub fn list_assign_section(
        &mut self,
        task: TaskId,
        section: Option<SectionId>,
    ) -> Result<(), String> {
        self.list_dispatch(Command::AssignSection { id: task, section })
    }

    /// The quick date picker (`t` / `⇧T`, in the list or triage): sets or
    /// clears the task's due date, or its hard deadline when `deadline`.
    ///
    /// # Errors
    ///
    /// The localized refusal (a due date after the deadline).
    pub fn list_set_date(
        &mut self,
        task: TaskId,
        deadline: bool,
        date: Option<LocalDate>,
    ) -> Result<(), String> {
        self.list_dispatch(if deadline {
            Command::SetDeadlineOn {
                id: task,
                deadline_on: date,
            }
        } else {
            Command::SetDueOn {
                id: task,
                due_on: date,
            }
        })
    }

    /// Runs one list-side edit and rebuilds the rows on success.
    fn list_dispatch(&mut self, command: Command) -> Result<(), String> {
        let Some(controller) = self.controller.as_mut() else {
            return Err(t("Tally is quitting").to_owned());
        };
        match controller.dispatch(command) {
            Ok(_) => {
                self.refresh_rows();
                Ok(())
            }
            Err(error) => Err(localized_error(&error)),
        }
    }

    /// The project a project view shows (`project_header`), with its colour,
    /// icon and folder name.
    pub fn list_project_header(&self) -> Option<ProjectHeader> {
        let project = self.composer_project()?;
        let controller = self.controller.as_ref()?;
        let found = controller
            .projects()
            .into_iter()
            .find(|candidate| candidate.id == project)?;
        let meta = controller.project_meta().get(&project);
        let folder = meta.and_then(|meta| meta.folder).and_then(|folder| {
            controller
                .folders()
                .iter()
                .find(|candidate| candidate.id == folder)
                .map(|found| found.name.clone())
        });
        Some(ProjectHeader {
            id: found.id,
            name: found.name.clone(),
            color: found.color.clone(),
            icon: meta.and_then(|meta| meta.icon.clone()),
            folder,
        })
    }

    /// The header's date kicker: `long_date(today)` in the app language.
    pub fn list_today_label(&self) -> String {
        tally_platform::locale::format_weekday_date(self.today(), self.today())
    }
}

/// Applies a drop to `controller`: `Ok(true)` when a command ran, `Ok(false)`
/// for a no-op, `Err(message)` when the command was refused.
///
/// # Errors
///
/// The localized refusal.
pub fn apply_drop<S: tally_core::TaskSink>(
    controller: &mut tally_core::Controller<S>,
    id: TaskId,
    target: DropTarget,
) -> Result<bool, String> {
    let Some(command) = drop_command(controller.get(id).as_ref(), target) else {
        return Ok(false);
    };
    controller
        .dispatch(command)
        .map(|_| true)
        .map_err(|error| localized_error(&error))
}

#[cfg(test)]
#[path = "list_tests.rs"]
mod tests;

//! The bridge for the projects, folders, sections and people panel.
//!
//! It wraps `shell.management` (`ManagementViewModel`) plus the orchestration in
//! `tally_shell::screens::management` (lists, id-only renames, the
//! `ManagementEdit` mutations, the list side effects of a key).
//!
//! Every call returns the whole panel snapshot; it is small (one row per
//! folder, active project, section and person), so there is no revision
//! scheme. Ids are ULIDs as text; an id that does not parse changes nothing.
//! Refusals land in the snapshot's `error`, already translated.
//!
//! Notices follow `TaskListView`: opening a tab, a section, a rename or an
//! archive confirmation, and every key, drop the app notice and the list's
//! own notice (`clear_app_notice` then `notice = None`).
//!
//! After a call that changes vault data (`management_handle_key` returning
//! an outcome, `management_assign_icon`, `management_file_project`,
//! `management_move_folder`, `management_delete_folder`,
//! `management_set_project_color`) the list and sidebar are already rebuilt
//! in Rust; the app re-reads its other snapshots.

use tally_core::{FolderId, IconTarget, PersonId, ProjectId, SectionId};
use tally_shell::Shell;
use tally_shell::screens::management::{ManagementEdit, ManagementLists};
use tally_viewmodel::view_model::{
    ManagementAction, ManagementCreated, ManagementKey, ManagementMode,
};

use crate::session::{STOPPED, SessionState, TallySession};

/// Which tab is open, as `ManagementMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ManagementPanelMode {
    /// No tab (the icon picker or an archive confirmation may still show).
    Closed,
    /// Create a project, or a section when `section_target` is set.
    Projects,
    /// List and create people.
    People,
    /// Create and manage folders.
    Folders,
    /// Sections grouped by project.
    Sections,
}

/// The entity an icon is chosen for, as `IconTarget`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ManagementIconRef {
    /// A project, by ULID.
    Project {
        /// ULID.
        id: String,
    },
    /// A section, by ULID.
    Section {
        /// ULID.
        id: String,
    },
    /// A folder, by ULID.
    Folder {
        /// ULID.
        id: String,
    },
}

/// The icon picker's state, as `IconPicker`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ManagementIconPickerState {
    /// The entity receiving the icon.
    pub target: ManagementIconRef,
    /// Search text.
    pub query: String,
    /// Index into the current results (the view clamps it).
    pub selected: u32,
    /// Category filter, by its untranslated catalog key.
    pub category: Option<String>,
}

/// A project awaiting the archive confirmation.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ManagementConfirmState {
    /// ULID.
    pub project: String,
    /// Its name, or `None` when unknown ("Archive this project?").
    pub name: Option<String>,
    /// Open tasks the project holds; they stay visible under All.
    pub open_tasks: u32,
}

/// A folder row, in sidebar order.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ManagementFolderRow {
    /// ULID.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Stored icon (`tabler:<slug>`), if any.
    pub icon: Option<String>,
}

/// An active project, sorted by lowercase name.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ManagementProjectRow {
    /// ULID.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Stored icon, if any.
    pub icon: Option<String>,
    /// Stored `#RRGGBB`, if any.
    pub color: Option<String>,
    /// The folder's ULID, if filed.
    pub folder: Option<String>,
    /// The folder's name; `None` when unfiled ("No folder").
    pub folder_name: Option<String>,
}

/// A section row.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ManagementSectionRow {
    /// ULID.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Stored icon, if any.
    pub icon: Option<String>,
    /// Tasks in the section, finished ones included: what a delete moves to no
    /// section.
    pub tasks: u32,
}

/// One active project's sections.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ManagementSectionGroupRow {
    /// The project's ULID.
    pub project: String,
    /// The project's name.
    pub project_name: String,
    /// Its sections.
    pub sections: Vec<ManagementSectionRow>,
}

/// A person row.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ManagementPersonRow {
    /// ULID.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Optional handle.
    pub handle: Option<String>,
    /// Tasks waiting on them; a person with any cannot be deleted.
    pub waiting: u32,
}

/// Everything the panel draws.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ManagementPanelSnapshot {
    /// The open tab.
    pub mode: ManagementPanelMode,
    /// The name input.
    pub input: String,
    /// The most recent refusal, translated.
    pub error: Option<String>,
    /// The archive confirmation.
    pub confirm: Option<ManagementConfirmState>,
    /// Folder awaiting a delete confirmation (ULID).
    pub folder_confirm: Option<String>,
    /// Folder whose name is loaded into the input.
    pub renaming_folder: Option<String>,
    /// Project whose name is loaded into the input.
    pub renaming_project: Option<String>,
    /// Person whose name is loaded into the input.
    pub renaming_person: Option<String>,
    /// Section whose name is loaded into the input.
    pub renaming_section: Option<String>,
    /// Person awaiting a delete confirmation (ULID).
    pub person_confirm: Option<String>,
    /// Section awaiting a delete confirmation (ULID).
    pub section_confirm: Option<String>,
    /// Project whose folder chooser is open.
    pub folder_picker: Option<String>,
    /// Project a section is being added to.
    pub section_target: Option<String>,
    /// The icon picker.
    pub icon_picker: Option<ManagementIconPickerState>,
    /// Icons assigned this session, newest first.
    pub recents: Vec<String>,
    /// Folders in sidebar order.
    pub folders: Vec<ManagementFolderRow>,
    /// Active projects by lowercase name.
    pub projects: Vec<ManagementProjectRow>,
    /// One group per active project, same order.
    pub section_groups: Vec<ManagementSectionGroupRow>,
    /// People in vault order.
    pub people: Vec<ManagementPersonRow>,
}

/// A key the panel handles, as `ManagementKey`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ManagementPanelKey {
    /// Submit; cancels while a confirmation is open.
    Enter,
    /// The confirm button: carry out the pending archive, person delete or
    /// section delete. The only way to confirm one.
    Confirm,
    /// Step back: rename, choosers, confirmation, then close.
    Escape,
    /// Remove the last grapheme.
    Backspace,
}

/// What a key did, as `ManagementAction`. The list side effects already ran.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ManagementOutcome {
    /// A project was created; the list now shows it.
    CreatedProject {
        /// ULID.
        id: String,
    },
    /// A section was created.
    CreatedSection {
        /// ULID.
        id: String,
    },
    /// A person was created.
    CreatedPerson {
        /// ULID.
        id: String,
    },
    /// A folder was created.
    CreatedFolder {
        /// ULID.
        id: String,
    },
    /// The project was archived; the list left its filter if it showed it.
    Archived {
        /// ULID.
        id: String,
    },
    /// The panel closed.
    Closed,
    /// The archive confirmation was dismissed.
    Cancelled,
    /// Panel state changed.
    Changed,
}

/// A key's outcome and the snapshot after it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ManagementKeyResult {
    /// What happened, or `None` when nothing the host cares about did.
    pub outcome: Option<ManagementOutcome>,
    /// The panel after the key.
    pub snapshot: ManagementPanelSnapshot,
}

/// Bridge-side state for this screen, kept in
/// [`Screens::management`](super::Screens::management). The panel keeps
/// all its state in `shell.management`.
#[derive(Debug, Default)]
pub struct ManagementBridge;

fn icon_ref(target: IconTarget) -> ManagementIconRef {
    match target {
        IconTarget::Project(id) => ManagementIconRef::Project { id: id.to_string() },
        IconTarget::Section(id) => ManagementIconRef::Section { id: id.to_string() },
        IconTarget::Folder(id) => ManagementIconRef::Folder { id: id.to_string() },
    }
}

fn parse_icon_ref(target: &ManagementIconRef) -> Option<IconTarget> {
    match target {
        ManagementIconRef::Project { id } => id.parse::<ProjectId>().ok().map(IconTarget::Project),
        ManagementIconRef::Section { id } => id.parse::<SectionId>().ok().map(IconTarget::Section),
        ManagementIconRef::Folder { id } => id.parse::<FolderId>().ok().map(IconTarget::Folder),
    }
}

fn project_id(id: &str) -> Option<ProjectId> {
    id.parse().ok()
}

fn folder_id(id: &str) -> Option<FolderId> {
    id.parse().ok()
}

fn person_id(id: &str) -> Option<PersonId> {
    id.parse().ok()
}

fn section_id(id: &str) -> Option<SectionId> {
    id.parse().ok()
}

const fn mode(mode: ManagementMode) -> ManagementPanelMode {
    match mode {
        ManagementMode::Closed => ManagementPanelMode::Closed,
        ManagementMode::Projects => ManagementPanelMode::Projects,
        ManagementMode::People => ManagementPanelMode::People,
        ManagementMode::Folders => ManagementPanelMode::Folders,
        ManagementMode::Sections => ManagementPanelMode::Sections,
    }
}

fn outcome(action: ManagementAction) -> ManagementOutcome {
    match action {
        ManagementAction::Created(ManagementCreated::Project(id)) => {
            ManagementOutcome::CreatedProject { id: id.to_string() }
        }
        ManagementAction::Created(ManagementCreated::Section(id)) => {
            ManagementOutcome::CreatedSection { id: id.to_string() }
        }
        ManagementAction::Created(ManagementCreated::Person(id)) => {
            ManagementOutcome::CreatedPerson { id: id.to_string() }
        }
        ManagementAction::Created(ManagementCreated::Folder(id)) => {
            ManagementOutcome::CreatedFolder { id: id.to_string() }
        }
        ManagementAction::Archived(id) => ManagementOutcome::Archived { id: id.to_string() },
        ManagementAction::Closed => ManagementOutcome::Closed,
        ManagementAction::Cancelled => ManagementOutcome::Cancelled,
        ManagementAction::Changed => ManagementOutcome::Changed,
    }
}

/// The panel as it stands.
pub fn build(shell: &Shell) -> ManagementPanelSnapshot {
    let panel = &shell.management;
    let ManagementLists {
        folders,
        projects,
        section_groups,
        people,
    } = shell.management_lists();
    ManagementPanelSnapshot {
        mode: mode(panel.mode),
        input: panel.input.clone(),
        error: panel.error.clone(),
        confirm: panel.confirm.map(|confirm| ManagementConfirmState {
            project: confirm.project.to_string(),
            name: shell.management_confirm_name(),
            open_tasks: shell.management_confirm_open_tasks(),
        }),
        folder_confirm: panel.folder_confirm.map(|id| id.to_string()),
        renaming_folder: panel.renaming.map(|id| id.to_string()),
        renaming_project: panel.renaming_project.map(|id| id.to_string()),
        renaming_person: panel.renaming_person.map(|id| id.to_string()),
        renaming_section: panel.renaming_section.map(|id| id.to_string()),
        person_confirm: panel.person_confirm.map(|id| id.to_string()),
        section_confirm: panel.section_confirm.map(|id| id.to_string()),
        folder_picker: panel.folder_picker.map(|id| id.to_string()),
        section_target: panel.target().map(|id| id.to_string()),
        icon_picker: panel
            .icon_picker
            .as_ref()
            .map(|picker| ManagementIconPickerState {
                target: icon_ref(picker.target),
                query: picker.query.clone(),
                selected: u32::try_from(picker.selected).unwrap_or(u32::MAX),
                category: picker.category.clone(),
            }),
        recents: panel.recents.clone(),
        folders: folders
            .into_iter()
            .map(|folder| ManagementFolderRow {
                id: folder.id.to_string(),
                name: folder.name,
                icon: folder.icon,
            })
            .collect(),
        projects: projects
            .into_iter()
            .map(|project| ManagementProjectRow {
                id: project.id.to_string(),
                name: project.name,
                icon: project.icon,
                color: project.color,
                folder: project.folder.map(|id| id.to_string()),
                folder_name: project.folder_name,
            })
            .collect(),
        section_groups: section_groups
            .into_iter()
            .map(|group| ManagementSectionGroupRow {
                project: group.project.to_string(),
                project_name: group.project_name,
                sections: group
                    .sections
                    .into_iter()
                    .map(|section| ManagementSectionRow {
                        id: section.id.to_string(),
                        name: section.name,
                        icon: section.icon,
                        tasks: section.tasks,
                    })
                    .collect(),
            })
            .collect(),
        people: people
            .into_iter()
            .map(|person| ManagementPersonRow {
                id: person.id.to_string(),
                name: person.name,
                handle: person.handle,
                waiting: person.waiting,
            })
            .collect(),
    }
}

/// The snapshot returned when the worker has stopped.
fn stopped_snapshot() -> ManagementPanelSnapshot {
    ManagementPanelSnapshot {
        mode: ManagementPanelMode::Closed,
        input: String::new(),
        error: Some(STOPPED.to_owned()),
        confirm: None,
        folder_confirm: None,
        renaming_folder: None,
        renaming_project: None,
        renaming_person: None,
        renaming_section: None,
        person_confirm: None,
        section_confirm: None,
        folder_picker: None,
        section_target: None,
        icon_picker: None,
        recents: Vec::new(),
        folders: Vec::new(),
        projects: Vec::new(),
        section_groups: Vec::new(),
        people: Vec::new(),
    }
}

/// `clear_app_notice` plus the list's own notice, as the former Rust UI openers did.
fn clear_notices(state: &mut SessionState) {
    state.shell.clear_notice();
    state.screens.list.clear_notice();
}

impl TallySession {
    /// Runs `job` and returns the panel after it.
    fn management(
        &self,
        job: impl FnOnce(&mut SessionState) + Send + 'static,
    ) -> ManagementPanelSnapshot {
        self.run(move |state| {
            job(state);
            build(&state.shell)
        })
        .unwrap_or_else(stopped_snapshot)
    }
}

// `UniFFI` passes strings by value; `#[must_use]` means nothing to Swift.
#[allow(clippy::needless_pass_by_value, clippy::must_use_candidate)]
#[uniffi::export]
impl TallySession {
    /// The panel as it stands.
    pub fn management_snapshot(&self) -> ManagementPanelSnapshot {
        self.management(|_| {})
    }

    /// Sidebar "+ Project": the Projects tab with a blank input.
    pub fn management_open_projects(&self) -> ManagementPanelSnapshot {
        self.management(|state| {
            clear_notices(state);
            state.shell.management.open_projects();
        })
    }

    /// Project header "+" / "Add section…": section creation for `project`.
    pub fn management_open_section(&self, project: String) -> ManagementPanelSnapshot {
        self.management(move |state| {
            if let Some(project) = project_id(&project) {
                clear_notices(state);
                state.shell.management.open_section(project);
            }
        })
    }

    /// Sidebar "People": the People tab.
    pub fn management_open_people(&self) -> ManagementPanelSnapshot {
        self.management(|state| {
            clear_notices(state);
            state.shell.management.open_people();
        })
    }

    /// Sidebar "+ Folder": the Folders tab.
    pub fn management_open_folders(&self) -> ManagementPanelSnapshot {
        self.management(|state| {
            clear_notices(state);
            state.shell.management.open_folders();
        })
    }

    /// The Sections tab.
    pub fn management_open_sections(&self) -> ManagementPanelSnapshot {
        self.management(|state| state.shell.management.open_sections())
    }

    /// Closes the panel, discarding the draft and any rename.
    pub fn management_close(&self) -> ManagementPanelSnapshot {
        self.management(|state| state.shell.management.close())
    }

    /// Project menu "Rename…": the Projects tab with the name loaded.
    pub fn management_open_project_rename(&self, project: String) -> ManagementPanelSnapshot {
        self.management(move |state| {
            if let Some(project) = project_id(&project) {
                clear_notices(state);
                state.shell.open_project_rename(project);
            }
        })
    }

    /// A folder name click: its name loaded for renaming.
    pub fn management_start_rename(&self, folder: String) -> ManagementPanelSnapshot {
        self.management(move |state| {
            if let Some(folder) = folder_id(&folder) {
                state.shell.start_folder_rename(folder);
            }
        })
    }

    /// Cancels a folder rename and clears the input.
    pub fn management_cancel_rename(&self) -> ManagementPanelSnapshot {
        self.management(|state| state.shell.management.cancel_rename())
    }

    /// The name field's edit: replaces the input and drops a stale error.
    pub fn management_set_input(&self, text: String) -> ManagementPanelSnapshot {
        self.management(move |state| state.shell.management.set_input(&text))
    }

    /// One key (`handle_key`) and its list side effects.
    pub fn management_handle_key(&self, key: ManagementPanelKey) -> ManagementKeyResult {
        self.run(move |state| {
            let key = match key {
                ManagementPanelKey::Enter => ManagementKey::Enter,
                ManagementPanelKey::Confirm => ManagementKey::Confirm,
                ManagementPanelKey::Escape => ManagementKey::Escape,
                ManagementPanelKey::Backspace => ManagementKey::Backspace,
            };
            state.screens.list.clear_notice();
            let action = state.shell.handle_management_key(key);
            ManagementKeyResult {
                outcome: action.map(outcome),
                snapshot: build(&state.shell),
            }
        })
        .unwrap_or_else(|| ManagementKeyResult {
            outcome: None,
            snapshot: stopped_snapshot(),
        })
    }

    /// Project header archive / "Archive…": the confirmation.
    pub fn management_request_archive(&self, project: String) -> ManagementPanelSnapshot {
        self.management(move |state| {
            if let Some(project) = project_id(&project) {
                clear_notices(state);
                state.shell.management.request_archive(project);
            }
        })
    }

    /// Opens the icon picker for `target` (closes the folder chooser).
    pub fn management_open_icon_picker(
        &self,
        target: ManagementIconRef,
    ) -> ManagementPanelSnapshot {
        self.management(move |state| {
            if let Some(target) = parse_icon_ref(&target) {
                state.shell.management.open_icon_picker(target);
            }
        })
    }

    /// Closes the icon picker without assigning.
    pub fn management_close_icon_picker(&self) -> ManagementPanelSnapshot {
        self.management(|state| state.shell.management.close_icon_picker())
    }

    /// Appends typed text to the icon search (control characters dropped).
    pub fn management_icon_query_append(&self, text: String) -> ManagementPanelSnapshot {
        self.management(move |state| {
            for ch in text.chars() {
                state.shell.management.icon_query_char(ch);
            }
        })
    }

    /// Removes the last character of the icon search.
    pub fn management_icon_query_backspace(&self) -> ManagementPanelSnapshot {
        self.management(|state| state.shell.management.icon_query_backspace())
    }

    /// Moves the picker selection by cells, clamped to `results`.
    pub fn management_icon_move(
        &self,
        dx: i32,
        dy: i32,
        columns: u32,
        results: u32,
    ) -> ManagementPanelSnapshot {
        self.management(move |state| {
            state.shell.management.icon_move(
                dx,
                dy,
                usize::try_from(columns).unwrap_or(1),
                usize::try_from(results).unwrap_or(0),
            );
        })
    }

    /// Sets or clears the picker's category filter.
    pub fn management_set_icon_category(
        &self,
        category: Option<String>,
    ) -> ManagementPanelSnapshot {
        self.management(move |state| {
            state
                .shell
                .management
                .set_icon_category(category.as_deref());
        })
    }

    /// Assigns (or clears, with `None`) an icon: remembers it, closes the
    /// picker and dispatches `SetIcon`.
    pub fn management_assign_icon(
        &self,
        target: ManagementIconRef,
        icon: Option<String>,
    ) -> ManagementPanelSnapshot {
        self.management(move |state| {
            if let Some(target) = parse_icon_ref(&target) {
                let _ = state.shell.assign_icon(target, icon);
            }
        })
    }

    /// Opens the folder chooser for `project` (closes the icon picker).
    pub fn management_open_folder_picker(&self, project: String) -> ManagementPanelSnapshot {
        self.management(move |state| {
            if let Some(project) = project_id(&project) {
                state.shell.management.open_folder_picker(project);
            }
        })
    }

    /// Closes the folder chooser.
    pub fn management_close_folder_picker(&self) -> ManagementPanelSnapshot {
        self.management(|state| state.shell.management.close_folder_picker())
    }

    /// A chooser row: closes the chooser and files `project` under `folder`
    /// (`None` unfiles).
    pub fn management_file_project(
        &self,
        project: String,
        folder: Option<String>,
    ) -> ManagementPanelSnapshot {
        self.management(move |state| {
            let Some(project) = project_id(&project) else {
                return;
            };
            let folder = match folder {
                Some(text) => match folder_id(&text) {
                    Some(id) => Some(id),
                    None => return,
                },
                None => None,
            };
            let _ = state.shell.file_project(project, folder);
        })
    }

    /// ↑ / ↓ on a folder row: moves it to `position` (clamped by Rust).
    pub fn management_move_folder(&self, folder: String, position: u32) -> ManagementPanelSnapshot {
        self.management(move |state| {
            if let Some(id) = folder_id(&folder) {
                let _ = state
                    .shell
                    .manage_edit(ManagementEdit::MoveFolder { id, position });
            }
        })
    }

    /// ✕ on a folder row: asks for the delete confirmation.
    pub fn management_request_folder_delete(&self, folder: String) -> ManagementPanelSnapshot {
        self.management(move |state| {
            if let Some(id) = folder_id(&folder) {
                state.shell.management.folder_confirm = Some(id);
            }
        })
    }

    /// Cancel on the folder delete confirmation.
    pub fn management_cancel_folder_delete(&self) -> ManagementPanelSnapshot {
        self.management(|state| state.shell.management.folder_confirm = None)
    }

    /// Delete on the confirmation: its projects become unfiled.
    pub fn management_delete_folder(&self, folder: String) -> ManagementPanelSnapshot {
        self.management(move |state| {
            if let Some(id) = folder_id(&folder) {
                let _ = state.shell.delete_folder(id);
            }
        })
    }

    /// A person name click: their name loaded for renaming.
    pub fn management_start_person_rename(&self, person: String) -> ManagementPanelSnapshot {
        self.management(move |state| {
            if let Some(id) = person_id(&person) {
                state.shell.start_person_rename(id);
            }
        })
    }

    /// A section name click: its name loaded for renaming.
    pub fn management_start_section_rename(&self, section: String) -> ManagementPanelSnapshot {
        self.management(move |state| {
            if let Some(id) = section_id(&section) {
                state.shell.start_section_rename(id);
            }
        })
    }

    /// ✕ on a person row: asks for the delete confirmation, or shows the
    /// refusal at once when tasks are waiting on them. `Confirm` (the key)
    /// carries it out.
    pub fn management_request_person_delete(&self, person: String) -> ManagementPanelSnapshot {
        self.management(move |state| {
            if let Some(id) = person_id(&person) {
                state.shell.request_person_delete(id);
            }
        })
    }

    /// ✕ on a section row: asks for the delete confirmation. `Confirm` (the
    /// key) carries it out; its tasks move to no section.
    pub fn management_request_section_delete(&self, section: String) -> ManagementPanelSnapshot {
        self.management(move |state| {
            if let Some(id) = section_id(&section) {
                state.shell.request_section_delete(id);
            }
        })
    }

    /// ↑ / ↓ on a section row: moves it one place within its project. At
    /// either end nothing changes.
    pub fn management_move_section(&self, section: String, up: bool) -> ManagementPanelSnapshot {
        self.management(move |state| {
            if let Some(id) = section_id(&section) {
                let _ = state
                    .shell
                    .manage_edit(ManagementEdit::MoveSection { id, up });
            }
        })
    }

    /// The project menu's colour row (`None` clears).
    pub fn management_set_project_color(
        &self,
        project: String,
        color: Option<String>,
    ) -> ManagementPanelSnapshot {
        self.management(move |state| {
            if let Some(project) = project_id(&project) {
                let _ = state
                    .shell
                    .manage_edit(ManagementEdit::SetProjectColor { project, color });
            }
        })
    }
}

#[cfg(test)]
#[path = "management_tests.rs"]
mod tests;

//! Management logic moved out of the former Rust UI code (wave 3).
//!
//! It holds the lists the panel draws (`ui/management.rs`), the id-only
//! entry points the project menu and the panel rows use, the
//! `ManagementEdit` mutations (`TaskListView::manage_edit`) and the side
//! effects of a key (`TaskListView::{apply_management, finish_management}`).
//!
//! Owned by the management integration agent.

use tally_core::{Command, FolderId, IconTarget, PersonId, ProjectId, SectionId};

use crate::i18n::{localized_error, t};
use crate::shell::{AppMode, Shell};
use crate::view_model::{ManagementAction, ManagementCreated, ManagementKey};

/// A folder row, in sidebar order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedFolder {
    /// The folder.
    pub id: FolderId,
    /// Display name.
    pub name: String,
    /// Stored icon reference (`tabler:<slug>`), if any.
    pub icon: Option<String>,
}

/// A project row: active projects only, sorted by lowercase name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedProject {
    /// The project.
    pub id: ProjectId,
    /// Display name.
    pub name: String,
    /// Stored icon reference, if any.
    pub icon: Option<String>,
    /// Stored `#RRGGBB` colour, if any.
    pub color: Option<String>,
    /// The folder it is filed under, if any.
    pub folder: Option<FolderId>,
    /// That folder's name; `None` when unfiled (the panel says "No folder").
    pub folder_name: Option<String>,
}

/// A section row inside its project's group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedSection {
    /// The section.
    pub id: tally_core::SectionId,
    /// Display name.
    pub name: String,
    /// Stored icon reference, if any.
    pub icon: Option<String>,
    /// Tasks in the section, finished ones included: what a delete moves to
    /// no section.
    pub tasks: u32,
}

/// One active project's sections, for the Sections tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedSectionGroup {
    /// The project.
    pub project: ProjectId,
    /// Its name.
    pub project_name: String,
    /// Its sections in position order.
    pub sections: Vec<ManagedSection>,
}

/// A person row, in vault order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedPerson {
    /// The person.
    pub id: tally_core::PersonId,
    /// Display name.
    pub name: String,
    /// Optional handle, shown as "Name · handle".
    pub handle: Option<String>,
    /// Tasks waiting on them; a person with any cannot be deleted.
    pub waiting: u32,
}

/// Everything the panel lists, ready to draw.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ManagementLists {
    /// Folders in sidebar order.
    pub folders: Vec<ManagedFolder>,
    /// Active projects sorted by lowercase name.
    pub projects: Vec<ManagedProject>,
    /// One group per active project, in the same order as `projects`.
    pub section_groups: Vec<ManagedSectionGroup>,
    /// People in vault order.
    pub people: Vec<ManagedPerson>,
}

/// A mutation from a panel row or the project menu, as the former Rust UI's `ManagementEdit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManagementEdit {
    /// Set or clear an icon.
    SetIcon {
        /// Entity receiving the icon.
        target: IconTarget,
        /// `tabler:<slug>`, or `None` to clear.
        icon: Option<String>,
    },
    /// File a project into a folder, or unfile it.
    SetProjectFolder {
        /// Project being filed.
        project: ProjectId,
        /// Destination folder, or `None`.
        folder: Option<FolderId>,
    },
    /// Set or clear a project's colour.
    SetProjectColor {
        /// Project being edited.
        project: ProjectId,
        /// `#RRGGBB`, or `None` to clear.
        color: Option<String>,
    },
    /// Move a folder to a zero-based position.
    MoveFolder {
        /// Folder being moved.
        id: FolderId,
        /// Destination index (the controller clamps it).
        position: u32,
    },
    /// Delete a folder; its projects become unfiled.
    DeleteFolder(FolderId),
    /// Move a section one place up or down within its project.
    MoveSection {
        /// Section being moved.
        id: SectionId,
        /// `true` toward the start of the project's list.
        up: bool,
    },
}

impl ManagementEdit {
    fn command(self) -> Command {
        match self {
            Self::SetIcon { target, icon } => Command::SetIcon { target, icon },
            Self::SetProjectFolder { project, folder } => {
                Command::SetProjectFolder { project, folder }
            }
            Self::SetProjectColor { project, color } => {
                Command::SetProjectColor { id: project, color }
            }
            Self::MoveFolder { id, position } => Command::MoveFolder { id, position },
            Self::DeleteFolder(id) => Command::DeleteFolder(id),
            Self::MoveSection { id, up } => Command::MoveSection { id, up },
        }
    }
}

impl Shell {
    /// The lists the panel draws (`ui/management.rs`): folders in order,
    /// active projects by lowercase name with their folder's name resolved,
    /// sections grouped under those projects, and people.
    pub fn management_lists(&self) -> ManagementLists {
        let Some(controller) = self.controller.as_ref() else {
            return ManagementLists::default();
        };
        let folders: Vec<ManagedFolder> = controller
            .folders()
            .iter()
            .map(|folder| ManagedFolder {
                id: folder.id,
                name: folder.name.clone(),
                icon: folder.icon.clone(),
            })
            .collect();
        let mut active: Vec<_> = controller
            .projects()
            .into_iter()
            .filter(|project| !project.is_archived())
            .collect();
        active.sort_by_key(|project| project.name.to_lowercase());
        let projects = active
            .iter()
            .map(|project| {
                let folder = controller.project_folder(project.id);
                ManagedProject {
                    id: project.id,
                    name: project.name.clone(),
                    icon: controller.project_icon(project.id).map(str::to_owned),
                    color: project.color.clone(),
                    folder,
                    folder_name: folder.and_then(|wanted| {
                        folders
                            .iter()
                            .find(|known| known.id == wanted)
                            .map(|known| known.name.clone())
                    }),
                }
            })
            .collect();
        let (section_tasks, waiting) = controller.section_and_waiting_counts();
        let mut sections = controller.sections();
        // A move rewrites positions in place, so list in position order.
        sections.sort_by_key(|section| (section.position, section.id));
        let section_groups = active
            .iter()
            .map(|project| ManagedSectionGroup {
                project: project.id,
                project_name: project.name.clone(),
                sections: sections
                    .iter()
                    .filter(|section| section.project_id == project.id)
                    .map(|section| ManagedSection {
                        id: section.id,
                        name: section.name.clone(),
                        icon: controller.section_icon(section.id).map(str::to_owned),
                        tasks: count(section_tasks.get(&section.id).copied().unwrap_or(0)),
                    })
                    .collect(),
            })
            .collect();
        let people = controller
            .persons()
            .into_iter()
            .map(|person| ManagedPerson {
                id: person.id,
                name: person.name.clone(),
                handle: person.handle.clone(),
                waiting: count(waiting.get(&person.id).copied().unwrap_or(0)),
            })
            .collect();
        ManagementLists {
            folders,
            projects,
            section_groups,
            people,
        }
    }

    /// The name of the project awaiting an archive confirmation, including
    /// an archived one; `None` when unknown ("Archive this project?").
    pub fn management_confirm_name(&self) -> Option<String> {
        let project = self.management.confirm?.project;
        self.project_name(project)
    }

    /// How many open (not done or dropped) tasks the project awaiting an
    /// archive confirmation holds, snoozed ones included; `0` when unknown.
    pub fn management_confirm_open_tasks(&self) -> u32 {
        let (Some(confirm), Some(controller)) = (self.management.confirm, self.controller.as_ref())
        else {
            return 0;
        };
        let mut query = tally_core::Query::new(controller.now());
        query.include_snoozed = true;
        query.project = Some(confirm.project);
        let open = controller
            .tasks(&query)
            .into_iter()
            .filter(|task| !task.is_terminal())
            .count();
        u32::try_from(open).unwrap_or(u32::MAX)
    }

    fn project_name(&self, id: ProjectId) -> Option<String> {
        self.controller
            .as_ref()?
            .projects()
            .into_iter()
            .find(|project| project.id == id)
            .map(|project| project.name.clone())
    }

    /// The project menu's "Rename…": the Projects tab with the current name
    /// loaded. An unknown project changes nothing.
    pub fn open_project_rename(&mut self, id: ProjectId) {
        if let Some(name) = self.project_name(id) {
            self.management.open_project_rename(id, &name);
        }
    }

    /// A click on a folder's name: its name loaded for renaming. An unknown
    /// folder changes nothing.
    pub fn start_folder_rename(&mut self, id: FolderId) {
        let name = self.controller.as_ref().and_then(|controller| {
            controller
                .folders()
                .iter()
                .find(|folder| folder.id == id)
                .map(|folder| folder.name.clone())
        });
        if let Some(name) = name {
            self.management.start_rename(id, &name);
        }
    }

    /// A click on a person's name: their name loaded for renaming. An unknown
    /// person changes nothing.
    pub fn start_person_rename(&mut self, id: PersonId) {
        let name = self.controller.as_ref().and_then(|controller| {
            controller
                .persons()
                .into_iter()
                .find(|person| person.id == id)
                .map(|person| person.name.clone())
        });
        if let Some(name) = name {
            self.management.start_rename_person(id, &name);
        }
    }

    /// A click on a section's name: its name loaded for renaming. An unknown
    /// section changes nothing.
    pub fn start_section_rename(&mut self, id: SectionId) {
        let name = self.controller.as_ref().and_then(|controller| {
            controller
                .sections()
                .into_iter()
                .find(|section| section.id == id)
                .map(|section| section.name.clone())
        });
        if let Some(name) = name {
            self.management.start_rename_section(id, &name);
        }
    }

    /// ✕ on a person row: the delete confirmation, or the inline refusal when
    /// tasks are still waiting on them.
    pub fn request_person_delete(&mut self, id: PersonId) {
        if let Some(controller) = self.controller.as_ref() {
            self.management.request_person_delete(id, controller);
        }
    }

    /// ✕ on a section row: the delete confirmation.
    pub fn request_section_delete(&mut self, id: SectionId) {
        self.management.request_section_delete(id);
    }

    /// `TaskListView::apply_management`: one key through `handle_key`, then
    /// the list side effects of what it did (see
    /// [`finish_management`](Self::finish_management)).
    pub fn handle_management_key(&mut self, key: ManagementKey) -> Option<ManagementAction> {
        self.notice = None;
        let action = {
            let controller = self.controller.as_mut()?;
            self.management.handle_key(key, controller)
        };
        if let Some(action) = action {
            self.finish_management(action);
        }
        action
    }

    /// `TaskListView::finish_management`: a created project becomes the
    /// list filter; archiving the filtered project clears the filter;
    /// anything else refreshes the list (and the day plan when it shows).
    pub fn finish_management(&mut self, action: ManagementAction) {
        let Some(controller) = self.controller.as_ref() else {
            return;
        };
        match action {
            ManagementAction::Created(ManagementCreated::Project(id)) => {
                self.view_model.refresh(controller, controller.now());
                self.view_model
                    .handle_sidebar(crate::view_model::SidebarKind::Project(id), controller);
            }
            ManagementAction::Archived(id) => {
                if !self.view_model.clear_filter_if_project(id, controller) {
                    self.view_model.refresh(controller, controller.now());
                }
            }
            ManagementAction::Created(_)
            | ManagementAction::Closed
            | ManagementAction::Cancelled
            | ManagementAction::Changed => {
                self.view_model.refresh(controller, controller.now());
            }
        }
        if self.mode == AppMode::Day {
            self.day.refresh(controller);
        }
    }

    /// `TaskListView::manage_edit`: dispatches one row or menu mutation and
    /// rebuilds the list and sidebar. A refusal becomes the panel's inline
    /// error, unprefixed; success clears it.
    ///
    /// # Errors
    ///
    /// Returns the localized refusal.
    pub fn manage_edit(&mut self, edit: ManagementEdit) -> Result<(), String> {
        let Some(controller) = self.controller.as_mut() else {
            return Err(t("Tally is quitting").to_owned());
        };
        match controller.dispatch(edit.command()) {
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

    /// The icon picker's assignment (↵, a cell click or "No icon"): remember
    /// the icon, close the picker, then dispatch `SetIcon`.
    ///
    /// # Errors
    ///
    /// Returns the localized refusal.
    pub fn assign_icon(&mut self, target: IconTarget, icon: Option<String>) -> Result<(), String> {
        if let Some(icon) = icon.as_deref() {
            self.management.remember_icon(icon);
        }
        self.management.close_icon_picker();
        self.manage_edit(ManagementEdit::SetIcon { target, icon })
    }

    /// A folder chooser row: close the chooser, then file the project.
    ///
    /// # Errors
    ///
    /// Returns the localized refusal.
    pub fn file_project(
        &mut self,
        project: ProjectId,
        folder: Option<FolderId>,
    ) -> Result<(), String> {
        self.management.close_folder_picker();
        self.manage_edit(ManagementEdit::SetProjectFolder { project, folder })
    }

    /// The folder delete confirmation's Delete: clear it, then delete.
    ///
    /// # Errors
    ///
    /// Returns the localized refusal.
    pub fn delete_folder(&mut self, id: FolderId) -> Result<(), String> {
        self.management.folder_confirm = None;
        self.manage_edit(ManagementEdit::DeleteFolder(id))
    }
}

/// A task count as the bridge's `u32`.
fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
#[path = "management_tests.rs"]
mod tests;

//! The management modal: create, rename, archive and delete projects,
//! folders, sections and people.

use tally_core::{
    Change, Command, Controller, DomainError, FolderId, IconTarget, PersonId, ProjectId, SectionId,
    TaskSink,
};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::i18n::{localized_error, t, tf};

/// Returns the text a management keystroke may insert.
///
/// The modal is not a general editor: modified keys such as `Cmd+V` and `Cmd+K`
/// must not append their bare letter to the name. Only unmodified printable
/// text is accepted.
#[cfg(test)]
fn management_text(
    key_char: Option<&str>,
    command: bool,
    control: bool,
    alt: bool,
) -> Option<&str> {
    if command || control || alt {
        return None;
    }
    key_char.filter(|text| text.chars().any(|ch| !ch.is_control()))
}

/// Which management panel is open, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagementMode {
    /// No management panel is showing.
    Closed,
    /// Create a project, or a section when a target project is set.
    Projects,
    /// List and create people.
    People,
    /// Create and manage folders.
    Folders,
    /// List sections grouped by project.
    Sections,
}

/// A project waiting for the person to confirm archiving it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Confirm {
    /// Project that would be archived.
    pub project: ProjectId,
}

/// One keystroke the management panel understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagementKey {
    /// Submit the input. While a confirmation is open it cancels instead:
    /// confirmations default to Cancel, so a bare return never destroys.
    Enter,
    /// The confirm button: carries out the pending archive.
    Confirm,
    /// Close the panel, or cancel a pending archive.
    Escape,
    /// Remove the last grapheme from the input.
    Backspace,
}

/// An entity that a successful submit created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagementCreated {
    /// A project was created.
    Project(ProjectId),
    /// A section was created.
    Section(SectionId),
    /// A person was created.
    Person(PersonId),
    /// A folder was created.
    Folder(FolderId),
}

/// What the view should do after a management key was handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagementAction {
    /// An entity was created.
    Created(ManagementCreated),
    /// The named project was archived.
    Archived(ProjectId),
    /// The panel was dismissed.
    Closed,
    /// A pending archive was dismissed without changing anything.
    Cancelled,
    /// Panel state changed without creating or archiving.
    Changed,
}

/// The project, section, and people modal, without any GUI types.
///
/// Project creation opens from the sidebar; [`open_section`](Self::open_section)
/// narrows the same panel to one project. A failed submit leaves the panel
/// open with the input intact so the person can correct the name.
pub struct ManagementViewModel {
    /// Which panel is showing.
    pub mode: ManagementMode,
    /// New project, section, or person name.
    pub input: String,
    /// Message from the most recent refusal.
    pub error: Option<String>,
    /// Project waiting for an archive confirmation.
    pub confirm: Option<Confirm>,
    /// Folder waiting for a delete confirmation.
    pub folder_confirm: Option<FolderId>,
    /// Folder whose name is loaded into the input.
    pub renaming: Option<FolderId>,
    /// Project whose name is loaded into the input.
    pub renaming_project: Option<ProjectId>,
    /// Person whose name is loaded into the input.
    pub renaming_person: Option<PersonId>,
    /// Section whose name is loaded into the input.
    pub renaming_section: Option<SectionId>,
    /// Person waiting for a delete confirmation.
    pub person_confirm: Option<PersonId>,
    /// Section waiting for a delete confirmation.
    pub section_confirm: Option<SectionId>,
    /// Project whose folder chooser is open.
    pub folder_picker: Option<ProjectId>,
    /// Open icon picker, when one is showing over the panel.
    pub icon_picker: Option<IconPicker>,
    /// Icons assigned in this session, newest first.
    pub recents: Vec<String>,
    target: Option<ProjectId>,
    created: Option<ManagementCreated>,
}

/// The icon picker's transient state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconPicker {
    /// Entity receiving the icon.
    pub target: IconTarget,
    /// Search text.
    pub query: String,
    /// Index into the current results.
    pub selected: usize,
    /// Optional category filter.
    pub category: Option<String>,
}

impl IconPicker {
    const fn new(target: IconTarget) -> Self {
        Self {
            target,
            query: String::new(),
            selected: 0,
            category: None,
        }
    }
}

impl core::fmt::Debug for ManagementViewModel {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ManagementViewModel")
            .field("mode", &self.mode)
            .field("confirm", &self.confirm)
            .finish_non_exhaustive()
    }
}

impl ManagementViewModel {
    /// Builds a closed panel.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            mode: ManagementMode::Closed,
            input: String::new(),
            error: None,
            confirm: None,
            folder_confirm: None,
            renaming: None,
            renaming_project: None,
            renaming_person: None,
            renaming_section: None,
            person_confirm: None,
            section_confirm: None,
            folder_picker: None,
            icon_picker: None,
            recents: Vec::new(),
            target: None,
            created: None,
        }
    }

    /// Opens the panel on project creation.
    #[cfg(test)]
    #[must_use]
    pub fn projects() -> Self {
        let mut panel = Self::new();
        panel.open_projects();
        panel
    }

    /// Opens the panel on the people list.
    #[cfg(test)]
    #[must_use]
    pub fn people() -> Self {
        let mut panel = Self::new();
        panel.open_people();
        panel
    }

    /// Shows the project tab with a blank new-project input.
    ///
    /// Like every other tab switch, it drops a pending rename (folder or
    /// project), the folder and icon choosers and a folder delete
    /// confirmation, so Enter on the fresh tab can only create.
    pub fn open_projects(&mut self) {
        self.mode = ManagementMode::Projects;
        self.input.clear();
        self.error = None;
        self.confirm = None;
        self.folder_confirm = None;
        self.renaming = None;
        self.renaming_project = None;
        self.clear_pending_entity_actions();
        self.folder_picker = None;
        self.icon_picker = None;
        self.target = None;
        self.created = None;
    }

    /// Shows the section input for `project`.
    pub fn open_section(&mut self, project: ProjectId) {
        self.open_projects();
        self.target = Some(project);
    }

    /// Shows the people tab with a blank new-person input.
    pub fn open_people(&mut self) {
        self.mode = ManagementMode::People;
        self.input.clear();
        self.error = None;
        self.confirm = None;
        self.folder_confirm = None;
        self.renaming = None;
        self.renaming_project = None;
        self.clear_pending_entity_actions();
        self.folder_picker = None;
        self.icon_picker = None;
        self.target = None;
        self.created = None;
    }

    /// Shows the folder list with a blank new-folder input.
    pub fn open_folders(&mut self) {
        self.mode = ManagementMode::Folders;
        self.input.clear();
        self.error = None;
        self.confirm = None;
        self.folder_confirm = None;
        self.renaming = None;
        self.renaming_project = None;
        self.clear_pending_entity_actions();
        self.folder_picker = None;
        self.icon_picker = None;
        self.target = None;
        self.created = None;
    }

    /// Shows every section, grouped by project.
    pub fn open_sections(&mut self) {
        self.mode = ManagementMode::Sections;
        self.input.clear();
        self.error = None;
        self.confirm = None;
        self.folder_confirm = None;
        self.renaming = None;
        self.renaming_project = None;
        self.clear_pending_entity_actions();
        self.folder_picker = None;
        self.icon_picker = None;
        self.target = None;
        self.created = None;
    }

    /// Opens the icon picker for `target`.
    pub fn open_icon_picker(&mut self, target: IconTarget) {
        self.icon_picker = Some(IconPicker::new(target));
        self.folder_picker = None;
    }

    /// Closes the icon picker without assigning.
    pub fn close_icon_picker(&mut self) {
        self.icon_picker = None;
    }

    /// Appends a character to the icon search and resets the cursor.
    pub fn icon_query_char(&mut self, ch: char) {
        if let Some(picker) = self.icon_picker.as_mut()
            && !ch.is_control()
        {
            picker.query.push(ch);
            picker.selected = 0;
        }
    }

    /// Removes the last character from the icon search.
    pub fn icon_query_backspace(&mut self) {
        if let Some(picker) = self.icon_picker.as_mut() {
            picker.query.pop();
            picker.selected = 0;
        }
    }

    /// Moves the picker cursor by grid cells.
    pub fn icon_move(&mut self, dx: i32, dy: i32, columns: usize, results: usize) {
        if let Some(picker) = self.icon_picker.as_mut()
            && results > 0
        {
            let columns = i32::try_from(columns.max(1)).unwrap_or(1);
            let index = i32::try_from(picker.selected).unwrap_or(0);
            let moved = (index + dx + dy.saturating_mul(columns)).max(0);
            picker.selected = usize::try_from(moved).unwrap_or(0).min(results - 1);
        }
    }

    /// Sets or clears the category filter.
    pub fn set_icon_category(&mut self, category: Option<&str>) {
        if let Some(picker) = self.icon_picker.as_mut() {
            picker.category = category.map(str::to_owned);
            picker.selected = 0;
        }
    }

    /// Records an assigned icon in the recents row.
    pub fn remember_icon(&mut self, icon: &str) {
        self.recents.retain(|known| known != icon);
        self.recents.insert(0, icon.to_owned());
        self.recents.truncate(12);
    }

    /// Opens the project tab with `id`'s name ready to rename.
    pub fn open_project_rename(&mut self, id: ProjectId, name: &str) {
        self.open_projects();
        self.renaming_project = Some(id);
        name.clone_into(&mut self.input);
    }

    /// Starts renaming `id` with `name` in the input.
    pub fn start_rename(&mut self, id: FolderId, name: &str) {
        self.renaming = Some(id);
        name.clone_into(&mut self.input);
        self.error = None;
    }

    /// Starts renaming person `id` with `name` in the input.
    pub fn start_rename_person(&mut self, id: PersonId, name: &str) {
        self.renaming_person = Some(id);
        self.person_confirm = None;
        name.clone_into(&mut self.input);
        self.error = None;
    }

    /// Starts renaming section `id` with `name` in the input.
    pub fn start_rename_section(&mut self, id: SectionId, name: &str) {
        self.renaming_section = Some(id);
        self.section_confirm = None;
        name.clone_into(&mut self.input);
        self.error = None;
    }

    /// Abandons a person or section rename, so Escape on a fresh delete
    /// confirmation cancels the confirmation and nothing else.
    fn drop_entity_rename(&mut self) {
        let person = self.renaming_person.take().is_some();
        let section = self.renaming_section.take().is_some();
        if person || section {
            self.input.clear();
        }
    }

    /// Drops the person and section rename and delete states, which every tab
    /// switch and a close discard together.
    const fn clear_pending_entity_actions(&mut self) {
        self.renaming_person = None;
        self.renaming_section = None;
        self.person_confirm = None;
        self.section_confirm = None;
    }

    /// Returns whether any rename (folder, project, person or section) is
    /// loaded into the input.
    #[must_use]
    pub const fn is_renaming(&self) -> bool {
        self.renaming.is_some()
            || self.renaming_project.is_some()
            || self.renaming_person.is_some()
            || self.renaming_section.is_some()
    }

    /// Cancels a pending rename and clears the input.
    pub fn cancel_rename(&mut self) {
        self.renaming = None;
        self.renaming_person = None;
        self.renaming_section = None;
        self.input.clear();
    }

    /// Opens the folder chooser for `project`.
    pub fn open_folder_picker(&mut self, project: ProjectId) {
        self.folder_picker = Some(project);
        self.icon_picker = None;
    }

    /// Closes the folder chooser.
    pub const fn close_folder_picker(&mut self) {
        self.folder_picker = None;
    }

    /// Returns the project a section is being added to, if any.
    #[must_use]
    pub const fn target(&self) -> Option<ProjectId> {
        self.target
    }

    /// Closes the panel and discards the draft, including a pending rename.
    pub fn close(&mut self) {
        self.mode = ManagementMode::Closed;
        self.input.clear();
        self.error = None;
        self.confirm = None;
        self.folder_confirm = None;
        self.renaming = None;
        self.renaming_project = None;
        self.clear_pending_entity_actions();
        self.folder_picker = None;
        self.icon_picker = None;
        self.target = None;
        self.created = None;
    }

    /// Returns whether the panel or an archive confirmation is showing.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.confirm.is_some()
            || self.icon_picker.is_some()
            || !matches!(self.mode, ManagementMode::Closed)
    }

    /// Dispatches the create command for the current tab and input.
    ///
    /// On success the panel closes and [`created`](Self::created) names the new
    /// entity. On failure the controller's message is shown inline and the
    /// input is kept, so a duplicate or invalid name can be corrected.
    ///
    /// # Errors
    ///
    /// Returns the inline message when the controller refuses the command.
    #[allow(
        clippy::too_many_lines,
        reason = "one submit path keeps create, rename, and their errors consistent"
    )]
    pub fn submit<S: TaskSink>(&mut self, controller: &mut Controller<S>) -> Result<(), String> {
        if let Some(id) = self.renaming_project {
            return match controller.dispatch(Command::RenameProject {
                id,
                name: self.input.clone(),
            }) {
                Ok(_) => {
                    self.renaming_project = None;
                    self.input.clear();
                    self.error = None;
                    Ok(())
                }
                Err(error) => {
                    let message = tf(
                        "Could not rename the project. {}",
                        &[&localized_error(&error)],
                    );
                    self.error = Some(message.clone());
                    Err(message)
                }
            };
        }
        if let Some(id) = self.renaming_person {
            return match controller.dispatch(Command::RenamePerson {
                id,
                name: self.input.clone(),
            }) {
                Ok(_) => {
                    self.renaming_person = None;
                    self.input.clear();
                    self.error = None;
                    Ok(())
                }
                Err(error) => {
                    let message = tf(
                        "Could not rename the person. {}",
                        &[&localized_error(&error)],
                    );
                    self.error = Some(message.clone());
                    Err(message)
                }
            };
        }
        if let Some(id) = self.renaming_section {
            return match controller.dispatch(Command::RenameSection {
                id,
                name: self.input.clone(),
            }) {
                Ok(_) => {
                    self.renaming_section = None;
                    self.input.clear();
                    self.error = None;
                    Ok(())
                }
                Err(error) => {
                    let message = tf(
                        "Could not rename the section. {}",
                        &[&localized_error(&error)],
                    );
                    self.error = Some(message.clone());
                    Err(message)
                }
            };
        }
        if let Some(id) = self.renaming {
            return match controller.dispatch(Command::RenameFolder {
                id,
                name: self.input.clone(),
            }) {
                Ok(_) => {
                    self.renaming = None;
                    self.input.clear();
                    self.error = None;
                    Ok(())
                }
                Err(error) => {
                    let message = tf(
                        "Could not rename the folder. {}",
                        &[&localized_error(&error)],
                    );
                    self.error = Some(message.clone());
                    Err(message)
                }
            };
        }
        let (entity, command) = match self.mode {
            ManagementMode::Closed => {
                return Err(t("No management panel is open. Open one first.").to_owned());
            }
            ManagementMode::People => (
                "person",
                Command::CreatePerson {
                    name: self.input.clone(),
                    handle: None,
                },
            ),
            ManagementMode::Folders => (
                "folder",
                Command::CreateFolder {
                    name: self.input.clone(),
                },
            ),
            ManagementMode::Sections => match self.target {
                Some(project) => (
                    "section",
                    Command::CreateSection {
                        project,
                        name: self.input.clone(),
                    },
                ),
                None => return Err(t("Choose a project for the section.").to_owned()),
            },
            ManagementMode::Projects => match self.target {
                Some(project) => (
                    "section",
                    Command::CreateSection {
                        project,
                        name: self.input.clone(),
                    },
                ),
                None => (
                    "project",
                    Command::CreateProject {
                        name: self.input.clone(),
                    },
                ),
            },
        };
        match controller.dispatch(command) {
            Ok(change) => {
                let created = match change {
                    Change::ProjectCreated(id) => ManagementCreated::Project(id),
                    Change::SectionCreated(id) => ManagementCreated::Section(id),
                    Change::PersonCreated(id) => ManagementCreated::Person(id),
                    Change::FolderCreated(id) => ManagementCreated::Folder(id),
                    _ => {
                        let message = match entity {
                            "person" => t("Unexpected change while creating a person."),
                            "folder" => t("Unexpected change while creating a folder."),
                            "section" => t("Unexpected change while creating a section."),
                            _ => t("Unexpected change while creating a project."),
                        }
                        .to_owned();
                        self.error = Some(message.clone());
                        return Err(message);
                    }
                };
                self.created = Some(created);
                self.mode = ManagementMode::Closed;
                self.input.clear();
                self.error = None;
                self.target = None;
                Ok(())
            }
            Err(error) => {
                let message = create_failure(entity, &error);
                self.error = Some(message.clone());
                Err(message)
            }
        }
    }

    /// Asks for confirmation before archiving `project`.
    pub fn request_archive(&mut self, project: ProjectId) {
        self.confirm = Some(Confirm { project });
        self.error = None;
    }

    /// Archives the confirmed project, keeping its tasks attached.
    ///
    /// # Errors
    ///
    /// Returns the inline message and keeps the confirmation open when the
    /// controller refuses the write.
    pub fn archive<S: TaskSink>(&mut self, controller: &mut Controller<S>) -> Result<(), String> {
        let Some(confirm) = self.confirm else {
            return Err(t("No project is waiting to be archived.").to_owned());
        };
        match controller.dispatch(Command::ArchiveProject(confirm.project)) {
            Ok(_) => {
                self.confirm = None;
                self.error = None;
                Ok(())
            }
            Err(error) => {
                let message = tf(
                    "Could not archive the project. {}",
                    &[&localized_error(&error)],
                );
                self.error = Some(message.clone());
                Err(message)
            }
        }
    }

    /// Asks for confirmation before deleting person `id`.
    ///
    /// A person with waiting tasks cannot be deleted, so the refusal shows at
    /// once and no confirmation opens for a delete that would only fail.
    pub fn request_person_delete<S: TaskSink>(&mut self, id: PersonId, controller: &Controller<S>) {
        self.error = None;
        self.drop_entity_rename();
        let waiting = controller.waiting_on(id);
        if waiting > 0 {
            let name = controller
                .persons()
                .into_iter()
                .find(|person| person.id == id)
                .map_or_else(String::new, |person| person.name.clone());
            self.person_confirm = None;
            self.error = Some(localized_error(&DomainError::PersonHasWaiting {
                name,
                count: waiting,
            }));
            return;
        }
        self.person_confirm = Some(id);
    }

    /// Asks for confirmation before deleting section `id`.
    pub fn request_section_delete(&mut self, id: SectionId) {
        self.error = None;
        self.drop_entity_rename();
        self.section_confirm = Some(id);
    }

    /// Dispatches a confirmed person or section delete. The refusal, if any,
    /// shows inline unprefixed, like a refused row action.
    fn delete_entity<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
        command: Command,
    ) -> Option<ManagementAction> {
        match controller.dispatch(command) {
            Ok(_) => {
                self.error = None;
                Some(ManagementAction::Changed)
            }
            Err(error) => {
                self.error = Some(localized_error(&error));
                None
            }
        }
    }

    /// Handles one key and reports what the view should do next.
    pub fn handle_key<S: TaskSink>(
        &mut self,
        key: ManagementKey,
        controller: &mut Controller<S>,
    ) -> Option<ManagementAction> {
        match key {
            ManagementKey::Enter => {
                if self.confirm.take().is_some() {
                    self.error = None;
                    Some(ManagementAction::Cancelled)
                } else if self.folder_confirm.take().is_some()
                    || self.person_confirm.take().is_some()
                    || self.section_confirm.take().is_some()
                {
                    self.error = None;
                    Some(ManagementAction::Changed)
                } else {
                    self.submit(controller)
                        .ok()
                        .and_then(|()| self.created.map(ManagementAction::Created))
                }
            }
            ManagementKey::Confirm => {
                if let Some(confirm) = self.confirm {
                    return self
                        .archive(controller)
                        .ok()
                        .map(|()| ManagementAction::Archived(confirm.project));
                }
                if let Some(id) = self.folder_confirm.take() {
                    return self.delete_entity(controller, Command::DeleteFolder(id));
                }
                if let Some(id) = self.person_confirm.take() {
                    return self.delete_entity(controller, Command::DeletePerson(id));
                }
                let id = self.section_confirm.take()?;
                self.delete_entity(controller, Command::DeleteSection(id))
            }
            ManagementKey::Escape => {
                if self.renaming.is_some()
                    || self.renaming_person.is_some()
                    || self.renaming_section.is_some()
                {
                    self.cancel_rename();
                    return Some(ManagementAction::Changed);
                }
                if self.icon_picker.take().is_some()
                    || self.folder_picker.take().is_some()
                    || self.folder_confirm.take().is_some()
                    || self.person_confirm.take().is_some()
                    || self.section_confirm.take().is_some()
                {
                    return Some(ManagementAction::Changed);
                }
                if self.confirm.take().is_some() {
                    self.error = None;
                    Some(ManagementAction::Cancelled)
                } else if self.mode == ManagementMode::Closed {
                    None
                } else {
                    self.close();
                    Some(ManagementAction::Closed)
                }
            }
            ManagementKey::Backspace => {
                self.backspace();
                None
            }
        }
    }

    /// Replaces the input (a native text field's edit) and drops a stale error.
    pub fn set_input(&mut self, text: &str) {
        text.clone_into(&mut self.input);
        self.error = None;
    }

    /// Appends a typed character to the input and drops a stale error.
    pub fn type_char(&mut self, ch: char) {
        self.input.push(ch);
        self.error = None;
    }

    /// Removes the last grapheme from the input and drops a stale error.
    pub fn backspace(&mut self) {
        if let Some((offset, _)) = self.input.grapheme_indices(true).next_back() {
            self.input.truncate(offset);
        }
        self.error = None;
    }

    /// Returns the message from the most recent failed action, if any.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

impl Default for ManagementViewModel {
    fn default() -> Self {
        Self::new()
    }
}

/// Formats a refused create. A rule the person broke by typing (duplicate,
/// empty, too long, spaces) reads bare, as a sentence under the field; anything
/// else is wrapped.
fn create_failure(entity: &str, error: &DomainError) -> String {
    if matches!(
        error,
        DomainError::DuplicateName { .. }
            | DomainError::EmptyName
            | DomainError::NameTooLong { .. }
    ) {
        localized_error(error)
    } else {
        let detail = localized_error(error);
        match entity {
            "person" => tf("Could not create the person. {}", &[&detail]),
            "folder" => tf("Could not create the folder. {}", &[&detail]),
            "section" => tf("Could not create the section. {}", &[&detail]),
            _ => tf("Could not create the project. {}", &[&detail]),
        }
    }
}

#[cfg(test)]
#[path = "management_tests.rs"]
mod tests;

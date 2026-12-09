//! The triage screen and its pickers.

use tally_core::{Command, Controller, Person, Priority, Project, Section, Task, TaskId, TaskSink};
use unicode_segmentation::UnicodeSegmentation as _;

use super::shared::{
    count, filtered_persons, filtered_projects, filtered_sections, recurred_notice,
};
use crate::i18n::{localized_error, t, tf};

/// One keystroke the triage screen understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriageKey {
    /// Accept the current inbox task into the active list.
    Accept,
    /// Drop the current inbox task.
    Drop,
    /// Snooze the current task until tomorrow at 09:00.
    Snooze,
    /// Set the current task's due date to today.
    DueToday,
    /// Set the current task's priority.
    Priority(Priority),
    /// Open the project picker.
    Project,
    /// Open the section picker for the task's project.
    Section,
    /// Open the person picker and delegate the task.
    Delegate,
    /// Move the picker highlight down one match, clamped at the last row.
    PickerDown,
    /// Move the picker highlight up one match, clamped at the first row.
    PickerUp,
    /// Close a picker, or leave triage when no picker is open.
    Escape,
}

/// What a triage keystroke should do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriageInput<'a> {
    /// Run a triage command.
    Command(TriageKey),
    /// Delete the last grapheme from an open picker's filter.
    Backspace,
    /// Append printable text to an open picker's filter.
    Text(&'a str),
    /// The key means nothing in the current screen state.
    Idle,
}

/// Routes one triage keystroke.
///
/// While a picker is open, printable characters always belong to its filter,
/// even when the same character is a triage shortcut with the picker closed.
/// `Enter`, `Escape`, `Up`, `Down`, and `Backspace` remain picker controls.
/// Otherwise the usual triage shortcuts apply and printable text does nothing.
pub fn route_triage_key<'a>(
    key: &str,
    key_char: Option<&'a str>,
    picker_open: bool,
) -> TriageInput<'a> {
    if picker_open {
        if key == "backspace" {
            return TriageInput::Backspace;
        }
        if let Some(text) = key_char.filter(|text| text.chars().any(|ch| !ch.is_control())) {
            return TriageInput::Text(text);
        }
        return match key {
            "enter" => TriageInput::Command(TriageKey::Accept),
            "escape" => TriageInput::Command(TriageKey::Escape),
            "down" => TriageInput::Command(TriageKey::PickerDown),
            "up" => TriageInput::Command(TriageKey::PickerUp),
            _ => TriageInput::Idle,
        };
    }
    match key {
        "enter" => TriageInput::Command(TriageKey::Accept),
        "escape" => TriageInput::Command(TriageKey::Escape),
        "1" => TriageInput::Command(TriageKey::Priority(Priority::P1)),
        "2" => TriageInput::Command(TriageKey::Priority(Priority::P2)),
        "3" => TriageInput::Command(TriageKey::Priority(Priority::P3)),
        "4" => TriageInput::Command(TriageKey::Priority(Priority::P4)),
        "t" => TriageInput::Command(TriageKey::DueToday),
        "s" => TriageInput::Command(TriageKey::Snooze),
        "x" => TriageInput::Command(TriageKey::Drop),
        "p" => TriageInput::Command(TriageKey::Project),
        "g" => TriageInput::Command(TriageKey::Section),
        "d" => TriageInput::Command(TriageKey::Delegate),
        _ => TriageInput::Idle,
    }
}

/// What the view should do after a triage key was handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriageAction {
    /// The current task or the queue changed.
    Changed,
    /// Leave triage and return to the list.
    Exit,
    /// Snooze the task with this id until tomorrow at 09:00.
    Snooze(TaskId),
}

/// A keyboard-driven picker over projects, the current task's sections, or
/// people to delegate to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picker {
    /// Choose one non-archived project.
    Project {
        /// Text typed into the filter.
        query: String,
        /// Index of the highlighted match.
        selected: usize,
    },
    /// Choose one section of the task's current project.
    Section {
        /// Text typed into the filter.
        query: String,
        /// Index of the highlighted match.
        selected: usize,
    },
    /// Choose one person to delegate the task to.
    Person {
        /// Text typed into the filter.
        query: String,
        /// Index of the highlighted match.
        selected: usize,
    },
}

impl Picker {
    pub const fn project() -> Self {
        Self::Project {
            query: String::new(),
            selected: 0,
        }
    }

    pub const fn section() -> Self {
        Self::Section {
            query: String::new(),
            selected: 0,
        }
    }

    pub const fn person() -> Self {
        Self::Person {
            query: String::new(),
            selected: 0,
        }
    }

    /// Returns the text typed into the filter.
    #[must_use]
    pub fn query(&self) -> &str {
        match self {
            Self::Project { query, .. }
            | Self::Section { query, .. }
            | Self::Person { query, .. } => query,
        }
    }

    /// Returns the highlighted match index.
    #[must_use]
    pub const fn selected(&self) -> usize {
        match self {
            Self::Project { selected, .. }
            | Self::Section { selected, .. }
            | Self::Person { selected, .. } => *selected,
        }
    }

    pub const fn set_selected(&mut self, index: usize) {
        match self {
            Self::Project { selected, .. }
            | Self::Section { selected, .. }
            | Self::Person { selected, .. } => {
                *selected = index;
            }
        }
    }

    pub fn push_char(&mut self, ch: char) {
        match self {
            Self::Project { query, selected }
            | Self::Section { query, selected }
            | Self::Person { query, selected } => {
                query.push(ch);
                *selected = 0;
            }
        }
    }

    pub fn backspace(&mut self) {
        match self {
            Self::Project { query, selected }
            | Self::Section { query, selected }
            | Self::Person { query, selected } => {
                if let Some((offset, _)) = query.grapheme_indices(true).next_back() {
                    query.truncate(offset);
                }
                *selected = 0;
            }
        }
    }
}

/// The one-task-at-a-time triage screen, without any GUI types.
///
/// The queue comes from [`Controller::inbox_queue`], so it is oldest first
/// and already hides future snoozes. Commands are dispatched through the
/// controller; a refused write leaves the current task in place and records
/// the error for the notice.
pub struct TriageViewModel {
    /// Task currently on screen, if the inbox is not empty.
    pub current: Option<TaskId>,
    /// Tasks still waiting in the inbox, including the current one.
    pub remaining: u32,
    /// Open project or section picker, if any.
    pub picker: Option<Picker>,
    error: Option<String>,
    /// "Dropped “…” · next on …" after a recurring task left the queue,
    /// until [`take_notice`](Self::take_notice) hands it to the app notice.
    notice: Option<String>,
}

impl core::fmt::Debug for TriageViewModel {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TriageViewModel")
            .field("current", &self.current)
            .field("remaining", &self.remaining)
            .field("picker", &self.picker)
            .finish_non_exhaustive()
    }
}

impl TriageViewModel {
    /// Builds an empty triage view. Call [`refresh`](Self::refresh) to fill it.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            current: None,
            remaining: 0,
            picker: None,
            error: None,
            notice: None,
        }
    }

    /// Takes the informational notice the last command left, if any: the
    /// "next on" line after a recurring task was dropped.
    pub const fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }

    /// Rebuilds the queue from the controller and shows its oldest task.
    ///
    /// The task on screen is always the first task in the inbox queue. A
    /// refresh that moves to a different task closes any open picker, which
    /// belonged to the previous task.
    pub fn refresh<S: TaskSink>(&mut self, controller: &Controller<S>) {
        let queue = controller.inbox_queue();
        let next = queue.first().map(|task| task.id);
        if next != self.current {
            self.picker = None;
        }
        self.current = next;
        self.remaining = count(queue.len());
        self.error = None;
    }

    /// Handles one triage key.
    ///
    /// Returns the action the view still has to take. Most keys change the
    /// controller and refresh the queue here; `Snooze` is returned for the
    /// view to dispatch through the list's existing tomorrow-09:00 path.
    pub fn handle<S: TaskSink>(
        &mut self,
        key: TriageKey,
        controller: &mut Controller<S>,
    ) -> Option<TriageAction> {
        self.error = None;
        if self.picker.is_some() {
            return self.handle_picker(key, controller);
        }
        match key {
            TriageKey::Accept => {
                self.apply(controller, t("Could not keep the task."), Command::Accept)
            }
            TriageKey::Drop => self.apply(controller, t("Could not drop the task."), Command::Drop),
            TriageKey::Snooze => self.current.map(TriageAction::Snooze),
            TriageKey::DueToday => self.apply(
                controller,
                t("Could not set the due date."),
                Command::SetDueToday,
            ),
            TriageKey::Priority(priority) => {
                self.apply(controller, t("Could not set the priority."), |id| {
                    Command::SetPriority { id, priority }
                })
            }
            TriageKey::Project => {
                self.picker = Some(Picker::project());
                Some(TriageAction::Changed)
            }
            TriageKey::Section => self.open_section_picker(controller),
            TriageKey::Delegate => self.open_person_picker(controller),
            TriageKey::PickerDown | TriageKey::PickerUp => None,
            TriageKey::Escape => Some(TriageAction::Exit),
        }
    }

    /// Appends a typed character to an open picker's filter.
    pub fn type_char(&mut self, ch: char) {
        self.error = None;
        if let Some(picker) = self.picker.as_mut() {
            picker.push_char(ch);
        }
    }

    /// Removes the last grapheme from an open picker's filter.
    pub fn backspace(&mut self) {
        if let Some(picker) = self.picker.as_mut() {
            picker.backspace();
        }
    }

    /// Returns the message from the most recent failed action, if any.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Returns a copy of the task on screen, for the rendered card.
    #[must_use]
    pub fn current_task<S: TaskSink>(&self, controller: &Controller<S>) -> Option<Task> {
        self.current.and_then(|id| controller.get(id))
    }

    /// Returns the projects matching the open project picker.
    #[must_use]
    pub fn project_matches<'a, S: TaskSink>(
        &self,
        controller: &'a Controller<S>,
    ) -> Vec<&'a Project> {
        let Some(Picker::Project { query, .. }) = &self.picker else {
            return Vec::new();
        };
        filtered_projects(controller, query)
    }

    /// Returns the sections matching the open section picker.
    #[must_use]
    pub fn section_matches<'a, S: TaskSink>(
        &self,
        controller: &'a Controller<S>,
    ) -> Vec<&'a Section> {
        let Some(Picker::Section { query, .. }) = &self.picker else {
            return Vec::new();
        };
        let Some(id) = self.current else {
            return Vec::new();
        };
        let Some(project) = controller.get(id).and_then(|task| task.project_id) else {
            return Vec::new();
        };
        filtered_sections(controller, project, query)
    }

    /// Returns the people matching the open person picker.
    #[must_use]
    pub fn person_matches<'a, S: TaskSink>(
        &self,
        controller: &'a Controller<S>,
    ) -> Vec<&'a Person> {
        let Some(Picker::Person { query, .. }) = &self.picker else {
            return Vec::new();
        };
        filtered_persons(controller, query)
    }

    fn apply<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
        message: &str,
        command: impl FnOnce(TaskId) -> Command,
    ) -> Option<TriageAction> {
        let id = self.current?;
        match controller.dispatch(command(id)) {
            Ok(change) => {
                self.notice = recurred_notice(&change, controller);
                self.refresh(controller);
                Some(TriageAction::Changed)
            }
            Err(error) => {
                self.error = Some(format!("{message} {}", localized_error(&error)));
                None
            }
        }
    }

    fn open_section_picker<S: TaskSink>(
        &mut self,
        controller: &Controller<S>,
    ) -> Option<TriageAction> {
        let id = self.current?;
        let task = controller.get(id)?;
        if task.project_id.is_none() {
            self.error = Some(t("Pick a project first, then press return.").to_owned());
            return None;
        }
        self.picker = Some(Picker::section());
        Some(TriageAction::Changed)
    }

    fn open_person_picker<S: TaskSink>(
        &mut self,
        controller: &Controller<S>,
    ) -> Option<TriageAction> {
        self.current?;
        if controller.persons().is_empty() {
            self.error =
                Some(t("There is no one to delegate to. Add someone in People first.").to_owned());
            return None;
        }
        self.picker = Some(Picker::person());
        Some(TriageAction::Changed)
    }

    fn handle_picker<S: TaskSink>(
        &mut self,
        key: TriageKey,
        controller: &mut Controller<S>,
    ) -> Option<TriageAction> {
        match key {
            TriageKey::Escape => {
                self.picker = None;
                Some(TriageAction::Changed)
            }
            TriageKey::Accept => self.confirm_picker(controller),
            TriageKey::PickerDown => {
                self.move_picker(controller, 1);
                Some(TriageAction::Changed)
            }
            TriageKey::PickerUp => {
                self.move_picker(controller, -1);
                Some(TriageAction::Changed)
            }
            _ => None,
        }
    }

    /// Moves the picker highlight by `delta`, clamped to the matching rows.
    fn move_picker<S: TaskSink>(&mut self, controller: &Controller<S>, delta: isize) {
        let Some(picker) = self.picker.as_ref() else {
            return;
        };
        let len = match picker {
            Picker::Project { query, .. } => filtered_projects(controller, query).len(),
            Picker::Section { query, .. } => {
                let Some(id) = self.current else {
                    return;
                };
                let Some(project) = controller.get(id).and_then(|task| task.project_id) else {
                    return;
                };
                filtered_sections(controller, project, query).len()
            }
            Picker::Person { query, .. } => filtered_persons(controller, query).len(),
        };
        let last = len.saturating_sub(1);
        let selected = picker.selected().saturating_add_signed(delta).min(last);
        if let Some(picker) = self.picker.as_mut() {
            picker.set_selected(selected);
        }
    }

    fn confirm_picker<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
    ) -> Option<TriageAction> {
        let picker = self.picker.clone()?;
        let id = self.current?;
        match picker {
            Picker::Project { query, selected } => {
                let chosen = {
                    let matches = filtered_projects(controller, &query);
                    let index = selected.min(matches.len().saturating_sub(1));
                    matches.get(index).map(|project| project.id)
                };
                let project = chosen?;
                match controller.dispatch(Command::AssignProject {
                    id,
                    project: Some(project),
                }) {
                    Ok(_) => {
                        self.picker = None;
                        self.refresh(controller);
                        Some(TriageAction::Changed)
                    }
                    Err(error) => {
                        self.error = Some(tf(
                            "Could not assign the project. {}",
                            &[&localized_error(&error)],
                        ));
                        None
                    }
                }
            }
            Picker::Section { query, selected } => {
                let chosen = {
                    let project = controller.get(id).and_then(|task| task.project_id);
                    let Some(project) = project else {
                        self.error = Some(t("Pick a project first, then press return.").to_owned());
                        self.picker = None;
                        return None;
                    };
                    let matches = filtered_sections(controller, project, &query);
                    let index = selected.min(matches.len().saturating_sub(1));
                    matches.get(index).map(|section| section.id)
                };
                let section = chosen?;
                match controller.dispatch(Command::AssignSection {
                    id,
                    section: Some(section),
                }) {
                    Ok(_) => {
                        self.picker = None;
                        self.refresh(controller);
                        Some(TriageAction::Changed)
                    }
                    Err(error) => {
                        self.error = Some(tf(
                            "Could not assign the section. {}",
                            &[&localized_error(&error)],
                        ));
                        None
                    }
                }
            }
            Picker::Person { query, selected } => {
                let chosen = {
                    let matches = filtered_persons(controller, &query);
                    let index = selected.min(matches.len().saturating_sub(1));
                    matches.get(index).map(|person| person.id)
                };
                let person = chosen?;
                match controller.dispatch(Command::Delegate {
                    id,
                    person,
                    chase_on: None,
                }) {
                    Ok(_) => {
                        self.picker = None;
                        self.refresh(controller);
                        Some(TriageAction::Changed)
                    }
                    Err(error) => {
                        self.error = Some(tf(
                            "Could not delegate the task. {}",
                            &[&localized_error(&error)],
                        ));
                        None
                    }
                }
            }
        }
    }
}

impl Default for TriageViewModel {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[path = "triage_tests.rs"]
mod tests;

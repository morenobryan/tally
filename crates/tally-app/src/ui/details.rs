//! The task-details modal: the editable title, notes, due, deadline, project,
//! section, person, and priority, and the save/cancel surface the list view
//! drives.
//!
//! Editing decisions live on [`DetailsEditor`]; the view model behind the
//! modal is [`DetailsDraft`](crate::details::DetailsDraft), which owns the
//! [`Command::EditTask`](tally_core::Command::EditTask) that commits the change.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Entity, FontWeight, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, ScrollHandle, Styled, Window, canvas, div,
    point, prelude::*, px, relative, rgba,
};
use jiff::ToSpan as _;
use tally_core::{
    Command, Controller, LocalDate, Person, PersonId, Priority, Project, ProjectId, Section,
    SectionId, State, Task, TaskSink, default_chase_date,
};

use crate::details::DetailsDraft;
use crate::i18n::{numeric_date, parse_date, t, tf};
use crate::markdown::{parse_notes, parse_title};
use crate::ui::controls::{primary_button, quiet_button};
use crate::ui::markdown::{TextLook, notes_view, styled_inline};
use crate::ui::task_list::TaskListView;
use crate::ui::text_field::{
    TextArea, TextAreaLayout, TextField, TextFieldState, text_area_index_at, text_area_position_for,
};
use crate::ui::theme::{SERIF, Theme, label, meta};
use crate::view_model::{
    Picker, filtered_persons, filtered_projects, filtered_sections, priority_label,
};

/// Which field of the editor currently owns the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DetailsField {
    /// The single-line title.
    Title,
    /// The multiline notes.
    Notes,
    /// The single-line soft due date.
    Due,
    /// The single-line hard deadline.
    Deadline,
    /// The project row; Enter or Space opens its picker.
    Project,
    /// The section row; Enter or Space opens its picker.
    Section,
    /// The person row; Enter or Space opens its picker.
    Person,
    /// The priority chips; arrows or 1–4 choose one.
    Priority,
}

impl DetailsField {
    /// Whether the field edits text, so typing and caret keys apply to it.
    pub(crate) const fn is_text(self) -> bool {
        matches!(self, Self::Title | Self::Notes | Self::Due | Self::Deadline)
    }
}

/// What confirming an open picker asks the view to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DetailsAction {
    /// The draft changed; the view repaints.
    Changed,
    /// Delegate to this person; the view runs the person commands.
    Delegated(PersonId),
}

/// The editor state behind the details modal.
#[derive(Debug)]
pub(crate) struct DetailsEditor {
    /// The task being edited; the save draft is rebuilt from it.
    task: Task,
    title: TextFieldState,
    notes: TextFieldState,
    due: TextFieldState,
    deadline: TextFieldState,
    /// An always-empty state the text handlers see while a non-text field
    /// such as Project has focus, so they can never edit real text.
    inert: TextFieldState,
    /// The chosen project, or `None` for no project.
    project: Option<ProjectId>,
    /// The chosen section within `project`, or `None` for no section.
    section: Option<SectionId>,
    /// The chosen priority.
    priority: Priority,
    /// Open project, section, or person picker.
    picker: Option<Picker>,
    /// The field currently receiving keys.
    pub(crate) focus: DetailsField,
    /// The inline save error, shown until the next edit.
    pub(crate) error: Option<String>,
    /// Date field whose calendar dropdown is open.
    calendar: Option<DetailsField>,
    selected_due: Option<LocalDate>,
    selected_deadline: Option<LocalDate>,
    /// Number of months browsed from the parsed input.
    calendar_offset: i32,
    /// The day the keyboard highlights in the open calendar; `None` means the
    /// selected date, or today.
    calendar_cursor: Option<LocalDate>,
    /// Vertical scroll of the notes area, in pixels.
    notes_scroll: Pixels,
    /// The laid-out notes geometry, refreshed by the [`TextArea`] every frame.
    notes_layout: Rc<RefCell<Option<TextAreaLayout>>>,
    /// Scroll position for the whole modal content column.
    modal_scroll: ScrollHandle,
    /// Grab offset while dragging the modal's visible scrollbar thumb.
    scrollbar_drag_offset: Rc<RefCell<Option<Pixels>>>,
}

impl DetailsEditor {
    /// Builds an editor from a task, selecting the whole title so typing
    /// replaces it and leaving the other carets at the end.
    pub(crate) fn from_task(task: &Task) -> Self {
        let mut title = TextFieldState::default();
        title.text.clone_from(&task.title);
        title.select_all();
        let mut notes = TextFieldState::default();
        notes.text = task.notes.clone().unwrap_or_default();
        notes.move_to_end();
        let mut due = TextFieldState {
            text: format_date(task.due_on),
            ..TextFieldState::default()
        };
        due.move_to_end();
        let mut deadline = TextFieldState {
            text: format_date(task.deadline_on),
            ..TextFieldState::default()
        };
        deadline.move_to_end();
        Self {
            task: task.clone(),
            title,
            notes,
            due,
            deadline,
            inert: TextFieldState::default(),
            project: task.project_id,
            section: task.section_id,
            priority: task.priority,
            picker: None,
            focus: DetailsField::Title,
            error: None,
            calendar: None,
            selected_due: task.due_on,
            selected_deadline: task.deadline_on,
            calendar_offset: 0,
            calendar_cursor: None,
            notes_scroll: px(0.0),
            notes_layout: Rc::new(RefCell::new(None)),
            modal_scroll: ScrollHandle::new(),
            scrollbar_drag_offset: Rc::new(RefCell::new(None)),
        }
    }

    /// Focuses `field` with the caret at the end of its text and no selection.
    pub(crate) fn focus_field(&mut self, field: DetailsField) {
        self.focus = field;
        self.calendar = None;
        self.picker = None;
        self.calendar_offset = 0;
        self.calendar_cursor = None;
        self.inert = TextFieldState::default();
        self.active_state_mut().move_to_end();
    }

    pub(crate) fn open_calendar(&mut self, field: DetailsField, toggle: bool) {
        if toggle && self.calendar == Some(field) {
            self.calendar = None;
            return;
        }
        if self.focus != field {
            self.focus_field(field);
        }
        self.picker = None;
        if self.calendar != Some(field) {
            self.calendar_offset = 0;
            self.calendar_cursor = None;
        }
        self.calendar = Some(field);
    }

    pub(crate) const fn close_calendar(&mut self) -> bool {
        self.calendar_cursor = None;
        self.calendar.take().is_some()
    }

    /// Whether the focused date field's calendar is open.
    pub(crate) fn calendar_is_open(&self) -> bool {
        self.calendar.is_some_and(|field| field == self.focus)
    }

    pub(crate) const fn reset_calendar_month(&mut self) {
        self.calendar_offset = 0;
        self.calendar_cursor = None;
    }

    pub(crate) const fn shift_calendar(&mut self, delta: i32) {
        self.calendar_offset += delta;
        self.calendar_cursor = None;
    }

    /// The date the focused field holds: the one picked, else the parsed text.
    fn calendar_selected(&self, today: LocalDate) -> Option<LocalDate> {
        let picked = match self.focus {
            DetailsField::Due => self.selected_due,
            DetailsField::Deadline => self.selected_deadline,
            _ => None,
        };
        picked
            .filter(|date| numeric_date(*date) == self.active_state().text.trim())
            .or_else(|| parse_date(&self.active_state().text, today))
    }

    /// The first day of the month the calendar shows.
    fn calendar_month(&self, today: LocalDate) -> LocalDate {
        first_of_month(self.calendar_selected(today).unwrap_or(today))
            .saturating_add(self.calendar_offset.months())
    }

    /// The day the keyboard highlights: the cursor, the selection, or today.
    fn calendar_cursor(&self, today: LocalDate) -> LocalDate {
        self.calendar_cursor
            .unwrap_or_else(|| self.calendar_selected(today).unwrap_or(today))
    }

    /// Moves the highlighted day by `months` and then `days`, turning the
    /// calendar to the month it lands in.
    pub(crate) fn move_calendar_cursor(&mut self, today: LocalDate, months: i32, days: i64) {
        let to = self
            .calendar_cursor(today)
            .saturating_add(months.months())
            .saturating_add(days.days());
        let base = first_of_month(self.calendar_selected(today).unwrap_or(today));
        self.calendar_offset = month_index(to) - month_index(base);
        self.calendar_cursor = Some(to);
    }

    /// Picks the highlighted day, as a click on it would.
    pub(crate) fn choose_calendar_cursor(&mut self, today: LocalDate) {
        let date = self.calendar_cursor(today);
        self.choose_date(date);
    }

    /// Whether the person row can open its picker: only open work delegates.
    const fn can_delegate(&self) -> bool {
        matches!(self.task.state, State::Inbox | State::Active)
    }

    /// Moves the priority one step: `-1` towards P1, `1` towards P4.
    pub(crate) const fn step_priority(&mut self, delta: i8) {
        let index: u8 = match self.priority {
            Priority::P1 => 0,
            Priority::P2 => 1,
            Priority::P3 => 2,
            Priority::P4 => 3,
        };
        let index = if delta < 0 {
            index.saturating_sub(1)
        } else if index < 3 {
            index + 1
        } else {
            3
        };
        self.priority = match index {
            0 => Priority::P1,
            1 => Priority::P2,
            2 => Priority::P3,
            _ => Priority::P4,
        };
    }

    pub(crate) fn choose_date(&mut self, date: LocalDate) {
        match self.focus {
            DetailsField::Due => self.selected_due = Some(date),
            DetailsField::Deadline => self.selected_deadline = Some(date),
            _ => return,
        }
        let state = self.active_state_mut();
        state.text = numeric_date(date);
        state.move_to_end();
        self.calendar = None;
        self.calendar_cursor = None;
    }

    /// Builds the draft to save, copying the editor's fields over the task.
    pub(crate) fn draft(&self) -> DetailsDraft {
        let mut draft = DetailsDraft::from_task(&self.task);
        draft.title.clone_from(&self.title.text);
        draft.notes.clone_from(&self.notes.text);
        draft.due.clone_from(&self.due.text);
        draft.deadline.clone_from(&self.deadline.text);
        draft.original_due = self.selected_due;
        draft.original_deadline = self.selected_deadline;
        draft.project = self.project;
        draft.section = self.section;
        draft.priority = self.priority;
        draft
    }

    /// Whether the draft would change nothing about the task.
    pub(crate) fn is_unchanged(&self) -> bool {
        self.draft().is_unchanged(&self.task)
    }

    /// Borrows the field currently focused.
    pub(crate) const fn active_state(&self) -> &TextFieldState {
        match self.focus {
            DetailsField::Title => &self.title,
            DetailsField::Notes => &self.notes,
            DetailsField::Due => &self.due,
            DetailsField::Deadline => &self.deadline,
            DetailsField::Project
            | DetailsField::Section
            | DetailsField::Person
            | DetailsField::Priority => &self.inert,
        }
    }

    /// Mutably borrows the field currently focused.
    pub(crate) const fn active_state_mut(&mut self) -> &mut TextFieldState {
        match self.focus {
            DetailsField::Title => &mut self.title,
            DetailsField::Notes => &mut self.notes,
            DetailsField::Due => &mut self.due,
            DetailsField::Deadline => &mut self.deadline,
            DetailsField::Project
            | DetailsField::Section
            | DetailsField::Person
            | DetailsField::Priority => &mut self.inert,
        }
    }

    /// Borrows the title field's state, for the shared element.
    pub(crate) const fn title_state(&self) -> &TextFieldState {
        &self.title
    }

    /// Borrows the notes field's state, for the shared element.
    pub(crate) const fn notes_state(&self) -> &TextFieldState {
        &self.notes
    }

    /// Borrows the due field's state, for the shared element.
    pub(crate) const fn due_state(&self) -> &TextFieldState {
        &self.due
    }

    /// Borrows the deadline field's state, for the shared element.
    pub(crate) const fn deadline_state(&self) -> &TextFieldState {
        &self.deadline
    }

    /// Clones the notes layout handle shared with the [`TextArea`].
    pub(crate) fn notes_layout(&self) -> Rc<RefCell<Option<TextAreaLayout>>> {
        Rc::clone(&self.notes_layout)
    }

    /// Returns the notes area's vertical scroll.
    pub(crate) const fn notes_scroll(&self) -> Pixels {
        self.notes_scroll
    }

    pub(crate) fn modal_scroll(&self) -> ScrollHandle {
        self.modal_scroll.clone()
    }

    pub(crate) fn scrollbar_drag_offset(&self) -> Rc<RefCell<Option<Pixels>>> {
        Rc::clone(&self.scrollbar_drag_offset)
    }

    /// Whether the active field is safe to save: no composing (marked) text.
    pub(crate) const fn can_save(&self) -> bool {
        self.active_state().marked.is_none()
    }

    /// The field after `focus` in the Tab cycle, in reading order: Title,
    /// Notes, Due, Deadline, Project, Section, Person, Priority. Person is
    /// skipped when the task cannot be delegated.
    pub(crate) const fn next_field(&self) -> DetailsField {
        let next = match self.focus {
            DetailsField::Title => DetailsField::Notes,
            DetailsField::Notes => DetailsField::Due,
            DetailsField::Due => DetailsField::Deadline,
            DetailsField::Deadline => DetailsField::Project,
            DetailsField::Project => DetailsField::Section,
            DetailsField::Section => DetailsField::Person,
            DetailsField::Person => DetailsField::Priority,
            DetailsField::Priority => DetailsField::Title,
        };
        if matches!(next, DetailsField::Person) && !self.can_delegate() {
            DetailsField::Priority
        } else {
            next
        }
    }

    /// The field before `focus` in the Tab cycle.
    pub(crate) const fn prev_field(&self) -> DetailsField {
        let prev = match self.focus {
            DetailsField::Title => DetailsField::Priority,
            DetailsField::Notes => DetailsField::Title,
            DetailsField::Due => DetailsField::Notes,
            DetailsField::Deadline => DetailsField::Due,
            DetailsField::Project => DetailsField::Deadline,
            DetailsField::Section => DetailsField::Project,
            DetailsField::Person => DetailsField::Section,
            DetailsField::Priority => DetailsField::Person,
        };
        if matches!(prev, DetailsField::Person) && !self.can_delegate() {
            DetailsField::Section
        } else {
            prev
        }
    }

    /// Applies Enter: single-line fields move on; notes inserts a newline.
    pub(crate) fn enter(&mut self) {
        match self.focus {
            DetailsField::Title => self.focus = DetailsField::Notes,
            DetailsField::Notes => self.notes.replace_committed_multiline(None, "\n"),
            DetailsField::Due => self.focus = DetailsField::Deadline,
            DetailsField::Deadline => self.focus = DetailsField::Due,
            // The view opens these fields' pickers; the editor has nothing to do.
            DetailsField::Project
            | DetailsField::Section
            | DetailsField::Person
            | DetailsField::Priority => {}
        }
    }

    /// Moves the notes caret one line up (`delta` negative) or down.
    pub(crate) fn move_notes_vertical(&mut self, delta: f32) {
        let layout = self.notes_layout.borrow();
        let Some(layout) = layout.as_ref() else {
            return;
        };
        let caret = text_area_position_for(layout, self.notes.caret());
        let target = point(
            caret.x,
            caret.y - self.notes_scroll + layout.line_height * delta,
        );
        let index = text_area_index_at(layout, target, self.notes_scroll);
        self.notes.selection = index..index;
        self.notes.reversed = false;
    }

    /// Adjusts the notes scroll so the caret stays inside the viewport.
    pub(crate) fn scroll_notes_to_caret(&mut self) {
        let layout = self.notes_layout.borrow();
        let Some(layout) = layout.as_ref() else {
            return;
        };
        let caret = text_area_position_for(layout, self.notes.caret());
        let top = caret.y - self.notes_scroll;
        let bottom = top + layout.line_height;
        if top < layout.bounds.top() {
            self.notes_scroll -= layout.bounds.top() - top;
        } else if bottom > layout.bounds.bottom() {
            self.notes_scroll += bottom - layout.bounds.bottom();
        }
        if self.notes_scroll < px(0.0) {
            self.notes_scroll = px(0.0);
        }
    }

    /// Toggles a picker, replacing any different picker already open.
    pub(crate) fn open_picker(&mut self, picker: Picker) {
        self.calendar = None;
        if self.picker.as_ref().is_some_and(|current| {
            std::mem::discriminant(current) == std::mem::discriminant(&picker)
        }) {
            self.picker = None;
        } else {
            self.picker = Some(picker);
        }
    }

    /// Opens the project picker.
    pub(crate) fn open_project_picker(&mut self) {
        self.open_picker(Picker::project());
    }

    /// Opens the section picker, or reports that a project is needed first.
    pub(crate) fn open_section_picker(&mut self) -> Result<(), &'static str> {
        if self.project.is_none() {
            return Err(t("pick a project first"));
        }
        self.open_picker(Picker::section());
        Ok(())
    }

    /// Opens the person picker, or reports that someone must be added first.
    pub(crate) fn open_person_picker<S: TaskSink>(
        &mut self,
        controller: &Controller<S>,
    ) -> Result<(), &'static str> {
        if controller.persons().is_empty() {
            return Err(t("add someone in People"));
        }
        self.open_picker(Picker::person());
        Ok(())
    }

    /// Closes the open picker without changing the draft.
    pub(crate) fn close_picker(&mut self) {
        self.picker = None;
    }

    /// Borrows the open picker, if any.
    pub(crate) const fn picker(&self) -> Option<&Picker> {
        self.picker.as_ref()
    }

    /// Sets the open picker's highlighted row.
    pub(crate) const fn set_picker_selected(&mut self, index: usize) {
        if let Some(picker) = self.picker.as_mut() {
            picker.set_selected(index);
        }
    }

    /// Appends a printable character to the open picker's filter.
    pub(crate) fn picker_char(&mut self, ch: char) {
        if let Some(picker) = self.picker.as_mut() {
            picker.push_char(ch);
        }
    }

    /// Removes the last grapheme from the open picker's filter.
    pub(crate) fn picker_backspace(&mut self) {
        if let Some(picker) = self.picker.as_mut() {
            picker.backspace();
        }
    }

    /// Moves the open picker's highlight by `delta`, clamped to its rows.
    pub(crate) fn move_picker<S: TaskSink>(&mut self, controller: &Controller<S>, delta: isize) {
        let Some(picker) = self.picker.as_ref() else {
            return;
        };
        let last = self.picker_row_count(controller).saturating_sub(1);
        let selected = picker.selected().saturating_add_signed(delta).min(last);
        if let Some(picker) = self.picker.as_mut() {
            picker.set_selected(selected);
        }
    }

    /// Confirms the open picker, mutating only the draft. It never dispatches.
    ///
    /// Project and section pickers update their field (clearing the section
    /// when the project changes) and return [`DetailsAction::Changed`]. The
    /// person picker returns [`DetailsAction::Delegated`] for the view to run
    /// the person commands.
    pub(crate) fn confirm_picker<S: TaskSink>(
        &mut self,
        controller: &Controller<S>,
    ) -> Option<DetailsAction> {
        let picker = self.picker.clone()?;
        match picker {
            Picker::Project { query, selected } => {
                let chosen = if selected == 0 {
                    None
                } else {
                    filtered_projects(controller, &query)
                        .get(selected.wrapping_sub(1))
                        .map(|project| project.id)
                };
                if chosen != self.project {
                    self.section = None;
                }
                self.project = chosen;
                self.picker = None;
                Some(DetailsAction::Changed)
            }
            Picker::Section { query, selected } => {
                let chosen = if selected == 0 {
                    None
                } else {
                    self.project.and_then(|project| {
                        filtered_sections(controller, project, &query)
                            .get(selected.wrapping_sub(1))
                            .map(|section| section.id)
                    })
                };
                self.section = chosen;
                self.picker = None;
                Some(DetailsAction::Changed)
            }
            Picker::Person { query, selected } => {
                let person = filtered_persons(controller, &query)
                    .get(selected)
                    .map(|person| person.id)?;
                self.picker = None;
                Some(DetailsAction::Delegated(person))
            }
        }
    }

    /// Builds the commands a person choice must run, in order.
    ///
    /// When the draft is unchanged this is only the [`Command::Delegate`];
    /// otherwise the draft is validated and saved as [`Command::EditTask`]
    /// first, so the delegation is never folded into the edit. An invalid
    /// draft returns the domain message and no commands.
    pub(crate) fn person_commands(
        &self,
        person: PersonId,
        today: LocalDate,
        task: &Task,
    ) -> Result<Vec<Command>, String> {
        let delegate = Command::Delegate {
            id: task.id,
            person,
            chase_on: None,
        };
        let draft = self.draft();
        if draft.is_unchanged(task) {
            return Ok(vec![delegate]);
        }
        let edit = draft.command(today)?;
        Ok(vec![edit, delegate])
    }

    /// Borrows the task being edited, for the person flow and the Waiting name.
    pub(crate) const fn task(&self) -> &Task {
        &self.task
    }

    /// Sets the priority chip's value.
    pub(crate) const fn set_priority(&mut self, priority: Priority) {
        self.priority = priority;
    }

    /// Returns the projects matching the open project picker.
    pub(crate) fn project_matches<'a, S: TaskSink>(
        &self,
        controller: &'a Controller<S>,
    ) -> Vec<&'a Project> {
        match &self.picker {
            Some(Picker::Project { query, .. }) => filtered_projects(controller, query),
            _ => Vec::new(),
        }
    }

    /// Returns the sections matching the open section picker.
    pub(crate) fn section_matches<'a, S: TaskSink>(
        &self,
        controller: &'a Controller<S>,
    ) -> Vec<&'a Section> {
        match (&self.picker, self.project) {
            (Some(Picker::Section { query, .. }), Some(project)) => {
                filtered_sections(controller, project, query)
            }
            _ => Vec::new(),
        }
    }

    /// Returns the people matching the open person picker.
    pub(crate) fn person_matches<'a, S: TaskSink>(
        &self,
        controller: &'a Controller<S>,
    ) -> Vec<&'a Person> {
        match &self.picker {
            Some(Picker::Person { query, .. }) => filtered_persons(controller, query),
            _ => Vec::new(),
        }
    }

    /// The number of rows the open picker shows, including the leading
    /// "No project"/"No section" row for those pickers.
    fn picker_row_count<S: TaskSink>(&self, controller: &Controller<S>) -> usize {
        match self.picker.as_ref() {
            Some(Picker::Project { query, .. }) => 1 + filtered_projects(controller, query).len(),
            Some(Picker::Section { query, .. }) => self.project.map_or(1, |project| {
                1 + filtered_sections(controller, project, query).len()
            }),
            Some(Picker::Person { query, .. }) => filtered_persons(controller, query).len(),
            None => 0,
        }
    }
}

/// Renders the dimmed overlay, the panel, and the Cancel/Save buttons.
#[allow(
    clippy::too_many_lines,
    reason = "the modal is one declarative element tree"
)]
pub(crate) fn details_modal<S: TaskSink>(
    theme: Theme,
    editor: &DetailsEditor,
    controller: &Controller<S>,
    line_height: Pixels,
    window_width: Pixels,
    entity: &Entity<TaskListView>,
) -> impl IntoElement {
    let title_active = editor.focus == DetailsField::Title;
    let notes_active = editor.focus == DetailsField::Notes;
    let error = editor.error.clone();
    let wide_layout = window_width >= px(900.0);
    let compact_layout = window_width < px(520.0);
    let save = entity.clone();
    let cancel = entity.clone();
    let backdrop = entity.clone();
    let dismiss = entity.clone();
    let project_entity = entity.clone();
    let section_entity = entity.clone();
    let modal_scroll = editor.modal_scroll();

    // The title is the modal's heading: a serif line edited in place, with
    // only a sage rule beneath it while it has the caret.
    let title_look = TextLook {
        family: SERIF,
        ..TextLook::title(theme, theme.text)
    };
    let title_field = if title_active {
        title_frame(theme, true)
            .child(TextField {
                view: entity.clone(),
                placeholder: t("Task title").into(),
                theme,
                state: TaskListView::details_title_state,
                active: true,
            })
            .into_any_element()
    } else {
        let spans = parse_title(&editor.title_state().text);
        let title_entity = entity.clone();
        title_frame(theme, false)
            .id("details-title-rendered")
            .cursor_text()
            .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                title_entity.update(cx, |view, cx| {
                    view.focus_details_field(DetailsField::Title, cx);
                });
            })
            .child(if spans.is_empty() {
                div()
                    .text_color(theme.muted)
                    .child(t("Task title"))
                    .into_any_element()
            } else {
                div()
                    .truncate()
                    .child(styled_inline(&spans, title_look))
                    .into_any_element()
            })
            .into_any_element()
    };

    // Notes sit on the paper itself; focus shows as a faint wash, not a box.
    let notes_field = if notes_active {
        notes_frame(theme, true)
            .child(TextArea {
                view: entity.clone(),
                placeholder: t("Add notes…").into(),
                theme,
                state: TaskListView::details_notes_state,
                active: true,
                height: line_height * 9.0,
                scroll: editor.notes_scroll(),
                layout: editor.notes_layout(),
            })
            .into_any_element()
    } else {
        let text = &editor.notes_state().text;
        let notes_entity = entity.clone();
        notes_frame(theme, false)
            .id("details-notes-rendered")
            .cursor_text()
            .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                notes_entity.update(cx, |view, cx| {
                    view.focus_details_field(DetailsField::Notes, cx);
                });
            })
            .child(
                div()
                    .id("details-notes-scroll")
                    .h(line_height * 9.0)
                    .overflow_y_scroll()
                    .child(if text.trim().is_empty() {
                        div()
                            .text_color(theme.muted)
                            .child(t("Add notes…"))
                            .into_any_element()
                    } else {
                        notes_view("details-notes", &parse_notes(text), theme)
                    }),
            )
            .into_any_element()
    };

    let document = div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .min_w_0()
        .when(wide_layout, gpui::Styled::flex_1)
        .child(meta(theme, breadcrumb(editor, controller)))
        .child(title_field)
        .child(div().h(px(1.0)).bg(theme.border))
        .child(notes_field);

    let dates_group = property_section(
        theme,
        t("Dates"),
        property_pair(
            date_control(theme, editor, controller.today(), entity, DetailsField::Due),
            date_control(
                theme,
                editor,
                controller.today(),
                entity,
                DetailsField::Deadline,
            ),
        ),
    );

    let project_open = matches!(editor.picker(), Some(Picker::Project { .. }));
    let section_open = matches!(editor.picker(), Some(Picker::Section { .. }));
    let organization_group = property_section(
        theme,
        t("Organization"),
        property_pair(
            dropdown(
                theme,
                property_button(
                    theme,
                    PropertyRow {
                        id: "details-project",
                        icon: "tabler:folder",
                        label: t("Project"),
                        value: project_label(editor, controller),
                        empty: editor.project.is_none(),
                        open: project_open,
                        focused: editor.focus == DetailsField::Project,
                    },
                    move |cx| {
                        project_entity.update(cx, TaskListView::open_details_project_picker);
                    },
                ),
                project_open,
                PopoverEdge::Left,
                editor,
                controller,
                entity,
            ),
            dropdown(
                theme,
                property_button(
                    theme,
                    PropertyRow {
                        id: "details-section",
                        icon: "tabler:layout-list",
                        label: t("Section"),
                        value: section_label(editor, controller),
                        empty: editor.section.is_none(),
                        open: section_open,
                        focused: editor.focus == DetailsField::Section,
                    },
                    move |cx| {
                        section_entity.update(cx, TaskListView::open_details_section_picker);
                    },
                ),
                section_open,
                PopoverEdge::Right,
                editor,
                controller,
                entity,
            ),
        ),
    );

    let assignment_group = property_section(
        theme,
        t("Assignment"),
        property_pair(
            dropdown(
                theme,
                person_control(theme, editor, controller, entity),
                matches!(editor.picker(), Some(Picker::Person { .. })),
                PopoverEdge::Left,
                editor,
                controller,
                entity,
            ),
            property_line(
                theme,
                "tabler:flag",
                t("Priority"),
                // The chips carry their own padding; pull the first dot back
                // under the label's icon.
                div()
                    .ml(px(-5.0))
                    .child(priority_chips(theme, editor, entity)),
            )
            .when(editor.focus == DetailsField::Priority, |this| {
                this.border_color(theme.accent)
            }),
        ),
    );

    let rule = || div().h(px(1.0)).mx(px(8.0)).bg(theme.border);
    let properties = div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .min_w_0()
        .when(wide_layout, |this| {
            this.w(px(270.0)).flex_shrink_0().pt(px(30.0))
        })
        .when(!wide_layout, gpui::Styled::w_full)
        .child(dates_group)
        .child(rule())
        .child(organization_group)
        .child(rule())
        .child(assignment_group);

    let columns = div()
        .flex()
        .gap(px(if wide_layout { 32.0 } else { 20.0 }))
        .when(wide_layout, gpui::Styled::flex_row)
        .when(!wide_layout, gpui::Styled::flex_col)
        .child(document)
        .child(properties);

    let scroll_area = div()
        .relative()
        .flex_1()
        .min_h_0()
        .child(
            div()
                .id("details-content-scroll")
                .size_full()
                .overflow_y_scroll()
                .scrollbar_width(px(12.0))
                .track_scroll(&modal_scroll)
                .flex()
                .flex_col()
                .gap(px(12.0))
                .px(px(if compact_layout { 18.0 } else { 28.0 }))
                .pt(px(24.0))
                .pb(px(20.0))
                .child(columns)
                .when_some(error.as_deref(), |this, message| {
                    this.child(error_banner(theme, message))
                }),
        )
        .child(modal_scrollbar(
            theme,
            &modal_scroll,
            editor.scrollbar_drag_offset(),
            entity.clone(),
        ));

    overlay()
        .id("details-backdrop")
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            backdrop.update(cx, TaskListView::close_details);
        })
        .child(
            div()
                .id("details-modal")
                .on_click(|_: &ClickEvent, _: &mut Window, cx: &mut App| cx.stop_propagation())
                .on_mouse_down(
                    MouseButton::Left,
                    move |_: &MouseDownEvent, _: &mut Window, cx: &mut App| {
                        dismiss.update(cx, TaskListView::dismiss_details_popovers);
                    },
                )
                .w(if wide_layout { px(800.0) } else { px(560.0) })
                .max_w(relative(0.95))
                .max_h(relative(0.95))
                .shadow(theme.floating_shadow())
                .flex()
                .flex_col()
                .min_h_0()
                .overflow_hidden()
                .rounded(px(12.0))
                .border_1()
                .border_color(theme.border)
                .bg(theme.surface)
                .text_color(theme.text)
                .child(scroll_area)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .border_t_1()
                        .border_color(theme.border)
                        .pl(px(if compact_layout { 18.0 } else { 28.0 }))
                        .pr(px(18.0))
                        .py(px(12.0))
                        .child(meta(theme, t("⌘↵ to save · esc to close")))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.0))
                                .child(quiet_button(
                                    theme,
                                    "details-cancel",
                                    t("Cancel"),
                                    move |cx| {
                                        cancel.update(cx, TaskListView::close_details);
                                    },
                                ))
                                .child(primary_button(
                                    theme,
                                    "details-save",
                                    t("Save"),
                                    move |cx| {
                                        save.update(cx, TaskListView::save_details);
                                    },
                                )),
                        ),
                ),
        )
}

/// The serif title line. A sage rule marks it while it has the caret; an
/// invisible one keeps the line from shifting when focus moves.
fn title_frame(theme: Theme, active: bool) -> gpui::Div {
    let rule: gpui::Hsla = if active {
        theme.accent.into()
    } else {
        gpui::transparent_black()
    };
    div()
        .font_family(SERIF)
        .text_size(px(26.0))
        .line_height(px(34.0))
        .text_color(theme.text)
        .pb(px(2.0))
        .border_b_1()
        .border_color(rule)
}

/// The notes area: plain paper, with a faint wash while it is being edited.
fn notes_frame(theme: Theme, active: bool) -> gpui::Div {
    div()
        .text_size(px(13.5))
        .rounded(px(6.0))
        .mx(px(-8.0))
        .px(px(8.0))
        .py(px(6.0))
        .when(active, |this| this.bg(theme.background))
}

/// Where the task lives, shown above the title: `Work / Planning · Inbox`.
fn breadcrumb<S: TaskSink>(editor: &DetailsEditor, controller: &Controller<S>) -> String {
    let project = editor
        .project
        .and_then(|id| controller.projects().into_iter().find(|p| p.id == id))
        .map(|project| project.name.clone());
    let section = editor
        .section
        .and_then(|id| controller.sections().into_iter().find(|s| s.id == id))
        .map(|section| section.name.clone());
    let place = match (project, section) {
        (Some(project), Some(section)) => format!("{project} / {section}"),
        (Some(project), None) => project,
        _ => t("Task details").to_owned(),
    };
    format!("{place} · {}", state_label(editor.task.state))
}

/// The task's state as the breadcrumb names it.
fn state_label(state: State) -> &'static str {
    match state {
        State::Inbox => t("Inbox"),
        State::Active => t("Active"),
        State::Waiting => t("Waiting"),
        State::Done => t("Done"),
        State::Dropped => t("Dropped"),
    }
}

/// One group of property rows under a small structural label.
fn property_section(
    theme: Theme,
    heading: &'static str,
    rows: impl IntoElement,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(div().px(px(8.0)).child(label(theme, heading)))
        .child(rows)
}

/// The shared row frame: a small icon and label, with the value beneath.
fn property_line(
    theme: Theme,
    icon_name: &'static str,
    row_label: &'static str,
    value: impl IntoElement,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .px(px(8.0))
        .py(px(6.0))
        .rounded(px(6.0))
        // A clear border keeps rows from shifting when one takes the focus ring.
        .border_1()
        .border_color(gpui::transparent_black())
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(11.0))
                .text_color(theme.muted)
                .child(crate::ui::icons::icon(icon_name, 12.0, theme.muted))
                .child(row_label),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .min_h(px(20.0))
                .text_size(px(12.5))
                .child(value),
        )
}

/// Keeps a mouse-down on a popover or its trigger from reaching the modal,
/// whose own mouse-down closes any open picker or calendar.
fn keep_popover_open(_: &MouseDownEvent, _: &mut Window, cx: &mut App) {
    cx.stop_propagation();
}

/// Two properties side by side, each taking half the column.
fn property_pair(left: impl IntoElement, right: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .gap(px(4.0))
        .child(div().flex_1().min_w_0().child(left))
        .child(div().flex_1().min_w_0().child(right))
}

/// Width of a picker or month grid opened from a property.
const POPOVER_WIDTH: f32 = 250.0;

/// Which edge of its property a popover lines up with. The right half of a
/// pair opens leftwards so the popover stays inside the modal.
#[derive(Debug, Clone, Copy)]
enum PopoverEdge {
    Left,
    Right,
}

impl PopoverEdge {
    fn pin(self, popover: gpui::Div) -> gpui::Div {
        match self {
            Self::Left => popover.left_0(),
            Self::Right => popover.right_0(),
        }
    }
}

/// What one clickable property row shows.
struct PropertyRow {
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    value: String,
    /// The value is a placeholder such as `No project`, drawn quieter.
    empty: bool,
    /// The row's picker is open, so the row keeps its wash.
    open: bool,
    /// The row has keyboard focus, so it shows the sage ring.
    focused: bool,
}

/// A property row that opens a picker. It has no box: only a wash on hover
/// and while its picker is open.
fn property_button(
    theme: Theme,
    row: PropertyRow,
    action: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let value = div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(if row.empty { theme.muted } else { theme.text })
                .when(row.empty, gpui::Styled::italic)
                .child(row.value),
        )
        .child(
            div()
                .text_color(theme.muted)
                .child(if row.open { "▴" } else { "▾" }),
        );
    property_line(theme, row.icon, row.label, value)
        .id(row.id)
        .cursor_pointer()
        .when(row.open, |this| this.bg(theme.selected))
        .when(!row.open, |this| {
            this.hover(move |this| this.bg(theme.hover))
        })
        .when(row.focused, |this| this.border_color(theme.accent))
        .on_mouse_down(MouseButton::Left, keep_popover_open)
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| action(cx))
}

/// A visible, draggable scrollbar for the independently scrolling modal body.
fn modal_scrollbar(
    theme: Theme,
    scroll: &ScrollHandle,
    drag_offset: Rc<RefCell<Option<Pixels>>>,
    entity: Entity<TaskListView>,
) -> impl IntoElement {
    let scroll_for_paint = scroll.clone();
    let scroll_for_down = scroll.clone();
    let scroll_for_move = scroll.clone();
    let drag_for_down = drag_offset.clone();
    let drag_for_move = drag_offset.clone();
    let drag_for_up = drag_offset;
    let entity_for_down = entity.clone();
    let entity_for_move = entity.clone();
    let entity_for_up = entity;

    div()
        .id("details-modal-scrollbar")
        .absolute()
        .top_0()
        .right(px(3.0))
        .w(px(6.0))
        .h_full()
        .cursor_pointer()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    if let Some((thumb_top, thumb_height, _)) =
                        scrollbar_thumb(&scroll_for_paint, bounds)
                    {
                        window.paint_quad(gpui::fill(bounds, theme.border));
                        window.paint_quad(gpui::fill(
                            gpui::Bounds::new(
                                point(bounds.left(), bounds.top() + thumb_top),
                                gpui::size(bounds.size.width, thumb_height),
                            ),
                            theme.muted,
                        ));
                    }

                    window.on_mouse_event(move |event: &MouseDownEvent, _, _, cx| {
                        if event.button != MouseButton::Left || !bounds.contains(&event.position) {
                            return;
                        }
                        let Some((thumb_top, thumb_height, scroll_range)) =
                            scrollbar_thumb(&scroll_for_down, bounds)
                        else {
                            return;
                        };
                        let pointer = event.position.y - bounds.top() - px(4.0);
                        let grab = if pointer >= thumb_top && pointer <= thumb_top + thumb_height {
                            pointer - thumb_top
                        } else {
                            thumb_height / 2.0
                        };
                        let next_top = (pointer - grab).clamp(px(0.0), scroll_range);
                        let next_fraction = if scroll_range > px(0.0) {
                            next_top / scroll_range
                        } else {
                            0.0
                        };
                        scroll_for_down.set_offset(point(
                            scroll_for_down.offset().x,
                            -(scroll_for_down.max_offset().height * next_fraction),
                        ));
                        *drag_for_down.borrow_mut() = Some(grab);
                        cx.stop_propagation();
                        cx.notify(entity_for_down.entity_id());
                    });

                    window.on_mouse_event(move |event: &MouseMoveEvent, _, _, cx| {
                        if !event.dragging() {
                            return;
                        }
                        let Some(grab) = *drag_for_move.borrow() else {
                            return;
                        };
                        let Some((_, _, scroll_range)) = scrollbar_thumb(&scroll_for_move, bounds)
                        else {
                            return;
                        };
                        let next_top = (event.position.y - bounds.top() - px(4.0) - grab)
                            .clamp(px(0.0), scroll_range);
                        let next_fraction = if scroll_range > px(0.0) {
                            next_top / scroll_range
                        } else {
                            0.0
                        };
                        scroll_for_move.set_offset(point(
                            scroll_for_move.offset().x,
                            -(scroll_for_move.max_offset().height * next_fraction),
                        ));
                        cx.notify(entity_for_move.entity_id());
                    });

                    window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                        if drag_for_up.borrow_mut().take().is_some() {
                            cx.notify(entity_for_up.entity_id());
                        }
                    });
                },
            )
            .size_full(),
        )
}

/// Returns the thumb position, thumb length, and available travel distance.
fn scrollbar_thumb(
    scroll: &ScrollHandle,
    bounds: gpui::Bounds<Pixels>,
) -> Option<(Pixels, Pixels, Pixels)> {
    let viewport_height = bounds.size.height;
    let max_offset = scroll.max_offset().height;
    if viewport_height <= px(0.0) || max_offset <= px(0.0) {
        return None;
    }
    let track_height = (viewport_height - px(8.0)).max(px(1.0));
    let content_height = viewport_height + max_offset;
    let thumb_height = (viewport_height * (viewport_height / content_height))
        .max(px(28.0))
        .min(track_height);
    let scroll_range = (track_height - thumb_height).max(px(0.0));
    let fraction = (-scroll.offset().y / max_offset).clamp(0.0, 1.0);
    Some((
        px(4.0) + scroll_range * fraction,
        thumb_height,
        scroll_range,
    ))
}

/// One date row: the parsed text is edited in place, and the arrow opens the
/// month grid beneath the row.
fn date_control(
    theme: Theme,
    editor: &DetailsEditor,
    today: LocalDate,
    entity: &Entity<TaskListView>,
    field: DetailsField,
) -> impl IntoElement {
    let (label_text, icon_name, placeholder, id, arrow_id, state) = match field {
        DetailsField::Due => (
            t("Due"),
            "tabler:calendar",
            t("due…"),
            "details-due",
            "details-due-toggle",
            TaskListView::details_due_state as fn(&TaskListView) -> &TextFieldState,
        ),
        DetailsField::Deadline => (
            t("Deadline"),
            "tabler:hourglass-high",
            t("by…"),
            "details-deadline",
            "details-deadline-toggle",
            TaskListView::details_deadline_state as fn(&TaskListView) -> &TextFieldState,
        ),
        _ => unreachable!("date control requires a date field"),
    };
    let active = editor.focus == field;
    let open = editor.calendar == Some(field);
    // Deadline is the right half of its pair, so its month grid opens
    // leftwards and stays inside the modal.
    let calendar_edge = if field == DetailsField::Deadline {
        PopoverEdge::Right
    } else {
        PopoverEdge::Left
    };
    let focus_entity = entity.clone();
    let toggle_entity = entity.clone();
    div()
        .relative()
        .child(
            property_line(
                theme,
                icon_name,
                label_text,
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id((id, 0_usize))
                            .flex_1()
                            .min_w_0()
                            .cursor_text()
                            .on_click(move |_, _, cx| {
                                focus_entity.update(cx, |view, cx| {
                                    view.open_details_calendar(field, false, cx);
                                });
                            })
                            .child(TextField {
                                view: entity.clone(),
                                placeholder: placeholder.into(),
                                theme,
                                state,
                                active,
                            }),
                    )
                    .child(
                        div()
                            .id(arrow_id)
                            .cursor_pointer()
                            .text_color(theme.muted)
                            .on_click(move |_, _, cx| {
                                toggle_entity.update(cx, |view, cx| {
                                    view.open_details_calendar(field, true, cx);
                                });
                            })
                            .child(if open { "▴" } else { "▾" }),
                    ),
            )
            .id(id)
            .when(active || open, |this| this.bg(theme.selected))
            .when(!active && !open, |this| {
                this.hover(move |this| this.bg(theme.hover))
            })
            .on_mouse_down(MouseButton::Left, keep_popover_open),
        )
        .when(open, |this| {
            this.child(gpui::deferred(
                calendar_edge
                    .pin(div().absolute().top(relative(1.0)))
                    .child(
                        gpui::anchored().snap_to_window().child(
                            div()
                                .w(px(250.0))
                                .on_mouse_down(MouseButton::Left, keep_popover_open)
                                .child(date_calendar(theme, editor, today, entity)),
                        ),
                    ),
            ))
        })
}

fn dropdown<S: TaskSink>(
    theme: Theme,
    button: impl IntoElement,
    open: bool,
    edge: PopoverEdge,
    editor: &DetailsEditor,
    controller: &Controller<S>,
    entity: &Entity<TaskListView>,
) -> impl IntoElement {
    div()
        .relative()
        .child(button)
        .when_some(editor.picker().filter(|_| open), |this, picker| {
            this.child(gpui::deferred(
                edge.pin(div().absolute().top(relative(1.0)))
                    .w(px(POPOVER_WIDTH))
                    .on_mouse_down(MouseButton::Left, keep_popover_open)
                    .child(picker_panel(theme, editor, picker, controller, entity)),
            ))
        })
}

/// A month grid follows the date parsed from the active input.
fn date_calendar(
    theme: Theme,
    editor: &DetailsEditor,
    today: LocalDate,
    entity: &Entity<TaskListView>,
) -> impl IntoElement {
    let selected = editor.calendar_selected(today);
    let cursor = editor.calendar_cursor(today);
    let month = editor.calendar_month(today);
    let start = month.saturating_sub(i64::from(month.weekday().to_monday_zero_offset()).days());
    let mut grid = div().flex().flex_col().gap(px(2.0));
    for week in 0..6 {
        let mut row = div().flex().gap(px(2.0));
        for day in 0..7 {
            let date = start.saturating_add((week * 7 + day).days());
            let entity = entity.clone();
            row = row.child(
                div()
                    .id((
                        "date-day",
                        usize::try_from(week * 7 + day).unwrap_or_default(),
                    ))
                    .flex_1()
                    .text_center()
                    .py(px(4.0))
                    .rounded(px(5.0))
                    .text_size(px(12.0))
                    .text_color(if date.month() == month.month() {
                        theme.text
                    } else {
                        theme.faint
                    })
                    .border_1()
                    .border_color(if date == cursor {
                        theme.accent
                    } else {
                        gpui::transparent_black().into()
                    })
                    .when(selected == Some(date), |this| this.bg(theme.selected))
                    .hover(move |this| this.bg(theme.hover))
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |view, cx| view.choose_details_date(date, cx));
                    })
                    .child(date.day().to_string()),
            );
        }
        grid = grid.child(row);
    }
    let prev = entity.clone();
    let next = entity.clone();
    div()
        .rounded(px(7.0))
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface)
        .shadow(theme.floating_shadow())
        .p(px(8.0))
        .child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .id("date-prev")
                        .cursor_pointer()
                        .px(px(8.0))
                        .on_click(move |_, _, cx| {
                            prev.update(cx, |view, cx| view.shift_details_calendar(-1, cx));
                        })
                        .child("‹"),
                )
                .child(tally_platform::locale::format_month_year(month))
                .child(
                    div()
                        .id("date-next")
                        .cursor_pointer()
                        .px(px(8.0))
                        .on_click(move |_, _, cx| {
                            next.update(cx, |view, cx| view.shift_details_calendar(1, cx));
                        })
                        .child("›"),
                ),
        )
        .child(
            div()
                .flex()
                .children(["M", "T", "W", "T", "F", "S", "S"].into_iter().map(|day| {
                    div()
                        .flex_1()
                        .text_center()
                        .text_color(theme.muted)
                        .text_size(px(10.0))
                        .child(day)
                })),
        )
        .child(grid)
}

/// The current project name, or `No project`.
fn project_label<S: TaskSink>(editor: &DetailsEditor, controller: &Controller<S>) -> String {
    editor
        .project
        .and_then(|id| controller.projects().into_iter().find(|p| p.id == id))
        .map_or_else(
            || t("No project").to_owned(),
            |project| project.name.clone(),
        )
}

/// The current section name, or `No section`.
fn section_label<S: TaskSink>(editor: &DetailsEditor, controller: &Controller<S>) -> String {
    editor
        .section
        .and_then(|id| controller.sections().into_iter().find(|s| s.id == id))
        .map_or_else(
            || t("No section").to_owned(),
            |section| section.name.clone(),
        )
}

/// The Person row: it opens the picker for Inbox/Active, and is read-only
/// for the rest.
fn person_control<S: TaskSink>(
    theme: Theme,
    editor: &DetailsEditor,
    controller: &Controller<S>,
    entity: &Entity<TaskListView>,
) -> AnyElement {
    let assignee = editor
        .task
        .assignee_id
        .and_then(|id| controller.persons().into_iter().find(|p| p.id == id))
        .map(|person| person.name.clone());
    match editor.task.state {
        State::Inbox | State::Active => {
            let entity = entity.clone();
            property_button(
                theme,
                PropertyRow {
                    id: "details-person",
                    icon: "tabler:user",
                    label: t("Person"),
                    empty: assignee.is_none(),
                    value: assignee.unwrap_or_else(|| t("Delegate…").to_owned()),
                    open: matches!(editor.picker(), Some(Picker::Person { .. })),
                    focused: editor.focus == DetailsField::Person,
                },
                move |cx| {
                    entity.update(cx, TaskListView::open_details_person_picker);
                },
            )
            .into_any_element()
        }
        State::Waiting | State::Done | State::Dropped => property_line(
            theme,
            "tabler:user",
            t("Person"),
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(theme.muted)
                .child(assignee.unwrap_or_else(|| "—".to_owned())),
        )
        .into_any_element(),
    }
}

/// The four priorities as dot-and-label chips; the chosen one is washed.
fn priority_chips(
    theme: Theme,
    editor: &DetailsEditor,
    entity: &Entity<TaskListView>,
) -> impl IntoElement {
    let priorities = [Priority::P1, Priority::P2, Priority::P3, Priority::P4];
    div().flex().flex_row().gap(px(2.0)).children(
        priorities
            .into_iter()
            .enumerate()
            .map(|(index, priority)| priority_chip(theme, editor, priority, index, entity)),
    )
}

/// One priority chip: its colour dot and label, washed when chosen.
fn priority_chip(
    theme: Theme,
    editor: &DetailsEditor,
    priority: Priority,
    index: usize,
    entity: &Entity<TaskListView>,
) -> impl IntoElement {
    let active = editor.priority == priority;
    let label = priority_label(priority);
    let entity = entity.clone();
    div()
        .id(("details-priority", index))
        .flex()
        .items_center()
        .gap(px(4.0))
        .px(px(5.0))
        .py(px(3.0))
        .rounded(px(5.0))
        .text_size(px(11.5))
        .cursor_pointer()
        .child(div().size(px(6.0)).rounded_full().bg(theme.priority(label)))
        .when(active, |this| {
            this.bg(theme.selected)
                .text_color(theme.selected_text)
                .font_weight(FontWeight::SEMIBOLD)
        })
        .when(!active, |this| {
            this.text_color(theme.muted)
                .hover(move |this| this.bg(theme.hover).text_color(theme.text))
        })
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            entity.update(cx, |this, cx| this.set_details_priority(priority, cx));
        })
        // The row is labelled Priority, so the chip only needs the digit.
        .child(label.trim_start_matches('P').to_owned())
}

/// The small filter picker panel rendered inside the modal.
fn picker_panel<S: TaskSink>(
    theme: Theme,
    editor: &DetailsEditor,
    picker: &Picker,
    controller: &Controller<S>,
    entity: &Entity<TaskListView>,
) -> impl IntoElement {
    let selected = picker.selected();

    let labels: Vec<String> = match picker {
        Picker::Project { .. } => {
            let mut labels = vec![t("No project").to_owned()];
            labels.extend(
                editor
                    .project_matches(controller)
                    .into_iter()
                    .map(|project| project.name.clone()),
            );
            labels
        }
        Picker::Section { .. } => {
            let mut labels = vec![t("No section").to_owned()];
            labels.extend(
                editor
                    .section_matches(controller)
                    .into_iter()
                    .map(|section| section.name.clone()),
            );
            labels
        }
        Picker::Person { .. } => editor
            .person_matches(controller)
            .into_iter()
            .map(|person| person.name.clone())
            .collect(),
    };

    let title = match picker {
        Picker::Person { .. } => {
            let chase_on = numeric_date(default_chase_date(controller.today()));
            tf("Person: {} · chase {}", &[&picker.query(), &chase_on])
        }
        Picker::Project { .. } => tf("Project: {}", &[&picker.query()]),
        Picker::Section { .. } => tf("Section: {}", &[&picker.query()]),
    };

    let window_start = selected
        .saturating_sub(4)
        .min(labels.len().saturating_sub(8));
    let mut rows: Vec<AnyElement> = labels
        .iter()
        .enumerate()
        .skip(window_start)
        .take(8)
        .map(|(index, label)| {
            picker_row(theme, label, index, index == selected, entity).into_any_element()
        })
        .collect();
    if rows.is_empty() {
        rows.push(
            div()
                .px(px(22.0))
                .py(px(6.0))
                .text_size(px(12.0))
                .text_color(theme.muted)
                .child(t("No matches."))
                .into_any_element(),
        );
    }
    div()
        .rounded(px(7.0))
        .border_1()
        .border_color(theme.border)
        .shadow(theme.floating_shadow())
        .bg(theme.panel)
        .py(px(8.0))
        .child(
            div()
                .px(px(22.0))
                .py(px(4.0))
                .text_size(px(11.0))
                .text_color(theme.muted)
                .child(title),
        )
        .children(rows)
}

/// One row of the modal's picker panel.
fn picker_row(
    theme: Theme,
    label: &str,
    index: usize,
    selected: bool,
    entity: &Entity<TaskListView>,
) -> impl IntoElement {
    let entity = entity.clone();
    div()
        .id(("details-picker-row", index))
        .mx(px(8.0))
        .px(px(12.0))
        .py(px(5.0))
        .rounded(px(5.0))
        .text_size(px(12.5))
        .cursor_pointer()
        .when(selected, |this| this.bg(theme.selected))
        .when(!selected, |this| {
            this.hover(move |this| this.bg(theme.hover))
        })
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            entity.update(cx, |this, cx| this.choose_details_picker(index, cx));
        })
        .child(label.to_owned())
}

/// Formats an optional date as its ISO string, or empty when unset.
fn format_date(date: Option<LocalDate>) -> String {
    date.map_or_else(String::new, numeric_date)
}

/// The first day of `date`'s month.
fn first_of_month(date: LocalDate) -> LocalDate {
    date.with().day(1).build().unwrap_or(date)
}

/// Months since year zero, so two dates' difference counts whole months.
fn month_index(date: LocalDate) -> i32 {
    i32::from(date.year()) * 12 + i32::from(date.month())
}

fn overlay() -> gpui::Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x00_00_00_aa))
}

fn error_banner(theme: Theme, message: &str) -> impl IntoElement {
    div()
        .px(px(8.0))
        .py(px(5.0))
        .rounded(px(4.0))
        .text_size(px(11.5))
        .bg(theme.danger_background)
        .text_color(theme.danger)
        .child(message.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tally_core::test_support::{FixedClock, MemSink, controller_with, date, ts};
    use tally_core::{Change, Command, Controller, LocalDate, PersonId, ProjectId, SectionId};

    const TODAY: LocalDate = date(2026, 12, 1);

    /// Builds a controller with two projects, a section in the first, and one
    /// person, returning the ids for the picker and person tests.
    fn seeded() -> (
        Controller<MemSink>,
        ProjectId,
        ProjectId,
        SectionId,
        PersonId,
    ) {
        let mut controller = controller_with(Vec::new(), FixedClock::at(TODAY));
        let Change::ProjectCreated(alpha) = controller
            .dispatch(Command::CreateProject {
                name: "Alpha".into(),
            })
            .expect("project creates")
        else {
            unreachable!("CreateProject returns ProjectCreated");
        };
        let Change::ProjectCreated(beta) = controller
            .dispatch(Command::CreateProject {
                name: "Beta".into(),
            })
            .expect("project creates")
        else {
            unreachable!("CreateProject returns ProjectCreated");
        };
        let Change::SectionCreated(section) = controller
            .dispatch(Command::CreateSection {
                project: alpha,
                name: "A1".into(),
            })
            .expect("section creates")
        else {
            unreachable!("CreateSection returns SectionCreated");
        };
        let Change::PersonCreated(person) = controller
            .dispatch(Command::CreatePerson {
                name: "Priya".into(),
                handle: None,
            })
            .expect("person creates")
        else {
            unreachable!("CreatePerson returns PersonCreated");
        };
        (controller, alpha, beta, section, person)
    }

    /// A task filed into `project` and `section`, for the picker tests.
    fn filed_task(project: ProjectId, section: SectionId) -> Task {
        let mut task = Task::new("draft", ts(1)).expect("valid title");
        task.project_id = Some(project);
        task.section_id = Some(section);
        task
    }

    #[test]
    fn editor_starts_on_the_title_with_all_text_selected() {
        let task = Task::new("draft", ts(1)).unwrap();
        let editor = DetailsEditor::from_task(&task);
        assert_eq!(editor.focus, DetailsField::Title);
        assert_eq!(editor.title.text, "draft");
        assert_eq!(editor.title.selection, 0..5);
    }

    #[test]
    fn focus_field_moves_the_caret_to_the_end_without_selection() {
        let mut task = Task::new("draft", ts(1)).unwrap();
        task.notes = Some("abc".into());
        let mut editor = DetailsEditor::from_task(&task);
        editor.focus_field(DetailsField::Notes);
        assert_eq!(editor.focus, DetailsField::Notes);
        assert_eq!(editor.notes.selection, 3..3);
    }

    #[test]
    fn rendered_views_follow_the_unsaved_draft() {
        let task = Task::new("old", ts(1)).unwrap();
        let mut editor = DetailsEditor::from_task(&task);
        editor.title.replace_committed(None, "**new**");
        let spans = crate::markdown::parse_title(&editor.title_state().text);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].text, "new");
        assert!(spans[0].style.bold);
    }

    #[test]
    fn editor_refuses_save_while_composing() {
        let task = Task::new("draft", ts(1)).unwrap();
        let mut editor = DetailsEditor::from_task(&task);
        editor.title.replace_marked(None, "に", None);
        assert!(!editor.can_save());
        editor.title.replace_committed(None, "日本");
        assert!(editor.can_save());
    }

    #[test]
    fn project_picker_clears_the_section_when_the_project_changes() {
        let (controller, alpha, beta, section, _person) = seeded();
        let task = filed_task(alpha, section);
        let mut editor = DetailsEditor::from_task(&task);

        editor.open_picker(Picker::project());
        // Rows: 0 "No project", 1 "Alpha", 2 "Beta".
        editor.set_picker_selected(2);
        assert_eq!(
            editor.confirm_picker(&controller),
            Some(DetailsAction::Changed)
        );
        assert_eq!(editor.project, Some(beta));
        assert!(editor.section.is_none());
        assert!(editor.picker.is_none());
    }

    #[test]
    fn project_picker_has_a_no_project_row_and_section_has_no_section() {
        let (controller, alpha, _beta, section, _person) = seeded();
        let task = filed_task(alpha, section);

        // The project picker's row 0 is "No project"; choosing it clears the
        // project and, because the project changed, the section too.
        let mut editor = DetailsEditor::from_task(&task);
        editor.open_picker(Picker::project());
        editor.set_picker_selected(0);
        assert_eq!(
            editor.confirm_picker(&controller),
            Some(DetailsAction::Changed)
        );
        assert!(editor.project.is_none());
        assert!(editor.section.is_none());

        // The section picker's row 0 is "No section"; choosing it clears only
        // the section, leaving the project in place.
        let mut editor = DetailsEditor::from_task(&task);
        editor.open_picker(Picker::section());
        editor.set_picker_selected(0);
        assert_eq!(
            editor.confirm_picker(&controller),
            Some(DetailsAction::Changed)
        );
        assert_eq!(editor.project, Some(alpha));
        assert!(editor.section.is_none());
    }

    #[test]
    fn person_choice_saves_the_draft_before_delegating() {
        let (_controller, _alpha, _beta, _section, person) = seeded();
        let task = Task::new("draft", ts(1)).unwrap();
        let mut editor = DetailsEditor::from_task(&task);
        editor.title.replace_committed(None, "new");

        let commands = editor
            .person_commands(person, TODAY, &task)
            .expect("the retitled draft is valid");
        assert_eq!(commands.len(), 2);

        let Command::EditTask { title, .. } = &commands[0] else {
            panic!("the first command should save the draft");
        };
        assert_eq!(title, "new");
        assert_eq!(
            commands[1],
            Command::Delegate {
                id: task.id,
                person,
                chase_on: None,
            }
        );
    }

    #[test]
    fn person_choice_skips_the_edit_when_the_draft_is_unchanged() {
        let (_controller, _alpha, _beta, _section, person) = seeded();
        let task = Task::new("draft", ts(1)).unwrap();
        let editor = DetailsEditor::from_task(&task);

        let commands = editor
            .person_commands(person, TODAY, &task)
            .expect("the unchanged draft is valid");
        assert_eq!(
            commands,
            vec![Command::Delegate {
                id: task.id,
                person,
                chase_on: None,
            }]
        );
    }

    #[test]
    fn person_choice_stops_before_delegating_when_the_draft_is_invalid() {
        let (_controller, _alpha, _beta, _section, person) = seeded();
        let task = Task::new("draft", ts(1)).unwrap();
        let mut editor = DetailsEditor::from_task(&task);
        editor.title.replace_committed(None, "");

        assert!(editor.person_commands(person, TODAY, &task).is_err());
    }

    #[test]
    fn tab_visits_every_field_in_reading_order_and_back() {
        let task = Task::new("draft", ts(1)).unwrap();
        let mut editor = DetailsEditor::from_task(&task);
        let order = [
            DetailsField::Title,
            DetailsField::Notes,
            DetailsField::Due,
            DetailsField::Deadline,
            DetailsField::Project,
            DetailsField::Section,
            DetailsField::Person,
            DetailsField::Priority,
        ];
        let mut seen = vec![editor.focus];
        for _ in 0..order.len() {
            editor.focus = editor.next_field();
            seen.push(editor.focus);
        }
        assert_eq!(seen[..order.len()], order);
        assert_eq!(seen.last(), Some(&DetailsField::Title), "Tab wraps");
        for expected in order.iter().rev() {
            editor.focus = editor.prev_field();
            assert_eq!(editor.focus, *expected);
        }
    }

    #[test]
    fn tab_skips_person_when_the_task_cannot_be_delegated() {
        let mut task = Task::new("draft", ts(1)).unwrap();
        task.state = State::Done;
        let mut editor = DetailsEditor::from_task(&task);
        editor.focus = DetailsField::Section;
        assert_eq!(editor.next_field(), DetailsField::Priority);
        editor.focus = DetailsField::Priority;
        assert_eq!(editor.prev_field(), DetailsField::Section);
    }

    #[test]
    fn rows_without_text_hand_the_text_keys_an_inert_state() {
        let task = Task::new("draft", ts(1)).unwrap();
        let mut editor = DetailsEditor::from_task(&task);
        editor.focus_field(DetailsField::Project);
        assert!(!editor.focus.is_text());
        editor.active_state_mut().replace_committed(None, "stray");
        editor.focus_field(DetailsField::Priority);
        assert_eq!(editor.active_state().text, "", "the inert state resets");
        assert_eq!(editor.title_state().text, "draft");
    }

    #[test]
    fn priority_steps_stop_at_either_end() {
        let task = Task::new("draft", ts(1)).unwrap();
        let mut editor = DetailsEditor::from_task(&task);
        editor.set_priority(Priority::P2);
        editor.step_priority(-1);
        assert_eq!(editor.priority, Priority::P1);
        editor.step_priority(-1);
        assert_eq!(editor.priority, Priority::P1);
        for expected in [Priority::P2, Priority::P3, Priority::P4, Priority::P4] {
            editor.step_priority(1);
            assert_eq!(editor.priority, expected);
        }
    }

    #[test]
    fn the_calendar_cursor_walks_days_and_weeks_and_turns_the_month() {
        let today = date(2026, 12, 4);
        let mut task = Task::new("draft", ts(1)).unwrap();
        task.due_on = Some(date(2026, 12, 30));
        let mut editor = DetailsEditor::from_task(&task);
        editor.open_calendar(DetailsField::Due, false);
        assert_eq!(editor.calendar_cursor(today), date(2026, 12, 30));

        editor.move_calendar_cursor(today, 0, 1);
        editor.move_calendar_cursor(today, 0, 7);
        assert_eq!(editor.calendar_cursor(today), date(2027, 1, 7));
        assert_eq!(editor.calendar_month(today), date(2027, 1, 1));

        editor.move_calendar_cursor(today, -1, 0);
        assert_eq!(editor.calendar_cursor(today), date(2026, 12, 7));
        assert_eq!(editor.calendar_month(today), date(2026, 12, 1));

        editor.choose_calendar_cursor(today);
        assert!(!editor.calendar_is_open());
        assert_eq!(editor.due_state().text, numeric_date(date(2026, 12, 7)));
    }

    #[test]
    fn the_calendar_cursor_starts_on_today_for_an_empty_field() {
        let today = date(2026, 12, 4);
        let task = Task::new("draft", ts(1)).unwrap();
        let mut editor = DetailsEditor::from_task(&task);
        editor.open_calendar(DetailsField::Deadline, false);
        assert_eq!(editor.calendar_cursor(today), today);
        editor.move_calendar_cursor(today, 0, -7);
        assert_eq!(editor.calendar_month(today), date(2026, 11, 1));
    }

    #[test]
    fn date_dropdown_toggles_switches_and_closes_on_choice() {
        let task = Task::new("draft", ts(1)).unwrap();
        let mut editor = DetailsEditor::from_task(&task);
        editor.open_calendar(DetailsField::Due, true);
        assert_eq!(editor.calendar, Some(DetailsField::Due));
        editor.open_calendar(DetailsField::Due, true);
        assert_eq!(editor.calendar, None);
        editor.open_calendar(DetailsField::Due, false);
        editor.open_calendar(DetailsField::Deadline, true);
        assert_eq!(editor.calendar, Some(DetailsField::Deadline));
        editor.choose_date(date(2026, 12, 18));
        assert!(editor.calendar.is_none());
        assert_eq!(editor.draft().deadline, numeric_date(date(2026, 12, 18)));
    }

    #[test]
    fn calendar_choice_updates_only_the_focused_date() {
        let task = Task::new("draft", ts(1)).unwrap();
        let mut editor = DetailsEditor::from_task(&task);
        editor.focus_field(DetailsField::Deadline);
        editor.choose_date(date(2027, 1, 3));
        assert_eq!(editor.draft().deadline, numeric_date(date(2027, 1, 3)));
        assert_eq!(editor.draft().due, "");
    }

    #[test]
    fn clicking_a_picker_again_closes_it_and_another_picker_replaces_it() {
        let task = Task::new("draft", ts(1)).unwrap();
        let mut editor = DetailsEditor::from_task(&task);
        editor.open_project_picker();
        editor.picker_char('a');
        editor.open_project_picker();
        assert!(editor.picker().is_none());
        editor.open_project_picker();
        editor.open_picker(Picker::person());
        assert!(matches!(editor.picker(), Some(Picker::Person { .. })));
        editor.open_picker(Picker::person());
        assert!(editor.picker().is_none());
    }

    #[test]
    fn closing_the_picker_leaves_the_draft_untouched() {
        let task = Task::new("draft", ts(1)).unwrap();
        let mut editor = DetailsEditor::from_task(&task);
        editor.title.replace_committed(None, "edited");
        editor.open_picker(Picker::project());
        editor.picker_char('a');

        editor.close_picker();

        assert!(editor.picker().is_none());
        assert_eq!(editor.title.text, "edited");
        assert!(editor.project.is_none());
    }
}

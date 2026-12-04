//! The task-list window: a virtualized list, a search line, and keystrokes.
//!
//! There is no business logic here. Keys are translated into [`ViewKey`]s and
//! handed to [`TaskListViewModel`](crate::view_model::TaskListViewModel); the
//! model decides what happens and dispatches through the controller.

use crate::i18n::{localized_error, t, tf, tn};
use crate::ui::markdown::{TextLook, styled_inline};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, AnyElement, App, ClickEvent, Context, ElementId, Entity,
    EntityInputHandler, FocusHandle, FontWeight, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Render, ScrollHandle,
    ScrollStrategy, Styled, UTF16Selection, UniformListScrollHandle, Window, WindowControlArea,
    div, prelude::*, px, relative, uniform_list,
};
use tally_core::{
    Command, DomainError, LocalDate, PersonId, Priority, ProjectId, TaskId, TaskSink,
    default_chase_date,
};
use tally_platform::{native_key_is_repeat, reduce_motion};

use crate::app::{AppMode, Redo, TallyApp, Undo};
use crate::drag::{DraggedTask, DropTarget, drop_command, inbox_drop_notice};
use crate::ui::day::day_screen;
use crate::ui::details::{DetailsAction, DetailsEditor, DetailsField, details_modal};
use crate::ui::drag_preview::draggable_task;
use crate::ui::management::management_modal;
use crate::ui::sidebar::sidebar;
use crate::ui::text_field::{self, TextField, TextFieldHost, TextFieldState};
use crate::ui::theme::{
    GUTTER, ROW_HEIGHT, SIDEBAR_WIDTH, TITLE_STRIP, Theme, label, long_date, meta, screen_title,
};
use crate::ui::triage::triage_screen;
use crate::ui::{calendar_screen, focus_screen, overview_screen, waiting_screen};
use crate::view_model::{
    DayAction, DayKey, DelegatePickerKey, FocusKey, HeadingRow, ManagementAction,
    ManagementCreated, ManagementKey, ManagementViewModel, OverviewKey, SidebarKind, TaskListRow,
    TaskListViewModel, TriageAction, TriageInput, TriageKey, ViewAction, ViewFilter, ViewKey,
    calendar_key_for, day_key_for, focus_key_for, overview_key_for, route_triage_key,
    waiting_key_for,
};

/// The project whose view is showing, named in the header.
#[derive(Debug)]
struct ProjectHeader {
    id: ProjectId,
    name: String,
}

/// Banner and picker elements layered under the list header.
struct ListOverlays<'a> {
    notice: Option<&'a str>,
    delegate_picker: Option<AnyElement>,
}

/// How long a completed row's ink strike and fade play before it leaves.
const COMPLETE_ANIMATION: Duration = Duration::from_millis(460);
/// The share of the animation the strike takes to cross the title.
const STRIKE_SHARE: f32 = 0.55;
/// Where in the animation the row starts to fade.
const FADE_FROM: f32 = 0.45;

/// The root view of the task-list window.
#[derive(Debug)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent UI focus and overlay states"
)]
pub(crate) struct TaskListView {
    app: Entity<TallyApp>,
    focus: FocusHandle,
    scroll_handle: UniformListScrollHandle,
    overview_scroll: ScrollHandle,
    focus_scroll: ScrollHandle,
    waiting_scroll: ScrollHandle,
    search_focused: bool,
    sidebar_width: f32,
    sidebar_resize: Option<(f32, f32)>,
    composer: TextFieldState,
    management_input: TextFieldState,
    management_focused: bool,
    search_input: TextFieldState,
    composer_focused: bool,
    text_field_active: bool,
    shortcuts_open: bool,
    project_menu: Option<ProjectMenu>,
    task_menu: Option<TaskMenu>,
    details: Option<DetailsEditor>,
    notice: Option<String>,
}

impl TaskListView {
    /// Builds the view and gives it keyboard focus.
    pub(crate) fn new(
        app: Entity<TallyApp>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        cx.observe(&app, |view, app, cx| {
            // Search exists only on the list. A screen change, including the
            // global Show Day action, must not leave the stale flag behind and
            // keep undo gated as if a text field still had focus.
            if app.read(cx).mode != AppMode::List {
                view.search_focused = false;
                view.composer_focused = false;
            }
            view.reveal_selection(cx);
            cx.notify();
        })
        .detach();
        cx.observe_window_activation(window, |view, window, cx| {
            if window.is_window_active() {
                view.app.update(cx, TallyApp::check_wakes);
            }
        })
        .detach();
        let view = Self {
            app,
            focus,
            scroll_handle: UniformListScrollHandle::default(),
            overview_scroll: ScrollHandle::default(),
            focus_scroll: ScrollHandle::default(),
            waiting_scroll: ScrollHandle::default(),
            search_focused: false,
            sidebar_width: load_sidebar_width(),
            sidebar_resize: None,
            composer: TextFieldState::default(),
            management_input: TextFieldState::default(),
            management_focused: false,
            search_input: TextFieldState::default(),
            composer_focused: false,
            text_field_active: false,
            shortcuts_open: false,
            project_menu: None,
            task_menu: None,
            details: None,
            notice: None,
        };
        view.reveal_selection(cx);
        view
    }

    #[cfg(test)]
    pub(crate) const fn details_open(&self) -> bool {
        self.details.is_some()
    }

    /// Whether a text editor in this window owns the keyboard.
    ///
    /// Undo/redo are document commands for Tally, not text editing; they must
    /// stay out of the search field, management name fields, and triage picker
    /// filters while those are active.
    fn editing_text(&self, cx: &App) -> bool {
        let app = self.app.read(cx);
        // The search field is only rendered by the list screen, so its focus
        // flag must not gate undo from Day or triage.
        (self.text_field_active
            && (self.details.is_some()
                || ((self.search_focused || self.composer_focused) && app.mode == AppMode::List)
                || self.management_focused))
            || app.app_text_editor_open()
    }

    /// Returns which undo/redo actions this window should expose right now.
    fn undo_availability(&self, app: &TallyApp, cx: &App) -> (bool, bool) {
        if self.editing_text(cx) {
            (false, false)
        } else {
            journal_actions(app)
        }
    }

    #[allow(
        clippy::needless_pass_by_ref_mut,
        reason = "GPUI mouse listeners require a mutable window"
    )]
    fn begin_sidebar_resize(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let width = self
            .sidebar_width
            .min(f32::from(window.viewport_size().width) * 0.55);
        self.sidebar_resize = Some((f32::from(event.position.x), width));
        cx.stop_propagation();
    }

    fn resize_sidebar(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some((start_x, start_width)) = self.sidebar_resize else {
            return;
        };
        if !event.dragging() {
            self.sidebar_resize = None;
            save_sidebar_width(self.sidebar_width);
            return;
        }
        self.sidebar_width = sidebar_width_for_drag(
            start_width,
            f32::from(event.position.x) - start_x,
            f32::from(window.viewport_size().width),
        );
        cx.notify();
    }

    fn finish_sidebar_resize(
        &mut self,
        _: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.sidebar_resize.take().is_some() {
            save_sidebar_width(self.sidebar_width);
            cx.notify();
        }
    }

    /// Dismisses undo/redo feedback before a different action or message.
    fn clear_app_notice(&self, cx: &mut Context<'_, Self>) {
        if self.app.read(cx).notice.is_some() {
            self.app.update(cx, |app, _| app.clear_notice());
            cx.notify();
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the key table is one readable routing decision"
    )]
    fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        // A plain key dismisses undo/redo feedback. Menu actions and Cmd-Z
        // stop dispatch before this handler runs, so their notice survives.
        self.clear_app_notice(cx);
        let keystroke = &event.keystroke;
        if (self.project_menu.is_some() || self.task_menu.is_some()) && keystroke.key == "escape" {
            cx.stop_propagation();
            self.project_menu = None;
            self.task_menu = None;
            cx.notify();
            return;
        }
        if self.shortcuts_open {
            if keystroke.key == "escape" || keystroke.key_char.as_deref() == Some("?") {
                cx.stop_propagation();
                self.shortcuts_open = false;
                cx.notify();
            }
            return;
        }
        if self.details.is_some() {
            self.on_details_key(event, cx);
            return;
        }
        if self.app.read(cx).management.is_open() {
            self.on_management_key(event, cx);
            return;
        }
        let mode = self.app.read(cx).mode;
        if self.composer_focused && mode == AppMode::List {
            self.on_composer_key(event, window, cx);
            return;
        }
        if self.search_focused
            && mode == AppMode::List
            && text_field::handle_edit_key(&mut self.search_input, event, cx, false)
        {
            cx.stop_propagation();
            self.sync_search_input(cx);
            return;
        }
        if keystroke.modifiers.platform {
            if mode == AppMode::List && keystroke.key.eq_ignore_ascii_case("k") {
                self.apply(ViewKey::CmdK, window, cx);
            }
            return;
        }
        if keystroke.key == "tab" {
            cx.stop_propagation();
            if !tab_should_toggle(event.is_held, native_key_is_repeat()) {
                return;
            }
            self.toggle_triage(window, cx);
            return;
        }
        if mode == AppMode::Triage {
            cx.stop_propagation();
            self.on_triage_key(event, cx);
            return;
        }
        if mode == AppMode::Day {
            cx.stop_propagation();
            self.on_day_key(event, cx);
            return;
        }
        if mode == AppMode::Calendar {
            cx.stop_propagation();
            self.on_calendar_key(event, cx);
            return;
        }
        if mode == AppMode::Focus {
            cx.stop_propagation();
            self.on_focus_key(event, cx);
            return;
        }
        if mode == AppMode::Overview {
            cx.stop_propagation();
            self.on_overview_key(event, cx);
            return;
        }
        if mode == AppMode::Waiting {
            cx.stop_propagation();
            self.on_waiting_key(event, cx);
            return;
        }
        if self.delegate_picker_open(cx) {
            cx.stop_propagation();
            self.on_delegate_picker_key(event, cx);
            return;
        }

        if keystroke.key_char.as_deref() == Some("?") && !self.search_focused {
            cx.stop_propagation();
            self.shortcuts_open = true;
            cx.notify();
            return;
        }
        if keystroke.key == "n" && !self.search_focused {
            cx.stop_propagation();
            self.focus_composer(window, cx);
            return;
        }
        let key = match keystroke.key.as_str() {
            "up" => Some(ViewKey::Up),
            "down" => Some(ViewKey::Down),
            "enter" => Some(ViewKey::Enter),
            "escape" => Some(ViewKey::Escape),
            "s" if !self.search_focused => Some(ViewKey::Snooze),
            "x" if !self.search_focused => Some(ViewKey::Drop),
            "d" if !self.search_focused => Some(ViewKey::Delegate),
            "space" if !self.search_focused => Some(ViewKey::Start),
            "j" if !self.search_focused => Some(ViewKey::Down),
            "k" if !self.search_focused => Some(ViewKey::Up),
            _ => None,
        };
        if let Some(key) = key {
            cx.stop_propagation();
            if !key.accepts_repeat() && (event.is_held || native_key_is_repeat()) {
                return;
            }
            self.apply(key, window, cx);
        }
    }

    /// Sends one key to the management panel, or edits its name input.
    fn on_management_key(&mut self, event: &KeyDownEvent, cx: &mut Context<'_, Self>) {
        if self.app.read(cx).management.icon_picker.is_some() {
            self.on_icon_picker_key(event, cx);
            return;
        }
        let keystroke = &event.keystroke;
        if text_field::handle_edit_key(&mut self.management_input, event, cx, false) {
            cx.stop_propagation();
            self.sync_management_input(cx);
            return;
        }
        if keystroke.modifiers.platform || keystroke.modifiers.control || keystroke.modifiers.alt {
            return;
        }
        match keystroke.key.as_str() {
            "enter" | "escape" => {
                cx.stop_propagation();
                if !(event.is_held || native_key_is_repeat()) {
                    self.apply_management(
                        if keystroke.key == "enter" {
                            ManagementKey::Enter
                        } else {
                            ManagementKey::Escape
                        },
                        cx,
                    );
                }
            }
            _ => {}
        }
    }

    fn sync_management_input(&self, cx: &mut Context<'_, Self>) {
        let text = self.management_input.text.clone();
        self.app.update(cx, |app, _| {
            app.management.input = text;
        });
        cx.notify();
    }

    /// Drives the icon picker: type, arrows, Enter, Escape.
    fn on_icon_picker_key(&mut self, event: &KeyDownEvent, cx: &mut Context<'_, Self>) {
        let keystroke = &event.keystroke;
        let (query, category, target, selected) = {
            let app = self.app.read(cx);
            let Some(picker) = app.management.icon_picker.as_ref() else {
                return;
            };
            (
                picker.query.clone(),
                picker.category.clone(),
                picker.target,
                picker.selected,
            )
        };
        let results =
            crate::ui::icons::search(&query, category.as_deref(), crate::ui::icons::PICKER_LIMIT);
        match keystroke.key.as_str() {
            "escape" => {
                self.edit_management(cx, ManagementViewModel::close_icon_picker);
            }
            "enter" => {
                if let Some(icon) = results.get(selected.min(results.len().saturating_sub(1))) {
                    let slug = format!("tabler:{}", icon.name);
                    self.edit_management(cx, |panel| panel.remember_icon(&slug));
                    self.edit_management(cx, ManagementViewModel::close_icon_picker);
                    self.manage_edit(
                        ManagementEdit::SetIcon {
                            target,
                            icon: Some(slug),
                        },
                        cx,
                    );
                }
            }
            "up" => {
                self.edit_management(cx, |panel| {
                    panel.icon_move(0, -1, 8, results.len());
                });
            }
            "down" => {
                self.edit_management(cx, |panel| {
                    panel.icon_move(0, 1, 8, results.len());
                });
            }
            "left" => {
                self.edit_management(cx, |panel| {
                    panel.icon_move(-1, 0, 8, results.len());
                });
            }
            "right" => {
                self.edit_management(cx, |panel| {
                    panel.icon_move(1, 0, 8, results.len());
                });
            }
            "backspace" => {
                self.edit_management(cx, ManagementViewModel::icon_query_backspace);
            }
            _ => {
                if let Some(text) = keystroke.key_char.as_deref()
                    && !keystroke.modifiers.platform
                    && !keystroke.modifiers.control
                {
                    for ch in text.chars().filter(|ch| !ch.is_control()) {
                        self.edit_management(cx, |panel| panel.icon_query_char(ch));
                    }
                }
            }
        }
    }

    /// Opens the project context menu at `at`.
    pub(crate) fn open_project_menu(
        &mut self,
        project: ProjectId,
        at: gpui::Point<gpui::Pixels>,
        cx: &mut Context<'_, Self>,
    ) {
        let app = self.app.read(cx);
        let (name, color) = app.controller.as_ref().map_or_else(
            || (String::new(), None),
            |controller| {
                controller
                    .projects()
                    .into_iter()
                    .find(|known| known.id == project)
                    .map_or_else(
                        || (String::new(), None),
                        |known| (known.name.clone(), known.color.clone()),
                    )
            },
        );
        self.project_menu = Some(ProjectMenu {
            project,
            name,
            color,
            at,
        });
        cx.notify();
    }

    /// Opens the task context menu at `at`.
    #[allow(
        clippy::redundant_clone,
        reason = "the title is borrowed from the controller and copied into the menu"
    )]
    pub(crate) fn open_task_menu(
        &mut self,
        task: TaskId,
        at: gpui::Point<gpui::Pixels>,
        cx: &mut Context<'_, Self>,
    ) {
        let title = self
            .app
            .read(cx)
            .controller
            .as_ref()
            .and_then(|controller| controller.get(task))
            .map_or_else(String::new, |found| found.title.clone());
        self.task_menu = Some(TaskMenu { task, title, at });
        self.project_menu = None;
        cx.notify();
    }

    /// Opens the details modal for `task`, focusing the shared field handle.
    ///
    /// A missing task is a no-op.
    pub(crate) fn open_details(
        &mut self,
        task: TaskId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.clear_app_notice(cx);
        let task = self
            .app
            .read(cx)
            .controller
            .as_ref()
            .and_then(|controller| controller.get(task));
        if let Some(task) = task {
            self.details = Some(DetailsEditor::from_task(&task));
            self.text_field_active = true;
        }
        self.task_menu = None;
        self.search_focused = false;
        self.composer_focused = false;
        window.focus(&self.focus);
        cx.notify();
    }

    /// Closes the details modal, returning the keyboard to the list.
    pub(crate) fn close_details(&mut self, cx: &mut Context<'_, Self>) {
        if self.details.take().is_some() {
            cx.notify();
        }
    }

    /// Builds the draft and dispatches it, closing the modal on success.
    ///
    /// A no-op save just closes; a validation or dispatch error stays on the
    /// modal as an inline message.
    pub(crate) fn save_details(&mut self, cx: &mut Context<'_, Self>) {
        // Refuse to save while the active field is still composing.
        let Some(editor) = self.details.as_ref() else {
            return;
        };
        if !editor.can_save() {
            return;
        }
        let unchanged = editor.is_unchanged();

        if unchanged {
            self.details = None;
            cx.notify();
            return;
        }

        let draft = editor.draft();
        let today = {
            let app = self.app.read(cx);
            app.controller
                .as_ref()
                .map_or(app.last_date, tally_core::Controller::today)
        };
        let command = match draft.command(today) {
            Ok(command) => command,
            Err(message) => {
                self.set_details_error(cx, message);
                return;
            }
        };

        let result = self.app.update(cx, |app, _| {
            app.controller
                .as_mut()
                .ok_or_else(|| t("Tally is quitting").to_owned())
                .and_then(|controller| {
                    controller
                        .dispatch(command)
                        .map_err(|error| localized_error(&error))
                })
        });
        match result {
            Ok(_) => {
                self.details = None;
                self.app.update(cx, |app, _| {
                    app.refresh_rows();
                    app.refresh_waiting();
                });
                self.notice = None;
                self.reveal_selection(cx);
                cx.notify();
            }
            Err(message) => self.set_details_error(cx, message),
        }
    }

    /// Shows `message` inline on the open editor and repaints.
    fn set_details_error(&mut self, cx: &mut Context<'_, Self>, message: String) {
        if let Some(editor) = self.details.as_mut() {
            editor.error = Some(message);
        }
        cx.notify();
    }

    /// Clears the open details editor's inline error, if one is showing.
    fn clear_details_error(&mut self) {
        if let Some(editor) = self.details.as_mut() {
            editor.error = None;
        }
    }

    /// Click handler for a rendered title/notes box: focuses that field raw.
    pub(crate) fn focus_details_field(&mut self, field: DetailsField, cx: &mut Context<'_, Self>) {
        self.text_field_active = true;
        self.clear_details_error();
        if let Some(editor) = self.details.as_mut() {
            editor.focus_field(field);
        }
        cx.notify();
    }

    pub(crate) fn open_details_calendar(
        &mut self,
        field: DetailsField,
        toggle: bool,
        cx: &mut Context<'_, Self>,
    ) {
        self.text_field_active = true;
        if let Some(editor) = self.details.as_mut() {
            editor.open_calendar(field, toggle);
            cx.notify();
        }
    }

    /// The details draft as it would save now, plus the focused field.
    #[cfg(test)]
    pub(crate) fn details_draft(&self) -> Option<(crate::details::DetailsDraft, DetailsField)> {
        self.details
            .as_ref()
            .map(|editor| (editor.draft(), editor.focus))
    }

    /// Whether the details modal has a picker open.
    #[cfg(test)]
    pub(crate) fn details_picker_open(&self) -> bool {
        self.details
            .as_ref()
            .is_some_and(|editor| editor.picker().is_some())
    }

    /// Closes the details picker or calendar after a click elsewhere in the
    /// modal. Triggers and popovers stop that click, so they still toggle.
    pub(crate) fn dismiss_details_popovers(&mut self, cx: &mut Context<'_, Self>) {
        let Some(editor) = self.details.as_mut() else {
            return;
        };
        let had_picker = editor.picker().is_some();
        editor.close_picker();
        if editor.close_calendar() || had_picker {
            cx.notify();
        }
    }

    pub(crate) fn shift_details_calendar(&mut self, delta: i32, cx: &mut Context<'_, Self>) {
        if let Some(editor) = self.details.as_mut() {
            editor.shift_calendar(delta);
            cx.notify();
        }
    }

    pub(crate) fn choose_details_date(&mut self, date: LocalDate, cx: &mut Context<'_, Self>) {
        if let Some(editor) = self.details.as_mut() {
            editor.choose_date(date);
            cx.notify();
        }
    }

    /// Opens the details project picker.
    pub(crate) fn open_details_project_picker(&mut self, cx: &mut Context<'_, Self>) {
        self.clear_details_error();
        if let Some(editor) = self.details.as_mut() {
            editor.open_project_picker();
        }
        cx.notify();
    }

    /// Opens the details section picker, refusing without a project.
    pub(crate) fn open_details_section_picker(&mut self, cx: &mut Context<'_, Self>) {
        self.clear_details_error();
        if let Some(editor) = self.details.as_mut()
            && let Err(message) = editor.open_section_picker()
        {
            editor.error = Some(message.to_owned());
        }
        cx.notify();
    }

    /// Opens the details person picker, refusing with no people.
    pub(crate) fn open_details_person_picker(&mut self, cx: &mut Context<'_, Self>) {
        self.clear_details_error();
        let refused = {
            let app = self.app.read(cx);
            let Some(controller) = app.controller.as_ref() else {
                return;
            };
            self.details
                .as_mut()
                .and_then(|editor| editor.open_person_picker(controller).err())
        };
        if let Some(message) = refused
            && let Some(editor) = self.details.as_mut()
        {
            editor.error = Some(message.to_owned());
        }
        cx.notify();
    }

    /// Sets the details draft's priority from a chip click.
    pub(crate) fn set_details_priority(&mut self, priority: Priority, cx: &mut Context<'_, Self>) {
        self.clear_details_error();
        if let Some(editor) = self.details.as_mut() {
            editor.set_priority(priority);
        }
        cx.notify();
    }

    /// Chooses a picker row by index and confirms it.
    pub(crate) fn choose_details_picker(&mut self, index: usize, cx: &mut Context<'_, Self>) {
        if let Some(editor) = self.details.as_mut() {
            editor.set_picker_selected(index);
        }
        self.confirm_details_picker(cx);
    }

    /// Confirms the open details picker and runs the resulting action.
    fn confirm_details_picker(&mut self, cx: &mut Context<'_, Self>) {
        let action = {
            let app = self.app.read(cx);
            let Some(controller) = app.controller.as_ref() else {
                return;
            };
            let Some(editor) = self.details.as_mut() else {
                return;
            };
            editor.confirm_picker(controller)
        };
        match action {
            Some(DetailsAction::Changed) => cx.notify(),
            Some(DetailsAction::Delegated(person)) => self.delegate_details(person, cx),
            None => {}
        }
    }

    /// Moves the open details picker's highlight by `delta`.
    fn move_details_picker(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        {
            let app = self.app.read(cx);
            let Some(controller) = app.controller.as_ref() else {
                return;
            };
            let Some(editor) = self.details.as_mut() else {
                return;
            };
            editor.move_picker(controller, delta);
        }
        cx.notify();
    }

    /// Removes the last grapheme from the open details picker's filter.
    fn details_picker_backspace(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(editor) = self.details.as_mut() {
            editor.picker_backspace();
        }
        cx.notify();
    }

    /// Appends a printable character to the open details picker's filter.
    fn details_picker_char(&mut self, ch: char, cx: &mut Context<'_, Self>) {
        if let Some(editor) = self.details.as_mut() {
            editor.picker_char(ch);
        }
        cx.notify();
    }

    /// Delegates the details task to `person`, saving the draft first.
    ///
    /// The draft's `EditTask` (when changed) runs before `Delegate`; a refused
    /// edit keeps the modal open with the error and never delegates.
    fn delegate_details(&mut self, person: PersonId, cx: &mut Context<'_, Self>) {
        let commands = {
            let app = self.app.read(cx);
            let Some(controller) = app.controller.as_ref() else {
                return;
            };
            let Some(editor) = self.details.as_ref() else {
                return;
            };
            editor.person_commands(person, controller.today(), editor.task())
        };
        let commands = match commands {
            Ok(commands) => commands,
            Err(message) => {
                self.set_details_error(cx, message);
                return;
            }
        };

        let result = self.app.update(cx, |app, _| {
            let Some(controller) = app.controller.as_mut() else {
                return Err(t("Tally is quitting").to_owned());
            };
            for command in commands {
                controller
                    .dispatch(command)
                    .map_err(|error| localized_error(&error))?;
            }
            Ok(())
        });
        match result {
            Ok(()) => {
                self.details = None;
                self.app.update(cx, |app, _| {
                    app.refresh_rows();
                    app.refresh_waiting();
                });
                self.notice = None;
                self.reveal_selection(cx);
                cx.notify();
            }
            Err(message) => self.set_details_error(cx, message),
        }
    }

    /// Routes one key to the open details modal.
    #[allow(
        clippy::too_many_lines,
        reason = "the details key table is one readable routing decision"
    )]
    fn on_details_key(&mut self, event: &KeyDownEvent, cx: &mut Context<'_, Self>) {
        let keystroke = &event.keystroke;
        let extend = keystroke.modifiers.shift;

        if self
            .details
            .as_ref()
            .is_some_and(|editor| editor.picker().is_some())
        {
            // While a picker is open it owns the keyboard. Printable filter
            // characters are not handled here: they arrive through the IME
            // path (`replace_text_in_range`), which feeds the picker instead
            // of the text field, so handling `key_char` too would double them.
            cx.stop_propagation();
            match keystroke.key.as_str() {
                "escape" => {
                    if let Some(editor) = self.details.as_mut() {
                        editor.close_picker();
                    }
                    cx.notify();
                }
                "up" => self.move_details_picker(-1, cx),
                "down" => self.move_details_picker(1, cx),
                "enter" if !(event.is_held || native_key_is_repeat()) => {
                    self.confirm_details_picker(cx);
                }
                "backspace" => self.details_picker_backspace(cx),
                _ => {}
            }
            return;
        }

        if self.on_details_navigation_key(event, cx) {
            cx.stop_propagation();
            return;
        }

        let handled = self.text_field_active
            && self.details.as_mut().is_some_and(|editor| {
                if !editor.focus.is_text() {
                    return false;
                }
                let old_text = editor.active_state().text.clone();
                let multiline = editor.focus == DetailsField::Notes;
                let handled =
                    text_field::handle_edit_key(editor.active_state_mut(), event, cx, multiline);
                if editor.active_state().text != old_text {
                    editor.reset_calendar_month();
                }
                if handled && multiline {
                    editor.scroll_notes_to_caret();
                }
                handled
            });
        if handled {
            cx.stop_propagation();
            self.clear_details_error();
            cx.notify();
            return;
        }
        if keystroke.modifiers.platform {
            if keystroke.key == "enter" {
                cx.stop_propagation();
                if !event.is_held {
                    self.save_details(cx);
                }
            }
            return;
        }

        match keystroke.key.as_str() {
            "escape" => {
                cx.stop_propagation();
                if self
                    .details
                    .as_mut()
                    .is_some_and(DetailsEditor::close_calendar)
                {
                    cx.notify();
                } else {
                    self.close_details(cx);
                }
            }
            "tab" => {
                cx.stop_propagation();
                if !tab_should_toggle(event.is_held, native_key_is_repeat()) {
                    return;
                }
                if let Some(editor) = self.details.as_mut() {
                    editor.close_calendar();
                    editor.focus = if extend {
                        editor.prev_field()
                    } else {
                        editor.next_field()
                    };
                }
                cx.notify();
            }
            "enter" => {
                cx.stop_propagation();
                if event.is_held || native_key_is_repeat() {
                    return;
                }
                self.edit_details(cx, |editor| {
                    editor.close_calendar();
                    editor.enter();
                });
            }
            "backspace" => {
                cx.stop_propagation();
                if let Some(editor) = self.details.as_mut()
                    && editor.active_state().marked.is_none()
                {
                    editor.active_state_mut().backspace();
                    editor.error = None;
                    cx.notify();
                }
            }
            "delete" => {
                cx.stop_propagation();
                self.edit_details(cx, |editor| editor.active_state_mut().delete_forward());
            }
            "left" => {
                cx.stop_propagation();
                self.edit_details(cx, |editor| editor.active_state_mut().move_left(extend));
            }
            "right" => {
                cx.stop_propagation();
                self.edit_details(cx, |editor| editor.active_state_mut().move_right(extend));
            }
            "home" => {
                cx.stop_propagation();
                self.edit_details(cx, |editor| {
                    editor.active_state_mut().selection = 0..0;
                });
            }
            "end" => {
                cx.stop_propagation();
                self.edit_details(cx, |editor| editor.active_state_mut().move_to_end());
            }
            "up" | "down" => {
                cx.stop_propagation();
                let delta = if keystroke.key == "up" { -1.0 } else { 1.0 };
                let is_notes = self
                    .details
                    .as_ref()
                    .is_some_and(|editor| editor.focus == DetailsField::Notes);
                if is_notes {
                    self.edit_details(cx, |editor| {
                        editor.move_notes_vertical(delta);
                        editor.scroll_notes_to_caret();
                    });
                }
            }
            _ => {}
        }
    }

    /// Applies an edit to the open editor, clearing its inline error.
    /// Handles the keys that move around the details modal without editing
    /// text: the open calendar's day cursor, and the non-text fields
    /// (Project, Section, Person, Priority). Returns whether it took the key.
    fn on_details_navigation_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(editor) = self.details.as_ref() else {
            return false;
        };
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if modifiers.platform || modifiers.alt || modifiers.control || modifiers.shift {
            return false;
        }
        let repeat = event.is_held || native_key_is_repeat();
        let key = keystroke.key.as_str();
        let focus = editor.focus;
        let today = self
            .app
            .read(cx)
            .controller
            .as_ref()
            .map(tally_core::Controller::today);

        if matches!(focus, DetailsField::Due | DetailsField::Deadline) {
            let Some(today) = today else {
                return false;
            };
            if !editor.calendar_is_open() {
                if key == "down" {
                    self.open_details_calendar(focus, false, cx);
                    return true;
                }
                return false;
            }
            let step = match key {
                "left" => (0, -1),
                "right" => (0, 1),
                "up" => (0, -7),
                "down" => (0, 7),
                "pageup" => (-1, 0),
                "pagedown" => (1, 0),
                "enter" => {
                    if !repeat {
                        self.edit_details(cx, |editor| editor.choose_calendar_cursor(today));
                    }
                    return true;
                }
                _ => return false,
            };
            self.edit_details(cx, |editor| {
                editor.move_calendar_cursor(today, step.0, step.1);
            });
            return true;
        }

        match (focus, key) {
            (
                DetailsField::Project | DetailsField::Section | DetailsField::Person,
                "enter" | "space",
            ) => {
                if !repeat {
                    match focus {
                        DetailsField::Project => self.open_details_project_picker(cx),
                        DetailsField::Section => self.open_details_section_picker(cx),
                        _ => self.open_details_person_picker(cx),
                    }
                }
                true
            }
            (DetailsField::Priority, "left" | "up") => {
                self.edit_details(cx, |editor| editor.step_priority(-1));
                true
            }
            (DetailsField::Priority, "right" | "down") => {
                self.edit_details(cx, |editor| editor.step_priority(1));
                true
            }
            (DetailsField::Priority, "1" | "2" | "3" | "4") => {
                let priority = match key {
                    "1" => Priority::P1,
                    "2" => Priority::P2,
                    "3" => Priority::P3,
                    _ => Priority::P4,
                };
                self.set_details_priority(priority, cx);
                true
            }
            // Text keys do nothing on a row; Tab, Escape and ⌘↵ fall through.
            (focus, key) if !focus.is_text() => !matches!(key, "tab" | "escape"),
            _ => false,
        }
    }

    fn edit_details(&mut self, cx: &mut Context<'_, Self>, edit: impl FnOnce(&mut DetailsEditor)) {
        if let Some(editor) = self.details.as_mut() {
            edit(editor);
            editor.error = None;
            cx.notify();
        }
    }

    /// Files a dragged task into the drop target and refreshes every screen.
    ///
    /// A refusal (such as an archived project) is shown in the notice; a drop
    /// where the task already lives does nothing.
    pub(crate) fn drop_task(
        &mut self,
        dragged: &DraggedTask,
        target: DropTarget,
        cx: &mut Context<'_, Self>,
    ) {
        self.clear_app_notice(cx);
        self.notice = None;
        self.app.update(cx, |app, _| {
            let previous = app.controller.as_ref().and_then(|controller| {
                let project = controller.get(dragged.id)?.project_id?;
                controller
                    .projects()
                    .into_iter()
                    .find(|candidate| candidate.id == project)
                    .map(|found| found.name.clone())
            });
            let result = app
                .controller
                .as_mut()
                .ok_or_else(|| t("Tally is quitting").to_owned())
                .and_then(|controller| apply_drop(controller, dragged.id, target));
            match result {
                Ok(true) => {
                    app.refresh_all_screens();
                    if target == DropTarget::Inbox {
                        app.notice = previous.as_deref().map(inbox_drop_notice);
                    }
                }
                Ok(false) => {}
                Err(message) => app.notice = Some(message),
            }
        });
        cx.notify();
    }

    /// Dispatches one task command from the context menu and refreshes.
    fn act_on_task(&self, task: TaskId, command: Command, cx: &mut Context<'_, Self>) {
        let _ = task;
        let done = self.app.update(cx, |app, _| {
            app.controller
                .as_mut()
                .is_some_and(|controller| controller.dispatch(command).is_ok())
        });
        if done {
            self.app.update(cx, |app, _| app.refresh_rows());
        }
        cx.notify();
    }

    /// Completes `task` with the ink-strike animation, committing at its end.
    ///
    /// The row keeps its place while the strike plays and the cursor moves on
    /// at once. With Reduce Motion on, the task completes immediately.
    pub(crate) fn complete_task(&self, task: TaskId, cx: &mut Context<'_, Self>) {
        if reduce_motion() {
            self.act_on_task(task, Command::Complete(task), cx);
            return;
        }
        let started = self
            .app
            .update(cx, |app, _| app.view_model.begin_complete(task));
        if !started {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COMPLETE_ANIMATION).await;
            let _ = this.update(cx, |this, cx| {
                let notice = this.app.update(cx, |app, _| app.finish_completion(task));
                if notice.is_some() {
                    this.notice = notice;
                }
                this.reveal_selection(cx);
                cx.notify();
            });
        })
        .detach();
        self.reveal_selection(cx);
        cx.notify();
    }

    /// Opens or closes the keyboard reference.
    pub(crate) fn toggle_shortcuts(&mut self, cx: &mut Context<'_, Self>) {
        self.shortcuts_open = !self.shortcuts_open;
        cx.notify();
    }

    /// Appends the reference over a screen when it is open.
    fn with_shortcuts(
        &self,
        root: gpui::Stateful<gpui::Div>,
        theme: Theme,
        cx: &Context<'_, Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let mut root = root;
        if self.shortcuts_open {
            let entity = cx.entity();
            root = root.child(crate::ui::shortcuts::sheet(theme, move |cx| {
                entity.update(cx, |this, cx| {
                    this.shortcuts_open = false;
                    cx.notify();
                });
            }));
        }
        if let Some(menu) = &self.project_menu {
            root = root.child(project_menu(theme, menu, cx.entity()));
        }
        if let Some(menu) = &self.task_menu {
            root = root.child(task_menu(theme, menu, cx.entity()));
        }
        root
    }

    /// Borrows the composer's state for the shared field element.
    pub(crate) const fn management_state(&self) -> &TextFieldState {
        &self.management_input
    }
    pub(crate) const fn search_state(&self) -> &TextFieldState {
        &self.search_input
    }

    pub(crate) const fn composer_state(&self) -> &TextFieldState {
        &self.composer
    }

    /// Borrows the details title's state for the shared field element.
    pub(crate) fn details_title_state(&self) -> &TextFieldState {
        self.details
            .as_ref()
            .map_or(&self.composer, DetailsEditor::title_state)
    }

    /// Borrows the details notes' state for the shared field element.
    pub(crate) fn details_notes_state(&self) -> &TextFieldState {
        self.details
            .as_ref()
            .map_or(&self.composer, DetailsEditor::notes_state)
    }

    /// Borrows the details due date's state for the shared field element.
    pub(crate) fn details_due_state(&self) -> &TextFieldState {
        self.details
            .as_ref()
            .map_or(&self.composer, DetailsEditor::due_state)
    }

    /// Borrows the details deadline's state for the shared field element.
    pub(crate) fn details_deadline_state(&self) -> &TextFieldState {
        self.details
            .as_ref()
            .map_or(&self.composer, DetailsEditor::deadline_state)
    }

    /// Focuses the inline composer and keeps the list's focus handle.
    pub(crate) fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.composer_focused = true;
        self.text_field_active = true;
        window.focus(&self.focus);
        cx.notify();
    }

    /// Files the composer's text through the capture grammar and stays ready.
    pub(crate) fn submit_composer(&mut self, cx: &mut Context<'_, Self>) {
        if self.composer.is_idle() {
            return;
        }
        let text = self.composer.text.clone();
        let result = self.app.update(cx, |app, cx| {
            // The composer files into the project on screen; the global
            // capture overlay keeps sending work to the inbox.
            let project = match app.view_model.view_filter {
                ViewFilter::Project(project) => Some(project),
                _ => None,
            };
            app.capture(&text, project, cx)
        });
        self.composer.clear();
        self.notice = result.err();
        self.reveal_selection(cx);
        cx.notify();
    }

    /// Handles editing keys while the composer owns the keyboard.
    fn on_composer_key(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let keystroke = &event.keystroke;
        if text_field::handle_edit_key(&mut self.composer, event, cx, false) {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if keystroke.modifiers.platform || keystroke.modifiers.alt || keystroke.modifiers.control {
            return;
        }
        let extend = keystroke.modifiers.shift;
        match keystroke.key.as_str() {
            "escape" => {
                cx.stop_propagation();
                self.composer.clear();
                self.composer_focused = false;
                cx.notify();
            }
            "enter" => {
                cx.stop_propagation();
                if !event.is_held && !native_key_is_repeat() {
                    self.submit_composer(cx);
                }
            }
            "backspace" => {
                cx.stop_propagation();
                if self.composer.marked.is_none() {
                    self.composer.backspace();
                    cx.notify();
                }
            }
            "left" => {
                cx.stop_propagation();
                self.composer.move_left(extend);
                cx.notify();
            }
            "right" => {
                cx.stop_propagation();
                self.composer.move_right(extend);
                cx.notify();
            }
            "home" => {
                cx.stop_propagation();
                self.composer.selection = 0..0;
                cx.notify();
            }
            "end" => {
                cx.stop_propagation();
                self.composer.move_to_end();
                cx.notify();
            }
            _ => {}
        }
    }

    fn apply_management(&mut self, key: ManagementKey, cx: &mut Context<'_, Self>) {
        self.clear_app_notice(cx);
        let action = self.app.update(cx, |app, _| {
            let controller = app.controller.as_mut()?;
            app.management.handle_key(key, controller)
        });
        if let Some(action) = action {
            self.finish_management(action, cx);
        }
        self.notice = self.app.read(cx).management.error().map(str::to_owned);
        cx.notify();
    }

    /// Applies the side effects of a successful create or archive.
    fn finish_management(&mut self, action: ManagementAction, cx: &mut Context<'_, Self>) {
        self.app.update(cx, |app, _| {
            let Some(controller) = app.controller.as_ref() else {
                return;
            };
            match action {
                ManagementAction::Created(ManagementCreated::Project(id)) => {
                    app.view_model.refresh(controller, controller.now());
                    app.view_model
                        .handle_sidebar(SidebarKind::Project(id), controller);
                }
                ManagementAction::Archived(id) => {
                    if !app.view_model.clear_filter_if_project(id, controller) {
                        app.view_model.refresh(controller, controller.now());
                    }
                }
                ManagementAction::Created(_)
                | ManagementAction::Closed
                | ManagementAction::Cancelled
                | ManagementAction::Changed => {
                    app.view_model.refresh(controller, controller.now());
                }
            }
            if app.mode == AppMode::Day {
                app.day.refresh(controller);
            }
        });
        self.notice = None;
        self.reveal_selection(cx);
        cx.notify();
    }

    /// Sends one key to the triage model, or edits an open picker's filter.
    fn on_triage_key(&mut self, event: &KeyDownEvent, cx: &mut Context<'_, Self>) {
        let keystroke = &event.keystroke;
        let picker_open = self.app.read(cx).triage.picker.is_some();
        match route_triage_key(&keystroke.key, keystroke.key_char.as_deref(), picker_open) {
            TriageInput::Command(key) => {
                if event.is_held || native_key_is_repeat() {
                    return;
                }
                self.apply_triage(key, cx);
            }
            TriageInput::Backspace => self.edit_picker(None, cx),
            TriageInput::Text(text) => self.edit_picker(Some(text), cx),
            TriageInput::Idle => {}
        }
    }

    /// Edits the open picker's filter with typed text or a backspace.
    fn edit_picker(&mut self, text: Option<&str>, cx: &mut Context<'_, Self>) {
        let changed = self.app.update(cx, |app, _| {
            let triage = &mut app.triage;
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
        });
        if changed {
            self.notice = self.app.read(cx).triage.error().map(str::to_owned);
            cx.notify();
        }
    }

    fn apply_triage(&mut self, key: TriageKey, cx: &mut Context<'_, Self>) {
        self.clear_app_notice(cx);
        let before = self.app.read(cx).triage.current;
        let action = self.app.update(cx, |app, _| {
            let controller = app.controller.as_mut()?;
            app.triage.handle(key, controller)
        });
        match action {
            Some(TriageAction::Exit) => {
                self.app.update(cx, |app, _| app.leave_triage());
                self.search_focused = false;
                self.notice = None;
                self.reveal_selection(cx);
            }
            Some(TriageAction::Snooze(id)) => {
                self.snooze(id, cx);
                return;
            }
            Some(TriageAction::Changed) | None => {
                // Delegation advances the queue. Rebuild the Waiting cache only
                // then; filter typing also reports `Changed` and must not scan
                // every task on each keystroke.
                if self.app.read(cx).triage.current != before {
                    self.app.update(cx, |app, _| app.refresh_waiting());
                }
                self.notice = self.app.read(cx).triage.error().map(str::to_owned);
            }
        }
        cx.notify();
    }

    /// Switches screens. Triage always starts from a fresh inbox queue.
    fn toggle_triage(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.clear_app_notice(cx);
        let triage_active = self.app.update(cx, |app, _| {
            app.toggle_triage();
            app.mode == AppMode::Triage
        });
        self.search_focused = false;
        self.notice = if triage_active {
            self.app.read(cx).triage.error().map(str::to_owned)
        } else {
            None
        };
        if triage_active {
            window.focus(&self.focus);
        } else {
            self.reveal_selection(cx);
        }
        cx.notify();
    }

    /// Sends one day key to the day view model and applies its answer.
    fn on_day_key(&mut self, event: &KeyDownEvent, cx: &mut Context<'_, Self>) {
        let held_focused = self.app.read(cx).day.held_focused;
        let Some(key) = day_key_for(held_focused, event.keystroke.key.as_str()) else {
            return;
        };
        if !key.accepts_repeat() && (event.is_held || native_key_is_repeat()) {
            return;
        }
        self.apply_day(key, cx);
    }

    /// Sends one calendar key to the app and repaints the cached grid.
    fn on_calendar_key(&mut self, event: &KeyDownEvent, cx: &mut Context<'_, Self>) {
        let Some(key) = calendar_key_for(
            event.keystroke.key.as_str(),
            event.keystroke.modifiers.control,
            event.keystroke.modifiers.alt,
        ) else {
            return;
        };
        if !key.accepts_repeat() && (event.is_held || native_key_is_repeat()) {
            return;
        }
        self.app.update(cx, |app, _| app.handle_calendar(key));
        self.search_focused = false;
        self.notice = None;
        self.reveal_selection(cx);
        cx.notify();
    }

    /// Sends one focus key, or typed picker text, to the app.
    fn on_focus_key(&mut self, event: &KeyDownEvent, cx: &mut Context<'_, Self>) {
        let keystroke = &event.keystroke;
        let picker_open = self.app.read(cx).focus.picker.is_some();
        if let Some(key) = focus_key_for(
            picker_open,
            keystroke.key.as_str(),
            keystroke.modifiers.control,
            keystroke.modifiers.alt,
        ) {
            if !key.accepts_repeat() && (event.is_held || native_key_is_repeat()) {
                return;
            }
            self.app.update(cx, |app, _| app.handle_focus(key));
            if matches!(key, FocusKey::PickerDown | FocusKey::PickerUp) {
                let app = self.app.read(cx);
                if let Some(picker) = app.focus.picker.as_ref()
                    && !app.focus.picker_rows.is_empty()
                {
                    self.focus_scroll.scroll_to_item(picker.selected);
                }
            } else if key == FocusKey::Backspace {
                self.focus_scroll.set_offset(gpui::point(px(0.0), px(0.0)));
            }
        } else if picker_open
            && !keystroke.modifiers.platform
            && !keystroke.modifiers.control
            && !keystroke.modifiers.alt
            && let Some(text) = keystroke.key_char.as_deref()
        {
            let mut typed = false;
            for ch in text.chars().filter(|ch| !ch.is_control()) {
                typed = true;
                self.app
                    .update(cx, |app, _| app.handle_focus(FocusKey::Char(ch)));
            }
            if typed {
                self.focus_scroll.set_offset(gpui::point(px(0.0), px(0.0)));
            }
        }
        self.search_focused = false;
        self.notice = None;
        cx.notify();
    }

    /// Sends one overview key to the app.
    fn on_overview_key(&mut self, event: &KeyDownEvent, cx: &mut Context<'_, Self>) {
        let Some(key) = overview_key_for(
            event.keystroke.key.as_str(),
            event.keystroke.modifiers.control,
            event.keystroke.modifiers.alt,
        ) else {
            return;
        };
        if !key.accepts_repeat() && (event.is_held || native_key_is_repeat()) {
            return;
        }
        self.app.update(cx, |app, _| app.handle_overview(key));
        if matches!(key, OverviewKey::Next | OverviewKey::Prev) {
            let app = self.app.read(cx);
            if !app.overview.rows.is_empty() {
                self.overview_scroll
                    .scroll_to_item(app.overview.selected_index().saturating_add(1));
            }
        }
        self.search_focused = false;
        self.notice = None;
        self.reveal_selection(cx);
        cx.notify();
    }

    /// Returns whether the list's delegate person picker is open.
    fn delegate_picker_open(&self, cx: &App) -> bool {
        self.app.read(cx).view_model.delegate_picker.is_some()
    }

    /// Sends one key to the open delegate picker, or edits its filter.
    fn on_delegate_picker_key(&mut self, event: &KeyDownEvent, cx: &mut Context<'_, Self>) {
        let keystroke = &event.keystroke;
        if keystroke.modifiers.control || keystroke.modifiers.alt || keystroke.modifiers.platform {
            return;
        }
        let key = match keystroke.key.as_str() {
            "escape" => Some(DelegatePickerKey::Cancel),
            "enter" => Some(DelegatePickerKey::Confirm),
            "up" => Some(DelegatePickerKey::Prev),
            "down" => Some(DelegatePickerKey::Next),
            "backspace" => Some(DelegatePickerKey::Backspace),
            _ => None,
        };
        if matches!(
            key,
            Some(DelegatePickerKey::Confirm | DelegatePickerKey::Cancel)
        ) && (event.is_held || native_key_is_repeat())
        {
            return;
        }
        let mut delegated = false;
        if let Some(key) = key {
            delegated = self.app.update(cx, |app, _| {
                let controller = app.controller.as_mut()?;
                Some(app.view_model.handle_delegate_picker(key, controller))
            }) == Some(true);
        } else if let Some(text) = keystroke.key_char.as_deref() {
            self.app.update(cx, |app, _| {
                let Some(controller) = app.controller.as_mut() else {
                    return;
                };
                for ch in text.chars().filter(|ch| !ch.is_control()) {
                    app.view_model
                        .handle_delegate_picker(DelegatePickerKey::Char(ch), controller);
                }
            });
        }
        if delegated {
            // The delegate path also changed the Waiting cache and its badge.
            self.app.update(cx, |app, _| app.refresh_waiting());
        }
        self.search_focused = false;
        self.notice = self.app.read(cx).view_model.error().map(str::to_owned);
        self.reveal_selection(cx);
        cx.notify();
    }

    /// Sends one Waiting key to the app and scrolls the cursor into view.
    fn on_waiting_key(&mut self, event: &KeyDownEvent, cx: &mut Context<'_, Self>) {
        let Some(key) = waiting_key_for(
            event.keystroke.key.as_str(),
            event.keystroke.modifiers.control,
            event.keystroke.modifiers.alt,
        ) else {
            return;
        };
        if !key.accepts_repeat() && (event.is_held || native_key_is_repeat()) {
            return;
        }
        self.app.update(cx, |app, _| app.handle_waiting(key));
        self.search_focused = false;
        // The Waiting screen paints its own refusal through the app banner;
        // keeping it out of this view's notice stops it leaking to the list.
        self.notice = None;
        let selected = self.app.read(cx).waiting.selected_display_index();
        if let Some(index) = selected {
            self.waiting_scroll.scroll_to_item(index);
        }
        cx.notify();
    }

    /// Renders a screen inside the standard sidebar shell.
    fn render_named_screen(
        &self,
        theme: Theme,
        cx: &Context<'_, Self>,
        can_undo: bool,
        can_redo: bool,
        id: &'static str,
        content: AnyElement,
    ) -> gpui::Stateful<gpui::Div> {
        let app = self.app.read(cx);
        let entity = cx.entity();
        let view_filter = app.view_model.view_filter;
        let mut main = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .pt(px(TITLE_STRIP));
        if let Some(message) = named_screen_notice(app) {
            main = main.child(notice_banner(theme, message));
        }
        main = main.child(div().flex().flex_1().min_h_0().min_w_0().child(content));
        let root = div()
            .id(id)
            .track_focus(&self.focus)
            .on_mouse_move(cx.listener(Self::resize_sidebar))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::finish_sidebar_resize))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_sidebar_resize))
            .on_key_down(cx.listener(Self::on_key_down))
            .flex()
            .flex_row()
            .size_full()
            .bg(theme.background)
            .font_family(crate::ui::theme::SANS)
            .text_color(theme.text)
            .child(sidebar(
                theme,
                &app.view_model.sidebar,
                view_filter,
                app.mode,
                self.sidebar_width,
                cx.has_active_drag(),
                &entity,
            ))
            .child(sidebar_resize_handle(theme, &entity))
            .child(dim_drag_surface(main, cx.has_active_drag()))
            .child(drag_strip());
        undo_actions(root, can_undo, can_redo, cx)
    }

    /// Renders the calendar, focus, or overview screen when one is active.
    fn render_mode_screen(
        &self,
        theme: Theme,
        cx: &Context<'_, Self>,
        can_undo: bool,
        can_redo: bool,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let app = self.app.read(cx);
        let (id, content) = match app.mode {
            AppMode::Calendar => (
                "tally-calendar-root",
                calendar_screen(theme, &app.calendar).into_any_element(),
            ),
            AppMode::Focus => (
                "tally-focus-root",
                focus_screen(theme, &app.focus, &self.focus_scroll).into_any_element(),
            ),
            AppMode::Overview => (
                "tally-overview-root",
                overview_screen(theme, &app.overview, &self.overview_scroll).into_any_element(),
            ),
            AppMode::Waiting => {
                let today = app
                    .controller
                    .as_ref()
                    .map_or(app.last_date, tally_core::Controller::today);
                (
                    "tally-waiting-root",
                    waiting_screen(theme, &app.waiting, today, &self.waiting_scroll)
                        .into_any_element(),
                )
            }
            AppMode::List | AppMode::Day | AppMode::Triage => return None,
        };
        Some(self.render_named_screen(theme, cx, can_undo, can_redo, id, content))
    }

    /// Renders the one-task-at-a-time triage root.
    fn render_triage(
        &self,
        app: &TallyApp,
        theme: Theme,
        cx: &Context<'_, Self>,
        can_undo: bool,
        can_redo: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let notice = app.notice.clone().or_else(|| self.notice.clone());
        let content = app.controller.as_ref().map_or_else(
            || {
                div()
                    .text_sm()
                    .child(t("Tally is quitting"))
                    .into_any_element()
            },
            |controller| {
                triage_screen(theme, &app.triage, controller, notice.as_deref()).into_any_element()
            },
        );
        let root = div()
            .id("tally-triage-root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .pt(px(TITLE_STRIP))
            .bg(theme.background)
            .font_family(crate::ui::theme::SANS)
            .text_color(theme.text)
            .child(content)
            .child(drag_strip());
        undo_actions(root, can_undo, can_redo, cx)
    }

    /// Handles the Undo action from the menu or `⌘Z`.
    fn undo_action(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<'_, Self>) {
        if self.editing_text(cx) {
            return;
        }
        let repeat = native_key_is_repeat();
        self.app.update(cx, |app, _| app.undo_shortcut(repeat));
        self.notice = None;
        cx.notify();
    }

    /// Handles the Redo action from the menu or `⇧⌘Z`.
    fn redo_action(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<'_, Self>) {
        if self.editing_text(cx) {
            return;
        }
        let repeat = native_key_is_repeat();
        self.app.update(cx, |app, _| app.redo_shortcut(repeat));
        self.notice = None;
        cx.notify();
    }

    fn apply_day(&mut self, key: DayKey, cx: &mut Context<'_, Self>) {
        self.clear_app_notice(cx);
        let action = self.app.update(cx, |app, _| {
            let controller = app.controller.as_mut()?;
            app.day.handle(key, controller)
        });
        match action {
            Some(DayAction::Leave) => {
                self.app.update(cx, |app, _| app.show_list());
                self.search_focused = false;
                self.notice = None;
                self.reveal_selection(cx);
            }
            Some(DayAction::Changed) | None => {
                self.notice = self.app.read(cx).day.notice.clone();
            }
        }
        cx.notify();
    }

    /// Opens the day plan from a sidebar click.
    pub(crate) fn open_day(&mut self, cx: &mut Context<'_, Self>) {
        self.clear_app_notice(cx);
        self.app.update(cx, |app, _| app.show_day());
        self.search_focused = false;
        self.notice = self.app.read(cx).day.notice.clone();
        cx.notify();
    }

    /// Sends one interpreted key to the view model and applies its answer.
    fn apply(&mut self, key: ViewKey, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.clear_app_notice(cx);
        let search_focused = self.search_focused;
        if key == ViewKey::Enter && !search_focused && !reduce_motion() {
            if let Some(task) = self.app.read(cx).view_model.selected {
                self.complete_task(task, cx);
            }
            return;
        }
        let action = self.app.update(cx, |app, _| {
            let controller = app.controller.as_mut()?;
            app.view_model
                .handle_key_in_mode(key, search_focused, controller)
        });
        match action {
            Some(ViewAction::Complete(_) | ViewAction::Drop(_) | ViewAction::Filter(_)) => {
                self.refresh(cx);
                return;
            }
            Some(ViewAction::Start(_)) => {
                // The view model already rebuilt the rows after starting; the
                // only view state left is the notice and the cursor.
                self.notice = self.app.read(cx).view_model.error().map(str::to_owned);
                self.reveal_selection(cx);
                cx.notify();
                return;
            }
            Some(ViewAction::FocusSearch) => {
                self.search_focused = true;
                self.text_field_active = true;
            }
            Some(ViewAction::ClearSearch) => {
                self.search_focused = false;
                self.refresh(cx);
                return;
            }
            Some(ViewAction::Snooze(id)) => {
                self.snooze(id, cx);
                return;
            }
            Some(ViewAction::FocusList) => {
                self.search_focused = false;
                window.focus(&self.focus);
            }
            None => {}
        }
        self.notice = self.app.read(cx).view_model.error().map(str::to_owned);
        self.reveal_selection(cx);
        cx.notify();
    }

    /// Snoozes `id` until tomorrow at 09:00, then rebuilds both screens.
    fn snooze(&mut self, id: TaskId, cx: &mut Context<'_, Self>) {
        self.clear_app_notice(cx);
        match self.app.update(cx, |app, _| {
            app.controller
                .as_mut()
                .map(|controller| controller.dispatch(Command::SnoozeTomorrow(id)))
        }) {
            Some(Ok(_)) => {
                self.app.update(cx, |app, _| {
                    app.refresh_rows();
                    app.refresh_triage();
                });
                self.notice = None;
                self.reveal_selection(cx);
                cx.notify();
            }
            Some(Err(DomainError::SnoozeWaiting)) => {
                // R18: the exact wording tells the person why the chase date
                // wins over snoozing, without the generic command prefix.
                self.notice = Some(localized_error(&DomainError::SnoozeWaiting));
                cx.notify();
            }
            Some(Err(error)) => {
                self.notice = Some(tf(
                    "could not snooze the task: {}",
                    &[&localized_error(&error)],
                ));
                cx.notify();
            }
            None => {}
        }
    }

    fn sync_search_input(&mut self, cx: &mut Context<'_, Self>) {
        let text = self.search_input.text.clone();
        self.app.update(cx, |app, _| app.view_model.query = text);
        self.refresh(cx);
    }

    fn refresh(&mut self, cx: &mut Context<'_, Self>) {
        self.app.update(cx, |app, _| {
            app.refresh_rows();
        });
        self.notice = None;
        self.reveal_selection(cx);
        cx.notify();
    }

    /// Selects a row after a click, dismissing stale undo feedback first.
    pub(crate) fn select(&mut self, id: TaskId, cx: &mut Context<'_, Self>) {
        self.clear_app_notice(cx);
        if self.app.update(cx, |app, _| {
            let view_model = &mut app.view_model;
            if !view_model.rows.contains(&id) {
                return false;
            }
            view_model.selected = Some(id);
            true
        }) {
            self.search_focused = false;
            self.reveal_selection(cx);
        }
    }

    /// Applies a sidebar click by changing the project filter and reloading.
    pub(crate) fn select_sidebar(&mut self, kind: SidebarKind, cx: &mut Context<'_, Self>) {
        self.clear_app_notice(cx);
        let (action, switched) = self.app.update(cx, |app, _| {
            let switched = app.mode != AppMode::List;
            if switched {
                app.show_list();
            }
            let action = match app.controller.as_ref() {
                Some(controller) => app.view_model.handle_sidebar(kind, controller),
                None => None,
            };
            (action, switched)
        });
        if switched || matches!(action, Some(ViewAction::Filter(_))) {
            self.search_focused = false;
            self.notice = None;
            self.reveal_selection(cx);
            cx.notify();
        }
    }

    /// Opens the management panel on the project tab.
    pub(crate) fn open_projects(&mut self, cx: &mut Context<'_, Self>) {
        self.clear_app_notice(cx);
        self.app.update(cx, |app, _| app.management.open_projects());
        self.notice = None;
        cx.notify();
    }

    /// Returns the icon picker's current target, if one is open.
    pub(crate) fn icon_target(&self, cx: &Context<'_, Self>) -> Option<tally_core::IconTarget> {
        self.app
            .read(cx)
            .management
            .icon_picker
            .as_ref()
            .map(|picker| picker.target)
    }

    /// Applies one change to the management panel's own state.
    #[allow(
        clippy::needless_pass_by_ref_mut,
        reason = "the context is forwarded to Entity::update, which needs the mutable app"
    )]
    pub(crate) fn edit_management(
        &mut self,
        cx: &mut Context<'_, Self>,
        edit: impl FnOnce(&mut crate::view_model::ManagementViewModel),
    ) {
        self.app.update(cx, |app, _| edit(&mut app.management));
        cx.notify();
    }

    /// Opens the management panel on the folder tab.
    pub(crate) fn open_folders(&mut self, cx: &mut Context<'_, Self>) {
        self.clear_app_notice(cx);
        self.app.update(cx, |app, _| app.management.open_folders());
        self.notice = None;
        cx.notify();
    }

    /// Dispatches a management mutation and rebuilds the cached screens.
    pub(crate) fn manage_edit(&mut self, edit: ManagementEdit, cx: &mut Context<'_, Self>) {
        let result = self.app.update(cx, |app, _| {
            let Some(controller) = app.controller.as_mut() else {
                return Err(t("Tally is quitting").to_owned());
            };
            let command = match edit {
                ManagementEdit::SetIcon { target, icon } => Command::SetIcon { target, icon },
                ManagementEdit::FileProject { project, folder } => {
                    Command::SetProjectFolder { project, folder }
                }
                ManagementEdit::SetProjectColor { project, color } => {
                    Command::SetProjectColor { id: project, color }
                }
                ManagementEdit::MoveFolder { id, position } => Command::MoveFolder { id, position },
                ManagementEdit::DeleteFolder(id) => Command::DeleteFolder(id),
            };
            match controller.dispatch(command) {
                Ok(_) => {
                    app.refresh_rows();
                    app.management.error = None;
                    Ok(())
                }
                Err(error) => {
                    let message = localized_error(&error);
                    app.management.error = Some(message.clone());
                    Err(message)
                }
            }
        });
        if result.is_err() {
            self.notice = None;
        }
        cx.notify();
    }

    /// Opens the management panel on the people tab.
    pub(crate) fn open_people(&mut self, cx: &mut Context<'_, Self>) {
        self.clear_app_notice(cx);
        self.app.update(cx, |app, _| app.management.open_people());
        self.notice = None;
        cx.notify();
    }

    /// Opens the section input for the project currently being viewed.
    pub(crate) fn open_section(
        &mut self,
        project: tally_core::ProjectId,
        cx: &mut Context<'_, Self>,
    ) {
        self.clear_app_notice(cx);
        self.app
            .update(cx, |app, _| app.management.open_section(project));
        self.notice = None;
        cx.notify();
    }

    /// Asks for confirmation before archiving `project`.
    pub(crate) fn request_archive(
        &mut self,
        project: tally_core::ProjectId,
        cx: &mut Context<'_, Self>,
    ) {
        self.clear_app_notice(cx);
        self.app
            .update(cx, |app, _| app.management.request_archive(project));
        self.notice = None;
        cx.notify();
    }

    /// Submits the management input; the keyboard `Enter` path.
    pub(crate) fn submit_management(&mut self, cx: &mut Context<'_, Self>) {
        self.apply_management(ManagementKey::Enter, cx);
    }

    /// Closes the panel or cancels a pending archive.
    pub(crate) fn cancel_management(&mut self, cx: &mut Context<'_, Self>) {
        self.apply_management(ManagementKey::Escape, cx);
    }

    /// Archives the project shown in the confirmation.
    pub(crate) fn confirm_management_archive(&mut self, cx: &mut Context<'_, Self>) {
        self.apply_management(ManagementKey::Enter, cx);
    }

    /// Moves the WIP cap by one step and reports a refusal in the notice.
    fn adjust_cap(&mut self, delta: i8, cx: &mut Context<'_, Self>) {
        self.clear_app_notice(cx);
        let changed = self.app.update(cx, |app, _| {
            let Some(controller) = app.controller.as_mut() else {
                return false;
            };
            app.view_model.adjust_wip_cap(delta, controller)
        });
        self.notice = self.app.read(cx).view_model.error().map(str::to_owned);
        if changed {
            self.reveal_selection(cx);
        }
        cx.notify();
    }

    fn reveal_selection(&self, cx: &App) {
        let view_model = &self.app.read(cx).view_model;
        if let Some(index) = view_model
            .selected
            .and_then(|id| view_model.rows.iter().position(|row| *row == id))
        {
            let visual = view_model.visual_index(index);
            self.scroll_handle
                .scroll_to_item(visual, ScrollStrategy::Center);
        }
    }
}

const SIDEBAR_MIN: f32 = 150.0;
const SIDEBAR_MAX: f32 = 440.0;

fn sidebar_width_for_drag(start_width: f32, delta: f32, window_width: f32) -> f32 {
    let max_width = (window_width * 0.55).clamp(SIDEBAR_MIN, SIDEBAR_MAX);
    (start_width + delta).clamp(SIDEBAR_MIN, max_width)
}

fn parse_sidebar_width(value: &str) -> f32 {
    value
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|width| width.is_finite())
        .map_or(SIDEBAR_WIDTH, |width| width.clamp(SIDEBAR_MIN, SIDEBAR_MAX))
}

fn sidebar_width_path() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(tally_platform::support_directory(std::path::Path::new(&home)).join("sidebar-width"))
}

fn load_sidebar_width() -> f32 {
    sidebar_width_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map_or(SIDEBAR_WIDTH, |value| parse_sidebar_width(&value))
}

fn save_sidebar_width(width: f32) {
    if let Some(path) = sidebar_width_path()
        && let Err(error) = std::fs::write(path, format!("{width:.1}"))
    {
        eprintln!("tally: could not save sidebar width: {error}");
    }
}

/// Dims the content while leaving sidebar drop targets interactive and visible.
fn dim_drag_surface(content: impl IntoElement, dragging: bool) -> impl IntoElement {
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(content)
        .when(dragging, |this| {
            this.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(gpui::rgba(0x00_00_00_77)),
            )
        })
}

fn sidebar_resize_handle(theme: Theme, entity: &Entity<TaskListView>) -> impl IntoElement {
    let entity = entity.clone();
    div()
        .id("sidebar-resize")
        .w(px(6.0))
        .h_full()
        .flex_shrink_0()
        .cursor_col_resize()
        .bg(theme.background)
        .hover(move |this| this.bg(theme.border))
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            entity.update(cx, |view, cx| view.begin_sidebar_resize(event, window, cx));
        })
}

/// Tab toggles one screen per physical press; held and native repeats are
/// ignored, like the other destructive commands.
const fn tab_should_toggle(is_held: bool, native_repeat: bool) -> bool {
    !is_held && !native_repeat
}

impl Render for TaskListView {
    #[allow(
        clippy::too_many_lines,
        reason = "one render entry keeps the screen routing and its caches in one place"
    )]
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let app = self.app.read(cx);
        self.management_focused = app.management.is_open() && app.management.icon_picker.is_none();
        if self.management_input.text != app.management.input {
            self.management_input.text.clone_from(&app.management.input);
            self.management_input.move_to_end();
        }
        if self.search_input.text != app.view_model.query {
            self.search_input.text.clone_from(&app.view_model.query);
            self.search_input.move_to_end();
        }
        // Mark callback entry, not presentation. Setup may still be running.
        {
            let mut trace = app.trace.borrow_mut();
            if trace.mark_render_entry() {
                trace.record();
            }
        }
        let theme = app.theme_mode.resolve(window.appearance());
        let (can_undo, can_redo) = self.undo_availability(app, cx);
        if app.mode == AppMode::Triage {
            let root = self.render_triage(app, theme, cx, can_undo, can_redo);
            return self.with_shortcuts(root, theme, cx);
        }
        if let Some(screen) = self.render_mode_screen(theme, cx, can_undo, can_redo) {
            return self.with_shortcuts(screen, theme, cx);
        }
        let view_filter = app.view_model.view_filter;
        let entity = cx.entity();
        if app.mode == AppMode::Day {
            let content = app.controller.as_ref().map_or_else(
                || {
                    div()
                        .text_sm()
                        .child(t("Tally is quitting"))
                        .into_any_element()
                },
                |_| day_screen(theme, &app.day, app.notice.as_deref()).into_any_element(),
            );
            let root = div()
                .id("tally-day-root")
                .track_focus(&self.focus)
                .on_mouse_move(cx.listener(Self::resize_sidebar))
                .on_mouse_up(MouseButton::Left, cx.listener(Self::finish_sidebar_resize))
                .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_sidebar_resize))
                .on_key_down(cx.listener(Self::on_key_down))
                .flex()
                .flex_row()
                .size_full()
                .bg(theme.background)
                .font_family(crate::ui::theme::SANS)
                .font_family(crate::ui::theme::SANS)
                .text_color(theme.text)
                .child(sidebar(
                    theme,
                    &app.view_model.sidebar,
                    view_filter,
                    app.mode,
                    self.sidebar_width,
                    cx.has_active_drag(),
                    &entity,
                ))
                .child(sidebar_resize_handle(theme, &entity))
                .child(dim_drag_surface(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .pt(px(TITLE_STRIP))
                        .child(content),
                    cx.has_active_drag(),
                ))
                .child(drag_strip());
            let root = undo_actions(root, can_undo, can_redo, cx);
            return self.with_shortcuts(root, theme, cx);
        }
        let project_header = project_header(app, view_filter);
        let management = management_element(app, theme, &entity);
        let details =
            self.details
                .as_ref()
                .zip(app.controller.as_ref())
                .map(|(editor, controller)| {
                    details_modal(
                        theme,
                        editor,
                        controller,
                        window.line_height(),
                        window.bounds().size.width,
                        &entity,
                    )
                    .into_any_element()
                });
        let delegate_picker = app
            .controller
            .as_ref()
            .and_then(|controller| delegate_picker_element(theme, &app.view_model, controller));
        let notice = app.notice.as_deref().or(self.notice.as_deref());
        let main = list_panel(ListPanel {
            theme,
            today: app.last_date,
            view_model: &app.view_model,
            search_focused: self.search_focused,
            composer_focused: self.composer_focused,
            project_header: project_header.as_ref(),
            overlays: ListOverlays {
                notice,
                delegate_picker,
            },
            scroll_handle: self.scroll_handle.clone(),
            entity: entity.clone(),
        });

        let mut root = div()
            .id("tally-root")
            .track_focus(&self.focus)
            .on_mouse_move(cx.listener(Self::resize_sidebar))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::finish_sidebar_resize))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_sidebar_resize))
            .on_key_down(cx.listener(Self::on_key_down))
            .flex()
            .flex_row()
            .size_full()
            .bg(theme.background)
            .font_family(crate::ui::theme::SANS)
            .text_color(theme.text)
            .child(sidebar(
                theme,
                &app.view_model.sidebar,
                view_filter,
                app.mode,
                self.sidebar_width,
                cx.has_active_drag(),
                &entity,
            ))
            .child(sidebar_resize_handle(theme, &entity))
            .child(dim_drag_surface(main, cx.has_active_drag()))
            .child(drag_strip());
        root = undo_actions(root, can_undo, can_redo, cx);
        if let Some(modal) = management {
            root = root.child(modal);
        }
        if let Some(modal) = details {
            root = root.child(modal);
        }
        self.with_shortcuts(root, theme, cx)
    }
}

/// Returns the app-wide banner a named screen paints above its content.
///
/// Calendar, Focus, and Overview share the undo/redo notice with the list, Day,
/// and triage screens; it is app state, not per-screen state. The Waiting screen
/// also paints its own refusal from the waiting model.
pub(crate) fn named_screen_notice(app: &TallyApp) -> Option<&str> {
    app.notice.as_deref().or_else(|| {
        if app.mode == AppMode::Waiting {
            app.waiting.error()
        } else {
            None
        }
    })
}

/// Adds Undo/Redo action listeners only while each command is available.
///
/// GPUI derives menu enablement from whether an action has a listener on the
/// active window's dispatch path, so conditionally attaching these is what
/// greys out "Undo"/"Redo" when the journal side is empty.
fn journal_actions(app: &TallyApp) -> (bool, bool) {
    (app.can_undo(), app.can_redo())
}

fn undo_actions(
    mut root: gpui::Stateful<gpui::Div>,
    can_undo: bool,
    can_redo: bool,
    cx: &Context<'_, TaskListView>,
) -> gpui::Stateful<gpui::Div> {
    if can_undo {
        root = root.on_action(cx.listener(TaskListView::undo_action));
    }
    if can_redo {
        root = root.on_action(cx.listener(TaskListView::redo_action));
    }
    root
}

/// Finds the project named by a project filter, for the header actions.
fn project_header(app: &TallyApp, filter: ViewFilter) -> Option<ProjectHeader> {
    let ViewFilter::Project(id) = filter else {
        return None;
    };
    app.controller
        .as_ref()
        .and_then(|controller| {
            controller
                .projects()
                .into_iter()
                .find(|project| project.id == id)
        })
        .map(|project| ProjectHeader {
            id: project.id,
            name: project.name.clone(),
        })
}

fn management_element(
    app: &TallyApp,
    theme: Theme,
    entity: &Entity<TaskListView>,
) -> Option<AnyElement> {
    if !app.management.is_open() {
        return None;
    }
    app.controller.as_ref().map(|controller| {
        management_modal(theme, &app.management, controller, entity).into_any_element()
    })
}

/// Builds the list's delegate person picker when it is open.
fn delegate_picker_element<S: TaskSink>(
    theme: Theme,
    view_model: &TaskListViewModel,
    controller: &tally_core::Controller<S>,
) -> Option<AnyElement> {
    let picker = view_model.delegate_picker.as_ref()?;
    let matches = view_model.delegate_matches(controller);
    let selected = picker.selected();
    let chase_on = crate::i18n::numeric_date(default_chase_date(controller.today()));
    let title = tf("Person: {} · chase {}", &[&picker.query(), &chase_on]);
    let window_start = selected
        .saturating_sub(4)
        .min(matches.len().saturating_sub(8));
    let mut rows: Vec<AnyElement> = matches
        .iter()
        .enumerate()
        .skip(window_start)
        .take(8)
        .map(|(index, person)| {
            div()
                .id(("delegate-picker-row", index))
                .px_4()
                .py_1()
                .text_sm()
                .when(index == selected, |this| this.bg(theme.selected))
                .child(person.name.clone())
                .into_any_element()
        })
        .collect();
    if rows.is_empty() {
        rows.push(
            div()
                .px_4()
                .py_2()
                .text_sm()
                .text_color(theme.muted)
                .child(t("No matches."))
                .into_any_element(),
        );
    }
    Some(
        div()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.panel)
            .py_2()
            .child(
                div()
                    .px_4()
                    .py_1()
                    .text_sm()
                    .text_color(theme.muted)
                    .child(title),
            )
            .children(rows)
            .into_any_element(),
    )
}

/// The inline "New task…" row: a real field with caret, selection, and IME.
fn composer_row(theme: Theme, entity: Entity<TaskListView>, focused: bool) -> impl IntoElement {
    let click_entity = entity.clone();
    div()
        .id("task-composer")
        .text_size(px(12.0))
        .flex()
        .items_center()
        .gap(px(10.0))
        .mb(px(6.0))
        .map(|this| inline_field(this, theme, focused))
        .on_click(move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            click_entity.update(cx, |this, cx| this.focus_composer(window, cx));
        })
        .child(div().text_size(px(13.0)).text_color(theme.muted).child("+"))
        .child(TextField {
            view: entity,
            placeholder: t("New task…").into(),
            theme,
            state: TaskListView::composer_state,
            active: focused,
        })
}

/// The header's visible create action; focuses the composer.
fn new_task_button(theme: Theme, entity: Entity<TaskListView>) -> impl IntoElement {
    div()
        .id("new-task")
        .px(px(9.0))
        .py(px(3.0))
        .rounded(px(999.0))
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface)
        .shadow(theme.raised_shadow())
        .text_size(px(11.5))
        .text_color(theme.text)
        .cursor_pointer()
        .hover(move |this| this.bg(theme.hover))
        .active(move |this| this.bg(theme.pressed))
        .on_click(move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            entity.update(cx, |this, cx| this.focus_composer(window, cx));
        })
        .child(t("+ New task"))
}

/// A transparent strip over the top of the window that drags it, like a title
/// bar without the bar.
fn drag_strip() -> impl IntoElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(TITLE_STRIP))
        .window_control_area(WindowControlArea::Drag)
}

/// Everything the list panel needs, bundled so the signature stays readable.
struct ListPanel<'a> {
    theme: Theme,
    today: LocalDate,
    view_model: &'a TaskListViewModel,
    search_focused: bool,
    composer_focused: bool,
    project_header: Option<&'a ProjectHeader>,
    overlays: ListOverlays<'a>,
    scroll_handle: UniformListScrollHandle,
    entity: Entity<TaskListView>,
}

fn list_panel(panel: ListPanel<'_>) -> gpui::Div {
    let ListPanel {
        theme,
        today,
        view_model,
        search_focused,
        composer_focused,
        project_header,
        overlays,
        scroll_handle,
        entity,
    } = panel;
    let ListOverlays {
        notice,
        delegate_picker,
    } = overlays;
    let rows = Rc::clone(&view_model.display_rows);
    let selected = view_model.selected;
    let completing: Rc<[TaskId]> = view_model.completing().into();
    let slots: Rc<Vec<Slot>> = {
        let mut slots = Vec::with_capacity(rows.len() + view_model.headings.len());
        let mut headings = view_model.headings.iter().peekable();
        for (index, _) in rows.iter().enumerate() {
            while let Some(heading) = headings.next_if(|heading| heading.at == index) {
                slots.push(Slot::Heading(heading.clone()));
            }
            slots.push(Slot::Task(index));
        }
        Rc::new(slots)
    };
    let count = slots.len();
    let query = view_model.query.clone();
    let composer_entity = entity.clone();
    let mut main = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .pt(px(TITLE_STRIP))
        .child(header(
            theme,
            today,
            view_model.view_filter,
            count,
            view_model.wip,
            project_header,
            entity.clone(),
        ))
        .child(search_bar(theme, &query, search_focused, entity.clone()));
    if let Some(picker) = delegate_picker {
        main = main.child(picker);
    }
    if let Some(message) = notice {
        main = main.child(notice_banner(theme, message));
    }
    if rows.is_empty() {
        main = main.child(empty_state(theme, !query.trim().is_empty()));
    } else {
        main = main.child(
            uniform_list("task-rows", count, move |range, _, _| {
                slots
                    .get(range)
                    .unwrap_or_default()
                    .iter()
                    .map(|slot| match slot {
                        Slot::Heading(heading) => {
                            heading_element(theme, heading, &entity).into_any_element()
                        }
                        Slot::Task(index) => rows.get(*index).map_or_else(
                            || div().into_any_element(),
                            |row| {
                                row_element(
                                    row,
                                    *index,
                                    RowLook {
                                        selected: selected == Some(row.id),
                                        completing: completing.contains(&row.id),
                                    },
                                    theme,
                                    entity.clone(),
                                )
                            },
                        ),
                    })
                    .collect::<Vec<_>>()
            })
            .track_scroll(scroll_handle)
            .flex_1(),
        );
    }
    main.child(composer_row(theme, composer_entity, composer_focused))
        .child(footer(theme))
}

/// One visual row of the list: a task or a section heading.
enum Slot {
    Heading(HeadingRow),
    Task(usize),
}

/// Applies a drop to `controller`: `Ok(true)` when a command ran, `Ok(false)` for a
/// no-op, `Err(message)` when the command was refused.
pub(crate) fn apply_drop<S: TaskSink>(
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

/// A section heading: icon, name, and a hairline baseline.
///
/// Clicking the heading opens the icon picker for that section.
fn heading_element(
    theme: Theme,
    heading: &HeadingRow,
    entity: &Entity<TaskListView>,
) -> impl IntoElement {
    let section = heading.section;
    let entity = entity.clone();
    div()
        .id(gpui::SharedString::from(format!(
            "section-heading-{section}"
        )))
        .flex()
        .items_center()
        .gap(px(10.0))
        .h(px(ROW_HEIGHT))
        .pl(px(14.0))
        .pr(px(GUTTER))
        .border_b_1()
        .border_color(theme.border)
        .cursor_pointer()
        .hover(move |this| this.bg(theme.hover))
        .active(move |this| this.bg(theme.pressed))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            entity.update(cx, |this, cx| {
                this.edit_management(cx, |panel| {
                    panel.open_icon_picker(tally_core::IconTarget::Section(section));
                });
            });
        })
        .child(heading.icon.as_deref().map_or_else(
            || div().w(px(14.0)).into_any_element(),
            |stored| crate::ui::icons::icon(stored, 14.0, theme.muted),
        ))
        .child(
            div()
                .text_size(px(10.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.muted)
                .child(heading.name.to_uppercase()),
        )
}

/// Renders one task row. Clicking its body selects it; its leading circle completes it.
///
/// Selection is a wash plus a two-point rule at the window edge, with real
/// padding between the rule and the check so the row breathes.
#[allow(
    clippy::too_many_lines,
    reason = "one row layout reads best as a single builder chain"
)]
fn row_element(
    row: &TaskListRow,
    index: usize,
    look: RowLook,
    theme: Theme,
    entity: Entity<TaskListView>,
) -> AnyElement {
    let RowLook {
        selected,
        completing,
    } = look;
    let id = row.id;
    let menu_entity = entity.clone();
    let complete_entity = entity.clone();
    let title_color = if selected {
        theme.selected_text
    } else {
        theme.text
    };
    let drop_entity = entity.clone();
    let base = div()
        .id(("task-row", index))
        .flex()
        .items_center()
        .gap(px(12.0))
        .size_full()
        .rounded(px(6.0))
        // With the inset below, content keeps its old place: 14pt from the
        // window edge on the left and on the gutter on the right.
        .pl(px(14.0 - ROW_INSET))
        .pr(px(GUTTER - ROW_INSET))
        .cursor_pointer()
        .when(selected, |this| this.bg(theme.selected))
        .when(!selected, |this| {
            this.hover(move |this| this.bg(theme.hover))
        })
        .on_click(
            move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
                entity.update(cx, |this, cx| {
                    this.select(id, cx);
                    if event.click_count() == 2 {
                        this.open_details(id, window, cx);
                        return;
                    }
                    window.focus(&this.focus);
                    cx.notify();
                });
            },
        );
    let title_spans = &row.title_spans;
    let element = draggable_task(base, id, title_spans, theme)
        .on_drop::<DraggedTask>(move |dragged, window: &mut Window, cx: &mut App| {
            // A click whose pointer moved past GPUI's drag threshold becomes a
            // drag, so a drop back on the source row stands in for the click.
            if dragged.id == id {
                drop_entity.update(cx, |this, cx| {
                    this.select(id, cx);
                    window.focus(&this.focus);
                    cx.notify();
                });
            }
        })
        .on_mouse_down(
            MouseButton::Right,
            move |event: &gpui::MouseDownEvent, _: &mut Window, cx: &mut App| {
                menu_entity.update(cx, |this, cx| {
                    this.open_task_menu(id, event.position, cx);
                });
            },
        )
        .child(
            div()
                .w(px(2.0))
                .h(px(26.0))
                .rounded_full()
                .when(selected, |this| this.bg(theme.accent)),
        )
        .child(
            div()
                .id(("task-complete", index))
                .size(px(24.0))
                .flex_shrink_0()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |this| this.bg(theme.hover))
                .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    cx.stop_propagation();
                    complete_entity.update(cx, |this, cx| this.complete_task(id, cx));
                })
                .child(if completing {
                    completed_check(theme)
                } else {
                    div()
                        .size(px(15.0))
                        .rounded_full()
                        .border_1()
                        .border_color(if selected { theme.accent } else { theme.faint })
                        .hover(move |this| this.bg(theme.accent).border_color(theme.accent))
                        .into_any_element()
                }),
        )
        .child(
            div()
                .size(px(6.0))
                .flex_shrink_0()
                .rounded_full()
                .bg(theme.priority(row.priority)),
        )
        .child(if completing {
            struck_title(row, id, theme, title_color)
        } else {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.0))
                .text_color(title_color)
                .child(styled_inline(
                    &row.title_spans,
                    TextLook::title(theme, title_color),
                ))
                .into_any_element()
        })
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(12.0))
                .text_color(if selected {
                    theme.selected_text
                } else {
                    theme.muted
                })
                .opacity(if selected { 0.7 } else { 1.0 })
                .child(row_meta(row)),
        );
    // Like the sidebar, the selection and hover washes are inset, rounded
    // pills; a one-point gap keeps neighbouring washes from touching.
    let inset = div()
        .w_full()
        .h(px(ROW_HEIGHT))
        .px(px(ROW_INSET))
        .py(px(1.0));
    if !completing {
        return inset.child(element).into_any_element();
    }
    // The row holds still while the strike crosses the title, then fades.
    // The list is uniform, so the row cannot collapse; it leaves when the
    // completion commits at the end of the animation.
    inset
        .child(element.with_animation(
            completion_animation_id("row", id),
            Animation::new(COMPLETE_ANIMATION),
            |element, delta| {
                let fade = ((delta - FADE_FROM) / (1.0 - FADE_FROM)).clamp(0.0, 1.0);
                element.opacity(fade.mul_add(-fade, 1.0))
            },
        ))
        .into_any_element()
}

/// How far task rows sit in from the list's edges, matching the sidebar.
const ROW_INSET: f32 = 8.0;

/// How one task row is drawn this frame.
#[derive(Debug, Clone, Copy)]
struct RowLook {
    /// The keyboard cursor is on this row.
    selected: bool,
    /// The row is playing its completion animation.
    completing: bool,
}

/// An animation id tied to the task, not the row index, so a row that moves
/// up when an earlier completion commits keeps its place in the animation.
fn completion_animation_id(part: &str, id: TaskId) -> ElementId {
    ElementId::Name(format!("complete-{part}-{id}").into())
}

/// The filled sage check a completing row shows in place of its circle.
fn completed_check(theme: Theme) -> AnyElement {
    div()
        .size(px(15.0))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme.accent)
        .text_size(px(10.0))
        .font_weight(FontWeight::BOLD)
        .text_color(theme.surface)
        .child("✓")
        .into_any_element()
}

/// The title of a completing row, with an ink rule drawn across its text.
///
/// The text sits in a box sized to its content so the rule stops where the
/// words do, and the rule grows from the left with an ease-out, like a pen
/// stroke that slows as it lands.
fn struck_title(
    row: &TaskListRow,
    id: TaskId,
    theme: Theme,
    title_color: gpui::Rgba,
) -> AnyElement {
    let strike = div()
        .absolute()
        .left_0()
        .top(relative(0.5))
        .h(px(1.5))
        .rounded_full()
        .bg(theme.text)
        .with_animation(
            completion_animation_id("strike", id),
            Animation::new(COMPLETE_ANIMATION),
            |strike, delta| {
                let progress = (delta / STRIKE_SHARE).clamp(0.0, 1.0);
                let eased = 1.0 - (1.0 - progress).powi(3);
                strike.w(relative(eased))
            },
        );
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .child(
            div()
                .relative()
                .min_w_0()
                .truncate()
                .text_size(px(13.0))
                .text_color(theme.muted)
                .child(styled_inline(
                    &row.title_spans,
                    TextLook::title(theme, title_color),
                ))
                .child(strike),
        )
        .into_any_element()
}

/// The row's metadata without its priority label: the dot already says P1–P4.
fn row_meta(row: &TaskListRow) -> String {
    match row.meta.strip_prefix(row.priority) {
        Some("") => String::new(),
        Some(rest) => rest.strip_prefix(" · ").unwrap_or(rest).to_owned(),
        None => row.meta.clone(),
    }
}

/// The header: a dated kicker over a serif title, with quiet controls right.
fn header(
    theme: Theme,
    today: LocalDate,
    filter: ViewFilter,
    count: usize,
    wip: (u32, u8),
    project: Option<&ProjectHeader>,
    entity: Entity<TaskListView>,
) -> impl IntoElement {
    let summary = match count {
        0 => t("No open tasks").to_owned(),
        count => tn(count as u64, "{} open task", "{} open tasks"),
    };
    let title = project.map_or_else(
        || screen_title(theme, filter_title(filter)).into_any_element(),
        |project| {
            let id = project.id;
            let archive_entity = entity.clone();
            let section_entity = entity.clone();
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(screen_title(theme, project.name.clone()))
                .child(header_action(
                    theme,
                    "project-add-section",
                    "tabler:plus",
                    move |cx| {
                        section_entity.update(cx, |this, cx| this.open_section(id, cx));
                    },
                ))
                .child(header_action(
                    theme,
                    "project-archive",
                    "tabler:archive",
                    move |cx| {
                        archive_entity.update(cx, |this, cx| this.request_archive(id, cx));
                    },
                ))
                .into_any_element()
        },
    );
    div()
        .flex()
        .items_end()
        .justify_between()
        .gap(px(24.0))
        .px(px(GUTTER))
        .pt(px(4.0))
        .pb(px(14.0))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap(px(4.0))
                .min_w_0()
                .child(label(theme, long_date(today)))
                .child(title),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(18.0))
                .flex_shrink_0()
                .child(meta(theme, summary))
                .child(new_task_button(theme, entity.clone()))
                .child(wip_meter(theme, wip, entity)),
        )
}

/// The filter's name, used as the list title when no project is open.
fn filter_title(filter: ViewFilter) -> &'static str {
    match filter {
        ViewFilter::All => t("All tasks"),
        ViewFilter::Inbox => t("Inbox"),
        ViewFilter::Today => t("Today"),
        ViewFilter::Waiting => t("Waiting"),
        ViewFilter::Project(_) => t("Project"),
    }
}

/// A quiet icon action in the header, vertically centred with the title.
fn header_action(
    theme: Theme,
    id: &'static str,
    icon_name: &'static str,
    action: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .w(px(24.0))
        .h(px(24.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface)
        .shadow(theme.raised_shadow())
        .cursor_pointer()
        .hover(move |this| this.bg(theme.hover))
        .active(move |this| this.bg(theme.pressed))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| action(cx))
        .child(crate::ui::icons::icon(icon_name, 15.0, theme.muted))
}

/// The header's `started / cap` meter with single-step adjustments.
fn wip_meter(
    theme: Theme,
    (started, cap): (u32, u8),
    entity: Entity<TaskListView>,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .pl(px(8.0))
        .pr(px(5.0))
        .py(px(2.0))
        .rounded(px(999.0))
        .border_1()
        .border_color(theme.border)
        .bg(theme.panel)
        .shadow(theme.raised_shadow())
        .child(label(theme, "WIP"))
        .child(step_button(theme, "−", -1, entity.clone()))
        .child(
            div()
                .text_size(px(11.5))
                .text_color(theme.muted)
                .child(format!("{started} / {cap}")),
        )
        .child(step_button(theme, "+", 1, entity))
}

fn step_button(
    theme: Theme,
    label: &'static str,
    delta: i8,
    entity: Entity<TaskListView>,
) -> impl IntoElement {
    div()
        .id(if delta < 0 {
            "wip-decrease"
        } else {
            "wip-increase"
        })
        .flex()
        .items_center()
        .justify_center()
        .w(px(20.0))
        .h(px(20.0))
        .rounded(px(4.0))
        .bg(theme.surface)
        .shadow(theme.raised_shadow())
        .text_size(px(12.0))
        .text_color(theme.muted)
        .cursor_pointer()
        .hover(move |this| this.bg(theme.hover).text_color(theme.text))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            entity.update(cx, |this, cx| this.adjust_cap(delta, cx));
        })
        .child(label)
}

/// A quiet search line: no band, just a hairline that warms while focused.
fn search_bar(
    theme: Theme,
    _query: &str,
    focused: bool,
    entity: Entity<TaskListView>,
) -> impl IntoElement {
    let focus_entity = entity.clone();
    div()
        .id("task-search-bar")
        .flex()
        .items_center()
        .gap(px(10.0))
        .mb(px(6.0))
        .map(|this| inline_field(this, theme, focused))
        .on_click(move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            focus_entity.update(cx, |this, cx| {
                this.search_focused = true;
                this.text_field_active = true;
                window.focus(&this.focus);
                cx.notify();
            });
        })
        .child(
            div()
                .text_size(px(10.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.muted)
                .child("⌘K"),
        )
        .child(div().flex_1().child(TextField {
            view: entity,
            placeholder: t("Search tasks…").into(),
            theme,
            state: TaskListView::search_state,
            active: focused,
        }))
        .when(focused, |this| {
            this.child(
                div()
                    .text_size(px(11.0))
                    .text_color(theme.muted)
                    .child(t("esc clears")),
            )
        })
}

/// The frame shared by the search bar and the new-task composer.
///
/// At rest it is bare text on the paper, with only a faint wash on hover. With
/// the caret it becomes a text box: a raised surface with a sage border. The
/// padding is the same in both states, and the negative margin keeps the text
/// on the gutter, so nothing moves when the box appears.
fn inline_field(
    field: gpui::Stateful<gpui::Div>,
    theme: Theme,
    focused: bool,
) -> gpui::Stateful<gpui::Div> {
    field
        .mx(px(GUTTER - INLINE_FIELD_INSET))
        .px(px(INLINE_FIELD_INSET))
        .py(px(7.0))
        .rounded(px(7.0))
        .border_1()
        .cursor_text()
        .when(focused, |this| {
            this.border_color(theme.accent)
                .bg(theme.surface)
                .shadow(theme.raised_shadow())
        })
        .when(!focused, |this| {
            this.border_color(gpui::transparent_black())
                .hover(move |this| this.bg(theme.hover))
        })
}

/// Horizontal padding inside the search and composer boxes, in points.
const INLINE_FIELD_INSET: f32 = 10.0;

fn notice_banner(theme: Theme, message: &str) -> impl IntoElement {
    div()
        .px(px(GUTTER))
        .py(px(9.0))
        .bg(theme.danger_background)
        .text_size(px(12.0))
        .text_color(theme.danger)
        .child(message.to_owned())
}

fn empty_state(theme: Theme, searching: bool) -> impl IntoElement {
    let (title, hint) = if searching {
        (
            t("Nothing matches"),
            t("Try a shorter search, or clear it with esc."),
        )
    } else {
        (
            t("Nothing open"),
            t("Press ⌥Space anywhere, or type a task below."),
        )
    };
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .p_8()
        .child(
            div()
                .font_family(crate::ui::theme::SERIF)
                .text_size(px(20.0))
                .text_color(theme.muted)
                .child(title),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme.faint)
                .child(hint),
        )
}

fn footer(theme: Theme) -> impl IntoElement {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(18.0))
        .px(px(GUTTER))
        .py(px(10.0))
        .border_t_1()
        .border_color(theme.border)
        .text_size(px(11.0))
        .text_color(theme.faint)
        .child(t("j / k or ↑ ↓ move"))
        .child(t("space start"))
        .child(t("↵ complete"))
        .child(t("s snooze"))
        .child(t("x drop"))
        .child(t("tab triage"))
        .child(t("⌘K search"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn sidebar_width_is_bounded_and_invalid_preferences_fall_back() {
        use super::{
            SIDEBAR_MAX, SIDEBAR_MIN, SIDEBAR_WIDTH, parse_sidebar_width, sidebar_width_for_drag,
        };
        assert_eq!(parse_sidebar_width(" 320.5 "), 320.5);
        assert_eq!(parse_sidebar_width("NaN"), SIDEBAR_WIDTH);
        assert_eq!(parse_sidebar_width("bad"), SIDEBAR_WIDTH);
        assert_eq!(parse_sidebar_width("999"), SIDEBAR_MAX);
        assert_eq!(sidebar_width_for_drag(208.0, -500.0, 1000.0), SIDEBAR_MIN);
        assert_eq!(sidebar_width_for_drag(208.0, 500.0, 1000.0), SIDEBAR_MAX);
        assert_eq!(sidebar_width_for_drag(208.0, 500.0, 500.0), 275.0);
    }

    use super::tab_should_toggle;

    #[test]
    fn tab_toggles_only_on_a_fresh_press() {
        assert!(tab_should_toggle(false, false));
        assert!(!tab_should_toggle(true, false));
        assert!(!tab_should_toggle(false, true));
    }
}

/// A mutation requested by the management panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ManagementEdit {
    /// Set or clear an icon.
    SetIcon {
        /// Entity receiving the icon.
        target: tally_core::IconTarget,
        /// Icon value, or [`None`] to clear.
        icon: Option<String>,
    },
    /// File a project into a folder, or unfile it.
    FileProject {
        /// Project being filed.
        project: tally_core::ProjectId,
        /// Destination folder, or [`None`].
        folder: Option<tally_core::FolderId>,
    },
    /// Set or clear a project's colour.
    SetProjectColor {
        /// Project being edited.
        project: tally_core::ProjectId,
        /// `#RRGGBB`, or [`None`] to clear.
        color: Option<String>,
    },
    /// Move a folder to a zero-based position.
    MoveFolder {
        /// Folder being moved.
        id: tally_core::FolderId,
        /// Destination index.
        position: u32,
    },
    /// Delete a folder; its projects become unfiled.
    DeleteFolder(tally_core::FolderId),
}

impl TextFieldHost for TaskListView {
    fn text_field_state(&self) -> &TextFieldState {
        self.details.as_ref().map_or(
            if self.management_focused {
                &self.management_input
            } else if self.search_focused {
                &self.search_input
            } else {
                &self.composer
            },
            DetailsEditor::active_state,
        )
    }

    fn text_field_state_mut(&mut self) -> &mut TextFieldState {
        if let Some(editor) = &mut self.details {
            editor.active_state_mut()
        } else if self.management_focused {
            &mut self.management_input
        } else if self.search_focused {
            &mut self.search_input
        } else {
            &mut self.composer
        }
    }

    fn field_focus(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn text_field_active(&self) -> bool {
        self.text_field_active
    }

    fn set_text_field_active(&mut self, active: bool) {
        self.text_field_active = active;
        if !active {
            self.search_focused = false;
            self.composer_focused = false;
        }
    }
}

impl EntityInputHandler for TaskListView {
    fn text_for_range(
        &mut self,
        range_utf16: std::ops::Range<usize>,
        adjusted_range: &mut Option<std::ops::Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<String> {
        let state = self.text_field_state();
        *adjusted_range = Some(range_utf16.clone());
        Some(text_field::text_in_range(state, range_utf16))
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<UTF16Selection> {
        Some(text_field::selected_range(self.text_field_state()))
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<std::ops::Range<usize>> {
        text_field::marked_range(self.text_field_state())
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) {
        self.text_field_state_mut().marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<std::ops::Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self
            .details
            .as_ref()
            .is_some_and(|editor| editor.picker().is_some())
        {
            // An open details picker takes typed text as its filter.
            for ch in new_text.chars().filter(|ch| !ch.is_control()) {
                self.details_picker_char(ch, cx);
            }
            return;
        }
        if self
            .details
            .as_ref()
            .is_some_and(|editor| !editor.focus.is_text())
        {
            // A focused row such as Priority takes its keys on key-down;
            // typed text has nowhere to go.
            return;
        }
        self.text_field_state_mut()
            .replace_committed(range_utf16, new_text);
        self.clear_details_error();
        if let Some(editor) = self.details.as_mut() {
            editor.reset_calendar_month();
        }
        if self.details.is_none() && self.management_focused {
            self.sync_management_input(cx);
        } else if self.details.is_none() && self.search_focused {
            self.sync_search_input(cx);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<std::ops::Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<std::ops::Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self
            .details
            .as_ref()
            .is_some_and(|editor| editor.picker().is_some())
        {
            // Composition is ignored while a details picker is open.
            cx.notify();
            return;
        }
        if self
            .details
            .as_ref()
            .is_some_and(|editor| !editor.focus.is_text())
        {
            // A focused row such as Priority takes its keys on key-down;
            // typed text has nowhere to go.
            return;
        }
        self.text_field_state_mut()
            .replace_marked(range_utf16, new_text, new_selected_range_utf16);
        self.clear_details_error();
        if let Some(editor) = self.details.as_mut() {
            editor.reset_calendar_month();
        }
        if self.details.is_none() && self.management_focused {
            self.sync_management_input(cx);
        } else if self.details.is_none() && self.search_focused {
            self.sync_search_input(cx);
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: std::ops::Range<usize>,
        _element_bounds: gpui::Bounds<gpui::Pixels>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<gpui::Bounds<gpui::Pixels>> {
        None
    }

    fn character_index_for_point(
        &mut self,
        _point: gpui::Point<gpui::Pixels>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<usize> {
        None
    }
}

/// A project's right-click menu and where it opened.
#[derive(Debug)]
pub(crate) struct ProjectMenu {
    project: ProjectId,
    name: String,
    color: Option<String>,
    at: gpui::Point<gpui::Pixels>,
}

/// The colours offered for a project.
const PROJECT_COLOURS: [&str; 7] = [
    "#6F8F72", "#B4552C", "#B4832F", "#42647F", "#7A5C7E", "#5F6B78", "#A9483A",
];

/// Renders the project menu over the window, with a click-away backdrop.
#[allow(
    clippy::needless_pass_by_value,
    reason = "the entity is cloned into several callbacks; taking it by value reads naturally"
)]
fn project_menu(theme: Theme, menu: &ProjectMenu, entity: Entity<TaskListView>) -> AnyElement {
    let project = menu.project;
    let name = menu.name.clone();
    let close = entity.clone();
    let panel = div()
        .absolute()
        .left(menu.at.x)
        .top(menu.at.y)
        .w(px(228.0))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .p(px(8.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface)
        .shadow(theme.floating_shadow())
        .id("project-menu-panel")
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            cx.stop_propagation();
        })
        .child(menu_item(
            theme,
            t("Rename…"),
            entity.clone(),
            move |this, cx| {
                this.project_menu = None;
                this.edit_management(cx, |panel| {
                    panel.open_project_rename(project, &name);
                });
            },
        ))
        .child(menu_item(
            theme,
            t("Change icon…"),
            entity.clone(),
            move |this, cx| {
                this.project_menu = None;
                this.edit_management(cx, |panel| {
                    panel.open_icon_picker(tally_core::IconTarget::Project(project));
                });
            },
        ))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(8.0))
                .py(px(5.0))
                .child(label(theme, t("Colour"))),
        )
        .child(colour_row(theme, menu, entity.clone()))
        .child(div().h(px(1.0)).my(px(4.0)).bg(theme.border))
        .child(menu_item(
            theme,
            t("Add section…"),
            entity.clone(),
            move |this, cx| {
                this.project_menu = None;
                this.open_section(project, cx);
            },
        ))
        .child(menu_item(
            theme,
            t("Archive…"),
            entity,
            move |this, cx| {
                this.project_menu = None;
                this.request_archive(project, cx);
            },
        ));
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .id("project-menu-backdrop")
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            close.update(cx, |this, cx| {
                this.project_menu = None;
                cx.notify();
            });
        })
        .child(panel)
        .into_any_element()
}

fn colour_row(theme: Theme, menu: &ProjectMenu, entity: Entity<TaskListView>) -> impl IntoElement {
    let project = menu.project;
    let current = menu.color.clone();
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .px(px(8.0))
        .py(px(4.0));
    for hex in PROJECT_COLOURS {
        let entity = entity.clone();
        let selected = current.as_deref() == Some(hex);
        row = row.child(
            div()
                .id(hex)
                .size(px(16.0))
                .rounded_full()
                .bg(crate::ui::theme::parse_hex(hex).unwrap_or(theme.accent))
                .border_1()
                .border_color(if selected { theme.text } else { theme.surface })
                .cursor_pointer()
                .hover(move |this| this.opacity(0.85))
                .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    entity.update(cx, |this, cx| {
                        this.project_menu = None;
                        this.manage_edit(
                            ManagementEdit::SetProjectColor {
                                project,
                                color: Some(hex.to_owned()),
                            },
                            cx,
                        );
                    });
                }),
        );
    }
    let clear = entity;
    row.child(
        div()
            .id("colour-none")
            .px(px(4.0))
            .py(px(1.0))
            .rounded(px(4.0))
            .text_size(px(9.5))
            .text_color(theme.faint)
            .cursor_pointer()
            .hover(move |this| this.bg(theme.hover))
            .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                clear.update(cx, |this, cx| {
                    this.project_menu = None;
                    this.manage_edit(
                        ManagementEdit::SetProjectColor {
                            project,
                            color: None,
                        },
                        cx,
                    );
                });
            })
            .child(t("none")),
    )
}

fn menu_item(
    theme: Theme,
    label: &'static str,
    entity: Entity<TaskListView>,
    action: impl Fn(&mut TaskListView, &mut Context<'_, TaskListView>) + 'static,
) -> impl IntoElement {
    div()
        .id(label)
        .px(px(8.0))
        .py(px(5.0))
        .rounded(px(4.0))
        .text_size(px(12.0))
        .cursor_pointer()
        .hover(move |this| this.bg(theme.hover))
        .active(move |this| this.bg(theme.pressed))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            entity.update(cx, |this, cx| action(this, cx));
        })
        .child(label)
}

/// A task's right-click menu and where it opened.
#[derive(Debug)]
pub(crate) struct TaskMenu {
    task: TaskId,
    title: String,
    at: gpui::Point<gpui::Pixels>,
}

/// Renders the task menu over the window.
#[allow(
    clippy::needless_pass_by_value,
    reason = "the entity is cloned into several callbacks"
)]
#[expect(
    clippy::too_many_lines,
    reason = "one builder keeps the menu's items and separators visibly in order"
)]
fn task_menu(theme: Theme, menu: &TaskMenu, entity: Entity<TaskListView>) -> AnyElement {
    let task = menu.task;
    let close = entity.clone();
    let open = entity.clone();
    let complete = entity.clone();
    let due = entity.clone();
    let snooze = entity.clone();
    let drop_it = entity.clone();
    let panel = div()
        .id("task-menu-panel")
        .absolute()
        .left(menu.at.x)
        .top(menu.at.y)
        .w(px(232.0))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .p(px(8.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface)
        .shadow(theme.floating_shadow())
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            cx.stop_propagation();
        })
        .child(
            div()
                .px(px(8.0))
                .py(px(3.0))
                .truncate()
                .text_size(px(10.0))
                .text_color(theme.faint)
                .child(styled_inline(
                    &crate::markdown::parse_title(&menu.title),
                    TextLook::title(theme, theme.faint),
                )),
        )
        .child(
            div()
                .id("Open details…")
                .px(px(8.0))
                .py(px(5.0))
                .rounded(px(4.0))
                .text_size(px(12.0))
                .cursor_pointer()
                .hover(move |this| this.bg(theme.hover))
                .active(move |this| this.bg(theme.pressed))
                .on_click(move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    open.update(cx, |this, cx| this.open_details(task, window, cx));
                })
                .child(t("Open details…")),
        )
        .child(div().h(px(1.0)).my(px(4.0)).bg(theme.border))
        .child(menu_item(
            theme,
            t("Complete"),
            complete,
            move |this, cx| {
                this.task_menu = None;
                this.complete_task(task, cx);
            },
        ))
        .child(menu_item(theme, t("Due today"), due, move |this, cx| {
            this.task_menu = None;
            this.act_on_task(task, Command::SetDueToday(task), cx);
        }))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(8.0))
                .py(px(4.0))
                .child(label(theme, t("Priority"))),
        )
        .child(priority_row(theme, task, entity))
        .child(div().h(px(1.0)).my(px(4.0)).bg(theme.border))
        .child(menu_item(
            theme,
            t("Snooze to tomorrow"),
            snooze,
            move |this, cx| {
                this.task_menu = None;
                this.act_on_task(task, Command::SnoozeTomorrow(task), cx);
            },
        ))
        .child(menu_item(theme, t("Drop"), drop_it, move |this, cx| {
            this.task_menu = None;
            this.act_on_task(task, Command::Drop(task), cx);
        }));
    div()
        .id("task-menu-backdrop")
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            close.update(cx, |this, cx| {
                this.task_menu = None;
                cx.notify();
            });
        })
        .child(panel)
        .into_any_element()
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "the entity is cloned for each priority cell"
)]
fn priority_row(theme: Theme, task: TaskId, entity: Entity<TaskListView>) -> impl IntoElement {
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .px(px(8.0))
        .py(px(2.0));
    for (label, priority) in [
        ("P1", tally_core::Priority::P1),
        ("P2", tally_core::Priority::P2),
        ("P3", tally_core::Priority::P3),
        ("P4", tally_core::Priority::P4),
    ] {
        let entity = entity.clone();
        row = row.child(
            div()
                .id(label)
                .px(px(6.0))
                .py(px(1.0))
                .rounded(px(4.0))
                .text_size(px(10.0))
                .text_color(theme.text)
                .border_1()
                .border_color(theme.border)
                .cursor_pointer()
                .hover(move |this| this.bg(theme.hover))
                .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    entity.update(cx, |this, cx| {
                        this.task_menu = None;
                        this.act_on_task(task, Command::SetPriority { id: task, priority }, cx);
                    });
                })
                .child(label),
        );
    }
    row
}

#[cfg(test)]
mod drop_tests {
    use super::*;
    use tally_core::test_support::{FixedClock, MemSink, controller_with, date};
    use tally_core::{Change, Controller, SectionId};

    /// A controller with projects A and B, a section A1 in A, and one task filed in A / A1.
    fn seeded() -> (Controller<MemSink>, TaskId, ProjectId, ProjectId, SectionId) {
        let mut controller = controller_with(Vec::new(), FixedClock::at(date(2026, 12, 1)));
        let mut project = |name: &str| {
            let Change::ProjectCreated(id) = controller
                .dispatch(Command::CreateProject { name: name.into() })
                .expect("project creates")
            else {
                unreachable!("CreateProject returns ProjectCreated");
            };
            id
        };
        let a = project("A");
        let b = project("B");
        let Change::SectionCreated(section) = controller
            .dispatch(Command::CreateSection {
                project: a,
                name: "A1".into(),
            })
            .expect("section creates")
        else {
            unreachable!("CreateSection returns SectionCreated");
        };
        let Change::Captured(task) = controller
            .dispatch(Command::Capture("Write report".into()))
            .expect("task captures")
        else {
            unreachable!("Capture returns Captured");
        };
        controller
            .dispatch(Command::AssignProject {
                id: task,
                project: Some(a),
            })
            .expect("assigns project");
        controller
            .dispatch(Command::AssignSection {
                id: task,
                section: Some(section),
            })
            .expect("assigns section");
        (controller, task, a, b, section)
    }

    #[test]
    fn drop_files_the_task_and_one_undo_restores_project_and_section() {
        let (mut controller, id, a, b, section) = seeded();
        assert_eq!(
            apply_drop(&mut controller, id, DropTarget::Project(b)),
            Ok(true)
        );
        let moved = controller.get(id).expect("task exists");
        assert_eq!(moved.project_id, Some(b));
        assert_eq!(moved.section_id, None);

        controller.undo().expect("one undo");
        let restored = controller.get(id).expect("task exists");
        assert_eq!(restored.project_id, Some(a));
        assert_eq!(restored.section_id, Some(section));
    }

    #[test]
    fn drop_on_an_archived_project_is_refused_and_changes_nothing() {
        let (mut controller, id, a, b, section) = seeded();
        controller
            .dispatch(Command::ArchiveProject(b))
            .expect("archives");
        assert!(apply_drop(&mut controller, id, DropTarget::Project(b)).is_err());
        let task = controller.get(id).expect("task exists");
        assert_eq!(task.project_id, Some(a));
        assert_eq!(task.section_id, Some(section));
    }

    #[test]
    fn no_op_drop_writes_no_undo_entry() {
        let (mut controller, id, a, _b, _section) = seeded();
        let before = controller.sink().undo_entries(100).len();
        assert_eq!(
            apply_drop(&mut controller, id, DropTarget::Project(a)),
            Ok(false)
        );
        assert_eq!(controller.sink().undo_entries(100).len(), before);
    }
}

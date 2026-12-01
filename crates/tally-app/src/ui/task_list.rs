//! The task-list window: a virtualized list, a search line, and keystrokes.
//!
//! There is no business logic here. Keys are translated into [`ViewKey`]s and
//! handed to [`TaskListViewModel`](crate::view_model::TaskListViewModel); the
//! model decides what happens and dispatches through the controller.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, FontWeight, IntoElement,
    KeyDownEvent, Keystroke, ParentElement, Render, ScrollHandle, ScrollStrategy, Styled,
    UniformListScrollHandle, Window, WindowControlArea, div, prelude::*, px, uniform_list,
};
use tally_core::{
    Command, DomainError, LocalDate, ProjectId, TaskId, TaskSink, default_chase_date,
};
use tally_platform::native_key_is_repeat;

use crate::app::{AppMode, Redo, TallyApp, Undo};
use crate::ui::day::day_screen;
use crate::ui::management::management_modal;
use crate::ui::sidebar::sidebar;
use crate::ui::theme::{
    GUTTER, ROW_HEIGHT, TITLE_STRIP, Theme, label, long_date, meta, screen_title,
};
use crate::ui::triage::triage_screen;
use crate::ui::{calendar_screen, focus_screen, overview_screen, waiting_screen};
use crate::view_model::{
    DayAction, DayKey, DelegatePickerKey, FocusKey, ManagementAction, ManagementCreated,
    ManagementKey, ManagementMode, OverviewKey, SidebarKind, TaskListRow, TaskListViewModel,
    TriageAction, TriageInput, TriageKey, ViewAction, ViewFilter, ViewKey, calendar_key_for,
    day_key_for, focus_key_for, management_text, overview_key_for, route_triage_key,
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

/// The root view of the task-list window.
#[derive(Debug)]
pub(crate) struct TaskListView {
    app: Entity<TallyApp>,
    focus: FocusHandle,
    scroll_handle: UniformListScrollHandle,
    overview_scroll: ScrollHandle,
    focus_scroll: ScrollHandle,
    waiting_scroll: ScrollHandle,
    search_focused: bool,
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
            notice: None,
        };
        view.reveal_selection(cx);
        view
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
        (self.search_focused && app.mode == AppMode::List) || app.app_text_editor_open()
    }

    /// Returns which undo/redo actions this window should expose right now.
    fn undo_availability(&self, app: &TallyApp, cx: &App) -> (bool, bool) {
        if self.editing_text(cx) {
            (false, false)
        } else {
            journal_actions(app)
        }
    }

    /// Dismisses undo/redo feedback before a different action or message.
    fn clear_app_notice(&self, cx: &mut Context<'_, Self>) {
        if self.app.read(cx).notice.is_some() {
            self.app.update(cx, |app, _| app.clear_notice());
            cx.notify();
        }
    }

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
        if self.app.read(cx).management.is_open() {
            cx.stop_propagation();
            self.on_management_key(event, cx);
            return;
        }
        let mode = self.app.read(cx).mode;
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
        } else if self.search_focused {
            self.edit_query(keystroke, cx);
        }
    }

    /// Sends one key to the management panel, or edits its name input.
    fn on_management_key(&mut self, event: &KeyDownEvent, cx: &mut Context<'_, Self>) {
        let keystroke = &event.keystroke;
        // Modified keystrokes belong to the system or the app menu, not to the
        // name field. Without this, Cmd+V appended "v" instead of pasting.
        if keystroke.modifiers.platform || keystroke.modifiers.control || keystroke.modifiers.alt {
            return;
        }
        let key = match keystroke.key.as_str() {
            "enter" => Some(ManagementKey::Enter),
            "escape" => Some(ManagementKey::Escape),
            "backspace" => Some(ManagementKey::Backspace),
            _ => None,
        };
        if let Some(key) = key {
            if matches!(key, ManagementKey::Enter | ManagementKey::Escape)
                && (event.is_held || native_key_is_repeat())
            {
                return;
            }
            self.apply_management(key, cx);
            return;
        }
        if self.app.read(cx).management.mode == ManagementMode::Closed {
            return;
        }
        let Some(text) = management_text(
            keystroke.key_char.as_deref(),
            keystroke.modifiers.platform,
            keystroke.modifiers.control,
            keystroke.modifiers.alt,
        ) else {
            return;
        };
        let changed = self.app.update(cx, |app, _| {
            let before = app.management.input.len();
            for ch in text.chars().filter(|ch| !ch.is_control()) {
                app.management.type_char(ch);
            }
            app.management.input.len() != before
        });
        if changed {
            self.notice = None;
            cx.notify();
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
                | ManagementAction::Cancelled => {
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
            .on_key_down(cx.listener(Self::on_key_down))
            .flex()
            .flex_row()
            .size_full()
            .bg(theme.background)
            .text_color(theme.text)
            .child(sidebar(
                theme,
                &app.view_model.sidebar,
                view_filter,
                app.mode,
                &entity,
            ))
            .child(main)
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
                    .child("Tally is quitting")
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
            Some(ViewAction::FocusSearch) => self.search_focused = true,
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
                self.notice = Some(DomainError::SnoozeWaiting.to_string());
                cx.notify();
            }
            Some(Err(error)) => {
                self.notice = Some(format!("could not snooze the task: {error}"));
                cx.notify();
            }
            None => {}
        }
    }

    fn edit_query(&mut self, keystroke: &Keystroke, cx: &mut Context<'_, Self>) {
        self.clear_app_notice(cx);
        let changed = self.app.update(cx, |app, _| {
            let view_model = &mut app.view_model;
            let before = view_model.query.len();
            if keystroke.key == "backspace" {
                view_model.backspace();
            } else if let Some(text) = keystroke.key_char.as_deref() {
                for ch in text.chars().filter(|ch| !ch.is_control()) {
                    view_model.type_char(ch);
                }
            }
            view_model.query.len() != before
        });
        if changed {
            self.refresh(cx);
        }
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
            self.scroll_handle
                .scroll_to_item(index, ScrollStrategy::Center);
        }
    }
}

/// Tab toggles one screen per physical press; held and native repeats are
/// ignored, like the other destructive commands.
const fn tab_should_toggle(is_held: bool, native_repeat: bool) -> bool {
    !is_held && !native_repeat
}

impl Render for TaskListView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let app = self.app.read(cx);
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
            return self.render_triage(app, theme, cx, can_undo, can_redo);
        }
        if let Some(screen) = self.render_mode_screen(theme, cx, can_undo, can_redo) {
            return screen;
        }
        let view_filter = app.view_model.view_filter;
        let entity = cx.entity();
        if app.mode == AppMode::Day {
            let content = app.controller.as_ref().map_or_else(
                || {
                    div()
                        .text_sm()
                        .child("Tally is quitting")
                        .into_any_element()
                },
                |_| day_screen(theme, &app.day, app.notice.as_deref()).into_any_element(),
            );
            let root = div()
                .id("tally-day-root")
                .track_focus(&self.focus)
                .on_key_down(cx.listener(Self::on_key_down))
                .flex()
                .flex_row()
                .size_full()
                .bg(theme.background)
                .text_color(theme.text)
                .child(sidebar(
                    theme,
                    &app.view_model.sidebar,
                    view_filter,
                    app.mode,
                    &entity,
                ))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .pt(px(TITLE_STRIP))
                        .child(content),
                )
                .child(drag_strip());
            return undo_actions(root, can_undo, can_redo, cx);
        }
        let project_header = project_header(app, view_filter);
        let management = management_element(app, theme, &entity);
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
            .on_key_down(cx.listener(Self::on_key_down))
            .flex()
            .flex_row()
            .size_full()
            .bg(theme.background)
            .text_color(theme.text)
            .child(sidebar(
                theme,
                &app.view_model.sidebar,
                view_filter,
                app.mode,
                &entity,
            ))
            .child(main)
            .child(drag_strip());
        root = undo_actions(root, can_undo, can_redo, cx);
        if let Some(modal) = management {
            root = root.child(modal);
        }
        root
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
    let chase_on = default_chase_date(controller.today());
    let title = format!("Person: {} · chase {chase_on}", picker.query());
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
                .child("No matches.")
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
    let count = rows.len();
    let selected = view_model.selected;
    let query = view_model.query.clone();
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
        .child(search_bar(theme, &query, search_focused));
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
                let start = range.start;
                rows.get(range)
                    .unwrap_or_default()
                    .iter()
                    .enumerate()
                    .map(|(offset, row)| {
                        row_element(
                            row,
                            start + offset,
                            selected == Some(row.id),
                            theme,
                            entity.clone(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .track_scroll(scroll_handle)
            .flex_1(),
        );
    }
    main.child(footer(theme))
}

/// Renders one task row. Clicking it selects it; keys still do the work.
///
/// Selection is a wash plus a two-point rule at the window edge, with real
/// padding between the rule and the check so the row breathes.
fn row_element(
    row: &TaskListRow,
    index: usize,
    selected: bool,
    theme: Theme,
    entity: Entity<TaskListView>,
) -> gpui::Stateful<gpui::Div> {
    let id = row.id;
    let title_color = if selected {
        theme.selected_text
    } else {
        theme.text
    };
    div()
        .id(("task-row", index))
        .flex()
        .items_center()
        .gap(px(12.0))
        .w_full()
        .h(px(ROW_HEIGHT))
        .pl(px(14.0))
        .pr(px(GUTTER))
        .cursor_pointer()
        .when(selected, |this| this.bg(theme.selected))
        .when(!selected, |this| {
            this.hover(move |this| this.bg(theme.hover))
        })
        .on_click(move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            entity.update(cx, |this, cx| {
                this.select(id, cx);
                window.focus(&this.focus);
                cx.notify();
            });
        })
        .child(
            div()
                .w(px(2.0))
                .h(px(26.0))
                .rounded_full()
                .when(selected, |this| this.bg(theme.accent)),
        )
        .child(
            div()
                .size(px(15.0))
                .flex_shrink_0()
                .rounded_full()
                .border_1()
                .border_color(if selected { theme.accent } else { theme.faint }),
        )
        .child(
            div()
                .size(px(6.0))
                .flex_shrink_0()
                .rounded_full()
                .bg(theme.priority(row.priority)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.0))
                .text_color(title_color)
                .child(row.title.clone()),
        )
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
        )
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
        0 => "No open tasks".to_owned(),
        1 => "1 open task".to_owned(),
        count => format!("{count} open tasks"),
    };
    let title = project.map_or_else(
        || screen_title(theme, filter_title(filter)).into_any_element(),
        |project| {
            let id = project.id;
            let archive_entity = entity.clone();
            let section_entity = entity.clone();
            div()
                .flex()
                .items_baseline()
                .gap(px(16.0))
                .child(screen_title(theme, project.name.clone()))
                .child(header_action(
                    theme,
                    "project-add-section",
                    "Add section",
                    move |cx| {
                        section_entity.update(cx, |this, cx| this.open_section(id, cx));
                    },
                ))
                .child(header_action(
                    theme,
                    "project-archive",
                    "Archive",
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
                .child(wip_meter(theme, wip, entity)),
        )
}

/// The filter's name, used as the list title when no project is open.
const fn filter_title(filter: ViewFilter) -> &'static str {
    match filter {
        ViewFilter::All => "All tasks",
        ViewFilter::Inbox => "Inbox",
        ViewFilter::Today => "Today",
        ViewFilter::Waiting => "Waiting",
        ViewFilter::Project(_) => "Project",
    }
}

/// A quiet text action in the header: no box, a wash on hover.
fn header_action(
    theme: Theme,
    id: &'static str,
    label: &'static str,
    action: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(4.0))
        .text_size(px(11.0))
        .text_color(theme.muted)
        .cursor_pointer()
        .hover(move |this| this.bg(theme.hover).text_color(theme.text))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| action(cx))
        .child(label)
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
fn search_bar(theme: Theme, query: &str, focused: bool) -> impl IntoElement {
    let (placeholder, color) = if query.is_empty() {
        ("Search tasks…".to_owned(), theme.muted)
    } else {
        (query.to_owned(), theme.text)
    };
    div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .mx(px(GUTTER))
        .mb(px(6.0))
        .pb(px(8.0))
        .border_b_1()
        .border_color(if focused { theme.accent } else { theme.border })
        .child(
            div()
                .text_size(px(10.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.faint)
                .child("⌘K"),
        )
        .child(
            div()
                .flex_1()
                .truncate()
                .text_size(px(12.0))
                .text_color(color)
                .child(placeholder),
        )
        .when(focused, |this| {
            this.child(
                div()
                    .text_size(px(11.0))
                    .text_color(theme.muted)
                    .child("esc clears"),
            )
        })
}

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
            "Nothing matches",
            "Try a shorter search, or clear it with esc.",
        )
    } else {
        ("Nothing open", "Capture something and it will appear here.")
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
        .child("j / k or ↑ ↓ move")
        .child("space start")
        .child("↵ complete")
        .child("s snooze")
        .child("x drop")
        .child("tab triage")
        .child("⌘K search")
}

#[cfg(test)]
mod tests {
    use super::tab_should_toggle;

    #[test]
    fn tab_toggles_only_on_a_fresh_press() {
        assert!(tab_should_toggle(false, false));
        assert!(!tab_should_toggle(true, false));
        assert!(!tab_should_toggle(false, true));
    }
}

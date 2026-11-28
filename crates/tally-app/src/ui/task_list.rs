//! The task-list window: a virtualized list, a search line, and keystrokes.
//!
//! There is no business logic here. Keys are translated into [`ViewKey`]s and
//! handed to [`TaskListViewModel`](crate::view_model::TaskListViewModel); the
//! model decides what happens and dispatches through the controller.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, Context, Entity, FocusHandle, IntoElement, KeyDownEvent, Keystroke,
    ParentElement, Render, ScrollStrategy, Styled, UniformListScrollHandle, Window, div,
    prelude::*, px, uniform_list,
};
use tally_core::{Command, TaskId, Timestamp};

use crate::app::TallyApp;
use crate::ui::theme::Theme;
use crate::view_model::{TaskListRow, ViewAction, ViewKey, snooze_until_tomorrow_nine};

/// Height of every row; the virtualized list measures the first one.
const ROW_HEIGHT: f32 = 40.0;

/// The root view of the task-list window.
#[derive(Debug)]
pub(crate) struct TaskListView {
    app: TallyApp,
    focus: FocusHandle,
    scroll_handle: UniformListScrollHandle,
    search_focused: bool,
    notice: Option<String>,
}

impl TaskListView {
    /// Builds the view and gives it keyboard focus.
    pub(crate) fn new(app: TallyApp, window: &mut Window, cx: &Context<'_, Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        Self {
            app,
            focus,
            scroll_handle: UniformListScrollHandle::default(),
            search_focused: false,
            notice: None,
        }
    }

    fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let keystroke = &event.keystroke;
        if keystroke.modifiers.platform {
            if keystroke.key.eq_ignore_ascii_case("k") {
                self.apply(ViewKey::CmdK, window, cx);
            }
            return;
        }

        let key = match keystroke.key.as_str() {
            "up" => Some(ViewKey::Up),
            "down" => Some(ViewKey::Down),
            "enter" => Some(ViewKey::Enter),
            "escape" => Some(ViewKey::Escape),
            "s" if !self.search_focused => Some(ViewKey::Snooze),
            "j" if !self.search_focused => Some(ViewKey::Down),
            "k" if !self.search_focused => Some(ViewKey::Up),
            _ => None,
        };
        if let Some(key) = key {
            self.apply(key, window, cx);
        } else if self.search_focused {
            self.edit_query(keystroke, cx);
        }
    }

    /// Sends one interpreted key to the view model and applies its answer.
    fn apply(&mut self, key: ViewKey, window: &mut Window, cx: &mut Context<'_, Self>) {
        let search_focused = self.search_focused;
        let TallyApp {
            controller,
            view_model,
            ..
        } = &mut self.app;
        let action = view_model.handle_key_in_mode(key, search_focused, controller);
        match action {
            Some(ViewAction::Complete(_)) => {
                self.refresh(cx);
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
        self.notice = self.app.view_model.error().map(str::to_owned);
        self.reveal_selection();
        cx.notify();
    }

    /// Snoozes `id` until tomorrow at 09:00, then rebuilds the visible list.
    fn snooze(&mut self, id: TaskId, cx: &mut Context<'_, Self>) {
        let until = match snooze_until_tomorrow_nine(self.app.controller.today()) {
            Ok(until) => until,
            Err(error) => {
                self.notice = Some(format!(
                    "could not work out tomorrow's snooze time: {error}"
                ));
                cx.notify();
                return;
            }
        };
        match self.app.controller.dispatch(Command::Snooze { id, until }) {
            Ok(_) => self.refresh(cx),
            Err(error) => {
                self.notice = Some(format!("could not snooze the task: {error}"));
                cx.notify();
            }
        }
    }

    /// Files one capture line and rebuilds the cached rows before returning.
    ///
    /// The capture overlay calls this and closes only on `Ok`. On failure the
    /// message is returned so the overlay can keep the typed text and show it
    /// without losing anything.
    pub(crate) fn capture(&mut self, text: &str, cx: &mut Context<'_, Self>) -> Result<(), String> {
        match self
            .app
            .controller
            .dispatch(Command::Capture(text.to_owned()))
        {
            Ok(_) => {
                self.refresh(cx);
                Ok(())
            }
            Err(error) => {
                let message = format!("could not capture the task: {error}");
                self.notice = Some(message.clone());
                cx.notify();
                Err(message)
            }
        }
    }

    fn edit_query(&mut self, keystroke: &Keystroke, cx: &mut Context<'_, Self>) {
        let changed = if keystroke.key == "backspace" {
            self.app.view_model.backspace();
            true
        } else if let Some(text) = keystroke.key_char.as_deref() {
            let before = self.app.view_model.query.len();
            for ch in text.chars().filter(|ch| !ch.is_control()) {
                self.app.view_model.type_char(ch);
            }
            self.app.view_model.query.len() != before
        } else {
            false
        };
        if changed {
            self.refresh(cx);
        }
    }

    fn refresh(&mut self, cx: &mut Context<'_, Self>) {
        let TallyApp {
            controller,
            view_model,
            ..
        } = &mut self.app;
        view_model.refresh(controller, Timestamp::now());
        self.notice = self.app.view_model.error().map(str::to_owned);
        self.reveal_selection();
        cx.notify();
    }

    fn select(&mut self, id: TaskId) {
        if self.app.view_model.rows.contains(&id) {
            self.app.view_model.selected = Some(id);
            self.search_focused = false;
            self.reveal_selection();
        }
    }

    fn reveal_selection(&self) {
        let view_model = &self.app.view_model;
        if let Some(index) = view_model
            .selected
            .and_then(|id| view_model.rows.iter().position(|row| *row == id))
        {
            self.scroll_handle
                .scroll_to_item(index, ScrollStrategy::Center);
        }
    }
}

impl Render for TaskListView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        // Mark callback entry, not presentation. Setup may still be running.
        {
            let mut trace = self.app.trace.borrow_mut();
            if trace.mark_render_entry() {
                trace.record();
            }
        }
        let theme = Theme::dark();
        let view_model = &self.app.view_model;
        let rows = Rc::clone(&view_model.display_rows);
        let count = rows.len();
        let selected = view_model.selected;
        let query = view_model.query.clone();
        let search_focused = self.search_focused;
        let notice = self.notice.clone();
        let entity = cx.entity();

        let mut root = div()
            .id("tally-root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.background)
            .text_color(theme.text)
            .child(header(theme, count))
            .child(search_bar(theme, &query, search_focused));

        if let Some(message) = notice.as_deref() {
            root = root.child(notice_banner(theme, message));
        }

        if rows.is_empty() {
            root = root.child(empty_state(theme, !query.trim().is_empty()));
        } else {
            root = root.child(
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
                .flex_1(),
            );
        }

        root.child(footer(theme))
    }
}

/// Renders one task row. Clicking it selects it; keys still do the work.
fn row_element(
    row: &TaskListRow,
    index: usize,
    selected: bool,
    theme: Theme,
    entity: Entity<TaskListView>,
) -> gpui::Stateful<gpui::Div> {
    let id = row.id;
    div()
        .id(("task-row", index))
        .flex()
        .items_center()
        .gap_3()
        .w_full()
        .h(px(ROW_HEIGHT))
        .px_4()
        .border_b_1()
        .border_color(theme.border)
        .cursor_pointer()
        .when(selected, |this| this.bg(theme.selected))
        .when(!selected, |this| {
            this.hover(move |this| this.bg(theme.hover))
        })
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            entity.update(cx, |this, cx| {
                this.select(id);
                cx.notify();
            });
        })
        .child(
            div().w(px(10.0)).child(
                div()
                    .size_2()
                    .rounded_full()
                    .bg(theme.priority(row.priority)),
            ),
        )
        .child(
            div()
                .w(px(22.0))
                .text_sm()
                .text_color(theme.priority(row.priority))
                .child(row.priority),
        )
        .child(div().flex_1().min_w_0().truncate().child(row.title.clone()))
        .child(
            div()
                .text_sm()
                .text_color(theme.muted)
                .child(row.meta.clone()),
        )
}

fn header(theme: Theme, count: usize) -> impl IntoElement {
    let summary = match count {
        0 => "No open tasks".to_owned(),
        1 => "1 open task".to_owned(),
        count => format!("{count} open tasks"),
    };
    div()
        .flex()
        .items_center()
        .justify_between()
        .px_4()
        .py_3()
        .child(div().text_xl().child("Tally"))
        .child(div().text_sm().text_color(theme.muted).child(summary))
}

fn search_bar(theme: Theme, query: &str, focused: bool) -> impl IntoElement {
    let (label, color) = if query.is_empty() {
        ("Search tasks…".to_owned(), theme.muted)
    } else {
        (query.to_owned(), theme.text)
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_4()
        .py_2()
        .bg(theme.panel)
        .border_b_1()
        .border_color(if focused { theme.accent } else { theme.border })
        .child(div().text_sm().text_color(theme.muted).child("⌘K"))
        .child(div().flex_1().truncate().text_color(color).child(label))
        .when(focused, |this| {
            this.child(
                div()
                    .text_sm()
                    .text_color(theme.accent)
                    .child("typing · esc clears"),
            )
        })
}

fn notice_banner(theme: Theme, message: &str) -> impl IntoElement {
    div()
        .px_4()
        .py_2()
        .bg(theme.danger_background)
        .text_sm()
        .text_color(theme.danger)
        .child(message.to_owned())
}

fn empty_state(theme: Theme, searching: bool) -> impl IntoElement {
    let message = if searching {
        "No task matches that search."
    } else {
        "Nothing open. Capture something and it will appear here."
    };
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .p_8()
        .text_color(theme.muted)
        .child(message)
}

fn footer(theme: Theme) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .px_4()
        .py_2()
        .border_t_1()
        .border_color(theme.border)
        .text_sm()
        .text_color(theme.muted)
        .child("j / k or ↑ ↓ move")
        .child("↵ complete")
        .child("s snooze")
        .child("⌘K search")
}

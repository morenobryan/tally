//! The keyboard reference: one table, one sheet, no dispatch.

use gpui::{
    AnyElement, ClickEvent, IntoElement, ParentElement, Styled, Window, div, prelude::*, px,
};

use crate::i18n::t;
use crate::ui::theme::{SERIF, Theme, label};

/// One group of shortcuts.
pub(crate) struct Group {
    /// Where the shortcuts apply.
    pub(crate) scope: &'static str,
    /// Key label and action, in reading order.
    pub(crate) rows: Vec<(&'static str, &'static str)>,
}

/// The reference shown by `?`, translated. Display only: dispatch lives in the handlers.
pub(crate) fn shortcuts() -> Vec<Group> {
    vec![
        Group {
            scope: t("Global"),
            rows: vec![
                ("⌘1", t("task list")),
                ("⌘2", t("day plan")),
                ("⌘3", t("week calendar")),
                ("⌘4", t("project focus")),
                ("⌘5", t("overview")),
                ("⌘6", t("waiting")),
                ("⌥Space", t("capture anywhere")),
                ("⇧⌘N", t("capture window")),
                ("⌘Z", t("undo")),
                ("⇧⌘Z", t("redo")),
                ("⇧⌘B", t("back up vault")),
                ("?", t("this reference")),
            ],
        },
        Group {
            scope: t("List"),
            rows: vec![
                ("j / ↓", t("next task")),
                ("k / ↑", t("previous task")),
                ("↵", t("complete")),
                ("space", t("start")),
                ("s", t("snooze")),
                ("x", t("drop")),
                ("d", t("delegate")),
                ("n", t("new task")),
                ("tab", t("triage")),
                ("⌘K", t("search")),
                ("esc", t("clear search")),
            ],
        },
        Group {
            scope: t("Day"),
            rows: vec![
                ("a", t("accept all")),
                ("↵", t("accept block")),
                ("[ ]", t("previous / next block")),
                ("j / k", t("move task")),
                ("u", t("unplan")),
                ("t", t("block kind")),
                ("c", t("commit")),
                ("n", t("new block")),
                ("d", t("delete block")),
                ("h", t("held lane")),
                ("esc", t("list")),
            ],
        },
        Group {
            scope: t("Triage"),
            rows: vec![
                ("↵", t("accept")),
                ("x", t("drop")),
                ("n", t("snooze")),
                ("t", t("due today")),
                ("1–4", t("priority")),
                ("p", t("project")),
                ("s", t("section")),
                ("d", t("delegate")),
                ("↑ / ↓", t("move")),
                ("esc", t("back")),
                ("tab", t("list")),
            ],
        },
        Group {
            scope: t("Calendar"),
            rows: vec![
                ("h / l", t("previous / next week")),
                ("j / k", t("previous / next day")),
                ("↵", t("open day")),
                ("t", t("today")),
                ("esc", t("list")),
            ],
        },
        Group {
            scope: t("Focus, Overview, Waiting"),
            rows: vec![
                ("p", t("project picker (focus)")),
                ("↵", t("open (focus / overview)")),
                ("r", t("resume (waiting)")),
                ("p", t("chase +2 working days")),
                ("esc", t("list")),
            ],
        },
    ]
}

/// Renders the shortcut sheet over the window.
pub(crate) fn sheet(theme: Theme, close: impl Fn(&mut gpui::App) + 'static + Clone) -> AnyElement {
    let mut grid = div().flex().flex_wrap().gap(px(24.0));
    for group in shortcuts() {
        let mut rows = div().flex().flex_col().gap(px(4.0));
        for (keys, action) in group.rows {
            rows = rows.child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap(px(14.0))
                    .child(
                        div()
                            .font_family(SERIF)
                            .text_size(px(12.0))
                            .text_color(theme.text)
                            .child(keys.to_owned()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme.muted)
                            .child(action.to_owned()),
                    ),
            );
        }
        grid = grid.child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .w(px(300.0))
                .child(label(theme, group.scope))
                .child(rows),
        );
    }
    let close_click = close;
    div()
        .id("shortcut-sheet")
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui::rgba(0x00_00_00_aa))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut gpui::App| {
            close_click(cx);
        })
        .child(
            div()
                .w(px(980.0))
                .max_h(px(680.0))
                .flex()
                .flex_col()
                .gap(px(18.0))
                .p(px(28.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(theme.border)
                .bg(theme.surface)
                .text_color(theme.text)
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .justify_between()
                        .child(
                            div()
                                .font_family(SERIF)
                                .text_size(px(26.0))
                                .child(t("Keyboard")),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(theme.faint)
                                .child(t("? or esc to close")),
                        ),
                )
                .child(
                    div()
                        .id("shortcut-grid")
                        .max_h(px(560.0))
                        .overflow_y_scroll()
                        .child(grid),
                ),
        )
        .into_any_element()
}

//! The keyboard reference: one table, one sheet, no dispatch.

use gpui::{
    AnyElement, ClickEvent, IntoElement, ParentElement, Styled, Window, div, prelude::*, px,
};

use crate::ui::theme::{SERIF, Theme, label};

/// One group of shortcuts.
pub(crate) struct Group {
    /// Where the shortcuts apply.
    pub(crate) scope: &'static str,
    /// Key label and action, in reading order.
    pub(crate) rows: &'static [(&'static str, &'static str)],
}

/// The reference shown by `?`. Display only: dispatch lives in the handlers.
pub(crate) const SHORTCUTS: &[Group] = &[
    Group {
        scope: "Global",
        rows: &[
            ("⌘1", "task list"),
            ("⌘2", "day plan"),
            ("⌘3", "week calendar"),
            ("⌘4", "project focus"),
            ("⌘5", "overview"),
            ("⌘6", "waiting"),
            ("⌥Space", "capture anywhere"),
            ("⇧⌘N", "capture window"),
            ("⌘Z", "undo"),
            ("⇧⌘Z", "redo"),
            ("⇧⌘B", "back up vault"),
            ("?", "this reference"),
        ],
    },
    Group {
        scope: "List",
        rows: &[
            ("j / ↓", "next task"),
            ("k / ↑", "previous task"),
            ("↵", "complete"),
            ("space", "start"),
            ("s", "snooze"),
            ("x", "drop"),
            ("d", "delegate"),
            ("n", "new task"),
            ("tab", "triage"),
            ("⌘K", "search"),
            ("esc", "clear search"),
        ],
    },
    Group {
        scope: "Day",
        rows: &[
            ("a", "accept all"),
            ("↵", "accept block"),
            ("[ ]", "previous / next block"),
            ("j / k", "move task"),
            ("u", "unplan"),
            ("t", "block kind"),
            ("c", "commit"),
            ("n", "new block"),
            ("d", "delete block"),
            ("h", "held lane"),
            ("esc", "list"),
        ],
    },
    Group {
        scope: "Triage",
        rows: &[
            ("↵", "accept"),
            ("x", "drop"),
            ("n", "snooze"),
            ("t", "due today"),
            ("1–4", "priority"),
            ("p", "project"),
            ("s", "section"),
            ("d", "delegate"),
            ("↑ / ↓", "move"),
            ("esc", "back"),
            ("tab", "list"),
        ],
    },
    Group {
        scope: "Calendar",
        rows: &[
            ("h / l", "previous / next week"),
            ("j / k", "previous / next day"),
            ("↵", "open day"),
            ("t", "today"),
            ("esc", "list"),
        ],
    },
    Group {
        scope: "Focus, Overview, Waiting",
        rows: &[
            ("p", "project picker (focus)"),
            ("↵", "open (focus / overview)"),
            ("r", "resume (waiting)"),
            ("p", "chase +2 working days"),
            ("esc", "list"),
        ],
    },
];

/// Renders the shortcut sheet over the window.
pub(crate) fn sheet(theme: Theme, close: impl Fn(&mut gpui::App) + 'static + Clone) -> AnyElement {
    let mut grid = div().flex().flex_wrap().gap(px(24.0));
    for group in SHORTCUTS {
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
                            .child((*keys).to_owned()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme.muted)
                            .child((*action).to_owned()),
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
                                .child("Keyboard"),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(theme.faint)
                                .child("? or esc to close"),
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

//! One project's focus: where the day is now, the next three priorities, and
//! the planned work grouped by section.
//!
//! Every label and row comes from [`FocusViewModel`]'s refresh cache. The
//! screen never scans the controller.

use gpui::{IntoElement, ParentElement, Rgba, ScrollHandle, Styled, div, prelude::*, px};
use tally_core::{BlockKind, Flexibility};

use crate::ui::theme::Theme;
use crate::view_model::{FOCUS_FOOTER_HINTS, FocusBlock, FocusItem, FocusSection, FocusViewModel};

/// Renders the focus screen.
pub(crate) fn focus_screen(
    theme: Theme,
    focus: &FocusViewModel,
    picker_scroll: &ScrollHandle,
) -> impl IntoElement {
    let mut screen = div()
        .flex()
        .flex_col()
        .size_full()
        .child(header(theme, focus));
    if focus.picker.is_some() {
        screen = screen.child(picker_panel(theme, focus, picker_scroll));
    }
    let body = if focus.project.is_none() {
        prompt(theme).into_any_element()
    } else {
        project_body(theme, focus).into_any_element()
    };
    screen.child(body).child(footer(theme, focus))
}

fn header(theme: Theme, focus: &FocusViewModel) -> impl IntoElement {
    let title = focus
        .project_name
        .clone()
        .unwrap_or_else(|| "Focus".to_owned());
    div()
        .flex()
        .items_center()
        .justify_between()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .items_baseline()
                .gap_3()
                .child(div().text_xl().child("Focus"))
                .child(div().text_sm().text_color(theme.muted).child(title)),
        )
        .child(
            div()
                .text_sm()
                .text_color(theme.muted)
                .child(format!("WIP {} / {}", focus.wip.0, focus.wip.1)),
        )
}

fn prompt(theme: Theme) -> impl IntoElement {
    div()
        .flex()
        .flex_1()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .child(div().text_lg().child("Choose a project to focus on"))
        .child(
            div()
                .text_sm()
                .text_color(theme.muted)
                .child("Press p, or select a project in the list first."),
        )
}

fn picker_panel(
    theme: Theme,
    focus: &FocusViewModel,
    scroll_handle: &ScrollHandle,
) -> impl IntoElement {
    let picker = focus.picker.as_ref();
    let query = picker.map_or("", |picker| picker.query.as_str());
    let selected = picker.map_or(0, |picker| picker.selected);
    let panel = div()
        .id("focus-picker")
        .flex()
        .flex_col()
        .gap_2()
        .px_4()
        .py_3()
        .max_h(px(240.0))
        .bg(theme.panel)
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().text_sm().child("Project"))
                .child(
                    div()
                        .flex_1()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .border_1()
                        .border_color(theme.accent)
                        .text_sm()
                        .child(if query.is_empty() {
                            "type to filter".to_owned()
                        } else {
                            query.to_owned()
                        }),
                ),
        );
    let mut rows = div()
        .id("focus-picker-rows")
        .flex()
        .flex_col()
        .gap_1()
        .max_h(px(180.0))
        .overflow_y_scroll()
        .track_scroll(scroll_handle);
    if focus.picker_rows.is_empty() {
        rows = rows.child(
            div()
                .text_sm()
                .text_color(theme.muted)
                .child("No active project matches."),
        );
    } else {
        for (index, row) in focus.picker_rows.iter().enumerate() {
            let highlighted = index == selected;
            rows = rows.child(
                div()
                    .id(("focus-picker-row", index))
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .when(highlighted, |this| this.bg(theme.selected))
                    .text_sm()
                    .child(row.name.clone()),
            );
        }
    }
    panel.child(rows)
}

fn project_body(theme: Theme, focus: &FocusViewModel) -> impl IntoElement {
    let mut body = div().flex().flex_1().min_h_0().flex_row().gap_4().p_4();
    let mut left = div().flex().flex_col().flex_1().min_w_0().gap_3();
    left = left.child(block_card(theme, focus.current_block.as_ref()));
    left = left.child(next_panel(theme, &focus.next));
    body = body.child(left);
    body = body.child(section_column(theme, &focus.sections));
    body
}

fn block_card(theme: Theme, block: Option<&FocusBlock>) -> impl IntoElement {
    let mut card = div()
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .rounded_sm()
        .border_1()
        .border_color(theme.border)
        .bg(theme.panel)
        .child(div().text_sm().text_color(theme.muted).child("Now / next"));
    match block {
        Some(block) => {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(3.0))
                            .h(px(22.0))
                            .bg(kind_color(theme, block.kind)),
                    )
                    .child(div().text_lg().child(format!(
                        "{}–{} · {} · {}",
                        minutes(block.start_min),
                        minutes(block.end_min),
                        kind_label(block.kind),
                        flex_label(block.flexibility),
                    ))),
            );
        }
        None => {
            card = card.child(
                div()
                    .text_sm()
                    .text_color(theme.muted)
                    .child("No block left today."),
            );
        }
    }
    card
}

fn next_panel(theme: Theme, next: &[FocusItem]) -> impl IntoElement {
    let mut panel = div()
        .id("focus-next-panel")
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .max_h(px(260.0))
        .overflow_y_scroll()
        .rounded_sm()
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .text_sm()
                .text_color(theme.muted)
                .child("Next priorities"),
        );
    if next.is_empty() {
        panel = panel.child(
            div()
                .text_sm()
                .text_color(theme.muted)
                .child("Nothing proposed for this project today."),
        );
    } else {
        for (index, item) in next.iter().enumerate() {
            panel = panel.child(
                div()
                    .id(("focus-next", index))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .py_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.accent)
                                    .child(format!("{}", index + 1)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(item.title.clone()),
                            ),
                    ),
            );
            if !item.explanation.is_empty() {
                panel = panel.child(
                    div()
                        .pl_3()
                        .text_sm()
                        .text_color(theme.muted)
                        .child(item.explanation.clone()),
                );
            }
        }
    }
    panel
}

fn section_column(theme: Theme, sections: &[FocusSection]) -> impl IntoElement {
    let mut column = div()
        .id("focus-sections")
        .flex()
        .flex_col()
        .w(px(300.0))
        .flex_shrink_0()
        .gap_2()
        .overflow_y_scroll();
    if sections.is_empty() {
        column = column.child(
            div()
                .text_sm()
                .text_color(theme.muted)
                .child("No planned work yet."),
        );
    } else {
        for (section_index, section) in sections.iter().enumerate() {
            let mut card = div()
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .rounded_sm()
                .border_1()
                .border_color(theme.border)
                .bg(theme.panel)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_sm().child(section.name.clone()))
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.muted)
                                .child(section.tasks.len().to_string()),
                        ),
                );
            for (index, task) in section.tasks.iter().enumerate() {
                card = card.child(
                    div()
                        .id((
                            "focus-section-task",
                            section_index.saturating_mul(100).saturating_add(index),
                        ))
                        .text_sm()
                        .truncate()
                        .child(task.title.clone()),
                );
            }
            column = column.child(card);
        }
    }
    column
}

fn footer(theme: Theme, focus: &FocusViewModel) -> impl IntoElement {
    let hints: &[&str] = if focus.picker.is_some() {
        &FOCUS_PICKER_HINTS
    } else {
        &FOCUS_FOOTER_HINTS
    };
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_4()
        .px_4()
        .py_2()
        .border_t_1()
        .border_color(theme.border)
        .text_sm()
        .text_color(theme.muted)
        .children(hints.iter().map(|hint| (*hint).to_owned()))
}

const FOCUS_PICKER_HINTS: [&str; 4] = ["type filter", "↑↓ move", "↵ select", "esc close"];

fn minutes(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

const fn kind_color(theme: Theme, kind: BlockKind) -> Rgba {
    match kind {
        BlockKind::Deep => theme.accent,
        BlockKind::Reactive => theme.priority_2,
        BlockKind::Admin => theme.priority_4,
    }
}

const fn kind_label(kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Deep => "Deep",
        BlockKind::Reactive => "Reactive",
        BlockKind::Admin => "Admin",
    }
}

const fn flex_label(flexibility: Flexibility) -> &'static str {
    match flexibility {
        Flexibility::Committed => "Committed",
        Flexibility::Flexible => "Flexible",
    }
}

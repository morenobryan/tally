//! One project's focus: where the day is now, the next three priorities, and
//! the planned work grouped by section.
//!
//! Every label and row comes from [`FocusViewModel`]'s refresh cache. The
//! screen never scans the controller.

use crate::i18n::{t, tf};
use crate::ui::day::planning_hint;
use crate::ui::drag_preview::draggable_task;
use crate::ui::markdown::{TextLook, styled_inline};
use gpui::{IntoElement, ParentElement, Rgba, ScrollHandle, Styled, div, prelude::*, px};
use tally_core::{BlockKind, Flexibility};
use tally_viewmodel::explain::planning_explanation;

use crate::ui::theme::{GUTTER, Theme, label, meta, screen_title, section_title};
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
    let (kicker, title) = focus.project_name.as_ref().map_or_else(
        || (t("No project selected").to_owned(), t("Focus").to_owned()),
        |name| (t("Focus").to_owned(), name.clone()),
    );
    div()
        .flex()
        .items_end()
        .justify_between()
        .gap(px(24.0))
        .px(px(GUTTER))
        .pt(px(4.0))
        .pb(px(16.0))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap(px(4.0))
                .child(label(theme, kicker))
                .child(screen_title(theme, title)),
        )
        .child(meta(
            theme,
            tf("WIP {} / {}", &[&focus.wip.0, &focus.wip.1]),
        ))
}

fn prompt(theme: Theme) -> impl IntoElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .child(
            div()
                .font_family(crate::ui::theme::SERIF)
                .text_size(px(22.0))
                .text_color(theme.muted)
                .child(t("Choose a project to focus on")),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme.faint)
                .child(t("Press p, or select a project in the list first.")),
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
        .gap(px(8.0))
        .px(px(GUTTER))
        .py(px(14.0))
        .max_h(px(240.0))
        .bg(theme.panel)
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(label(theme, t("Project")))
                .child(
                    div()
                        .flex_1()
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(theme.accent)
                        .text_size(px(12.0))
                        .child(if query.is_empty() {
                            t("type to filter").to_owned()
                        } else {
                            query.to_owned()
                        }),
                ),
        );
    let mut rows = div()
        .id("focus-picker-rows")
        .flex()
        .flex_col()
        .gap(px(2.0))
        .max_h(px(180.0))
        .overflow_y_scroll()
        .track_scroll(scroll_handle);
    if focus.picker_rows.is_empty() {
        rows = rows.child(
            div()
                .text_size(px(12.0))
                .text_color(theme.muted)
                .child(t("No active project matches.")),
        );
    } else {
        for (index, row) in focus.picker_rows.iter().enumerate() {
            let highlighted = index == selected;
            rows = rows.child(
                div()
                    .id(("focus-picker-row", index))
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(5.0))
                    .when(highlighted, |this| this.bg(theme.selected))
                    .text_size(px(12.5))
                    .child(row.name.clone()),
            );
        }
    }
    panel.child(rows)
}

fn project_body(theme: Theme, focus: &FocusViewModel) -> impl IntoElement {
    let mut body = div()
        .flex()
        .flex_1()
        .min_h_0()
        .flex_row()
        .gap(px(20.0))
        .px(px(GUTTER))
        .pt(px(6.0))
        .pb(px(18.0));
    let mut left = div().flex().flex_col().flex_1().min_w_0().gap(px(12.0));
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
        .gap(px(6.0))
        .p(px(16.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface)
        .child(label(theme, t("Now / next")));
    match block {
        Some(block) => {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .w(px(2.0))
                            .h(px(24.0))
                            .rounded_full()
                            .bg(kind_color(theme, block.kind)),
                    )
                    .child(
                        div()
                            .font_family(crate::ui::theme::SERIF)
                            .text_size(px(18.0))
                            .child(format!(
                                "{} – {}",
                                minutes(block.start_min),
                                minutes(block.end_min)
                            )),
                    )
                    .child(meta(
                        theme,
                        format!(
                            "{} · {}",
                            kind_label(block.kind),
                            flex_label(block.flexibility)
                        ),
                    )),
            );
        }
        None => {
            card = card.child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.muted)
                    .child(t("No block left today.")),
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
        .gap(px(6.0))
        .p(px(16.0))
        .max_h(px(280.0))
        .overflow_y_scroll()
        .rounded(px(8.0))
        .border_1()
        .border_color(theme.border)
        .child(label(theme, t("Next priorities")));
    if next.is_empty() {
        panel = panel.child(
            div()
                .text_size(px(12.0))
                .text_color(theme.muted)
                .child(t("Nothing proposed for this project today.")),
        );
    } else {
        for (index, item) in next.iter().enumerate() {
            panel = panel.child(
                draggable_task(
                    div().id(("focus-next", index)),
                    item.task_id,
                    &item.title_spans,
                    theme,
                )
                .flex()
                .flex_col()
                .gap(px(2.0))
                .py(px(3.0))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(10.0))
                        .child(
                            div()
                                .font_family(crate::ui::theme::SERIF)
                                .text_size(px(14.0))
                                .text_color(theme.accent)
                                .child(format!("{}", index + 1)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.0))
                                .child(styled_inline(
                                    &item.title_spans,
                                    TextLook::title(theme, theme.text),
                                )),
                        ),
                ),
            );
            if !item.explanation.is_empty() {
                panel = panel.child(
                    div()
                        .pl(px(22.0))
                        .text_size(px(11.0))
                        .text_color(theme.faint)
                        .child(planning_explanation(&item.explanation)),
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
        .gap(px(10.0))
        .overflow_y_scroll();
    if sections.is_empty() {
        column = column.child(
            div()
                .text_size(px(12.0))
                .text_color(theme.muted)
                .child(t("No planned work yet.")),
        );
    } else {
        for (section_index, section) in sections.iter().enumerate() {
            let mut card = div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .p(px(14.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(theme.border)
                .bg(theme.surface)
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .justify_between()
                        .gap(px(10.0))
                        .child(section_title(theme, section.name.clone()))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(theme.faint)
                                .child(section.tasks.len().to_string()),
                        ),
                );
            for (index, task) in section.tasks.iter().enumerate() {
                card = card.child(
                    draggable_task(
                        div().id((
                            "focus-section-task",
                            section_index.saturating_mul(100).saturating_add(index),
                        )),
                        task.task_id,
                        &task.title_spans,
                        theme,
                    )
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(theme.text)
                    .child(styled_inline(
                        &task.title_spans,
                        TextLook::title(theme, theme.text),
                    )),
                );
            }
            column = column.child(card);
        }
    }
    column
}

fn footer(theme: Theme, focus: &FocusViewModel) -> impl IntoElement {
    let picker_hints = [
        t("type filter"),
        t("↑↓ move"),
        t("↵ select"),
        t("esc close"),
    ];
    let hints: &[&str] = if focus.picker.is_some() {
        &picker_hints
    } else {
        &FOCUS_FOOTER_HINTS
    };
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
        .children(hints.iter().map(|hint| planning_hint(hint)))
}

fn minutes(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

const fn kind_color(theme: Theme, kind: BlockKind) -> Rgba {
    match kind {
        BlockKind::Deep => theme.accent,
        BlockKind::Reactive => theme.priority_2,
        BlockKind::Admin => theme.faint,
    }
}

fn kind_label(kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Deep => t("Deep"),
        BlockKind::Reactive => t("Reactive"),
        BlockKind::Admin => t("Admin"),
    }
}

fn flex_label(flexibility: Flexibility) -> &'static str {
    match flexibility {
        Flexibility::Committed => t("Committed"),
        Flexibility::Flexible => t("Flexible"),
    }
}

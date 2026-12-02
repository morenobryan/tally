//! The day plan: a timeline of blocks, their proposed work, and what did not fit.
//!
//! Every string, count, and explanation comes from [`DayViewModel`]'s cached
//! timeline. Rendering walks that cache; it never scans the controller or
//! clones a task during a frame.

use crate::i18n::{Lang, lang, t, tf, tn};
use crate::ui::drag_preview::draggable_task;
use crate::ui::markdown::{TextLook, styled_inline};
use gpui::{IntoElement, ParentElement, Styled, div, prelude::*, px};
use tally_core::SwapPreview;

use crate::ui::theme::{GUTTER, Theme, label, long_date, meta, screen_title, section_title};
use crate::view_model::{
    DAY_FOOTER_HINTS, DayBlockRow, DayItemRow, DayViewModel, HELD_FOOTER_HINTS, HeldRow,
};

/// Width of the unplanned column, in points.
const UNPLANNED_WIDTH: f32 = 280.0;
/// Width of the held lane column, in points.
const HELD_WIDTH: f32 = 320.0;

/// Renders the day plan screen.
///
/// `app_notice` carries undo/redo feedback from the app shell; it takes
/// precedence over a stale view-level notice.
pub(crate) fn day_screen(
    theme: Theme,
    day: &DayViewModel,
    app_notice: Option<&str>,
) -> impl IntoElement {
    let mut screen = div()
        .flex()
        .flex_col()
        .size_full()
        .child(header(theme, day));
    if let Some(message) = app_notice.or(day.notice.as_deref()) {
        screen = screen.child(notice_banner(theme, message));
    }
    let mut body = div().flex().flex_1().min_h_0().child(timeline(theme, day));
    // The held panel takes the right-hand column while it owns the keys; the
    // plan and unplanned list need the width back at the default window size.
    if day.held_focused {
        body = body.child(held_column(theme, day));
    } else {
        body = body.child(unplanned_column(theme, day));
    }
    screen.child(body).child(footer(theme, day))
}

fn header(theme: Theme, day: &DayViewModel) -> impl IntoElement {
    let held = tf("Held {}", &[&day.held_count]);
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
                .gap(px(4.0))
                .child(label(theme, long_date(day.date)))
                .child(screen_title(theme, t("Day"))),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(18.0))
                .child(
                    div()
                        .id("day-held-chip")
                        .px(px(9.0))
                        .py(px(3.0))
                        .rounded(px(999.0))
                        .border_1()
                        .border_color(if day.held_focused {
                            theme.accent
                        } else {
                            theme.border
                        })
                        .when(day.held_focused, |this| this.bg(theme.selected))
                        .text_size(px(11.0))
                        .text_color(if day.held_count == 0 {
                            theme.muted
                        } else {
                            theme.text
                        })
                        .child(held),
                )
                .child(meta(theme, tf("WIP {} / {}", &[&day.wip.0, &day.wip.1]))),
        )
}

fn timeline(theme: Theme, day: &DayViewModel) -> impl IntoElement {
    let mut panel = div()
        .id("day-timeline")
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .overflow_y_scroll()
        .px(px(GUTTER))
        .pt(px(6.0))
        .pb(px(24.0))
        .gap(px(8.0));
    if day.timeline.blocks.is_empty() {
        panel = panel.child(
            div()
                .p(px(20.0))
                .text_size(px(12.5))
                .text_color(theme.muted)
                .child(t("No blocks today. Press n to add the afternoon block.")),
        );
    } else {
        let selected = day.selected_block;
        let task_cursor = (!day.held_focused).then_some(day.selected_task).flatten();
        for (index, block) in day.timeline.blocks.iter().enumerate() {
            let block_selected = selected == Some(block.id);
            panel = panel.child(block_card(
                theme,
                block,
                index,
                block_selected,
                block_selected.then_some(task_cursor).flatten(),
            ));
        }
    }
    panel
}

fn block_card(
    theme: Theme,
    block: &DayBlockRow,
    index: usize,
    selected: bool,
    selected_task: Option<tally_core::TaskId>,
) -> impl IntoElement {
    let mut card = div()
        .id(("day-block", index))
        .p(px(16.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(if selected { theme.accent } else { theme.border })
        .when(selected, |this| this.bg(theme.selected))
        .when(!selected, |this| this.bg(theme.surface))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_baseline()
                .justify_between()
                .gap(px(12.0))
                .child(section_title(theme, block.label.clone()))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(theme.muted)
                        .child(format!("{} / {} min", block.used_min, block.capacity_min)),
                ),
        );
    if block.items.is_empty() {
        card = card.child(
            div()
                .text_size(px(12.0))
                .text_color(theme.muted)
                .child(t("Nothing planned or proposed.")),
        );
    } else {
        for (item_index, item) in block.items.iter().enumerate() {
            let task_selected =
                !item.proposed && selected_task.is_some_and(|task| task == item.task_id);
            card = card.child(item_row(theme, item, item_index, task_selected));
        }
    }
    card
}

fn item_row(theme: Theme, item: &DayItemRow, index: usize, selected: bool) -> impl IntoElement {
    let mut row = draggable_task(
        div().id(("day-item", index)),
        item.task_id,
        &item.title_spans,
        theme,
    )
    .flex()
    .flex_col()
    .gap(px(2.0))
    .py(px(4.0))
    .px(px(8.0))
    .rounded(px(5.0))
    .when(selected, |this| this.bg(theme.hover))
    .child(
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .w(px(2.0))
                    .h(px(14.0))
                    .rounded_full()
                    .when(item.proposed, |this| this.bg(theme.accent))
                    .when(!item.proposed, |this| this.bg(theme.faint))
                    .when(selected, |this| this.bg(theme.accent)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .child(styled_inline(
                        &item.title_spans,
                        TextLook::title(theme, theme.text),
                    )),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(theme.muted)
                    .child(format!("{} min", item.minutes)),
            )
            .child(
                div()
                    .text_size(px(10.0))
                    .text_color(theme.faint)
                    .child(if item.proposed {
                        t("proposed")
                    } else {
                        t("planned")
                    }),
            ),
    );
    if !item.explanation.is_empty() {
        row = row.child(
            div()
                .pl(px(12.0))
                .text_size(px(11.5))
                .text_color(theme.muted)
                .child(planning_explanation(&item.explanation)),
        );
    }
    row
}

fn unplanned_column(theme: Theme, day: &DayViewModel) -> impl IntoElement {
    let count = day.timeline.unplanned.len();
    let mut column = div()
        .id("day-unplanned")
        .flex()
        .flex_col()
        .w(px(UNPLANNED_WIDTH))
        .flex_shrink_0()
        .border_l_1()
        .border_color(theme.border)
        .bg(theme.panel)
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .items_baseline()
                .justify_between()
                .px(px(18.0))
                .pt(px(18.0))
                .pb(px(12.0))
                .child(label(theme, t("Not planned")))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(theme.faint)
                        .child(count.to_string()),
                ),
        );
    if day.timeline.unplanned.is_empty() {
        column = column.child(
            div()
                .px(px(18.0))
                .pb(px(12.0))
                .text_size(px(12.0))
                .text_color(theme.muted)
                .child(t("Every candidate fits today.")),
        );
    } else {
        for (index, item) in day.timeline.unplanned.iter().enumerate() {
            column = column.child(unplanned_row(theme, item, index));
        }
    }
    column
}

fn unplanned_row(theme: Theme, item: &DayItemRow, index: usize) -> impl IntoElement {
    draggable_task(
        div().id(("day-unplanned-row", index)),
        item.task_id,
        &item.title_spans,
        theme,
    )
    .flex()
    .flex_col()
    .gap(px(2.0))
    .px(px(18.0))
    .py(px(10.0))
    .border_b_1()
    .border_color(theme.border)
    .child(
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .child(styled_inline(
                        &item.title_spans,
                        TextLook::title(theme, theme.text),
                    )),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(theme.muted)
                    .child(format!("{} min", item.minutes)),
            ),
    )
    .child(
        div()
            .text_size(px(11.0))
            .text_color(theme.muted)
            .child(planning_explanation(&item.explanation)),
    )
}

fn held_column(theme: Theme, day: &DayViewModel) -> impl IntoElement {
    let count = day.held.len();
    let mut column = div()
        .id("day-held")
        .flex()
        .flex_col()
        .w(px(HELD_WIDTH))
        .flex_shrink_0()
        .border_l_1()
        .border_color(theme.border)
        .bg(theme.panel)
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .items_baseline()
                .justify_between()
                .px(px(18.0))
                .pt(px(18.0))
                .pb(px(12.0))
                .child(label(theme, t("Held")))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(theme.faint)
                        .child(count.to_string()),
                ),
        );
    if day.held.is_empty() {
        column = column.child(
            div()
                .px(px(18.0))
                .text_size(px(12.0))
                .text_color(theme.muted)
                .child(t("Nothing held. Urgent arrivals wait here.")),
        );
    } else {
        for (index, row) in day.held.iter().enumerate() {
            column = column.child(held_row(
                theme,
                row,
                index,
                day.selected_held == Some(row.id),
            ));
        }
    }
    if let Some((_, preview)) = day.held_preview.as_ref() {
        column = column.child(held_preview_box(theme, day, preview));
    }
    column
}

fn held_preview_box(theme: Theme, day: &DayViewModel, preview: &SwapPreview) -> impl IntoElement {
    let target = day
        .timeline
        .blocks
        .iter()
        .find(|block| block.id == preview.block_id)
        .map_or_else(
            || t("an open block").to_owned(),
            |block| block.label.clone(),
        );
    let cost = if preview.freed_min > 0 {
        tf("Frees {} min", &[&preview.freed_min])
    } else {
        t("fits without displacing").to_owned()
    };
    let mut panel = div()
        .mx(px(14.0))
        .mt(px(10.0))
        .mb(px(14.0))
        .p(px(14.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(theme.accent)
        .bg(theme.selected)
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(section_title(theme, tf("Swap into {}", &[&target])))
        .child(
            div()
                .text_size(px(11.5))
                .text_color(theme.muted)
                .child(cost),
        );
    for (index, row) in day.held_preview_rows.iter().enumerate() {
        let next = row
            .next_fit
            .and_then(|id| {
                day.timeline
                    .blocks
                    .iter()
                    .find(|block| block.id == id)
                    .map(|block| block.label.clone())
            })
            .unwrap_or_else(|| t("no fit").to_owned());
        panel = panel.child(
            draggable_task(
                div().id(("day-held-preview", index)),
                row.task_id,
                &row.title_spans,
                theme,
            )
            .flex()
            .flex_col()
            .gap(px(1.0))
            .child(div().text_size(px(12.5)).truncate().child(styled_inline(
                &row.title_spans,
                TextLook::title(theme, theme.text),
            )))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(theme.muted)
                    .child(format!("{} min → {next}", row.minutes)),
            ),
        );
    }
    panel.child(
        div()
            .text_size(px(10.5))
            .text_color(theme.muted)
            .child(t("s confirm swap · esc cancel")),
    )
}

fn held_row(theme: Theme, row: &HeldRow, index: usize, selected: bool) -> impl IntoElement {
    draggable_task(
        div().id(("day-held-row", index)),
        row.task_id,
        &row.title_spans,
        theme,
    )
    .mx(px(14.0))
    .mb(px(8.0))
    .p(px(12.0))
    .rounded(px(8.0))
    .border_1()
    .border_color(if selected { theme.accent } else { theme.border })
    .when(selected, |this| this.bg(theme.selected))
    .when(!selected, |this| this.bg(theme.surface))
    .flex()
    .flex_col()
    .gap(px(3.0))
    .child(
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .child(styled_inline(
                        &row.title_spans,
                        TextLook::title(theme, theme.text),
                    )),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(theme.muted)
                    .child(row.action_label),
            ),
    )
    .child(
        div()
            .text_size(px(11.0))
            .text_color(theme.muted)
            .child(row.detail_label.clone()),
    )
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

fn footer(theme: Theme, day: &DayViewModel) -> impl IntoElement {
    let hints: &[&str] = if day.held_focused {
        &HELD_FOOTER_HINTS
    } else {
        &DAY_FOOTER_HINTS
    };
    let mut bar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(14.0))
        .px(px(GUTTER))
        .py(px(10.0))
        .border_t_1()
        .border_color(theme.border)
        .text_size(px(10.5))
        .text_color(theme.faint);
    for hint in hints {
        bar = bar.child(planning_hint(hint));
    }
    bar
}

/// Translates the fixed planning footer vocabulary, preserving unknown hints.
pub(crate) fn planning_hint(hint: &'static str) -> &'static str {
    match hint {
        "h l week" => t("h l week"),
        "j k day" => t("j k day"),
        "↵ open day" => t("↵ open day"),
        "t today" => t("t today"),
        "esc list" => t("esc list"),
        "read-only" => t("read-only"),
        "p project" => t("p project"),
        "↵ day" => t("↵ day"),
        "j k project" => t("j k project"),
        "↵ focus" => t("↵ focus"),
        "j k waiting work" => t("j k waiting work"),
        "r resume" => t("r resume"),
        "p chase +2wd" => t("p chase +2wd"),
        "a accept all" => t("a accept all"),
        "↵ accept block" => t("↵ accept block"),
        "[ ] block" => t("[ ] block"),
        "j k task" => t("j k task"),
        "u unplan" => t("u unplan"),
        "t kind" => t("t kind"),
        "c commit" => t("c commit"),
        "n new block" => t("n new block"),
        "d delete" => t("d delete"),
        "h held" => t("h held"),
        "⌘1 list" => t("⌘1 list"),
        "j k move" => t("j k move"),
        "s swap" => t("s swap"),
        "f defer" => t("f defer"),
        "x dismiss" => t("x dismiss"),
        "esc close" => t("esc close"),
        _ => hint,
    }
}

/// Localizes planner-generated explanations without changing the underlying data.
pub(crate) fn planning_explanation(text: &str) -> String {
    text.split(" · ")
        .map(|part| {
            let fixed = match part {
                "deadline overdue" => Some(t("deadline overdue")),
                "deadline today" => Some(t("deadline today")),
                "due today" => Some(t("due today")),
                "due date passed" => Some(t("due date passed")),
                "project focus" => Some(t("project focus")),
                "snoozed less than a day ago" => Some(t("snoozed less than a day ago")),
                "snoozed over a day ago" => Some(t("snoozed over a day ago")),
                _ => None,
            };
            if let Some(value) = fixed {
                return value.to_owned();
            }
            for prefix in [
                "deadline in ",
                "due in ",
                "project idle for ",
                "active for ",
            ] {
                if let Some(n) = part
                    .strip_prefix(prefix)
                    .and_then(|s| s.strip_suffix(" days").or_else(|| s.strip_suffix(" day")))
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    // Preserve the planner's exact English text.
                    return if lang() == Lang::En {
                        part.to_owned()
                    } else {
                        match prefix {
                            "deadline in " => {
                                tn(n, "{} day until deadline", "{} days until deadline")
                            }
                            "due in " => tn(n, "{} day until due", "{} days until due"),
                            "project idle for " => {
                                tn(n, "{} day project idle", "{} days project idle")
                            }
                            _ => tn(n, "{} day active", "{} days active"),
                        }
                    };
                }
            }
            part.to_owned()
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

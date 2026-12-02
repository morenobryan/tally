//! The big picture: every active project, the WIP meter, and this week's load.
//!
//! Counts and totals come from [`OverviewViewModel`]'s refresh cache.

use gpui::{IntoElement, ParentElement, ScrollHandle, Styled, div, prelude::*, px};

use crate::i18n::{Lang, lang, t, tf};
use crate::ui::day::planning_hint;
use crate::ui::theme::{GUTTER, Theme, label, meta, screen_title};
use crate::view_model::{OVERVIEW_FOOTER_HINTS, OverviewViewModel, ProjectRow};

/// Renders the overview screen.
pub(crate) fn overview_screen(
    theme: Theme,
    overview: &OverviewViewModel,
    scroll_handle: &ScrollHandle,
) -> impl IntoElement {
    let screen = div()
        .flex()
        .flex_col()
        .size_full()
        .child(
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
                        .gap(px(4.0))
                        .child(label(theme, t("All projects")))
                        .child(screen_title(theme, t("Overview"))),
                )
                .child(meta(
                    theme,
                    tf("WIP {} / {}", &[&overview.wip.0, &overview.wip.1]),
                )),
        )
        .child(summary(theme, overview));
    let mut table = div()
        .id("overview-table")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .px(px(GUTTER))
        .pt(px(4.0))
        .overflow_y_scroll()
        .track_scroll(scroll_handle);
    table = table.child(table_header(theme));
    if overview.rows.is_empty() {
        table = table.child(
            div()
                .py(px(24.0))
                .text_size(px(12.0))
                .text_color(theme.muted)
                .child(t("No active projects.")),
        );
    } else {
        for (index, row) in overview.rows.iter().enumerate() {
            table = table.child(project_row(
                theme,
                row,
                index,
                overview.selected == Some(row.project),
            ));
        }
    }
    screen.child(table).child(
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
            .children(OVERVIEW_FOOTER_HINTS.map(planning_hint)),
    )
}

fn summary(theme: Theme, overview: &OverviewViewModel) -> impl IntoElement {
    div()
        .flex()
        .flex_wrap()
        .items_baseline()
        .gap(px(28.0))
        .px(px(GUTTER))
        .pb(px(16.0))
        .text_size(px(12.0))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(8.0))
                .child(label(theme, t("This week")))
                .child(div().text_color(theme.text).child(week_summary(overview))),
        )
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(8.0))
                .child(label(theme, t("Unscheduled")))
                .child(
                    div()
                        .text_color(theme.text)
                        .child(overview.unscheduled.to_string()),
                ),
        )
}

fn table_header(theme: Theme) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(16.0))
        .py(px(6.0))
        .border_b_1()
        .border_color(theme.border)
        .text_size(px(9.5))
        .text_color(theme.faint)
        .child(div().flex_1().child(t("Project").to_uppercase()))
        .child(div().w(px(56.0)).child(t("Open").to_uppercase()))
        .child(div().w(px(64.0)).child(t("Overdue").to_uppercase()))
        .child(
            div()
                .w(px(100.0))
                .flex_shrink_0()
                .child(t("Waiting").to_uppercase()),
        )
}

fn project_row(theme: Theme, row: &ProjectRow, index: usize, selected: bool) -> impl IntoElement {
    div()
        .id(("overview-row", index))
        .flex()
        .items_center()
        .gap(px(16.0))
        .h(px(38.0))
        .pl(px(8.0))
        .pr(px(2.0))
        .rounded(px(5.0))
        .when(selected, |this| this.bg(theme.selected))
        .when(!selected, |this| {
            this.hover(move |this| this.bg(theme.hover))
        })
        .text_size(px(12.5))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(if selected {
                    theme.selected_text
                } else {
                    theme.text
                })
                .child(row.name.clone()),
        )
        .child(
            div()
                .w(px(56.0))
                .text_color(theme.muted)
                .child(row.open.to_string()),
        )
        .child(
            div()
                .w(px(64.0))
                .text_color(if row.overdue > 0 {
                    theme.danger
                } else {
                    theme.faint
                })
                .child(row.overdue.to_string()),
        )
        .child(
            div()
                .w(px(100.0))
                .flex_shrink_0()
                .text_color(if row.waiting > 0 {
                    theme.text
                } else {
                    theme.faint
                })
                .child(row.waiting.to_string()),
        )
}

fn week_summary(overview: &OverviewViewModel) -> String {
    let args: &[&dyn std::fmt::Display] = &[
        &overview.week.committed_min,
        &overview.week.flexible_min,
        &overview.week.block_count,
    ];
    let count = overview.week.block_count;
    if count == 1 || (lang() == Lang::PtBr && count == 0) {
        tf("{} min committed · {} min flexible · {} block", args)
    } else {
        tf("{} min committed · {} min flexible · {} blocks", args)
    }
}

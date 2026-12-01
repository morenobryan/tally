//! The big picture: every active project, the WIP meter, and this week's load.
//!
//! Counts and totals come from [`OverviewViewModel`]'s refresh cache.

use gpui::{IntoElement, ParentElement, ScrollHandle, Styled, div, prelude::*, px};

use crate::ui::theme::Theme;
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
                .items_baseline()
                .justify_between()
                .px_4()
                .py_3()
                .border_b_1()
                .border_color(theme.border)
                .child(div().text_xl().child("Overview"))
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted)
                        .child(format!("WIP {} / {}", overview.wip.0, overview.wip.1)),
                ),
        )
        .child(summary(theme, overview));
    let mut table = div()
        .id("overview-table")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .px_4()
        .py_2()
        .overflow_y_scroll()
        .track_scroll(scroll_handle);
    table = table.child(table_header(theme));
    if overview.rows.is_empty() {
        table = table.child(
            div()
                .py_4()
                .text_sm()
                .text_color(theme.muted)
                .child("No active projects."),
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
            .gap_4()
            .px_4()
            .py_2()
            .border_t_1()
            .border_color(theme.border)
            .text_sm()
            .text_color(theme.muted)
            .children(OVERVIEW_FOOTER_HINTS.map(str::to_owned)),
    )
}

fn summary(theme: Theme, overview: &OverviewViewModel) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_6()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .text_sm()
        .child(
            div()
                .flex()
                .gap_2()
                .child(div().text_color(theme.muted).child("This week"))
                .child(format!(
                    "{} min committed · {} min flexible · {} blocks",
                    overview.week.committed_min,
                    overview.week.flexible_min,
                    overview.week.block_count
                )),
        )
        .child(
            div()
                .flex()
                .gap_2()
                .child(div().text_color(theme.muted).child("Unscheduled active"))
                .child(overview.unscheduled.to_string()),
        )
}

fn table_header(theme: Theme) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_4()
        .px_2()
        .py_1()
        .border_b_1()
        .border_color(theme.border)
        .text_sm()
        .text_color(theme.muted)
        .child(div().flex_1().child("Project"))
        .child(div().w(px(64.0)).child("Open"))
        .child(div().w(px(64.0)).child("Overdue"))
        .child(div().w(px(64.0)).child("Waiting"))
}

fn project_row(theme: Theme, row: &ProjectRow, index: usize, selected: bool) -> impl IntoElement {
    div()
        .id(("overview-row", index))
        .flex()
        .items_center()
        .gap_4()
        .px_2()
        .py_2()
        .rounded_sm()
        .border_1()
        .border_color(if selected { theme.accent } else { theme.border })
        .when(selected, |this| this.bg(theme.selected))
        .child(div().flex_1().min_w_0().truncate().child(row.name.clone()))
        .child(div().w(px(64.0)).child(row.open.to_string()))
        .child(
            div()
                .w(px(64.0))
                .text_color(if row.overdue > 0 {
                    theme.danger
                } else {
                    theme.muted
                })
                .child(row.overdue.to_string()),
        )
        .child(
            div()
                .w(px(64.0))
                .text_color(if row.waiting > 0 {
                    theme.priority_2
                } else {
                    theme.muted
                })
                .child(row.waiting.to_string()),
        )
}

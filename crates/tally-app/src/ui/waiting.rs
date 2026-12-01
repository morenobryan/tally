//! The Waiting screen: delegated work grouped by person and its chase state.
//!
//! Rows and headers come from [`WaitingViewModel`]'s refresh cache; rendering
//! never scans the controller.

use gpui::{IntoElement, ParentElement, ScrollHandle, Styled, div, prelude::*, px};
use tally_core::LocalDate;

use crate::ui::theme::Theme;
use crate::view_model::{WAITING_FOOTER_HINTS, WaitingRow, WaitingViewModel};

/// Renders the Waiting screen.
pub(crate) fn waiting_screen(
    theme: Theme,
    waiting: &WaitingViewModel,
    today: LocalDate,
    scroll_handle: &ScrollHandle,
) -> impl IntoElement {
    let due = waiting.rows.iter().filter(|row| row.due).count();
    let screen = div().flex().flex_col().size_full().child(
        div()
            .flex()
            .items_baseline()
            .justify_between()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(theme.border)
            .child(div().text_xl().child("Waiting"))
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted)
                    .child(format!("{} waiting · {due} due", waiting.rows.len())),
            ),
    );
    let mut list = div()
        .id("waiting-list")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .px_4()
        .py_2()
        .overflow_y_scroll()
        .track_scroll(scroll_handle);
    if waiting.rows.is_empty() {
        list = list.child(
            div()
                .py_4()
                .text_sm()
                .text_color(theme.muted)
                .child("No waiting work."),
        );
    } else {
        let mut previous_person: Option<&str> = None;
        for (index, row) in waiting.rows.iter().enumerate() {
            if previous_person != Some(row.person.as_str()) {
                let count = waiting.person_count(&row.person);
                list = list.child(person_header(theme, &row.person, count.total));
                previous_person = Some(row.person.as_str());
            }
            list = list.child(waiting_row(
                theme,
                row,
                index,
                today,
                waiting.selected == Some(row.task_id),
            ));
        }
    }
    screen.child(list).child(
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
            .children(WAITING_FOOTER_HINTS.map(str::to_owned)),
    )
}

/// Renders one person's heading, with how many of their tasks are waiting.
fn person_header(theme: Theme, person: &str, count: u32) -> impl IntoElement {
    div()
        .flex()
        .items_baseline()
        .justify_between()
        .px_2()
        .pt_3()
        .pb_1()
        .border_b_1()
        .border_color(theme.border)
        .child(div().text_sm().child(person.to_owned()))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted)
                .child(format!("{count} waiting")),
        )
}

/// Renders one waiting task with its age and chase date.
fn waiting_row(
    theme: Theme,
    row: &WaitingRow,
    index: usize,
    today: LocalDate,
    selected: bool,
) -> impl IntoElement {
    let (chase, chase_color) = row.chase_on.map_or_else(
        || ("no chase date".to_owned(), theme.muted),
        |chase_on| match chase_on.cmp(&today) {
            std::cmp::Ordering::Less => (format!("chase {chase_on} · overdue"), theme.danger),
            std::cmp::Ordering::Equal => ("chase today".to_owned(), theme.priority_2),
            std::cmp::Ordering::Greater => (format!("chase {chase_on}"), theme.muted),
        },
    );
    div()
        .id(("waiting-row", index))
        .flex()
        .items_center()
        .gap_4()
        .px_2()
        .py_2()
        .rounded_sm()
        .when(selected, |this| this.bg(theme.selected))
        .child(div().flex_1().min_w_0().truncate().child(row.title.clone()))
        .child(
            div()
                .w(px(90.0))
                .text_sm()
                .text_color(theme.muted)
                .child(format!("{}d waiting", row.days_waiting)),
        )
        .child(
            div()
                .w(px(190.0))
                .text_sm()
                .text_color(chase_color)
                .child(chase),
        )
}

//! The Waiting screen: delegated work grouped by person and its chase state.
//!
//! Rows and headers come from [`WaitingViewModel`]'s refresh cache; rendering
//! never scans the controller.

use crate::ui::markdown::{TextLook, styled_inline};
use gpui::{IntoElement, ParentElement, ScrollHandle, Styled, div, prelude::*, px};
use tally_core::LocalDate;

use crate::ui::theme::{GUTTER, Theme, label, meta, screen_title, section_title};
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
                    .child(label(theme, "Delegated"))
                    .child(screen_title(theme, "Waiting")),
            )
            .child(meta(
                theme,
                format!("{} waiting · {due} due", waiting.rows.len()),
            )),
    );
    let mut list = div()
        .id("waiting-list")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .px(px(GUTTER))
        .overflow_y_scroll()
        .track_scroll(scroll_handle);
    if waiting.rows.is_empty() {
        list = list.child(
            div()
                .py(px(24.0))
                .text_size(px(12.0))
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
            .gap(px(18.0))
            .px(px(GUTTER))
            .py(px(10.0))
            .border_t_1()
            .border_color(theme.border)
            .text_size(px(11.0))
            .text_color(theme.faint)
            .children(WAITING_FOOTER_HINTS.map(str::to_owned)),
    )
}

/// Renders one person's heading, with how many of their tasks are waiting.
fn person_header(theme: Theme, person: &str, count: u32) -> impl IntoElement {
    div()
        .flex()
        .items_baseline()
        .justify_between()
        .gap(px(12.0))
        .pt(px(20.0))
        .pb(px(6.0))
        .border_b_1()
        .border_color(theme.border)
        .child(section_title(theme, person.to_owned()))
        .child(
            div()
                .text_size(px(10.5))
                .text_color(theme.faint)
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
            std::cmp::Ordering::Equal => ("chase today".to_owned(), theme.text),
            std::cmp::Ordering::Greater => (format!("chase {chase_on}"), theme.muted),
        },
    );
    div()
        .id(("waiting-row", index))
        .flex()
        .items_center()
        .gap(px(16.0))
        .h(px(40.0))
        .pl(px(8.0))
        .pr(px(2.0))
        .rounded(px(5.0))
        .when(selected, |this| this.bg(theme.selected))
        .when(!selected, |this| {
            this.hover(move |this| this.bg(theme.hover))
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.0))
                .text_color(if selected {
                    theme.selected_text
                } else {
                    theme.text
                })
                .child(styled_inline(
                    &row.title_spans,
                    TextLook::title(
                        theme,
                        if selected {
                            theme.selected_text
                        } else {
                            theme.text
                        },
                    ),
                )),
        )
        .child(
            div()
                .w(px(90.0))
                .text_size(px(11.0))
                .text_color(theme.muted)
                .child(format!("{}d waiting", row.days_waiting)),
        )
        .child(
            div()
                .w(px(190.0))
                .text_size(px(11.0))
                .text_color(chase_color)
                .child(chase),
        )
}

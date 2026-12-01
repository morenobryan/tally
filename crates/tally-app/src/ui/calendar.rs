//! The read-only week calendar: seven days, their blocks, and open counts.
//!
//! Every column, bar, and count comes from [`CalendarViewModel`]'s cache. The
//! screen never reads the controller and never offers drag or drop; moving work
//! stays in the Day view.

use gpui::{IntoElement, ParentElement, Rgba, Styled, div, prelude::*};
use jiff::ToSpan as _;
use jiff::civil::Weekday;
use tally_core::{BlockKind, Flexibility, LocalDate};

use crate::ui::theme::Theme;
use crate::view_model::{CALENDAR_FOOTER_HINTS, CalendarDay, CalendarViewModel};

/// Renders the calendar week.
pub(crate) fn calendar_screen(theme: Theme, calendar: &CalendarViewModel) -> impl IntoElement {
    let last = calendar.week_start.saturating_add(6.days());
    let screen = div().flex().flex_col().size_full().child(
        div()
            .flex()
            .items_baseline()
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
                    .child(div().text_xl().child("Calendar"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted)
                            .child(format!("{} – {}", calendar.week_start, last)),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted)
                    .child("read-only · move blocks in Day"),
            ),
    );
    let mut week = div().flex().flex_row().flex_1().min_h_0().gap_2().p_3();
    for (index, day) in calendar.days.iter().enumerate() {
        week = week.child(day_column(
            theme,
            day,
            index,
            day.date == calendar.selected_date(),
        ));
    }
    screen.child(week).child(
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
            .children(CALENDAR_FOOTER_HINTS.map(str::to_owned)),
    )
}

fn day_column(
    theme: Theme,
    day: &CalendarDay,
    day_index: usize,
    selected: bool,
) -> impl IntoElement {
    let border = if selected {
        theme.accent
    } else if day.is_today {
        theme.priority_2
    } else {
        theme.border
    };
    let column = div()
        .id(("calendar-day", day_index))
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .rounded_sm()
        .border_1()
        .border_color(border)
        .when(selected, |this| this.bg(theme.selected))
        .when(!selected && day.is_today, |this| this.bg(theme.hover))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .px_2()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_sm().child(weekday_label(day.date)))
                        .when(day.is_today, |this| {
                            this.child(div().text_sm().text_color(theme.priority_2).child("today"))
                        }),
                )
                .child(div().text_lg().child(format!(
                    "{:02}-{:02}",
                    day.date.month(),
                    day.date.day()
                ))),
        );
    let mut bars = div()
        .id(("calendar-bars", day_index))
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .flex_1()
        .overflow_y_scroll();
    if day.blocks.is_empty() {
        bars = bars.child(div().text_sm().text_color(theme.muted).child("No blocks"));
    } else {
        for (bar_index, block) in day.blocks.iter().enumerate() {
            bars = bars.child(block_bar(theme, block, bar_index, day_index));
        }
    }
    column.child(bars).child(
        div()
            .px_2()
            .py_2()
            .border_t_1()
            .border_color(theme.border)
            .text_sm()
            .text_color(if day.open_count > 0 {
                theme.text
            } else {
                theme.muted
            })
            .child(format!(
                "{} open · {} {}",
                day.open_count,
                day.block_count,
                if day.block_count == 1 {
                    "block"
                } else {
                    "blocks"
                }
            )),
    )
}

fn block_bar(
    theme: Theme,
    block: &crate::view_model::CalendarBlock,
    index: usize,
    day_index: usize,
) -> impl IntoElement {
    div()
        .id((
            "calendar-bar",
            day_index.saturating_mul(100).saturating_add(index),
        ))
        .flex()
        .items_center()
        .gap_1()
        .rounded_sm()
        .bg(theme.hover)
        .overflow_hidden()
        .child(
            div()
                .w(gpui::px(3.0))
                .h(gpui::px(18.0))
                .bg(kind_color(theme, block.kind)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .px_1()
                .text_sm()
                .child(format!(
                    "{}–{} {}·{}",
                    minutes(block.start_min),
                    minutes(block.end_min),
                    kind_letter(block.kind),
                    flex_letter(block.flexibility),
                )),
        )
}

fn weekday_label(date: LocalDate) -> &'static str {
    match date.weekday() {
        Weekday::Monday => "Mon",
        Weekday::Tuesday => "Tue",
        Weekday::Wednesday => "Wed",
        Weekday::Thursday => "Thu",
        Weekday::Friday => "Fri",
        Weekday::Saturday => "Sat",
        Weekday::Sunday => "Sun",
    }
}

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

const fn kind_letter(kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Deep => "D",
        BlockKind::Reactive => "R",
        BlockKind::Admin => "A",
    }
}

const fn flex_letter(flexibility: Flexibility) -> &'static str {
    match flexibility {
        Flexibility::Committed => "C",
        Flexibility::Flexible => "F",
    }
}

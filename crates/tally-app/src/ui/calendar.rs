//! The read-only week calendar: seven days, their blocks, and open counts.
//!
//! Every column, bar, and count comes from [`CalendarViewModel`]'s cache. The
//! screen never reads the controller and never offers drag or drop; moving work
//! stays in the Day view.

use gpui::{IntoElement, ParentElement, Rgba, Styled, div, prelude::*, px};
use jiff::ToSpan as _;
use jiff::civil::Weekday;
use tally_core::{BlockKind, LocalDate};

use crate::ui::theme::{GUTTER, Theme, label, meta, screen_title, short_date};
use crate::view_model::{CALENDAR_FOOTER_HINTS, CalendarDay, CalendarViewModel};

/// Renders the calendar week.
pub(crate) fn calendar_screen(theme: Theme, calendar: &CalendarViewModel) -> impl IntoElement {
    let last = calendar.week_start.saturating_add(6.days());
    let screen = div().flex().flex_col().size_full().child(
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
                    .child(label(
                        theme,
                        format!("{} – {}", short_date(calendar.week_start), short_date(last)),
                    ))
                    .child(screen_title(theme, "Calendar")),
            )
            .child(meta(theme, "read-only · move blocks in Day")),
    );
    let mut week = div()
        .flex()
        .flex_row()
        .flex_1()
        .min_h_0()
        .gap(px(10.0))
        .px(px(GUTTER))
        .pb(px(18.0));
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
            .gap(px(18.0))
            .px(px(GUTTER))
            .py(px(10.0))
            .border_t_1()
            .border_color(theme.border)
            .text_size(px(11.0))
            .text_color(theme.faint)
            .children(CALENDAR_FOOTER_HINTS.map(str::to_owned)),
    )
}

fn day_column(
    theme: Theme,
    day: &CalendarDay,
    day_index: usize,
    selected: bool,
) -> impl IntoElement {
    let column = div()
        .id(("calendar-day", day_index))
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .rounded(px(8.0))
        .border_1()
        .border_color(if selected { theme.accent } else { theme.border })
        .when(selected, |this| this.bg(theme.selected))
        .when(!selected, |this| this.bg(theme.surface))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .px(px(12.0))
                .pt(px(12.0))
                .pb(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(9.5))
                                .text_color(theme.muted)
                                .child(weekday_label(day.date).to_uppercase()),
                        )
                        .when(day.is_today, |this| {
                            this.child(div().size(px(5.0)).rounded_full().bg(theme.accent))
                        }),
                )
                .child(
                    div()
                        .font_family(crate::ui::theme::SERIF)
                        .text_size(px(19.0))
                        .text_color(if day.is_today {
                            theme.text
                        } else {
                            theme.muted
                        })
                        .child(format!(
                            "{} {}",
                            month_label(day.date.month()),
                            day.date.day()
                        )),
                ),
        );
    let mut bars = div()
        .id(("calendar-bars", day_index))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .px(px(8.0))
        .pb(px(8.0))
        .flex_1()
        .overflow_y_scroll();
    if day.blocks.is_empty() {
        bars = bars.child(
            div()
                .px(px(4.0))
                .text_size(px(11.0))
                .text_color(theme.faint)
                .child("No blocks"),
        );
    } else {
        for (bar_index, block) in day.blocks.iter().enumerate() {
            bars = bars.child(block_bar(theme, block, bar_index, day_index));
        }
    }
    column.child(bars).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .px(px(12.0))
            .py(px(8.0))
            .border_t_1()
            .border_color(theme.border)
            .text_size(px(10.0))
            .text_color(if day.open_count > 0 {
                theme.text
            } else {
                theme.faint
            })
            .child(div().child(format!("{} open", day.open_count)))
            .child(
                div()
                    .text_color(theme.faint)
                    .child(format!("{} blocks", day.block_count)),
            ),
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
        .gap(px(6.0))
        .rounded(px(4.0))
        .bg(theme.hover)
        .overflow_hidden()
        .child(
            div()
                .w(px(2.0))
                .h(px(16.0))
                .bg(kind_color(theme, block.kind)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .pr(px(4.0))
                .text_size(px(10.5))
                .text_color(theme.muted)
                .child(minutes(block.start_min)),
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

const fn month_label(month: i8) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    }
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

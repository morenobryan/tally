//! Calendar exports over seeded temporary dev vaults.

use super::*;
use crate::screens::shell::BridgeAppMode;
use crate::session::tests::open_seeded;

#[test]
fn entering_the_calendar_shows_todays_week_with_labels() {
    let (_temp, session) = open_seeded(300);
    let shell = session.shell_show(BridgeAppMode::Calendar);
    assert_eq!(shell.mode, BridgeAppMode::Calendar);
    let week = session.calendar_snapshot();
    assert_eq!(week.columns.len(), 7);
    assert!(week.following);
    assert_eq!(week.selected_date, shell.today);
    let today: Vec<_> = week.columns.iter().filter(|day| day.is_today).collect();
    assert_eq!(today.len(), 1);
    assert_eq!(today[0].date, shell.today);
    assert_eq!(week.columns[0].date, week.week_start);
    let weekdays: Vec<_> = week
        .columns
        .iter()
        .map(|day| day.weekday_label.as_str())
        .collect();
    assert_eq!(weekdays, ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]);
    assert!(week.week_label.contains(" – "), "{}", week.week_label);
    assert!(
        week.columns
            .iter()
            .all(|day| !day.month_day_label.is_empty())
    );
    for day in &week.columns {
        assert_eq!(day.block_count as usize, day.bars.len());
    }
    // The cache matches a fresh rebuild.
    assert_eq!(session.calendar_refresh(), week);
}

#[test]
fn calendar_keys_return_outcomes_and_the_window_navigates() {
    let (_temp, session) = open_seeded(40);
    let shell = session.shell_show(BridgeAppMode::Calendar);
    let first = session.calendar_snapshot();

    assert_eq!(
        session.calendar_send(CalendarCommand::NextWeek, false),
        CalendarOutcome::Changed
    );
    let moved = session.calendar_snapshot();
    assert_ne!(moved.week_start, first.week_start);
    assert!(!moved.following);
    assert_eq!(
        session.calendar_send(CalendarCommand::PrevDay, true),
        CalendarOutcome::SelectionChanged
    );
    assert_eq!(
        session.calendar_send(CalendarCommand::Open, true),
        CalendarOutcome::Ignored,
        "a held ↵ fires once"
    );
    let CalendarOutcome::OpenDay { date } = session.calendar_send(CalendarCommand::Open, false)
    else {
        panic!("↵ asks to open a day");
    };
    assert_eq!(date, session.calendar_snapshot().selected_date);
    assert_eq!(
        session.shell_snapshot().mode,
        BridgeAppMode::Calendar,
        "sending never navigates"
    );

    session.calendar_open_day(date.clone());
    assert_eq!(session.shell_snapshot().mode, BridgeAppMode::Day);
    let (day, follows) = session
        .run(|state| {
            (
                iso_date(state.shell.day.date),
                state.shell.day.follows_today,
            )
        })
        .unwrap();
    assert_eq!(day, date);
    assert!(!follows, "another date is pinned");

    session.shell_show(BridgeAppMode::Calendar);
    assert_eq!(
        session.calendar_snapshot().week_start,
        first.week_start,
        "re-entering follows today again"
    );
    assert_eq!(
        session.calendar_send(CalendarCommand::Escape, false),
        CalendarOutcome::Leave
    );
    session.calendar_open_day(shell.today);
    assert!(session.run(|state| state.shell.day.follows_today).unwrap());
}

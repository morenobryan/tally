//! The Waiting screen's chase states and its key handling through the shell.

use super::*;
use crate::shell::AppMode;
use crate::test_support::{MovableClock, waiting_app, waiting_sidebar_count};
use crate::view_model::WaitingKey;
use tally_core::test_support::{date, ts_within};

#[test]
fn chase_states_compare_with_today() {
    let today = date(2026, 11, 25);
    assert_eq!(WaitingChase::of(None, today), WaitingChase::None);
    assert_eq!(
        WaitingChase::of(Some(date(2026, 11, 24)), today),
        WaitingChase::Overdue(date(2026, 11, 24))
    );
    assert_eq!(WaitingChase::of(Some(today), today), WaitingChase::Today);
    assert_eq!(
        WaitingChase::of(Some(date(2026, 11, 27)), today),
        WaitingChase::Upcoming(date(2026, 11, 27))
    );
}

#[test]
fn rows_turn_overdue_after_a_date_wake() {
    let day1 = date(2026, 11, 25);
    let day2 = date(2026, 11, 26);
    let clock = MovableClock::at(day1);
    let (mut app, _dir, _) = waiting_app(clock.clone(), day1, AppMode::Waiting);
    assert_eq!(app.waiting_chases(), [WaitingChase::Today]);
    assert_eq!(app.waiting_due_count(), 1);

    clock.advance(ts_within(day2, 0, 1), day2);
    app.check_wakes();
    assert_eq!(app.waiting_chases(), [WaitingChase::Overdue(day1)]);
    assert_eq!(app.waiting_due_count(), 1);
}

#[test]
fn push_moves_the_chase_and_rebuilds_the_sidebar() {
    let day = date(2026, 11, 25);
    let (mut app, _dir, id) = waiting_app(MovableClock::at(day), day, AppMode::List);
    app.show_waiting();
    assert_eq!(waiting_sidebar_count(&app), (1, 1));

    app.handle_waiting(WaitingKey::Push);

    assert!(app.waiting.error().is_none());
    assert_eq!(
        app.waiting.selected,
        Some(id),
        "the pushed row stays selected"
    );
    // Wednesday plus two working days is Friday.
    assert_eq!(
        app.waiting_chases(),
        [WaitingChase::Upcoming(date(2026, 11, 27))]
    );
    assert_eq!(app.waiting_due_count(), 0);
    assert_eq!(waiting_sidebar_count(&app), (1, 0), "the due badge cleared");
}

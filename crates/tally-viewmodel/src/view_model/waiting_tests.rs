//! Tests for the waiting module.

use super::*;
use crate::view_model::test_support::{FIRST, fixture_task, local_noon, waiting_controller};
use tally_core::test_support::{FixedClock, MemSink, date, ts};
use tally_core::{Controller, ControllerSeed, Person, State, WipCap};

#[test]
fn waiting_rows_group_by_person_and_order_groups_by_earliest_chase() {
    let day = date(2026, 11, 25);
    let (controller, ids) = waiting_controller(day);
    let mut waiting = WaitingViewModel::new();
    waiting.refresh(&controller, day);

    assert_eq!(
        waiting
            .rows
            .iter()
            .map(|row| row.task_id)
            .collect::<Vec<_>>(),
        ids,
        "Sam's day-2 chase beats Priya's day-1 chase"
    );
    assert_eq!(
        waiting
            .rows
            .iter()
            .map(|row| row.person.as_str())
            .collect::<Vec<_>>(),
        ["Sam", "Sam", "Priya", "Priya"]
    );
    assert_eq!(
        waiting
            .rows
            .iter()
            .map(|row| row.days_waiting)
            .collect::<Vec<_>>(),
        [10, 1, 5, 2]
    );
    assert_eq!(
        waiting.rows.iter().map(|row| row.due).collect::<Vec<_>>(),
        [true, true, true, false],
        "chase today or earlier is due"
    );
    assert_eq!(waiting.selected, Some(ids[0]));
    assert_eq!(
        waiting.selected_display_index(),
        Some(1),
        "after Sam's header"
    );
    assert_eq!(
        waiting.person_count("Sam"),
        WaitingPersonCount { total: 2, due: 2 }
    );
    assert_eq!(
        waiting.person_count("Priya"),
        WaitingPersonCount { total: 2, due: 1 }
    );
}

#[test]
fn push_week_chases_in_one_week_and_keeps_the_selection() {
    let day = date(2026, 11, 25);
    let (mut controller, ids) = waiting_controller(day);
    let mut waiting = WaitingViewModel::new();
    waiting.refresh(&controller, day);
    waiting.selected = Some(ids[2]);

    let action = waiting.handle(WaitingKey::PushWeek, &mut controller, day);
    assert_eq!(action, WaitingAction::Changed);
    assert_eq!(
        controller.get(ids[2]).unwrap().chase_on,
        Some(date(2026, 12, 2)),
        "⇧p chases in seven calendar days"
    );
    assert_eq!(
        waiting.selected,
        Some(ids[2]),
        "the pushed task stays selected"
    );
    assert!(waiting.error().is_none());
}

#[test]
fn push_week_key_mapping_and_repeat() {
    assert_eq!(
        waiting_key_for("shift-p", false, false),
        Some(WaitingKey::PushWeek)
    );
    assert_eq!(waiting_key_for("shift-p", true, false), None);
    assert!(!WaitingKey::PushWeek.accepts_repeat());
}

#[test]
fn resume_removes_the_row_and_clamps_the_selection() {
    let day = date(2026, 11, 25);
    let (mut controller, ids) = waiting_controller(day);
    let mut waiting = WaitingViewModel::new();
    waiting.refresh(&controller, day);
    waiting.selected = Some(ids[1]);

    let action = waiting.handle(WaitingKey::Resume, &mut controller, day);
    assert_eq!(action, WaitingAction::Changed);
    assert_eq!(
        controller.get(ids[1]).unwrap().state,
        State::Active,
        "resume moves the task back to active"
    );
    assert_eq!(
        waiting
            .rows
            .iter()
            .map(|row| row.task_id)
            .collect::<Vec<_>>(),
        [ids[0], ids[2], ids[3]]
    );
    assert_eq!(
        waiting.selected,
        Some(ids[2]),
        "the row that moved into the removed place is selected"
    );
}

#[test]
fn push_chase_updates_the_row_moves_the_group_and_keeps_the_selection() {
    let day = date(2026, 11, 25);
    let (mut controller, ids) = waiting_controller(day);
    let mut waiting = WaitingViewModel::new();
    waiting.refresh(&controller, day);
    waiting.selected = Some(ids[2]);
    let default_chase = tally_core::default_chase_date(day);

    let action = waiting.handle(WaitingKey::Push, &mut controller, day);
    assert_eq!(action, WaitingAction::Changed);
    let task = controller.get(ids[2]).unwrap();
    assert_eq!(task.chase_on, Some(default_chase));
    assert!(!task.is_chase_due(day), "two working days ahead is not due");
    assert_eq!(
        waiting
            .rows
            .iter()
            .map(|row| row.task_id)
            .collect::<Vec<_>>(),
        [ids[0], ids[1], ids[3], ids[2]],
        "Sam's day-2 group still sorts before Priya's pushed Friday group"
    );
    assert_eq!(
        waiting.selected,
        Some(ids[2]),
        "the pushed task stays selected"
    );
    assert_eq!(
        waiting.rows.last().map(|row| row.chase_on),
        Some(Some(default_chase))
    );
    assert_eq!(waiting.rows.last().map(|row| row.due), Some(false));
}

#[test]
fn resume_of_the_last_waiting_task_clears_the_selection() {
    let day = date(2026, 11, 25);
    let person = Person::new("Priya", None, ts(1)).unwrap();
    let mut task = fixture_task(FIRST, "only waiting");
    task.state = State::Waiting;
    task.assignee_id = Some(person.id);
    task.delegated_at = Some(local_noon(day));
    task.chase_on = Some(day);
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![task],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: vec![person],
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(day)),
    );
    let mut waiting = WaitingViewModel::new();
    waiting.refresh(&controller, day);
    assert_eq!(waiting.selected, Some(FIRST.parse().unwrap()));

    waiting.handle(WaitingKey::Resume, &mut controller, day);
    assert_eq!(waiting.rows, [] as [WaitingRow; 0]);
    assert_eq!(waiting.selected, None);
    assert_eq!(waiting.selected_display_index(), None);
}

#[test]
fn waiting_keeps_a_chase_less_row_and_counts_it() {
    let day = date(2026, 11, 25);
    let person = Person::new("Priya", None, ts(1)).unwrap();
    let mut task = fixture_task(FIRST, "legacy waiting");
    task.state = State::Waiting;
    task.assignee_id = Some(person.id);
    task.delegated_at = Some(local_noon(day));
    let controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![task],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: vec![person],
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(day)),
    );
    let mut waiting = WaitingViewModel::new();
    waiting.refresh(&controller, day);

    assert_eq!(waiting.rows.len(), 1, "no waiting row is silently dropped");
    assert_eq!(waiting.rows[0].chase_on, None);
    assert!(!waiting.rows[0].due);
    assert_eq!(
        waiting.person_count("Priya"),
        WaitingPersonCount { total: 1, due: 0 }
    );
    assert_eq!(waiting.selected, Some(FIRST.parse().unwrap()));
}

#[test]
fn waiting_keys_map_and_ignore_chords() {
    assert_eq!(waiting_key_for("j", false, false), Some(WaitingKey::Next));
    assert_eq!(
        waiting_key_for("down", false, false),
        Some(WaitingKey::Next)
    );
    assert_eq!(waiting_key_for("k", false, false), Some(WaitingKey::Prev));
    assert_eq!(waiting_key_for("r", false, false), Some(WaitingKey::Resume));
    assert_eq!(waiting_key_for("p", false, false), Some(WaitingKey::Push));
    assert_eq!(
        waiting_key_for("escape", false, false),
        Some(WaitingKey::Escape)
    );
    assert_eq!(waiting_key_for("enter", false, false), None);
    assert_eq!(waiting_key_for("j", true, false), None);
    assert_eq!(waiting_key_for("j", false, true), None);
    assert!(WaitingKey::Next.accepts_repeat());
    assert!(WaitingKey::Prev.accepts_repeat());
    assert!(!WaitingKey::Resume.accepts_repeat());
    assert!(!WaitingKey::Push.accepts_repeat());
    assert!(!WaitingKey::Escape.accepts_repeat());
}

//! Tests for the Waiting exports over seeded temporary dev vaults.

use super::*;
use crate::screens::shell::BridgeAppMode;
use crate::session::tests::open_seeded;

fn open_waiting() -> (tempfile::TempDir, TallySession, WaitingBridgeSnapshot) {
    let (temp, session) = open_seeded(300);
    assert_eq!(
        session.shell_show(BridgeAppMode::Waiting).mode,
        BridgeAppMode::Waiting
    );
    session.waiting_clear_error();
    let snap = session.waiting_refresh();
    (temp, session, snap)
}

#[test]
fn rows_carry_chase_states_and_person_counts() {
    let (_temp, _session, snap) = open_waiting();
    assert_ne!(snap.rows.len(), 0, "the seed delegates some tasks");
    let total: usize = snap.counts.iter().map(|count| count.total as usize).sum();
    assert_eq!(total, snap.rows.len());
    let due = snap.rows.iter().filter(|row| row.due).count();
    assert_eq!(snap.due_count as usize, due);
    for row in &snap.rows {
        match &row.chase {
            WaitingBridgeChase::Today | WaitingBridgeChase::Overdue { .. } => assert!(row.due),
            WaitingBridgeChase::Upcoming { date } => {
                assert!(!row.due);
                assert_ne!(date.len(), 0);
            }
            WaitingBridgeChase::None => assert!(!row.due),
        }
        assert_ne!(row.title_spans.len(), 0);
    }
    // Groups appear once each, in display order.
    let mut seen: Vec<&str> = Vec::new();
    for row in &snap.rows {
        if seen.last() != Some(&row.person.as_str()) {
            seen.push(&row.person);
        }
    }
    let order: Vec<&str> = snap
        .counts
        .iter()
        .map(|count| count.person.as_str())
        .collect();
    assert_eq!(seen, order);
}

#[test]
fn keys_select_resume_and_leave() {
    let (_temp, session, snap) = open_waiting();
    let count = snap.rows.len();
    let step = session.waiting_handle(WaitingBridgeKey::Next);
    assert!(!step.left);
    let selected = step.snapshot.selected.unwrap();
    assert!(snap.rows.iter().any(|row| row.id == selected));

    let step = session.waiting_handle(WaitingBridgeKey::Resume);
    assert_eq!(step.snapshot.error, None);
    assert_eq!(step.snapshot.rows.len(), count - 1, "the resumed task left");

    let step = session.waiting_handle(WaitingBridgeKey::Escape);
    assert!(step.left);
    assert_eq!(session.shell_snapshot().mode, BridgeAppMode::List);
}

#[test]
fn push_keeps_the_selection_and_updates_the_sidebar() {
    let (_temp, session, _) = open_waiting();
    let selected = session
        .waiting_handle(WaitingBridgeKey::Next)
        .snapshot
        .selected
        .unwrap();
    let step = session.waiting_handle(WaitingBridgeKey::Push);
    assert_eq!(step.snapshot.error, None);
    assert_eq!(step.snapshot.selected.as_deref(), Some(selected.as_str()));
    let row = step
        .snapshot
        .rows
        .iter()
        .find(|row| row.id == selected)
        .unwrap();
    assert!(matches!(row.chase, WaitingBridgeChase::Upcoming { .. }));
    let badge = session
        .shell_snapshot()
        .sidebar
        .into_iter()
        .find(|item| item.id == "waiting")
        .unwrap();
    assert_eq!(badge.count as usize, step.snapshot.rows.len());
}

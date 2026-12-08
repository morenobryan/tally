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
fn rows_carry_chase_states_and_person_groups() {
    let (_temp, _session, snap) = open_waiting();
    assert_ne!(snap.rows.len(), 0, "the seed delegates some tasks");
    let due = snap.rows.iter().filter(|row| row.due).count();
    assert_eq!(snap.due_count as usize, due);
    for row in &snap.rows {
        match &row.chase {
            WaitingBridgeChase::Today | WaitingBridgeChase::Overdue => assert!(row.due),
            WaitingBridgeChase::Upcoming => {
                assert!(!row.due);
                assert_ne!(row.chase_label.len(), 0);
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
    let mut unique = seen.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(seen.len(), unique.len(), "each person is one group");
}

#[test]
fn waiting_rows_have_no_absolute_dates() {
    let (_temp, _session, snap) = open_waiting();
    assert_ne!(snap.rows.len(), 0);
    for row in &snap.rows {
        // No numeric dates anywhere. A chase more than 6 days late reads "to chase since 20 Nov",
        // a short month-name date, which is wording and not an absolute numeric date.
        for label in [&row.chase_label, &row.waited_label] {
            assert!(
                !label.contains(['.', '/']),
                "{label:?} reads as an absolute date"
            );
        }
        assert!(!row.waited_label.contains("20"));
        assert!(row.waited_label.ends_with("day") || row.waited_label.ends_with("days"));
        match row.chase {
            WaitingBridgeChase::Today => assert_eq!(row.chase_label, "chase today"),
            WaitingBridgeChase::Overdue => assert!(
                row.chase_label.starts_with("to chase since "),
                "{:?}",
                row.chase_label
            ),
            WaitingBridgeChase::Upcoming => assert!(
                row.chase_label.starts_with("chase "),
                "{:?}",
                row.chase_label
            ),
            WaitingBridgeChase::None => assert_eq!(row.chase_label, "no chase date"),
        }
    }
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
    assert!(matches!(row.chase, WaitingBridgeChase::Upcoming));
    let badge = session
        .shell_snapshot()
        .sidebar
        .into_iter()
        .find(|item| item.id == "waiting")
        .unwrap();
    assert_eq!(badge.count as usize, step.snapshot.rows.len());
}

#[test]
fn waiting_rows_carry_priority_started_and_project_name() {
    let (_temp, session, _) = open_waiting();
    // Delegate a started P1 project task: `started_at` survives delegation.
    let target = session
        .run(|state| {
            let controller = state.shell.controller.as_mut().unwrap();
            let person = controller.persons().first().expect("a person").id;
            let task = controller
                .tasks(&tally_core::Query::new(controller.now()))
                .into_iter()
                .find(|task| {
                    task.state == tally_core::State::Active
                        && task.started_at.is_none()
                        && task.project_id.is_some()
                })
                .expect("an open project task")
                .clone();
            controller
                .dispatch(tally_core::Command::SetPriority {
                    id: task.id,
                    priority: tally_core::Priority::P1,
                })
                .unwrap();
            controller
                .dispatch(tally_core::Command::Start(task.id))
                .unwrap();
            controller
                .dispatch(tally_core::Command::Delegate {
                    id: task.id,
                    person,
                    chase_on: None,
                })
                .unwrap();
            task.id.to_string()
        })
        .unwrap();
    session.waiting_clear_error();
    let snap = session.waiting_refresh();
    let row = snap
        .rows
        .iter()
        .find(|row| row.id == target)
        .expect("the delegated task waits");
    assert_eq!(row.priority, 1);
    assert!(row.started, "started before it was delegated");
    assert_ne!(row.project_name, "");
    assert_eq!(snap.wip_cap, tally_core::WIP_CAP_DEFAULT);
    assert!(
        snap.rows
            .iter()
            .any(|row| row.priority == 4 && !row.started),
        "other waiting rows keep the defaults"
    );
    let rows = snap.rows;
    let all_match = session
        .run(move |state| {
            let controller = state.shell.controller.as_ref().unwrap();
            rows.iter().all(|row| {
                let task = controller.get(row.id.parse().unwrap()).unwrap();
                let project = task
                    .project_id
                    .and_then(|id| controller.projects().into_iter().find(|p| p.id == id))
                    .map_or_else(String::new, |project| project.name.clone());
                row.priority == task.priority as u8
                    && row.started == task.started_at.is_some()
                    && row.project_name == project
            })
        })
        .unwrap();
    assert!(all_match);
}

#[test]
fn waiting_rows_carry_the_repeat_label() {
    let (_temp, session, snap) = open_waiting();
    assert!(
        snap.rows.iter().all(|row| row.repeat_label.is_empty()),
        "seeded delegations do not repeat"
    );
    let target = session
        .run(|state| {
            let controller = state.shell.controller.as_mut().unwrap();
            let person = controller.persons().first().expect("a person").id;
            let task = controller
                .tasks(&tally_core::Query::new(controller.now()))
                .into_iter()
                .find(|task| task.state == tally_core::State::Active)
                .expect("an open task")
                .clone();
            let rule = tally_core::recurrence::parse_rule("every 3 days", controller.today());
            controller
                .dispatch(tally_core::Command::SetRecurrence {
                    id: task.id,
                    rule,
                    block: None,
                })
                .unwrap();
            controller
                .dispatch(tally_core::Command::Delegate {
                    id: task.id,
                    person,
                    chase_on: None,
                })
                .unwrap();
            task.id.to_string()
        })
        .unwrap();
    session.waiting_clear_error();
    let snap = session.waiting_refresh();
    let row = snap
        .rows
        .iter()
        .find(|row| row.id == target)
        .expect("the delegated task waits");
    assert_eq!(row.repeat_label, "every 3 days");
    assert!(
        snap.rows
            .iter()
            .filter(|row| row.id != target)
            .all(|row| row.repeat_label.is_empty())
    );
}

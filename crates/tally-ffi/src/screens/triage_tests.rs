//! Tests for the triage exports over seeded temporary dev vaults.

use super::*;
use crate::screens::shell::BridgeAppMode;
use crate::session::tests::open_seeded;

fn open_triage() -> (tempfile::TempDir, TallySession, TriageBridgeSnapshot) {
    let (temp, session) = open_seeded(300);
    assert_eq!(
        session.shell_show(BridgeAppMode::Triage).mode,
        BridgeAppMode::Triage
    );
    let snap = session.triage_refresh();
    (temp, session, snap)
}

#[test]
fn entering_shows_the_oldest_inbox_task_with_its_lookups() {
    let (_temp, _session, snap) = open_triage();
    assert!(snap.remaining > 1, "the seed leaves some inbox tasks");
    let current = snap.current.unwrap();
    assert_ne!(current.title.len(), 0);
    assert_ne!(current.title_spans.len(), 0);
    assert!((1..=4).contains(&current.priority));
    assert_eq!(current.project, None, "inbox tasks have no project");
    assert_eq!(snap.picker, None);
    assert_eq!(snap.error, None);
}

#[test]
fn cards_carry_relative_date_labels_and_the_hard_deadline_flag() {
    let (_temp, session, mut snap) = open_triage();
    let mut seen = 0;
    while let Some(task) = snap.current.clone() {
        assert_eq!(task.hard_deadline, task.deadline_label.is_some());
        for (label, prefix) in [
            (&task.due_label, "due "),
            (&task.deadline_label, "hard due "),
        ] {
            let Some(label) = label else { continue };
            assert!(label.starts_with(prefix), "{label:?}");
            assert!(!label.contains('.'), "{label:?} is an absolute date");
            assert!(!label.contains("deadline"));
            seen += 1;
        }
        let next = session.triage_handle(TriageBridgeKey::Drop).snapshot;
        if next.current.as_ref().map(|task| &task.id) == Some(&task.id) {
            break;
        }
        snap = next;
    }
    assert_ne!(seen, 0, "the seed dates some inbox tasks");
}

#[test]
fn priority_and_project_assignment_update_the_card() {
    let (_temp, session, snap) = open_triage();
    let id = snap.current.unwrap().id;
    let step = session.triage_handle(TriageBridgeKey::Priority { level: 1 });
    assert!(!step.left);
    let current = step.snapshot.current.unwrap();
    assert_eq!(current.id, id, "priority keeps the task");
    assert_eq!(current.priority, 1);

    let picker = session
        .triage_handle(TriageBridgeKey::Project)
        .snapshot
        .picker
        .unwrap();
    assert_eq!(picker.kind, TriageBridgePickerKind::Project);
    assert_ne!(picker.matches.len(), 0);
    assert_eq!(picker.default_chase_on, None);
    let first = picker.matches[0].name.clone();
    let snap = session.triage_handle(TriageBridgeKey::Accept).snapshot;
    assert_eq!(snap.picker, None);
    let current = snap.current.unwrap();
    assert_eq!(
        current.id, id,
        "assigning a project keeps the task on screen"
    );
    assert_eq!(current.project.as_deref(), Some(first.as_str()));
}

#[test]
fn the_person_picker_filters_and_shows_the_default_chase() {
    let (_temp, session, _) = open_triage();
    let picker = session
        .triage_handle(TriageBridgeKey::Delegate)
        .snapshot
        .picker
        .unwrap();
    assert_eq!(picker.kind, TriageBridgePickerKind::Person);
    let chase = picker.default_chase_on.clone().unwrap();
    assert!(
        !chase.chars().any(|c| c.is_ascii_digit() || c == '/'),
        "T-12: the default chase date is named, not numeric: {chase}"
    );
    let name = picker.matches[1].name.clone();
    let prefix: String = name.chars().take(3).collect();
    let picker = session.triage_type_text(prefix.clone()).picker.unwrap();
    assert_eq!(picker.query, prefix);
    assert!(picker.matches.iter().any(|row| row.name == name));
    assert_eq!(picker.selected, 0);
    let picker = session.triage_backspace().picker.unwrap();
    assert_eq!(picker.query.chars().count(), 2);
}

#[test]
fn delegating_from_triage_advances_and_refreshes_waiting() {
    let (_temp, session, snap) = open_triage();
    let before = session.waiting_refresh().rows.len();
    let remaining = snap.remaining;
    session.triage_handle(TriageBridgeKey::Delegate);
    let snap = session.triage_handle(TriageBridgeKey::Accept).snapshot;
    assert_eq!(snap.remaining, remaining - 1);
    assert_eq!(snap.error, None);
    assert_eq!(session.waiting_snapshot().rows.len(), before + 1);
}

#[test]
fn snooze_advances_and_refusals_keep_their_wording() {
    let (_temp, session, snap) = open_triage();
    let remaining = snap.remaining;
    let snap = session.triage_handle(TriageBridgeKey::Snooze).snapshot;
    assert_eq!(snap.remaining, remaining - 1);
    assert_eq!(snap.error, None);

    let waiting = session.waiting_refresh().rows[0].id.clone();
    match session.triage_snooze(waiting) {
        Err(BridgeError::Refused { message }) => {
            assert_eq!(
                message,
                "Waiting tasks keep their chase date. Change the chase date instead."
            );
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert_eq!(
        session.triage_snapshot().error.as_deref(),
        Some("Waiting tasks keep their chase date. Change the chase date instead.")
    );
    match session.triage_snooze("nonsense".into()) {
        Err(BridgeError::Refused { message }) => {
            assert!(message.starts_with("no task with id "), "{message}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn escape_leaves_through_the_shell() {
    let (_temp, session, _) = open_triage();
    session.triage_handle(TriageBridgeKey::Project);
    let step = session.triage_handle(TriageBridgeKey::Escape);
    assert!(!step.left, "the first Escape closes the picker");
    assert_eq!(step.snapshot.picker, None);
    let step = session.triage_handle(TriageBridgeKey::Escape);
    assert!(step.left);
    assert_eq!(session.shell_snapshot().mode, BridgeAppMode::List);
    // Leaving again is harmless.
    session.triage_leave();
    assert_eq!(session.shell_snapshot().mode, BridgeAppMode::List);
}

#[test]
fn the_card_previews_the_first_non_blank_notes_line() {
    assert_eq!(first_notes_line(None), None);
    assert_eq!(first_notes_line(Some("")), None);
    assert_eq!(first_notes_line(Some("  \n\n")), None);
    assert_eq!(
        first_notes_line(Some("\n  Call Sam first  \nthen the rest")),
        Some("Call Sam first".to_owned())
    );
    let long = "x".repeat(400);
    assert_eq!(
        first_notes_line(Some(&long)).map(|line| line.chars().count()),
        Some(NOTES_LINE_MAX)
    );
    let (_temp, _session, snap) = open_triage();
    let current = snap.current.unwrap();
    assert!(current.notes_line.is_none_or(|line| !line.contains('\n')));
}

//! Triage key handling over a real store: snooze from triage, delegation
//! refreshing the Waiting cache, leaving, and picker typing.

use super::*;
use crate::shell::AppMode;
use crate::test_support::{MovableClock, waiting_app, waiting_sidebar_count};
use tally_core::test_support::date;
use tally_core::{Command, State};

/// A shell on triage over one waiting task (delegated to Priya) and the
/// inbox tasks `titles`, oldest first.
fn triage_app(titles: &[&str]) -> (Shell, tempfile::TempDir, TaskId) {
    let day = date(2026, 11, 25);
    let (mut app, dir, waiting) = waiting_app(MovableClock::at(day), day, AppMode::List);
    for title in titles {
        app.controller
            .as_mut()
            .unwrap()
            .dispatch(Command::Capture((*title).into()))
            .unwrap();
    }
    app.toggle_triage();
    assert_eq!(app.mode, AppMode::Triage);
    (app, dir, waiting)
}

fn current_title(app: &Shell) -> Option<String> {
    let controller = app.controller.as_ref().unwrap();
    app.triage.current_task(controller).map(|task| task.title)
}

#[test]
fn snooze_from_triage_snoozes_and_rebuilds_the_queue_and_rows() {
    let (mut app, _dir, _) = triage_app(&["first", "second"]);
    let first = app.triage.current.unwrap();
    assert_eq!(app.triage.remaining, 2);
    app.notice = Some("undid something".into());

    assert_eq!(app.snooze_from_triage(first), Ok(()));

    assert_eq!(app.notice, None, "the app notice is dropped first");
    assert_eq!(current_title(&app).as_deref(), Some("second"));
    assert_eq!(app.triage.remaining, 1, "the snoozed task left the queue");
    let task = app.controller.as_ref().unwrap().get(first).unwrap();
    assert!(task.snooze_until.is_some(), "snoozed until tomorrow");
    assert!(
        !app.view_model.rows.contains(&first),
        "the list rows were rebuilt without the snoozed task"
    );
}

#[test]
fn snoozing_a_waiting_task_uses_the_exact_wording() {
    let (mut app, _dir, waiting) = triage_app(&["first"]);
    assert_eq!(
        app.snooze_from_triage(waiting),
        Err("Waiting tasks keep their chase date. Change the chase date instead.".to_owned())
    );
    let task = app.controller.as_ref().unwrap().get(waiting).unwrap();
    assert_eq!(task.state, State::Waiting);
    assert!(task.snooze_until.is_none());
}

#[test]
fn other_snooze_refusals_are_plain_sentences() {
    let (mut app, _dir, _) = triage_app(&["first"]);
    let error = app.snooze_from_triage(TaskId::new()).unwrap_err();
    assert!(
        error.starts_with("no task with id "),
        "unexpected wording: {error}"
    );
}

#[test]
fn triage_and_the_list_share_one_snooze_with_the_same_wording() {
    let (mut app, _dir, waiting) = triage_app(&["first"]);
    let gone = TaskId::new();
    let core_waiting = app.snooze_tomorrow(waiting).unwrap_err();
    let core_gone = app.snooze_tomorrow(gone).unwrap_err();
    assert_eq!(
        core_waiting,
        "Waiting tasks keep their chase date. Change the chase date instead."
    );

    assert_eq!(app.snooze_from_triage(waiting), Err(core_waiting.clone()));
    assert_eq!(app.list_snooze(waiting), Some(core_waiting));
    assert_eq!(app.snooze_from_triage(gone), Err(core_gone.clone()));
    assert_eq!(app.list_snooze(gone), Some(core_gone));
}

#[test]
fn the_shared_snooze_leaves_refreshing_to_its_caller() {
    let (mut app, _dir, _) = triage_app(&["first", "second"]);
    let first = app.triage.current.unwrap();
    assert_eq!(app.snooze_tomorrow(first), Ok(true));
    assert_eq!(app.triage.current, Some(first), "the queue is not rebuilt");
    let task = app.controller.as_ref().unwrap().get(first).unwrap();
    assert!(task.snooze_until.is_some(), "but the task is snoozed");

    app.controller = None;
    assert_eq!(
        app.snooze_tomorrow(first),
        Ok(false),
        "closed vault: nothing"
    );
    assert_eq!(app.snooze_from_triage(first), Ok(()));
    assert_eq!(app.list_snooze(first), None);
}

#[test]
fn the_n_key_snoozes_through_the_shell() {
    let (mut app, _dir, _) = triage_app(&["first", "second"]);
    let step = app.apply_triage(TriageKey::Snooze);
    assert_eq!(
        step,
        TriageStep {
            left: false,
            notice: None
        }
    );
    assert_eq!(current_title(&app).as_deref(), Some("second"));
}

#[test]
fn a_triage_delegation_rebuilds_the_waiting_cache() {
    let (mut app, _dir, _) = triage_app(&["delegate me", "next"]);
    assert_eq!(app.waiting.rows.len(), 1);

    assert_eq!(app.apply_triage(TriageKey::Delegate).notice, None);
    assert!(app.triage.picker.is_some(), "the person picker opened");
    let step = app.apply_triage(TriageKey::Accept);

    assert_eq!(step.notice, None);
    assert!(!step.left);
    assert_eq!(current_title(&app).as_deref(), Some("next"));
    assert_eq!(
        app.waiting.rows.len(),
        2,
        "Waiting sees the delegation without being reopened"
    );
    assert_eq!(
        waiting_sidebar_count(&app),
        (1, 1),
        "the sidebar waits for the list rebuild on leaving or showing Waiting"
    );
}

#[test]
fn picker_moves_do_not_rescan_the_waiting_cache() {
    let (mut app, _dir, _) = triage_app(&["first", "second"]);
    // Delegate the second task behind the screen's back: only a refresh of
    // the Waiting cache would show it.
    let second = {
        let controller = app.controller.as_ref().unwrap();
        controller.inbox_queue()[1].id
    };
    let person = app.controller.as_ref().unwrap().persons()[0].id;
    app.controller
        .as_mut()
        .unwrap()
        .dispatch(Command::Delegate {
            id: second,
            person,
            chase_on: None,
        })
        .unwrap();
    app.apply_triage(TriageKey::Project);
    app.apply_triage(TriageKey::PickerDown);
    assert_eq!(app.waiting.rows.len(), 1, "no rescan on a filter move");
}

#[test]
fn escape_leaves_triage_and_rebuilds_the_list() {
    let (mut app, _dir, _) = triage_app(&["first", "second"]);
    let first = app.triage.current.unwrap();
    app.apply_triage(TriageKey::Accept);

    // A picker swallows the first Escape.
    app.apply_triage(TriageKey::Project);
    let step = app.apply_triage(TriageKey::Escape);
    assert!(!step.left);
    assert!(app.triage.picker.is_none());
    assert_eq!(app.mode, AppMode::Triage);

    let step = app.apply_triage(TriageKey::Escape);
    assert_eq!(
        step,
        TriageStep {
            left: true,
            notice: None
        }
    );
    assert_eq!(app.mode, AppMode::List);
    assert!(
        app.view_model.rows.contains(&first),
        "the accepted task is on the rebuilt list"
    );
}

#[test]
fn a_refusal_becomes_the_notice_and_the_next_key_clears_it() {
    let (mut app, _dir, _) = triage_app(&["first"]);
    // The task has no project, so the section picker refuses.
    let step = app.apply_triage(TriageKey::Section);
    assert_eq!(
        step.notice.as_deref(),
        Some("Pick a project first, then press return.")
    );
    app.notice = Some("app notice".into());
    let step = app.apply_triage(TriageKey::Priority(tally_core::Priority::P1));
    assert_eq!(step.notice, None);
    assert_eq!(app.notice, None, "every key drops the app notice");
}

#[test]
fn picker_typing_reports_changes_and_skips_control_characters() {
    let (mut app, _dir, _) = triage_app(&["first"]);
    assert!(
        !app.edit_triage_picker(Some("p")),
        "nothing to type into without a picker"
    );
    app.apply_triage(TriageKey::Delegate);
    assert!(app.edit_triage_picker(Some("pr\u{7}")));
    assert_eq!(app.triage.picker.as_ref().unwrap().query(), "pr");
    assert!(!app.edit_triage_picker(Some("\u{1b}")), "control only");
    assert!(app.edit_triage_picker(None));
    assert!(app.edit_triage_picker(None));
    assert!(!app.edit_triage_picker(None), "already empty");
}

#[test]
fn dropping_a_recurring_task_in_triage_posts_the_next_on_notice() {
    let (mut app, _dir, _) = triage_app(&["water the plants *every 3 days", "next"]);
    let first = app.triage.current.unwrap();
    assert!(
        app.controller
            .as_ref()
            .unwrap()
            .get(first)
            .unwrap()
            .recurrence
            .is_some(),
        "the inbox task repeats"
    );

    let step = app.apply_triage(TriageKey::Drop);

    assert_eq!(step.notice, None, "no refusal");
    assert_eq!(
        app.notice.as_deref(),
        Some("Dropped “water the plants” · next on Saturday, 28 November")
    );
    assert_eq!(app.notice_kind, crate::shell::NoticeKind::Info);
    assert_eq!(current_title(&app).as_deref(), Some("next"));
}

#[test]
fn dropping_a_plain_task_in_triage_posts_no_notice() {
    let (mut app, _dir, _) = triage_app(&["first", "second"]);
    app.apply_triage(TriageKey::Drop);
    assert_eq!(app.notice, None);
}

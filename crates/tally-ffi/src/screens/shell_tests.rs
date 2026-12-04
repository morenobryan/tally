//! Tests for the shell exports the window uses, over seeded dev vaults.

use super::*;
use crate::session::tests::open_seeded;

fn first_row(session: &TallySession) -> String {
    session
        .run(|state| state.shell.view_model.rows.first().map(ToString::to_string))
        .flatten()
        .unwrap()
}

fn row_count(session: &TallySession) -> usize {
    session
        .run(|state| state.shell.view_model.rows.len())
        .unwrap()
}

#[test]
fn the_sidebar_width_is_remembered_in_the_dev_folder() {
    let (temp, session) = open_seeded(3);
    assert!((session.shell_sidebar_width() - 208.0).abs() < f64::EPSILON);
    session.shell_save_sidebar_width(300.0);
    assert_eq!(
        std::fs::read_to_string(temp.path().join("sidebar-width")).unwrap(),
        "300.0"
    );
    assert!((session.shell_sidebar_width() - 300.0).abs() < f64::EPSILON);
    // Out of range is clamped before it is written.
    session.shell_save_sidebar_width(9_000.0);
    assert!((session.shell_sidebar_width() - 440.0).abs() < f64::EPSILON);
}

#[test]
fn choosing_a_sidebar_row_from_another_screen_returns_to_the_list() {
    let (_temp, session) = open_seeded(20);
    session.shell_show(BridgeAppMode::Calendar);
    let snapshot = session.shell_choose_sidebar("today".to_owned());
    assert_eq!(snapshot.mode, BridgeAppMode::List);
    assert_eq!(snapshot.active_sidebar_id.as_deref(), Some("today"));
    // Headings and unknown ids choose nothing.
    let snapshot = session.shell_choose_sidebar("heading:0".to_owned());
    assert_eq!(snapshot.active_sidebar_id.as_deref(), Some("today"));
}

#[test]
fn flushing_commits_an_animating_completion() {
    let (_temp, session) = open_seeded(5);
    let before = row_count(&session);
    let id = first_row(&session);
    assert!(session.list_begin_completion(id));
    session.shell_flush_completions();
    assert_eq!(row_count(&session), before - 1);
    assert!(session.shell_snapshot().can_undo);
}

#[test]
fn the_management_panel_state_is_in_the_snapshot() {
    let (_temp, session) = open_seeded(1);
    assert!(!session.shell_snapshot().management_open);
    session.run(|state| state.shell.management.open_projects());
    assert!(session.shell_snapshot().management_open);
    session.shell_show(BridgeAppMode::Day);
    assert!(!session.shell_snapshot().management_open);
}

#[test]
fn toggling_an_unknown_folder_changes_nothing() {
    let (_temp, session) = open_seeded(2);
    let before = session.shell_snapshot();
    let after = session.shell_toggle_folder("not-a-ulid".to_owned());
    assert_eq!(before.sidebar, after.sidebar);
}

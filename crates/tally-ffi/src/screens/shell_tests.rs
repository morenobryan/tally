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
    session.shell_show(BridgeAppMode::Waiting);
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

#[test]
fn the_sidebar_sort_is_a_session_toggle_that_starts_manual() {
    let (_temp, session) = open_seeded(30);
    assert_eq!(
        session.shell_snapshot().sidebar_sort,
        BridgeSidebarSort::Manual
    );
    let manual: Vec<String> = session
        .shell_snapshot()
        .sidebar
        .iter()
        .map(|row| row.label.clone())
        .collect();

    let attention = session.shell_set_sidebar_sort(BridgeSidebarSort::NeedsAttention);
    assert_eq!(attention.sidebar_sort, BridgeSidebarSort::NeedsAttention);
    assert!(
        attention.sidebar.iter().any(|row| row.overdue > 0),
        "the seeded vault has overdue work, or this test proves nothing"
    );
    // Within one run of projects, overdue never rises and, at equal overdue,
    // waiting never rises.
    let mut previous: Option<(u32, u32)> = None;
    for row in &attention.sidebar {
        if matches!(row.kind, crate::common::BridgeSidebarKind::Project { .. }) {
            let key = (row.overdue, row.waiting);
            if let Some(before) = previous {
                assert!(key <= before, "{} sorts after {before:?}", row.label);
            }
            previous = Some(key);
        } else {
            previous = None;
        }
    }
    let mut same: Vec<String> = attention
        .sidebar
        .iter()
        .map(|row| row.label.clone())
        .collect();
    let mut sorted_manual = manual.clone();
    same.sort();
    sorted_manual.sort();
    assert_eq!(same, sorted_manual, "the same rows, only reordered");

    let back = session.shell_set_sidebar_sort(BridgeSidebarSort::Manual);
    let labels: Vec<String> = back.sidebar.iter().map(|row| row.label.clone()).collect();
    assert_eq!(labels, manual);
}

#[test]
fn the_removed_screens_are_not_modes_and_focus_keeps_its_entry() {
    let (_temp, session) = open_seeded(3);
    for mode in [
        BridgeAppMode::Day,
        BridgeAppMode::Focus,
        BridgeAppMode::Waiting,
        BridgeAppMode::List,
    ] {
        assert_eq!(session.shell_show(mode).mode, mode);
    }
}

#[test]
fn the_snapshot_carries_a_now_strip_that_matches_the_list_wip_meter() {
    let (_temp, session) = open_seeded(40);
    let snapshot = session.shell_snapshot();
    let strip = snapshot.now_strip;
    let (started, cap) = session.run(|state| state.shell.view_model.wip).unwrap();
    assert_eq!((strip.started, strip.cap), (started, cap));
    assert!(strip.rail_title.starts_with("Day plan · "));
    // The strip's state and strings agree with each other, whatever the time.
    match strip.state {
        BridgeNowStripState::Current | BridgeNowStripState::Between => {
            assert_ne!(strip.pill, "");
            assert_ne!(strip.line_one, "");
            assert_ne!(strip.blocks.len(), 0);
        }
        BridgeNowStripState::DayDone => {
            assert_eq!(strip.line_one, "Today's blocks are done");
            assert_eq!(strip.pill, "");
            assert_ne!(strip.blocks.len(), 0);
        }
        BridgeNowStripState::NoPlan => {
            assert_eq!(strip.line_one, "No blocks planned · ⌘2 to plan");
            assert_eq!(strip.blocks.len(), 0);
        }
    }
    for block in &strip.blocks {
        assert!(block.time_label.contains('–'));
        assert!(["D", "R", "A"].contains(&block.initial.as_str()));
    }
}

#[test]
fn the_strip_follows_a_started_task_and_new_blocks() {
    let (_temp, session) = open_seeded(40);
    // Clear today's blocks and add one covering the whole day, so the strip is
    // Current whatever the time and the weekday.
    session
        .run(|state| {
            let controller = state.shell.controller.as_mut().unwrap();
            let today = controller.today();
            let ids: Vec<_> = controller.blocks(today).iter().map(|b| b.id).collect();
            for id in ids {
                controller
                    .dispatch(tally_core::Command::DeleteBlock(id))
                    .unwrap();
            }
            controller
                .dispatch(tally_core::Command::CreateBlock {
                    date: today,
                    start_min: 0,
                    end_min: 1440,
                    kind: tally_core::BlockKind::Reactive,
                    flexibility: tally_core::Flexibility::Flexible,
                    project: None,
                    section: None,
                })
                .unwrap();
            state.shell.refresh_after_write();
        })
        .unwrap();
    let strip = session.shell_snapshot().now_strip;
    assert_eq!(strip.state, BridgeNowStripState::Current);
    assert_eq!(strip.pill, "NOW");
    assert!(strip.line_one.starts_with("Reactive work · until 24:00"));
    assert_eq!(strip.blocks.len(), 1);
    assert_eq!(strip.blocks[0].initial, "R");
    assert!(strip.blocks[0].is_current);
}

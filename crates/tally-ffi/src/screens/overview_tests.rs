//! Overview exports over seeded temporary dev vaults.

use super::*;
use crate::screens::shell::BridgeAppMode;
use crate::session::tests::open_seeded;

#[test]
fn overview_rows_selection_and_enter() {
    let (_temp, session) = open_seeded(300);
    session.shell_show(BridgeAppMode::Overview);
    let table = session.overview_snapshot();
    assert!(table.rows.len() > 1);
    let names: Vec<String> = table
        .rows
        .iter()
        .map(|row| row.name.to_lowercase())
        .collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted, "rows sort by case-folded name");
    assert_eq!(
        table.selected.as_deref(),
        Some(table.rows[0].project.as_str())
    );
    assert!(
        table.week_summary.contains("min committed"),
        "{}",
        table.week_summary
    );
    assert!(table.week_summary.contains(&table.block_count.to_string()));
    assert_eq!(session.overview_refresh(), table);

    assert_eq!(
        session.overview_send(OverviewCommand::Prev, false),
        OverviewOutcome::Moved
    );
    assert_eq!(
        session.overview_snapshot().selected,
        table.selected,
        "clamped at the first row"
    );
    assert_eq!(
        session.overview_send(OverviewCommand::Next, true),
        OverviewOutcome::Moved
    );
    let second = table.rows[1].project.clone();
    assert_eq!(session.overview_snapshot().selected, Some(second.clone()));
    assert_eq!(
        session.overview_send(OverviewCommand::Open, true),
        OverviewOutcome::Ignored
    );
    assert_eq!(
        session.overview_send(OverviewCommand::Open, false),
        OverviewOutcome::OpenFocus {
            project: second.clone()
        }
    );
    assert_eq!(session.shell_snapshot().mode, BridgeAppMode::Overview);
    session.focus_show_for(Some(second.clone()));
    assert_eq!(session.shell_snapshot().mode, BridgeAppMode::Focus);
    assert_eq!(session.focus_snapshot().project, Some(second.clone()));

    // The selection is kept by project id across a re-entry.
    session.shell_show(BridgeAppMode::Overview);
    assert_eq!(session.overview_snapshot().selected, Some(second));
    assert_eq!(
        session.overview_send(OverviewCommand::Escape, false),
        OverviewOutcome::Leave
    );
}

#[test]
fn an_empty_vault_selects_nothing_and_enter_is_ignored() {
    let (_temp, session) = open_seeded(0);
    session.shell_show(BridgeAppMode::Overview);
    let table = session.overview_snapshot();
    // The empty dev vault still has the seeded projects or none at all;
    // either way ↵ is only honoured with a selection.
    if table.rows.is_empty() {
        assert_eq!(table.selected, None);
        assert_eq!(
            session.overview_send(OverviewCommand::Open, false),
            OverviewOutcome::Ignored
        );
    } else {
        assert!(table.selected.is_some());
    }
}

#[test]
fn esc_through_the_bridge_clears_the_list_notice_like_gpui() {
    let (_temp, session) = open_seeded(300);
    // A refused snooze leaves the list's own notice.
    session.list_choose_sidebar("waiting".into());
    let waiting = session
        .run(|state| state.shell.view_model.rows.first().copied())
        .flatten()
        .expect("the fixture delegates some tasks");
    assert!(session.list_snooze(waiting.to_string()).is_some());
    assert!(session.list_snapshot(0).notice.is_some());
    session.shell_show(BridgeAppMode::Overview);

    assert_eq!(
        session.overview_send(OverviewCommand::Escape, true),
        OverviewOutcome::Ignored,
        "a held esc does nothing"
    );
    assert!(session.list_snapshot(0).notice.is_some());

    assert_eq!(
        session.overview_send(OverviewCommand::Escape, false),
        OverviewOutcome::Leave
    );
    session.shell_show(BridgeAppMode::List);
    assert_eq!(session.list_snapshot(0).notice, None);
}

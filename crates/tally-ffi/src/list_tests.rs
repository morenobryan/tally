//! Tests for the list exports, driven through [`SpikeSession`] over seeded
//! temporary vaults.

use super::*;
use crate::SpikeSession;

fn session(count: u32) -> (tempfile::TempDir, SpikeSession) {
    let temp = tempfile::tempdir().unwrap();
    let session = SpikeSession::new(temp.path().display().to_string(), count).unwrap();
    (temp, session)
}

fn rows(snapshot: &BridgeSnapshot) -> &[BridgeRow] {
    snapshot.rows.as_deref().unwrap()
}

fn count_of(snapshot: &BridgeSnapshot, id: &str) -> u32 {
    snapshot
        .sidebar
        .iter()
        .find(|item| item.id == id)
        .unwrap()
        .count
}

fn sidebar_id(snapshot: &BridgeSnapshot, label: &str) -> String {
    snapshot
        .sidebar
        .iter()
        .find(|item| item.label == label)
        .unwrap()
        .id
        .clone()
}

#[test]
fn the_first_snapshot_shows_all_tasks_with_the_contract_sidebar() {
    let (_temp, session) = session(200);
    let snap = session.snapshot(0);
    assert_eq!(snap.title, "All tasks");
    assert_eq!(snap.active_sidebar_id.as_deref(), Some("all"));
    let ids: Vec<&str> = snap.sidebar.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(
        ids.get(..4),
        Some(&["inbox", "today", "waiting", "all"][..])
    );
    assert!(ids.contains(&"heading:0"));
    let projects: Vec<_> = snap
        .sidebar
        .iter()
        .filter(|item| matches!(item.kind, BridgeSidebarKind::Project { .. }))
        .collect();
    assert_eq!(projects.len(), 6);
    for project in projects {
        let BridgeSidebarKind::Project { id } = &project.kind else {
            continue;
        };
        assert_eq!(project.id, format!("project:{id}"));
        assert_eq!(project.depth, 1);
        assert!(project.color.is_some());
    }
    assert_eq!(count_of(&snap, "all") as usize, rows(&snap).len());
    assert!(
        rows(&snap)
            .iter()
            .all(|row| (1..=4).contains(&row.priority))
    );
    assert_eq!(
        snap.selected_id.as_deref(),
        Some(rows(&snap)[0].id.as_str())
    );
    assert_eq!(snap.error, None);
}

#[test]
fn keys_move_the_selection_and_clamp_without_resending_rows() {
    let (_temp, session) = session(50);
    let first = session.snapshot(0);
    let revision = first.rows_revision;
    let all = rows(&first).to_vec();
    let snap = session.send(BridgeKey::Down, revision);
    assert_eq!(snap.rows, None, "a selection move sends no rows");
    assert_eq!(snap.rows_revision, revision);
    assert_eq!(snap.selected_id.as_deref(), Some(all[1].id.as_str()));
    session.send(BridgeKey::Up, revision);
    let snap = session.send(BridgeKey::Up, revision);
    assert_eq!(snap.selected_id.as_deref(), Some(all[0].id.as_str()));
    for _ in 0..100 {
        session.send(BridgeKey::Down, revision);
    }
    let snap = session.snapshot(revision);
    assert_eq!(
        snap.selected_id.as_deref(),
        Some(all.last().unwrap().id.as_str())
    );
    let snap = session.select(all[7].id.clone(), revision);
    assert_eq!(snap.selected_id.as_deref(), Some(all[7].id.as_str()));
    let snap = session.select("not-a-ulid".to_owned(), revision);
    assert_eq!(snap.selected_id.as_deref(), Some(all[7].id.as_str()));
    // A stale revision gets the rows again.
    assert_eq!(session.snapshot(0).rows.as_deref(), Some(&all[..]));
}

#[test]
fn completing_the_selected_row_selects_the_next_one() {
    let (_temp, session) = session(50);
    let first = session.snapshot(0);
    let all = rows(&first).to_vec();
    session.select(all[3].id.clone(), first.rows_revision);
    let snap = session.complete(all[3].id.clone(), first.rows_revision);
    assert!(snap.rows_revision > first.rows_revision);
    let after = rows(&snap);
    assert_eq!(after.len(), all.len() - 1);
    assert!(after.iter().all(|row| row.id != all[3].id));
    assert_eq!(snap.selected_id.as_deref(), Some(all[4].id.as_str()));
    assert_eq!(snap.error, None);
    assert_eq!(session.task_count(), 49);

    // Enter completes the selection at once, as with Reduce Motion.
    let snap = session.send(BridgeKey::Enter, snap.rows_revision);
    assert_eq!(rows(&snap).len(), all.len() - 2);
    assert_eq!(snap.selected_id.as_deref(), Some(all[5].id.as_str()));
}

#[test]
fn completing_after_the_view_moved_on_keeps_the_selection() {
    // The Swift views select the next row on Enter, play the strike, then
    // call `complete` for the row they left.
    let (_temp, session) = session(50);
    let first = session.snapshot(0);
    let all = rows(&first).to_vec();
    session.select(all[3].id.clone(), first.rows_revision);
    session.select(all[4].id.clone(), first.rows_revision);
    let snap = session.complete(all[3].id.clone(), first.rows_revision);
    assert!(rows(&snap).iter().all(|row| row.id != all[3].id));
    assert_eq!(snap.selected_id.as_deref(), Some(all[4].id.as_str()));
    // Moving further during the animation is kept too.
    session.select(all[9].id.clone(), snap.rows_revision);
    let snap = session.complete(all[4].id.clone(), snap.rows_revision);
    assert_eq!(snap.selected_id.as_deref(), Some(all[9].id.as_str()));
    assert_eq!(rows(&snap).len(), all.len() - 2);
}

#[test]
fn refusals_become_the_notice_with_the_apps_wording() {
    let (_temp, session) = session(300);
    let first = session.snapshot(0);
    let id = rows(&first)[0].id.clone();
    session.complete(id.clone(), 0);
    let snap = session.complete(id, 0);
    let error = snap.error.unwrap();
    assert!(
        error.starts_with("could not complete the task: "),
        "{error}"
    );
    let snap = session.complete("nonsense".to_owned(), 0);
    assert!(
        snap.error
            .unwrap()
            .starts_with("could not complete the task: ")
    );
    // The next action clears it.
    assert_eq!(session.send(BridgeKey::Down, 0).error, None);

    // Snoozing a delegated task gives the exact R18 wording.
    let waiting = session.choose_sidebar("waiting".to_owned(), 0);
    assert!(
        !rows(&waiting).is_empty(),
        "the fixture delegates some tasks"
    );
    session.send(BridgeKey::Down, 0);
    let snap = session.send(BridgeKey::Snooze, 0);
    assert_eq!(
        snap.error.as_deref(),
        Some(localized_error(&DomainError::SnoozeWaiting).as_str())
    );

    let error = session.capture("   ".to_owned(), 0).unwrap_err();
    assert!(matches!(error, SpikeError::Capture { .. }));
    assert!(
        error
            .to_string()
            .starts_with("could not capture the task: "),
        "{error}"
    );
}

#[test]
fn sidebar_choices_filter_the_list() {
    let (_temp, session) = session(300);
    let all = session.snapshot(0);
    let inbox = session.choose_sidebar("inbox".to_owned(), all.rows_revision);
    assert_eq!(inbox.title, "Inbox");
    assert_eq!(inbox.active_sidebar_id.as_deref(), Some("inbox"));
    assert_eq!(rows(&inbox).len(), count_of(&inbox, "inbox") as usize);
    assert!(rows(&inbox).len() < rows(&all).len());
    assert_eq!(
        inbox.selected_id, None,
        "a filter change clears the selection"
    );
    assert_eq!(
        session
            .send(BridgeKey::Down, inbox.rows_revision)
            .selected_id
            .as_deref(),
        Some(rows(&inbox)[0].id.as_str())
    );

    let home = sidebar_id(&all, "Home");
    let project = session.choose_sidebar(home.clone(), inbox.rows_revision);
    assert_eq!(project.title, "Home");
    assert_eq!(project.active_sidebar_id.as_deref(), Some(home.as_str()));
    assert!(
        !project.headings.is_empty(),
        "a project view has section headings"
    );
    assert!(
        project
            .headings
            .iter()
            .all(|heading| (heading.before_index as usize) < rows(&project).len())
    );
    assert_eq!(rows(&project).len(), count_of(&project, &home) as usize);

    // Choosing the same row again, a heading or garbage changes nothing.
    for id in [home.as_str(), "heading:0", "project:nope", "bogus"] {
        let snap = session.choose_sidebar(id.to_owned(), project.rows_revision);
        assert_eq!(snap.rows, None, "{id}");
        assert_eq!(snap.title, "Home");
    }
    let back = session.choose_sidebar("all".to_owned(), project.rows_revision);
    assert_eq!(rows(&back), rows(&all));
}

#[test]
fn search_filters_and_escape_clears_it() {
    let (_temp, session) = session(300);
    let all = session.snapshot(0);
    let snap = session.set_query("invoice".to_owned(), all.rows_revision);
    assert_eq!(snap.query, "invoice");
    assert_ne!(rows(&snap), []);
    assert!(rows(&snap).len() < rows(&all).len());
    assert!(rows(&snap).iter().all(|row| row.title.contains("invoice")));
    let same = session.set_query("invoice".to_owned(), snap.rows_revision);
    assert_eq!(same.rows, None, "an unchanged query rebuilds nothing");
    let cleared = session.send(BridgeKey::Escape, snap.rows_revision);
    assert_eq!(cleared.query, "");
    assert_eq!(rows(&cleared), rows(&all));
}

#[test]
fn capture_files_into_the_project_on_screen() {
    let (_temp, session) = session(100);
    let all = session.snapshot(0);
    let inbox_before = count_of(&all, "inbox");

    let snap = session.capture("Buy stamps".to_owned(), 0).unwrap();
    let inbox_after = count_of(&snap, "inbox");
    assert_eq!(
        inbox_after,
        inbox_before + 1,
        "outside a project it goes to the inbox"
    );

    let home = sidebar_id(&all, "Home");
    let before = session.choose_sidebar(home.clone(), 0);
    let snap = session.capture("Fix the gate".to_owned(), 0).unwrap();
    assert_eq!(rows(&snap).len(), rows(&before).len() + 1);
    assert!(rows(&snap).iter().any(|row| row.title == "Fix the gate"));
    // Filed in the project (it still waits for triage, as in the app).
    assert_eq!(count_of(&snap, &home), count_of(&before, &home) + 1);
    assert_eq!(snap.error, None);
}

#[test]
fn sidebar_ids_round_trip() {
    let project = ProjectId::new();
    let folder = FolderId::new();
    for kind in [
        SidebarKind::Inbox,
        SidebarKind::Today,
        SidebarKind::Waiting,
        SidebarKind::All,
        SidebarKind::Project(project),
        SidebarKind::Folder(folder),
    ] {
        let item = tally_viewmodel::view_model::SidebarItem {
            kind,
            label: String::new(),
            count: 0,
            due: 0,
            icon: None,
            depth: 0,
            collapsed: false,
            color: None,
        };
        let id = bridge_sidebar(std::slice::from_ref(&item))[0].id.clone();
        assert_eq!(parse_sidebar_id(&id), Some(kind), "{id}");
        if let Some(filter) = kind.filter() {
            assert_eq!(filter_sidebar_id(filter), id);
        }
    }
}

//! Tests for the list exports, driven through [`SpikeSession`] over seeded
//! temporary vaults by a client that mirrors the Swift adapter.

use super::*;
use crate::SpikeSession;

/// Mirrors `RustBackend.swift`: keeps the row revision and the row table, and
/// resolves every snapshot to its full rows.
struct Client {
    _temp: tempfile::TempDir,
    session: SpikeSession,
    revision: u64,
    table: Vec<BridgeRow>,
    rows: Vec<BridgeRow>,
}

/// One resolved snapshot.
struct View {
    snap: BridgeSnapshot,
    rows: Vec<BridgeRow>,
    /// Whether the call sent any rows (`order` at least).
    sent: bool,
    /// How many rows crossed with their text.
    added: usize,
}

impl View {
    fn selected(&self) -> Option<&str> {
        self.snap.selected_id.as_deref()
    }

    fn count_of(&self, id: &str) -> u32 {
        self.snap
            .sidebar
            .iter()
            .find(|item| item.id == id)
            .unwrap()
            .count
    }

    fn sidebar_id(&self, label: &str) -> String {
        self.snap
            .sidebar
            .iter()
            .find(|item| item.label == label)
            .unwrap()
            .id
            .clone()
    }
}

impl Client {
    fn new(count: u32) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let session = SpikeSession::new(temp.path().display().to_string(), count).unwrap();
        Self {
            _temp: temp,
            session,
            revision: 0,
            table: Vec::new(),
            rows: Vec::new(),
        }
    }

    fn apply(&mut self, snap: BridgeSnapshot) -> View {
        let mut sent = false;
        let mut added = 0;
        if let Some(rows) = &snap.rows {
            sent = true;
            added = rows.added.len();
            if rows.reset {
                self.table.clear();
            }
            for entry in &rows.added {
                assert_eq!(
                    entry.slot as usize,
                    self.table.len(),
                    "slots arrive in order"
                );
                self.table.push(entry.row.clone());
            }
            self.rows = rows
                .order
                .iter()
                .map(|slot| self.table[*slot as usize].clone())
                .collect();
            self.revision = snap.rows_revision;
        }
        View {
            snap,
            rows: self.rows.clone(),
            sent,
            added,
        }
    }

    /// A snapshot as a newly created adapter would ask for it.
    fn fresh(&mut self) -> View {
        let snap = self.session.snapshot(0);
        self.apply(snap)
    }

    fn snapshot(&mut self) -> View {
        let snap = self.session.snapshot(self.revision);
        self.apply(snap)
    }

    fn send(&mut self, key: BridgeKey) -> View {
        let snap = self.session.send(key, self.revision);
        self.apply(snap)
    }

    fn select(&mut self, id: &str) -> View {
        let snap = self.session.select(id.to_owned(), self.revision);
        self.apply(snap)
    }

    fn choose(&mut self, id: &str) -> View {
        let snap = self.session.choose_sidebar(id.to_owned(), self.revision);
        self.apply(snap)
    }

    fn query(&mut self, query: &str) -> View {
        let snap = self.session.set_query(query.to_owned(), self.revision);
        self.apply(snap)
    }

    fn capture(&mut self, text: &str) -> Result<View, SpikeError> {
        let snap = self.session.capture(text.to_owned(), self.revision)?;
        Ok(self.apply(snap))
    }

    fn complete(&mut self, id: &str) -> View {
        let snap = self.session.complete(id.to_owned(), self.revision);
        self.apply(snap)
    }
}

#[test]
fn the_first_snapshot_shows_all_tasks_with_the_contract_sidebar() {
    let mut client = Client::new(200);
    let view = client.fresh();
    assert_eq!(view.snap.title, "All tasks");
    assert_eq!(view.snap.active_sidebar_id.as_deref(), Some("all"));
    let ids: Vec<&str> = view
        .snap
        .sidebar
        .iter()
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(
        ids.get(..4),
        Some(&["inbox", "today", "waiting", "all"][..])
    );
    assert!(ids.contains(&"heading:0"));
    let projects: Vec<_> = view
        .snap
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
    assert_eq!(view.count_of("all") as usize, view.rows.len());
    assert_eq!(
        view.added,
        view.rows.len(),
        "a fresh adapter gets every row"
    );
    assert!(view.rows.iter().all(|row| (1..=4).contains(&row.priority)));
    assert_eq!(view.selected(), Some(view.rows[0].id.as_str()));
    assert_eq!(view.snap.error, None);
}

#[test]
fn keys_move_the_selection_and_clamp_without_resending_rows() {
    let mut client = Client::new(50);
    let all = client.fresh().rows;
    let view = client.send(BridgeKey::Down);
    assert!(!view.sent, "a selection move sends no rows");
    assert_eq!(view.selected(), Some(all[1].id.as_str()));
    client.send(BridgeKey::Up);
    let view = client.send(BridgeKey::Up);
    assert_eq!(view.selected(), Some(all[0].id.as_str()));
    for _ in 0..100 {
        client.send(BridgeKey::Down);
    }
    let view = client.snapshot();
    assert!(!view.sent);
    assert_eq!(view.selected(), Some(all.last().unwrap().id.as_str()));
    let view = client.select(&all[7].id);
    assert_eq!(view.selected(), Some(all[7].id.as_str()));
    let view = client.select("not-a-ulid");
    assert_eq!(view.selected(), Some(all[7].id.as_str()));
    // A new adapter (revision 0) gets the whole table again.
    let view = client.fresh();
    assert_eq!(view.added, all.len());
    assert_eq!(view.rows, all);
}

#[test]
fn completing_the_selected_row_selects_the_next_one() {
    let mut client = Client::new(50);
    let all = client.fresh().rows;
    client.select(&all[3].id);
    let view = client.complete(&all[3].id);
    assert!(view.sent);
    assert_eq!(view.added, 0, "the remaining rows are already in the table");
    assert_eq!(view.rows.len(), all.len() - 1);
    assert!(view.rows.iter().all(|row| row.id != all[3].id));
    assert_eq!(view.selected(), Some(all[4].id.as_str()));
    assert_eq!(view.snap.error, None);
    assert_eq!(client.session.task_count(), 49);

    // Enter completes the selection at once, as with Reduce Motion.
    let view = client.send(BridgeKey::Enter);
    assert_eq!(view.rows.len(), all.len() - 2);
    assert_eq!(view.selected(), Some(all[5].id.as_str()));
}

#[test]
fn completing_after_the_view_moved_on_keeps_the_selection() {
    // The Swift views select the next row on Enter, play the strike, then
    // call `complete` for the row they left.
    let mut client = Client::new(50);
    let all = client.fresh().rows;
    client.select(&all[3].id);
    client.select(&all[4].id);
    let view = client.complete(&all[3].id);
    assert!(view.rows.iter().all(|row| row.id != all[3].id));
    assert_eq!(view.selected(), Some(all[4].id.as_str()));
    // Moving further during the animation is kept too.
    client.select(&all[9].id);
    let view = client.complete(&all[4].id);
    assert_eq!(view.selected(), Some(all[9].id.as_str()));
    assert_eq!(view.rows.len(), all.len() - 2);
}

#[test]
fn refusals_become_the_notice_with_the_apps_wording() {
    let mut client = Client::new(300);
    let id = client.fresh().rows[0].id.clone();
    client.complete(&id);
    let error = client.complete(&id).snap.error.unwrap();
    assert!(
        error.starts_with("could not complete the task: "),
        "{error}"
    );
    let error = client.complete("nonsense").snap.error.unwrap();
    assert!(error.starts_with("could not complete the task: "));
    // The next action clears it.
    assert_eq!(client.send(BridgeKey::Down).snap.error, None);

    // Snoozing a delegated task gives the exact R18 wording.
    let waiting = client.choose("waiting");
    assert_ne!(waiting.rows, [], "the fixture delegates some tasks");
    client.send(BridgeKey::Down);
    let view = client.send(BridgeKey::Snooze);
    assert_eq!(
        view.snap.error.as_deref(),
        Some(localized_error(&DomainError::SnoozeWaiting).as_str())
    );

    let Err(error) = client.capture("   ") else {
        panic!("blank capture text must be refused");
    };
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
    let mut client = Client::new(300);
    let all = client.fresh();
    let inbox = client.choose("inbox");
    assert_eq!(inbox.snap.title, "Inbox");
    assert_eq!(inbox.snap.active_sidebar_id.as_deref(), Some("inbox"));
    assert_eq!(inbox.rows.len(), inbox.count_of("inbox") as usize);
    assert!(inbox.rows.len() < all.rows.len());
    assert_eq!(inbox.added, 0, "filtering reuses the table");
    assert_eq!(
        inbox.selected(),
        None,
        "a filter change clears the selection"
    );
    assert_eq!(
        client.send(BridgeKey::Down).selected(),
        Some(inbox.rows[0].id.as_str())
    );

    let home = all.sidebar_id("Home");
    let project = client.choose(&home);
    assert_eq!(project.snap.title, "Home");
    assert_eq!(
        project.snap.active_sidebar_id.as_deref(),
        Some(home.as_str())
    );
    assert!(
        !project.snap.headings.is_empty(),
        "a project view has section headings"
    );
    assert!(
        project
            .snap
            .headings
            .iter()
            .all(|heading| (heading.before_index as usize) < project.rows.len())
    );
    assert_eq!(project.rows.len(), project.count_of(&home) as usize);

    // Choosing the same row again, a heading or garbage changes nothing.
    for id in [home.as_str(), "heading:0", "project:nope", "bogus"] {
        let view = client.choose(id);
        assert!(!view.sent, "{id}");
        assert_eq!(view.snap.title, "Home");
    }
    let back = client.choose("all");
    assert_eq!(back.rows, all.rows);
    assert_eq!(back.added, 0);
}

#[test]
fn search_filters_and_escape_clears_it() {
    let mut client = Client::new(300);
    let all = client.fresh();
    let view = client.query("invoice");
    assert_eq!(view.snap.query, "invoice");
    assert_ne!(view.rows, []);
    assert!(view.rows.len() < all.rows.len());
    assert!(view.rows.iter().all(|row| row.title.contains("invoice")));
    let same = client.query("invoice");
    assert!(!same.sent, "an unchanged query rebuilds nothing");
    let cleared = client.send(BridgeKey::Escape);
    assert_eq!(cleared.snap.query, "");
    assert_eq!(cleared.rows, all.rows);
}

#[test]
fn capture_files_into_the_project_on_screen() {
    let mut client = Client::new(100);
    let all = client.fresh();
    let inbox_before = all.count_of("inbox");

    let view = client.capture("Buy stamps").unwrap();
    assert_eq!(
        view.count_of("inbox"),
        inbox_before + 1,
        "outside a project it goes to the inbox"
    );
    assert_eq!(view.added, 1, "only the new row crosses with its text");

    let home = all.sidebar_id("Home");
    let before = client.choose(&home);
    let view = client.capture("Fix the gate").unwrap();
    assert_eq!(view.rows.len(), before.rows.len() + 1);
    assert!(view.rows.iter().any(|row| row.title == "Fix the gate"));
    // Filed in the project (it still waits for triage, as in the app).
    assert_eq!(view.count_of(&home), before.count_of(&home) + 1);
    assert_eq!(view.snap.error, None);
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

/// Splits a completion at 50k rows into its Rust-side phases, to tell the
/// bridge's cost from the view model's. Run with
/// `cargo test --release -p tally-ffi -- --ignored --nocapture phases`.
#[test]
#[ignore = "a measurement, not a check; slow in debug builds"]
fn phases_of_a_completion_at_50k() {
    use std::time::Instant;
    let client = Client::new(50_000);
    let report = client.session.with_state(|state| {
        let ms = |started: Instant| started.elapsed().as_secs_f64() * 1000.0;
        let started = Instant::now();
        let first = state.build(0);
        let full_build = ms(started);
        let revision = first.rows_revision;
        let mut lines = vec![format!(
            "first snapshot (all rows, table reset) {full_build:.2}ms"
        )];
        for round in 0..5 {
            let id = state.view_model.rows[round * 7];
            let started = Instant::now();
            state.controller.dispatch(Command::Complete(id)).unwrap();
            let dispatch = ms(started);
            let started = Instant::now();
            state.refresh();
            let refresh = ms(started);
            let started = Instant::now();
            let snap = state.build(revision);
            let build = ms(started);
            let rows = snap.rows.unwrap();
            lines.push(format!(
                "complete: dispatch {dispatch:.2}ms · view-model refresh {refresh:.2}ms \
                 · snapshot build {build:.2}ms ({} order, {} added)",
                rows.order.len(),
                rows.added.len()
            ));
        }
        let current = state.rows_revision;
        let started = Instant::now();
        for _ in 0..100 {
            state.send(BridgeKey::Down, current);
        }
        lines.push(format!(
            "send(down) ×100, no rows: {:.3}ms each",
            ms(started) / 100.0
        ));
        lines
    });
    for line in report.unwrap() {
        eprintln!("phases: {line}");
    }
}

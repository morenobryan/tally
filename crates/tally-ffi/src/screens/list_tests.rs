//! Tests for the list exports, driven through [`TallySession`] over seeded
//! temporary dev vaults by a client that mirrors the Swift adapter.

use super::*;
use crate::screens::shell::BridgeAppMode;
use crate::session::tests::open_seeded;

/// Mirrors the Swift list adapter: keeps the row revision and the row table,
/// and resolves every snapshot to its full rows.
struct Client {
    _temp: tempfile::TempDir,
    session: TallySession,
    revision: u64,
    table: Vec<ListRow>,
    rows: Vec<ListRow>,
}

/// One resolved snapshot.
struct View {
    snap: ListSnapshot,
    rows: Vec<ListRow>,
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
        let (temp, session) = open_seeded(count);
        Self {
            _temp: temp,
            session,
            revision: 0,
            table: Vec::new(),
            rows: Vec::new(),
        }
    }

    fn apply(&mut self, snap: ListSnapshot) -> View {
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
        let snap = self.session.list_snapshot(0);
        self.apply(snap)
    }

    fn snapshot(&mut self) -> View {
        let snap = self.session.list_snapshot(self.revision);
        self.apply(snap)
    }

    fn send(&mut self, key: ListKey) -> View {
        let snap = self.session.list_send(key, false, self.revision);
        self.apply(snap)
    }

    fn select(&mut self, id: &str) -> View {
        let snap = self.session.list_select(id.to_owned(), self.revision);
        self.apply(snap)
    }

    fn choose(&mut self, id: &str) -> View {
        let snap = self
            .session
            .list_choose_sidebar(id.to_owned(), self.revision);
        self.apply(snap)
    }

    fn query(&mut self, query: &str) -> View {
        let snap = self.session.list_set_query(query.to_owned(), self.revision);
        self.apply(snap)
    }

    fn capture(&mut self, text: &str) -> View {
        let snap = self.session.list_capture(text.to_owned(), self.revision);
        self.apply(snap)
    }

    /// The animated completion: begin, then finish.
    fn complete(&mut self, id: &str) -> View {
        self.session.list_begin_completion(id.to_owned());
        let snap = self
            .session
            .list_finish_completion(id.to_owned(), self.revision);
        self.apply(snap)
    }

    fn complete_now(&mut self, id: &str) -> View {
        let snap = self.session.list_complete_now(id.to_owned(), self.revision);
        self.apply(snap)
    }
}

#[test]
fn the_first_snapshot_shows_all_tasks_with_the_sidebar() {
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
    let projects = view
        .snap
        .sidebar
        .iter()
        .filter(|item| matches!(item.kind, crate::common::BridgeSidebarKind::Project { .. }))
        .count();
    assert_eq!(projects, 6);
    assert_eq!(view.count_of("all") as usize, view.rows.len());
    assert_eq!(
        view.added,
        view.rows.len(),
        "a fresh adapter gets every row"
    );
    assert!(view.rows.iter().all(|row| (1..=4).contains(&row.priority)));
    assert!(view.rows.iter().all(|row| !row.title_spans.is_empty()));
    assert_eq!(view.selected(), Some(view.rows[0].id.as_str()));
    assert_eq!(view.snap.notice, None);
}

#[test]
fn keys_move_the_selection_and_clamp_without_resending_rows() {
    let mut client = Client::new(50);
    let all = client.fresh().rows;
    let view = client.send(ListKey::Down);
    assert!(!view.sent, "a selection move sends no rows");
    assert_eq!(view.selected(), Some(all[1].id.as_str()));
    client.send(ListKey::Up);
    let view = client.send(ListKey::Up);
    assert_eq!(view.selected(), Some(all[0].id.as_str()));
    for _ in 0..100 {
        client.send(ListKey::Down);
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
fn an_animated_completion_moves_on_at_once_and_commits_at_the_end() {
    let mut client = Client::new(50);
    let all = client.fresh().rows;
    client.select(&all[3].id);
    assert!(client.session.list_begin_completion(all[3].id.clone()));
    assert!(
        !client.session.list_begin_completion(all[3].id.clone()),
        "a row already completing does not start again"
    );
    let moving = client.snapshot();
    assert_eq!(
        moving.selected(),
        Some(all[4].id.as_str()),
        "the cursor moves on"
    );
    let view = client.apply(
        client
            .session
            .list_finish_completion(all[3].id.clone(), client.revision),
    );
    assert!(view.sent);
    assert_eq!(view.added, 0, "the remaining rows are already in the table");
    assert_eq!(view.rows.len(), all.len() - 1);
    assert!(view.rows.iter().all(|row| row.id != all[3].id));
    assert_eq!(view.selected(), Some(all[4].id.as_str()));
    assert_eq!(view.snap.notice, None);

    // Enter completes the selection at once, as with Reduce Motion.
    let view = client.send(ListKey::Enter);
    assert_eq!(view.rows.len(), all.len() - 2);
    assert_eq!(view.selected(), Some(all[5].id.as_str()));
    let view = client.complete_now(&all[10].id);
    assert_eq!(view.rows.len(), all.len() - 3);
}

#[test]
fn undo_commits_an_animating_completion_first_then_reverses_it() {
    let mut client = Client::new(20);
    let all = client.fresh().rows;
    assert!(client.session.list_begin_completion(all[0].id.clone()));
    assert!(client.session.shell_undo(false));
    let view = client.snapshot();
    assert_eq!(view.rows, all, "the completion was committed, then undone");
    assert!(view.snap.notice.as_deref().unwrap().starts_with("undid: "));
    // Finishing the animation afterwards is a no-op.
    let view = client.apply(
        client
            .session
            .list_finish_completion(all[0].id.clone(), client.revision),
    );
    assert_eq!(view.rows.len(), all.len());
}

#[test]
fn refusals_become_the_notice_with_the_apps_wording() {
    let mut client = Client::new(300);
    let id = client.fresh().rows[0].id.clone();
    client.complete(&id);
    // A row that is gone cannot start completing.
    assert!(!client.session.list_begin_completion(id));

    // Snoozing a delegated task gives the exact R18 wording.
    let waiting = client.choose("waiting");
    assert_ne!(waiting.rows, [], "the fixture delegates some tasks");
    client.send(ListKey::Down);
    let view = client.send(ListKey::Snooze);
    assert_eq!(
        view.snap.notice.as_deref(),
        Some(localized_error(&DomainError::SnoozeWaiting).as_str())
    );
    // The next action clears it.
    assert_eq!(client.send(ListKey::Down).snap.notice, None);

    // Blank composer text is ignored, like an idle composer.
    let view = client.capture("   ");
    assert_eq!(view.snap.notice, None);
}

#[test]
fn sidebar_choices_filter_the_list_and_return_from_other_screens() {
    let mut client = Client::new(300);
    let all = client.fresh();
    let inbox = client.choose("inbox");
    assert_eq!(inbox.snap.title, "Inbox");
    assert_eq!(inbox.snap.active_sidebar_id.as_deref(), Some("inbox"));
    assert_eq!(inbox.rows.len(), inbox.count_of("inbox") as usize);
    assert!(inbox.rows.len() < all.rows.len());
    assert_eq!(inbox.added, 0, "filtering reuses the table");

    let home = all.sidebar_id("Home");
    let project = client.choose(&home);
    assert_eq!(project.snap.title, "Home");
    assert!(
        !project.snap.headings.is_empty(),
        "a project view has headings"
    );
    assert!(
        project
            .snap
            .headings
            .iter()
            .all(|heading| (heading.before_index as usize) < project.rows.len())
    );

    for id in [home.as_str(), "heading:0", "project:nope", "bogus"] {
        let view = client.choose(id);
        assert!(!view.sent, "{id}");
        assert_eq!(view.snap.title, "Home");
    }

    // From another screen, a sidebar click returns to the list.
    client.session.shell_show(BridgeAppMode::Calendar);
    let back = client.choose("all");
    assert_eq!(client.session.shell_snapshot().mode, BridgeAppMode::List);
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
    let cleared = client.send(ListKey::Escape);
    assert_eq!(cleared.snap.query, "");
    assert_eq!(cleared.rows, all.rows);
}

#[test]
fn capture_files_into_the_project_on_screen() {
    let mut client = Client::new(100);
    let all = client.fresh();
    let inbox_before = all.count_of("inbox");

    let view = client.capture("Buy stamps");
    assert_eq!(view.count_of("inbox"), inbox_before + 1);
    assert_eq!(view.added, 1, "only the new row crosses with its text");

    let home = all.sidebar_id("Home");
    let before = client.choose(&home);
    let view = client.capture("Fix the gate");
    assert_eq!(view.rows.len(), before.rows.len() + 1);
    assert!(view.rows.iter().any(|row| row.title == "Fix the gate"));
    assert_eq!(view.count_of(&home), before.count_of(&home) + 1);
    assert_eq!(view.snap.notice, None);
}

/// Splits a completion at 50k rows into its Rust-side phases. Run with
/// `cargo test --release -p tally-ffi -- --ignored --nocapture phases`.
#[test]
#[ignore = "a measurement, not a check; slow in debug builds"]
fn phases_of_a_completion_at_50k() {
    use std::time::Instant;
    let client = Client::new(50_000);
    let report = client.session.run(|state| {
        let ms = |started: Instant| started.elapsed().as_secs_f64() * 1000.0;
        let started = Instant::now();
        let first = state.screens.list.build(&state.shell, 0);
        let mut lines = vec![format!("first snapshot {:.2}ms", ms(started))];
        let revision = first.rows_revision;
        for round in 0..5 {
            let id = state.shell.view_model.rows[round * 7];
            let started = Instant::now();
            state.shell.begin_completion(id);
            state.shell.finish_completion(id);
            let commit = ms(started);
            let started = Instant::now();
            let snap = state.screens.list.build(&state.shell, revision);
            let rows = snap.rows.unwrap();
            lines.push(format!(
                "complete: commit+refresh {commit:.2}ms · snapshot {:.2}ms ({} order, {} added)",
                ms(started),
                rows.order.len(),
                rows.added.len()
            ));
        }
        lines
    });
    for line in report.unwrap() {
        eprintln!("phases: {line}");
    }
}

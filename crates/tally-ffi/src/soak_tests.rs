//! The soak benchmark: thousands of mixed interactions against a lived-in
//! vault, timed the way the window sees them and with the process footprint
//! sampled as they run. See `docs/qa/perf-soak.md`.
//!
//! Every interaction is the sequence of bridge calls the Swift app makes for
//! it (the intent, then the snapshots it re-reads), timed end to end on this
//! thread, so each sample includes the worker hops. What Swift then does with
//! the snapshot (conversion, layout, drawing) is not included.
//!
//! Run one size per process, so the footprint belongs to that size alone:
//!
//! ```sh
//! cargo test --release -p tally-ffi -- --ignored --nocapture --exact soak_tests::soak_at_10k
//! ```

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use crate::TallySession;
use crate::common::BridgeSidebarKind;
use crate::screens::day::{BlockChoiceState, DayKey};
use crate::screens::details::{DetailsDraftRecord, DetailsTaskRecord, details_format_date};
use crate::screens::focus::FocusCommand;
use crate::screens::list::{ListAction, ListKey, ListRow, ListSnapshot};
use crate::screens::shell::{BridgeAppMode, ShellSnapshot};
use crate::screens::triage::TriageBridgeKey;
use crate::screens::waiting::WaitingBridgeKey;

/// Interactions per soak, unless `TALLY_SOAK_OPS` asks for another number.
const OPERATIONS: usize = 6_000;

fn operations() -> usize {
    std::env::var("TALLY_SOAK_OPS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(OPERATIONS)
}
/// The footprint is sampled every this many interactions.
const SAMPLE_EVERY: usize = 500;

#[test]
#[ignore = "a measurement, not a check; run it in release, one size per process"]
fn soak_at_1k() {
    soak(1_000);
}

#[test]
#[ignore = "a measurement, not a check; run it in release, one size per process"]
fn soak_at_10k() {
    soak(10_000);
}

#[test]
#[ignore = "a measurement, not a check; run it in release, one size per process"]
fn soak_at_50k() {
    soak(50_000);
}

/// The process footprint as `footprint(1)` reports it: the total
/// (`phys_footprint`, what Activity Monitor shows as Memory) and the dirty
/// malloc zones within it, in MiB.
#[derive(Debug, Clone, Copy)]
struct Footprint {
    total: f64,
    malloc: f64,
}

fn footprint() -> Footprint {
    let output = std::process::Command::new("/usr/bin/footprint")
        .arg(std::process::id().to_string())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    let total = text
        .lines()
        .find_map(|line| line.split("Footprint: ").nth(1))
        .and_then(|rest| size_mib(rest.split_whitespace().take(2)))
        .unwrap();
    // Category rows: "<dirty> <unit> <clean> <unit> <reclaimable> <unit> <regions> <name>".
    let malloc = text
        .lines()
        .filter(|line| line.contains(" Malloc ") && !line.contains("Metadata"))
        .filter_map(|line| size_mib(line.split_whitespace().take(2)))
        .sum();
    Footprint { total, malloc }
}

fn size_mib<'a>(mut parts: impl Iterator<Item = &'a str>) -> Option<f64> {
    let value: f64 = parts.next()?.parse().ok()?;
    let scale = match parts.next()? {
        "B" => 1.0 / 1024.0 / 1024.0,
        "KB" => 1.0 / 1024.0,
        "MB" => 1.0,
        "GB" => 1024.0,
        _ => return None,
    };
    Some(value * scale)
}

/// Per-interaction latencies.
#[derive(Default)]
struct Stats(BTreeMap<&'static str, Vec<Duration>>);

impl Stats {
    fn add(&mut self, name: &'static str, took: Duration) {
        self.0.entry(name).or_default().push(took);
    }

    fn count(&self) -> usize {
        self.0.values().map(Vec::len).sum()
    }

    fn table(&mut self) -> String {
        let mut out = String::from(
            "| interaction | n | p50 ms | p95 ms | p99 ms | max ms |\n|---|---:|---:|---:|---:|---:|\n",
        );
        let ms = |took: Duration| took.as_secs_f64() * 1000.0;
        for (name, samples) in &mut self.0 {
            samples.sort_unstable();
            let at = |p: f64| {
                let last = samples.len() - 1;
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    clippy::cast_precision_loss
                )]
                let index = ((last as f64) * p).round() as usize;
                ms(samples[index])
            };
            writeln!(
                out,
                "| {name} | {} | {:.2} | {:.2} | {:.2} | {:.2} |",
                samples.len(),
                at(0.50),
                at(0.95),
                at(0.99),
                ms(*samples.last().unwrap()),
            )
            .unwrap();
        }
        out
    }
}

/// The app's side of the bridge: the row table mirror `ListAdapter.swift`
/// keeps, and the latest snapshot of every screen the window holds.
struct App {
    session: TallySession,
    mode: BridgeAppMode,
    revision: u64,
    table: Vec<ListRow>,
    order: Vec<u32>,
    list: Option<ListSnapshot>,
    shell: Option<ShellSnapshot>,
    held: Vec<Box<dyn std::any::Any>>,
    stats: Stats,
    seq: u64,
}

impl App {
    fn new(session: TallySession) -> Self {
        let mut app = Self {
            session,
            mode: BridgeAppMode::List,
            revision: 0,
            table: Vec::new(),
            order: Vec::new(),
            list: None,
            shell: None,
            held: Vec::new(),
            stats: Stats::default(),
            seq: 0,
        };
        app.shell = Some(app.session.shell_snapshot());
        app.mode = app.shell.as_ref().unwrap().mode;
        app.list_reload();
        app
    }

    fn timed(&mut self, name: &'static str, work: impl FnOnce(&mut Self)) {
        let started = Instant::now();
        work(self);
        let took = started.elapsed();
        self.stats.add(name, took);
    }

    /// `ListAdapter.refresh`: the list snapshot, applied to the table.
    fn list_reload(&mut self) {
        let snap = self.session.list_snapshot(self.revision);
        if let Some(rows) = &snap.rows {
            if rows.reset {
                self.table.clear();
            }
            for entry in &rows.added {
                // A slot below the table's length replaces that row (a
                // bridge that keeps each task's slot); the next one appends.
                let slot = entry.slot as usize;
                assert!(slot <= self.table.len(), "new slots arrive in order");
                if slot == self.table.len() {
                    self.table.push(entry.row.clone());
                } else {
                    self.table[slot] = entry.row.clone();
                }
            }
            self.order.clone_from(&rows.order);
            self.revision = snap.rows_revision;
        }
        self.list = Some(snap);
    }

    fn shell_reload(&mut self) {
        let shell = self.session.shell_snapshot();
        self.mode = shell.mode;
        self.shell = Some(shell);
    }

    /// `TallyCore.dataChanged`: the shell, then the screen on show.
    fn data_changed(&mut self) {
        self.shell_reload();
        self.screen_reload();
    }

    fn screen_reload(&mut self) {
        match self.mode {
            BridgeAppMode::List => self.list_reload(),
            BridgeAppMode::Day => self.keep(self.session.day_snapshot()),
            BridgeAppMode::Focus => self.keep(self.session.focus_snapshot()),
            BridgeAppMode::Waiting => self.keep(self.session.waiting_snapshot()),
            BridgeAppMode::Triage => self.keep(self.session.triage_snapshot()),
        }
    }

    /// Holds a screen's latest snapshot, as its adapter does.
    fn keep<T: 'static>(&mut self, snapshot: T) {
        self.held.clear();
        self.held.push(Box::new(snapshot));
    }

    fn selected(&self) -> Option<String> {
        self.list.as_ref().and_then(|snap| snap.selected_id.clone())
    }

    fn row_id(&self, at: usize) -> Option<String> {
        let slot = *self.order.get(at % self.order.len().max(1))?;
        Some(self.table[slot as usize].id.clone())
    }

    fn sidebar_ids(&self) -> Vec<String> {
        let mut ids = vec!["all".to_owned(), "today".to_owned(), "inbox".to_owned()];
        if let Some(shell) = &self.shell {
            ids.extend(
                shell
                    .sidebar
                    .iter()
                    .filter(|item| matches!(item.kind, BridgeSidebarKind::Project { .. }))
                    .take(2)
                    .map(|item| item.id.clone()),
            );
        }
        ids
    }

    // Interactions. Each is the call sequence the Swift app makes.

    /// j / k: `TaskListScreenModel.apply`, then `reload`.
    fn nav(&mut self, key: ListKey) {
        self.timed("list: j/k", |app| {
            app.session.list_handle_key(key, false);
            app.list_reload();
        });
    }

    /// A row click.
    fn click(&mut self, at: usize) {
        let Some(id) = self.row_id(at) else { return };
        self.timed("list: click row", |app| {
            app.session.list_select(id);
            app.list_reload();
        });
    }

    /// A sidebar row (`TallyCore.chooseSidebar` through the list model).
    fn filter(&mut self, id: String) {
        self.timed("list: sidebar filter", |app| {
            app.session.list_choose_sidebar(id);
            app.list_reload();
            app.shell_reload();
        });
    }

    /// Opens details on the selection, then saves an edit (or closes
    /// unchanged) and gives the keyboard back to the list.
    fn details(&mut self, edit: bool) {
        let Some(id) = self.selected() else { return };
        let mut task: Option<DetailsTaskRecord> = None;
        self.timed("details: open", |app| {
            task = app.session.details_open(id);
            app.shell_reload();
            if let Some(task) = &task {
                if let Some(project) = &task.project_id {
                    app.session.details_project_name(project.clone());
                }
                if let Some(section) = &task.section_id {
                    app.session.details_section_name(section.clone());
                }
            }
        });
        let Some(task) = task else { return };
        if edit {
            self.seq += 1;
            let mut draft = draft_of(&task);
            draft.title = format!("{} ·{}", base_title(&task.title), self.seq % 10);
            let notes = draft.notes.lines().take(8).collect::<Vec<_>>().join("\n");
            draft.notes = format!("{notes}\nsoak edit {}", self.seq);
            self.timed("details: save + close", |app| {
                app.session.details_save(draft);
                app.data_changed();
            });
        } else {
            self.timed("details: close", Self::data_changed);
        }
    }

    /// ↵ with the completion animation: begin, then 460 ms later finish.
    fn complete(&mut self) {
        let Some(id) = self.selected() else { return };
        let mut began = false;
        self.timed("list: complete (begin)", |app| {
            began = app.session.list_begin_completion(id.clone());
            app.list_reload();
        });
        if began {
            self.timed("list: complete (finish)", |app| {
                app.session.list_finish_completion(id);
                app.list_reload();
                app.data_changed();
            });
        }
    }

    fn undo(&mut self) {
        self.timed("shell: undo", |app| {
            app.session.shell_undo(false);
            app.data_changed();
        });
    }

    fn redo(&mut self) {
        self.timed("shell: redo", |app| {
            app.session.shell_redo(false);
            app.data_changed();
        });
    }

    /// A list key that changes the task (start, priority, snooze), with the
    /// snooze the key hands back run as the model runs it.
    fn act(&mut self, name: &'static str, key: ListKey) {
        self.timed(name, |app| {
            if let Some(ListAction::Snooze { id }) = app.session.list_handle_key(key, false) {
                app.session.list_snooze(id);
            }
            app.list_reload();
            app.data_changed();
        });
    }

    /// ⌘K, a query typed one character at a time (each past the debounce),
    /// then esc.
    fn search(&mut self, query: &str) {
        self.timed("search: focus", |app| {
            app.session.list_handle_key(ListKey::CmdK, false);
            app.list_reload();
        });
        for end in 1..=query.len() {
            let typed = query[..end].to_owned();
            self.timed("search: keystroke", |app| {
                app.session.list_set_query(typed);
                app.list_reload();
            });
        }
        self.timed("search: clear", |app| {
            app.session.list_handle_key(ListKey::Escape, true);
            app.list_reload();
        });
    }

    /// `b`: the block picker on the next weekday (today's blocks may all be
    /// over), then ↵ on the first open block. Returns whether it planned.
    fn plan(&mut self) -> bool {
        let Some(id) = self.selected() else {
            return false;
        };
        let today: jiff::civil::Date = self.session.details_today().parse().unwrap();
        let date = (1..=3)
            .map(|days| today.checked_add(jiff::Span::new().days(days)).unwrap())
            .find(|date| {
                !matches!(
                    date.weekday(),
                    jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
                )
            })
            .unwrap()
            .to_string();
        let mut target = None;
        self.timed("plan: block picker", |app| {
            let day = app.session.block_choices(id.clone(), date);
            target = day
                .blocks
                .iter()
                .find(|block| block.state == BlockChoiceState::Open && !block.is_over)
                .map(|block| block.id.clone());
        });
        let Some(block) = target else {
            return false;
        };
        self.timed("plan: into block", |app| {
            app.session.plan_task_into(id, block);
            app.data_changed();
        });
        true
    }

    /// The list composer's ↵.
    fn capture_in_list(&mut self) {
        self.seq += 1;
        let text = format!("soak capture {} tomorrow", self.seq);
        self.timed("capture: list composer", |app| {
            let _ = app.session.list_capture(text, None);
            app.list_reload();
            app.data_changed();
        });
    }

    /// The global capture panel: a preview per keystroke, then ↵.
    fn capture_global(&mut self) {
        self.seq += 1;
        let text = format!("call the plumber {} p2", self.seq);
        for end in (4..=text.len()).step_by(4) {
            let typed = text[..end].to_owned();
            self.timed("capture: panel preview", |app| {
                app.session.shell_capture_preview(typed);
            });
        }
        self.timed("capture: panel file", |app| {
            let _ = app.session.shell_capture(text);
            app.data_changed();
        });
    }

    /// ⌘1–⌘4 and Tab: `TallyCore.show`, then the screen's own reload.
    fn show(&mut self, mode: BridgeAppMode) {
        let name = match mode {
            BridgeAppMode::List => "screen: to List",
            BridgeAppMode::Day => "screen: to Day",
            BridgeAppMode::Focus => "screen: to Focus",
            BridgeAppMode::Waiting => "screen: to Waiting",
            BridgeAppMode::Triage => "screen: to Triage",
        };
        self.timed(name, |app| {
            app.session.shell_flush_completions();
            app.session.list_close_delegate_picker();
            let shell = if mode == BridgeAppMode::Triage {
                app.session.shell_toggle_triage()
            } else {
                app.session.shell_show(mode)
            };
            app.mode = shell.mode;
            app.shell = Some(shell);
            app.screen_reload();
        });
    }

    fn day_key(&mut self, key: DayKey) {
        let name = match key {
            DayKey::NextDay | DayKey::PrevDay => "day: ←/→ (another date)",
            DayKey::NextTask | DayKey::PrevTask => "day: j/k (task)",
            _ => "day: ]/[ (block)",
        };
        self.timed(name, |app| {
            let outcome = app.session.day_handle(key);
            app.keep(outcome.snapshot);
        });
    }

    fn waiting_key(&mut self, key: WaitingBridgeKey) {
        self.timed("waiting: key", |app| {
            app.session.waiting_handle(key);
            app.keep(app.session.waiting_snapshot());
        });
    }

    fn triage_key(&mut self, key: TriageBridgeKey) {
        self.timed("triage: key", |app| {
            let step = app.session.triage_handle(key);
            app.keep(step);
            app.keep(app.session.triage_snapshot());
        });
    }

    fn focus_key(&mut self, command: FocusCommand) {
        self.timed("focus: key", |app| {
            app.session.focus_send(command, false);
            app.keep(app.session.focus_snapshot());
        });
    }

    /// The wake tick (`TallyCore.wakeTick`), refreshing when it changed.
    fn wake(&mut self) {
        self.timed("tick: wake check", |app| {
            if app.session.shell_check_wakes().changed {
                app.data_changed();
            }
        });
    }

    fn slot_counts(&self) -> (usize, usize) {
        let rust = self
            .session
            .run(|state| state.screens.list.table_len())
            .unwrap();
        (rust, self.table.len())
    }
}

/// The draft the modal holds right after opening `task`.
fn draft_of(task: &DetailsTaskRecord) -> DetailsDraftRecord {
    DetailsDraftRecord {
        task_id: task.id.clone(),
        title: task.title.clone(),
        notes: task.notes.clone().unwrap_or_default(),
        due: task
            .due_on
            .clone()
            .map_or_else(String::new, details_format_date),
        deadline: task
            .deadline_on
            .clone()
            .map_or_else(String::new, details_format_date),
        original_due: task.due_on.clone(),
        original_deadline: task.deadline_on.clone(),
        project_id: task.project_id.clone(),
        section_id: task.section_id.clone(),
        priority: task.priority,
        repeat: task.repeat.clone(),
        repeat_block_start: task.repeat_block_start,
        repeat_block_kind: task.repeat_block_kind.clone(),
    }
}

/// The title without a previous soak edit's suffix.
fn base_title(title: &str) -> &str {
    title.split(" ·").next().unwrap_or(title)
}

/// One round of a working session: browse and edit in the list, plan,
/// capture, then visit every other screen and come back.
fn round(app: &mut App, round: usize) {
    let filters = app.sidebar_ids();
    app.filter(filters[round % filters.len()].clone());
    for step in 0..12 {
        app.nav(if step % 4 == 3 {
            ListKey::Up
        } else {
            ListKey::Down
        });
    }
    app.click(round * 7 + 3);
    app.details(round % 3 != 2);
    app.wake();
    app.nav(ListKey::Down);
    app.complete();
    app.undo();
    app.redo();
    app.undo();
    app.nav(ListKey::Down);
    app.act("list: snooze", ListKey::Snooze);
    app.undo();
    app.nav(ListKey::Down);
    app.act("list: start", ListKey::Start);
    app.undo();
    #[allow(clippy::cast_possible_truncation, reason = "round % 4 + 1 is 1 to 4")]
    let level = (round % 4 + 1) as u8;
    app.act("list: priority", ListKey::Priority { level });
    app.wake();
    app.search(["review the", "slides", "plumber", "q3 budget"][round % 4]);
    app.nav(ListKey::Down);
    // Undone each time, so the blocks keep room for the next round's plan.
    if app.plan() {
        app.undo();
    }
    if round.is_multiple_of(3) {
        app.capture_in_list();
    } else if round % 3 == 1 {
        app.capture_global();
    }
    app.wake();

    app.show(BridgeAppMode::Day);
    for key in [
        DayKey::NextBlock,
        DayKey::NextBlock,
        DayKey::NextTask,
        DayKey::PrevBlock,
        DayKey::NextDay,
        DayKey::NextDay,
        DayKey::PrevDay,
        DayKey::PrevDay,
    ] {
        app.day_key(key);
    }
    app.wake();
    app.show(BridgeAppMode::Focus);
    app.focus_key(FocusCommand::OpenPicker);
    app.focus_key(FocusCommand::PickerDown);
    app.focus_key(FocusCommand::Escape);
    app.show(BridgeAppMode::Waiting);
    for key in [
        WaitingBridgeKey::Next,
        WaitingBridgeKey::Next,
        WaitingBridgeKey::Prev,
    ] {
        app.waiting_key(key);
    }
    app.show(BridgeAppMode::List);
    app.show(BridgeAppMode::Triage);
    app.triage_key(TriageBridgeKey::Priority { level });
    if round.is_multiple_of(2) {
        app.triage_key(TriageBridgeKey::Accept);
        app.undo();
    }
    app.show(BridgeAppMode::Triage);
    if app.mode != BridgeAppMode::List {
        app.show(BridgeAppMode::List);
    }
    app.wake();
}

fn soak(count: u32) {
    let before = footprint();
    let temp = tempfile::tempdir().unwrap();
    let started = Instant::now();
    crate::seed::seed_vault_with(temp.path(), count, true).unwrap();
    let seeded = started.elapsed();
    let seeded_footprint = footprint();
    let started = Instant::now();
    let session = TallySession::open_dev(temp.path().display().to_string(), 0).unwrap();
    let mut app = App::new(session);
    let opened = started.elapsed();
    let loaded = footprint();

    let mut report = format!(
        "## {count} tasks\n\nseed {:.0} ms · open + first snapshots {:.0} ms · {} list rows, {} sidebar rows\n\n",
        seeded.as_secs_f64() * 1000.0,
        opened.as_secs_f64() * 1000.0,
        app.order.len(),
        app.shell.as_ref().map_or(0, |shell| shell.sidebar.len()),
    );
    writeln!(
        report,
        "footprint MiB: process start {:.1} · after seeding {:.1} · after open {:.1} (malloc {:.1})\n",
        before.total, seeded_footprint.total, loaded.total, loaded.malloc
    )
    .unwrap();

    let mut samples = String::from(
        "| interactions | elapsed s | footprint MiB | malloc MiB | Rust slot table | Swift mirror table | visible rows |\n|---:|---:|---:|---:|---:|---:|---:|\n",
    );
    let soak_started = Instant::now();
    let sample = |app: &App, samples: &mut String| {
        let now = footprint();
        let (rust, mirror) = app.slot_counts();
        writeln!(
            samples,
            "| {} | {:.0} | {:.1} | {:.1} | {rust} | {mirror} | {} |",
            app.stats.count(),
            soak_started.elapsed().as_secs_f64(),
            now.total,
            now.malloc,
            app.order.len()
        )
        .unwrap();
    };
    sample(&app, &mut samples);
    let mut next_sample = SAMPLE_EVERY;
    let mut index = 0;
    let operations = operations();
    while app.stats.count() < operations {
        round(&mut app, index);
        index += 1;
        if app.stats.count() >= next_sample {
            sample(&app, &mut samples);
            next_sample += SAMPLE_EVERY;
        }
    }
    sample(&app, &mut samples);
    report.push_str(&samples);
    report.push('\n');
    report.push_str(&app.stats.table());
    drop(app);
    writeln!(
        report,
        "\nfootprint after closing the session: {:.1} MiB",
        footprint().total
    )
    .unwrap();
    eprintln!("{report}");
}

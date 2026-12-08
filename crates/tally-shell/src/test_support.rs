//! Fixtures for tests of the shell and of the windows built on it.
//!
//! Every fixture opens a fresh encrypted store in a temporary directory with a
//! fixed test key, so no test touches the real vault or the Keychain. The
//! returned [`tempfile::TempDir`] keeps the database alive for the test.

#![allow(
    clippy::unwrap_used,
    clippy::missing_panics_doc,
    reason = "test fixtures: a failed setup should stop the test loudly"
)]

use std::sync::{Arc, Mutex};

use tally_core::test_support::{FixedClock, ts, ts_within};
use tally_core::{
    Clock, Controller, ControllerSeed, HeldItem, LocalDate, Person, State, Task, TaskId, Timestamp,
    WipCap,
};
use tally_store::TaskStore;

use crate::shell::{AppMode, Shell};
use crate::view_model::SidebarKind;

/// A clock a test can move while the controller holds a shared handle.
#[derive(Debug, Clone)]
pub struct MovableClock(Arc<Mutex<FixedClock>>);

impl MovableClock {
    /// A clock fixed on `day`.
    pub fn at(day: LocalDate) -> Self {
        Self(Arc::new(Mutex::new(FixedClock::at(day))))
    }

    /// Moves the clock to `to` on the local date `day`.
    pub fn advance(&self, to: Timestamp, day: LocalDate) {
        *self.0.lock().unwrap() = FixedClock { now: to, date: day };
    }
}

impl Clock for MovableClock {
    fn now_utc(&self) -> Timestamp {
        self.0.lock().unwrap().now
    }

    fn local_calendar(&self, _instant: Timestamp) -> (LocalDate, jiff::tz::TimeZone) {
        (self.0.lock().unwrap().date, jiff::tz::TimeZone::UTC)
    }
}

/// An empty controller over a fresh store in `dir`, fixed on 2026-11-25.
pub fn stored_controller(dir: &tempfile::TempDir) -> Controller<TaskStore> {
    stored_controller_with(dir, Vec::new())
}

/// A controller over a fresh store in `dir` holding `tasks`, fixed on
/// 2026-11-25.
pub fn stored_controller_with(dir: &tempfile::TempDir, tasks: Vec<Task>) -> Controller<TaskStore> {
    let mut store = TaskStore::open(&dir.path().join("tally.db"), &[3u8; 32]).unwrap();
    for task in &tasks {
        store.insert(task).unwrap();
    }
    Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks,
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        store,
        Box::new(FixedClock::at(tally_core::test_support::date(2026, 11, 25))),
    )
}

/// Builds a shell over a fresh temporary store and the given movable clock.
pub fn wake_app(
    clock: MovableClock,
    today: LocalDate,
    mode: AppMode,
) -> (Shell, tempfile::TempDir) {
    wake_app_with(clock, today, mode, Vec::new(), Vec::new())
}

/// Builds a wake-test shell with seeded tasks and held rows.
pub fn wake_app_with(
    clock: MovableClock,
    today: LocalDate,
    mode: AppMode,
    tasks: Vec<Task>,
    held: Vec<HeldItem>,
) -> (Shell, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut store = TaskStore::open(&dir.path().join("tally.db"), &[5u8; 32]).unwrap();
    for task in &tasks {
        store.insert(task).unwrap();
    }
    for item in &held {
        store.insert_held(item).unwrap();
    }
    let templates = store.day_templates().unwrap();
    let controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates,
            tasks,
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held,
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        store,
        Box::new(clock),
    );
    let app = Shell {
        mode,
        ..Shell::new(Some(controller), today)
    };
    (app, dir)
}

/// Builds a shell with one task delegated to Priya, chased today.
pub fn waiting_app(
    clock: MovableClock,
    day: LocalDate,
    mode: AppMode,
) -> (Shell, tempfile::TempDir, TaskId) {
    waiting_app_with_start(clock, day, mode, false)
}

/// Like [`waiting_app`], optionally marking the waiting task as started.
pub fn waiting_app_with_start(
    clock: MovableClock,
    day: LocalDate,
    mode: AppMode,
    started: bool,
) -> (Shell, tempfile::TempDir, TaskId) {
    let dir = tempfile::tempdir().unwrap();
    let mut store = TaskStore::open(&dir.path().join("tally.db"), &[7u8; 32]).unwrap();
    let person = Person::new("Priya", None, ts(1)).unwrap();
    store.insert_person(&person).unwrap();
    let delegated_at = day
        .at(12, 0, 0, 0)
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .unwrap()
        .timestamp();
    let mut task = Task::new("reply to Priya", ts_within(day, 8, 0)).unwrap();
    task.state = State::Waiting;
    task.assignee_id = Some(person.id);
    task.delegated_at = Some(delegated_at);
    task.chase_on = Some(day);
    if started {
        task.started_at = Some(ts_within(day, 8, 0));
    }
    let id = task.id;
    store.insert(&task).unwrap();
    let templates = store.day_templates().unwrap();
    let controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates,
            tasks: vec![task],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: vec![person],
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        store,
        Box::new(clock),
    );
    let mut app = Shell {
        mode,
        ..Shell::new(Some(controller), day)
    };
    app.refresh_rows();
    app.refresh_waiting();
    (app, dir, id)
}

/// Returns the sidebar Waiting `(total, due)` counts.
pub fn waiting_sidebar_count(app: &Shell) -> (u32, u32) {
    app.view_model
        .sidebar
        .iter()
        .find(|item| item.kind == SidebarKind::Waiting)
        .map_or((0, 0), |item| (item.count, item.due))
}

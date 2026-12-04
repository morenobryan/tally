//! The exported session object: one open spike vault, its controller and the
//! list view model.
//!
//! # Threading
//!
//! `UniFFI` objects must be `Send + Sync`, but [`TaskListViewModel`] shares its
//! row cache through `Rc`, so it can never cross threads. The session
//! therefore owns a worker thread that opens the vault, builds the controller
//! and the view model, and runs every call. An exported method sends a closure
//! over a channel and waits for the reply, so calls stay synchronous for
//! Swift. No `unsafe` is needed. Dropping the session stops the worker and
//! waits for it, so the vault lock is released before the drop returns.
//!
//! [`TaskListViewModel`]: tally_viewmodel::view_model::TaskListViewModel

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Instant;

use tally_core::{Controller, Query, State};
use tally_store::TaskStore;

use crate::error::SpikeError;
use crate::list::{BridgeKey, BridgeRows, BridgeSnapshot, ListState};
use crate::load::build_controller;
use crate::seed::seed_vault;
use crate::vault;

/// How long opening the session took, in milliseconds, by phase. Seeding is
/// never included.
// The `_ms` suffix keeps the unit visible in the generated Swift (`storeMs`),
// where there is no `Duration` type to carry it.
#[allow(clippy::struct_field_names)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Record)]
pub struct OpenTiming {
    /// Opening the encrypted database: lock, key, migrations.
    pub store_ms: u32,
    /// Reading every row and building the controller's index.
    pub index_ms: u32,
    /// The app's startup writes: rollover, today's template, held expiry.
    pub startup_writes_ms: u32,
    /// The list view model's first refresh: filtering, row and sidebar caches.
    pub view_model_ms: u32,
    /// Everything above, end to end.
    pub total_ms: u32,
}

/// Everything the worker thread owns.
pub type SessionState = ListState;

type Job = Box<dyn FnOnce(&mut SessionState) + Send>;

/// The worker thread and the channel feeding it.
#[derive(Debug)]
struct Worker {
    jobs: Option<mpsc::Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

/// What the worker reports once the vault is open.
struct Opened {
    timing: OpenTiming,
    warnings: Vec<String>,
}

impl Worker {
    /// Starts the worker, which opens the vault in `dir` and builds the
    /// controller and view model, then serves calls until the session drops.
    fn open(dir: PathBuf) -> Result<(Self, Opened), SpikeError> {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (ready, opened) = mpsc::sync_channel::<Result<Opened, SpikeError>>(1);
        let thread = std::thread::Builder::new()
            .name("tally-ffi-session".to_owned())
            .spawn(move || {
                let (mut state, report) = match open_state(&dir) {
                    Ok(pair) => pair,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                if ready.send(Ok(report)).is_err() {
                    return;
                }
                while let Ok(job) = inbox.recv() {
                    job(&mut state);
                }
            })
            .map_err(|error| SpikeError::vault(format!("could not start the session: {error}")))?;
        let report = opened.recv().map_err(|_| {
            SpikeError::load("the session thread stopped while opening the vault")
        })??;
        Ok((
            Self {
                jobs: Some(jobs),
                thread: Some(thread),
            },
            report,
        ))
    }

    /// Runs `job` on the worker and waits for its result; `None` when the
    /// worker has stopped (only after a panic, which the lints rule out).
    fn call<R: Send + 'static>(
        &self,
        job: impl FnOnce(&mut SessionState) -> R + Send + 'static,
    ) -> Option<R> {
        let (reply, result) = mpsc::sync_channel(1);
        let job: Job = Box::new(move |state| {
            let _ = reply.send(job(state));
        });
        self.jobs.as_ref()?.send(job).ok()?;
        result.recv().ok()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Closing the channel ends the worker's loop; joining waits for the
        // controller (and the vault lock) to be dropped.
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Opens the store, builds the controller and refreshes the view model,
/// timing each phase. Runs on the worker thread.
fn open_state(dir: &Path) -> Result<(SessionState, Opened), SpikeError> {
    tally_viewmodel::i18n::init(Some("en".to_owned()));
    let started = Instant::now();
    let store = vault::open_store(dir).map_err(SpikeError::vault)?;
    let store_ms = started.elapsed().as_millis();
    let loaded = build_controller(store).map_err(SpikeError::load)?;
    let view_model_started = Instant::now();
    let state = ListState::new(loaded.controller);
    let view_model_ms = view_model_started.elapsed().as_millis();
    let total_ms = started.elapsed().as_millis();
    let ms = |value: u128| u32::try_from(value).unwrap_or(u32::MAX);
    Ok((
        state,
        Opened {
            timing: OpenTiming {
                store_ms: ms(store_ms),
                index_ms: ms(loaded.phases.index_ms),
                startup_writes_ms: ms(loaded.phases.startup_writes_ms),
                view_model_ms: ms(view_model_ms),
                total_ms: ms(total_ms),
            },
            warnings: loaded.warnings,
        },
    ))
}

const STOPPED: &str = "the Rust session stopped";

/// The snapshot returned when the worker has stopped.
fn stopped_snapshot() -> BridgeSnapshot {
    BridgeSnapshot {
        rows_revision: 0,
        rows: Some(BridgeRows {
            reset: true,
            added: Vec::new(),
            order: Vec::new(),
        }),
        headings: Vec::new(),
        selected_id: None,
        title: String::new(),
        query: String::new(),
        sidebar: Vec::new(),
        active_sidebar_id: None,
        wip_started: 0,
        wip_cap: 0,
        error: Some(STOPPED.to_owned()),
    }
}

/// An open spike vault: a controller and list view model over `spike.db` in
/// one directory, served by a worker thread (see the module docs).
///
/// The store holds the vault lock until the session is dropped, so a second
/// session or a reseed of the same directory fails cleanly instead of racing.
#[derive(Debug, uniffi::Object)]
pub struct SpikeSession {
    worker: Worker,
    dir: PathBuf,
    timing: OpenTiming,
    seeded: bool,
    warnings: Vec<String>,
}

// `UniFFI` passes strings across the boundary by value, and `#[must_use]`
// means nothing to the generated Swift; an allow on the impl reaches every
// exported method.
#[allow(clippy::needless_pass_by_value, clippy::must_use_candidate)]
#[uniffi::export]
impl SpikeSession {
    /// Opens the spike vault in `dir` (empty for the default
    /// `~/Library/Application Support/TallySpike`), first seeding it with
    /// `seed_count` tasks when it has no database yet (0 means
    /// [`crate::DEFAULT_SEED_COUNT`]). Seeding is not part of
    /// [`Self::open_timing`].
    ///
    /// # Errors
    ///
    /// Returns [`SpikeError::Vault`] when the vault cannot be created, opened
    /// or locked, [`SpikeError::Seed`] when seeding fails, and
    /// [`SpikeError::Load`] when the controller cannot be built.
    #[uniffi::constructor]
    pub fn new(dir: String, seed_count: u32) -> Result<Self, SpikeError> {
        let dir = vault::resolve_dir(&dir)?;
        let seeded = !vault::exists(&dir);
        if seeded {
            let count = if seed_count == 0 {
                crate::DEFAULT_SEED_COUNT
            } else {
                seed_count
            };
            seed_vault(&dir, count)?;
        }
        Self::open_existing(dir, seeded)
    }

    /// Open tasks (inbox, active and waiting, snoozed included).
    pub fn task_count(&self) -> u32 {
        self.worker
            .call(|state| open_task_count(&state.controller))
            .map_or(0, |open| u32::try_from(open).unwrap_or(u32::MAX))
    }

    /// Milliseconds to open the store, build the index, run startup writes
    /// and refresh the view model.
    pub const fn open_timing_ms(&self) -> u32 {
        self.timing.total_ms
    }

    /// The same timing, by phase.
    pub const fn open_timing(&self) -> OpenTiming {
        self.timing
    }

    /// Whether this session created and seeded the vault before opening it.
    pub const fn was_seeded(&self) -> bool {
        self.seeded
    }

    /// The vault's database path.
    pub fn vault_path(&self) -> String {
        vault::db_path(&self.dir).display().to_string()
    }

    /// Non-fatal startup problems the app would print to stderr.
    pub fn startup_warnings(&self) -> Vec<String> {
        self.warnings.clone()
    }

    /// The list as it stands. Rows are included only when they changed since
    /// `known_revision` (0 always includes them).
    pub fn snapshot(&self, known_revision: u64) -> BridgeSnapshot {
        self.list(move |state| state.snapshot(known_revision))
    }

    /// Spike prototype: the list with only its first `limit` rows and row
    /// revision 0, for a first paint that does not wait for every row. The
    /// next call with known revision 0 sends them all.
    pub fn first_page(&self, limit: u32) -> BridgeSnapshot {
        self.list(move |state| state.first_page(limit))
    }

    /// Applies one list key and returns the next snapshot.
    pub fn send(&self, key: BridgeKey, known_revision: u64) -> BridgeSnapshot {
        self.list(move |state| state.send(key, known_revision))
    }

    /// Selects the visible task with this ULID.
    pub fn select(&self, id: String, known_revision: u64) -> BridgeSnapshot {
        self.list(move |state| state.select(&id, known_revision))
    }

    /// Chooses a sidebar row by its id ("inbox", "project:<ulid>", ...).
    pub fn choose_sidebar(&self, id: String, known_revision: u64) -> BridgeSnapshot {
        self.list(move |state| state.choose_sidebar(&id, known_revision))
    }

    /// Replaces the search text.
    pub fn set_query(&self, query: String, known_revision: u64) -> BridgeSnapshot {
        self.list(move |state| state.set_query(query, known_revision))
    }

    /// Files one line of capture text, into the project on screen when the
    /// list shows one.
    ///
    /// # Errors
    ///
    /// Returns [`SpikeError::Capture`] when the text is refused.
    pub fn capture(&self, text: String, known_revision: u64) -> Result<BridgeSnapshot, SpikeError> {
        self.worker
            .call(move |state| state.capture(&text, known_revision))
            .unwrap_or_else(|| Err(SpikeError::capture(STOPPED)))
    }

    /// Completes the task with this ULID (after the view's animation).
    pub fn complete(&self, id: String, known_revision: u64) -> BridgeSnapshot {
        self.list(move |state| state.complete(&id, known_revision))
    }
}

impl SpikeSession {
    /// Opens an existing (or empty) vault in an already-resolved directory,
    /// timing every phase.
    ///
    /// # Errors
    ///
    /// Returns [`SpikeError::Vault`] when the store cannot be opened and
    /// [`SpikeError::Load`] when a read fails while building the controller.
    pub fn open_existing(dir: PathBuf, seeded: bool) -> Result<Self, SpikeError> {
        let (worker, opened) = Worker::open(dir.clone())?;
        Ok(Self {
            worker,
            dir,
            timing: opened.timing,
            seeded,
            warnings: opened.warnings,
        })
    }

    /// Runs `job` against the session state on the worker thread.
    ///
    /// Returns `None` only when the worker has stopped.
    pub fn with_state<R: Send + 'static>(
        &self,
        job: impl FnOnce(&mut SessionState) -> R + Send + 'static,
    ) -> Option<R> {
        self.worker.call(job)
    }

    fn list(
        &self,
        job: impl FnOnce(&mut SessionState) -> BridgeSnapshot + Send + 'static,
    ) -> BridgeSnapshot {
        self.worker.call(job).unwrap_or_else(stopped_snapshot)
    }
}

/// Open tasks (inbox, active and waiting, snoozed included) in `controller`.
fn open_task_count(controller: &Controller<TaskStore>) -> usize {
    let query = Query {
        states: vec![State::Inbox, State::Active, State::Waiting],
        include_snoozed: true,
        ..Query::new(controller.now())
    };
    controller.tasks(&query).len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_session_seeds_an_empty_directory_and_counts_its_tasks() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("vault");
        let session = SpikeSession::new(dir.display().to_string(), 300).unwrap();
        assert!(session.was_seeded());
        assert_eq!(session.task_count(), 300);
        assert_eq!(session.startup_warnings(), Vec::<String>::new());
        let timing = session.open_timing();
        assert!(timing.total_ms >= timing.store_ms);
        assert!(timing.total_ms >= timing.view_model_ms);
        assert_eq!(session.open_timing_ms(), timing.total_ms);
        assert!(session.vault_path().ends_with("vault/spike.db"));
    }

    #[test]
    fn an_existing_vault_is_opened_without_reseeding() {
        let temp = tempfile::tempdir().unwrap();
        seed_vault(temp.path(), 40).unwrap();
        let session = SpikeSession::new(temp.path().display().to_string(), 999).unwrap();
        assert!(!session.was_seeded());
        assert_eq!(session.task_count(), 40);
    }

    #[test]
    fn a_second_session_on_the_same_vault_is_an_error_not_a_panic() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().display().to_string();
        let _first = SpikeSession::new(path.clone(), 10).unwrap();
        assert!(matches!(
            SpikeSession::new(path, 10),
            Err(SpikeError::Vault { .. })
        ));
    }

    #[test]
    fn dropping_a_session_releases_the_vault_at_once() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().display().to_string();
        drop(SpikeSession::new(path.clone(), 10).unwrap());
        seed_vault(temp.path(), 5).unwrap();
        assert_eq!(SpikeSession::new(path, 10).unwrap().task_count(), 5);
    }

    #[test]
    fn a_session_is_send_and_sync() {
        const fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<SpikeSession>();
    }
}

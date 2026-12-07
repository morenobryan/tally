//! The exported session: one open vault and its [`Shell`], served by a
//! worker thread (see [`crate::worker`]).
//!
//! This file holds only opening and the state layout. The calls a window
//! makes live with their screen in [`crate::screens`], each in its own
//! `#[uniffi::export] impl TallySession` block, so screens can be added
//! without touching this file.

use std::path::{Path, PathBuf};
use std::time::Instant;

use tally_shell::Shell;
use tally_store::VaultLock;

use crate::dev;
use crate::error::StartupError;
use crate::screens::Screens;
use crate::worker::Worker;

/// Everything the worker thread owns.
#[derive(Debug)]
pub struct SessionState {
    /// The app orchestration: controller, every view model, mode, notices.
    pub shell: Shell,
    /// Per-screen bridge state (row tables, screen notices), one field per
    /// screen. See [`crate::screens`].
    pub screens: Screens,
    /// Where Back Up Vault writes; `None` means the shell's default
    /// (`Application Support/Tally/Backups`). A dev vault backs up beside
    /// itself.
    pub backup_dir: Option<PathBuf>,
    /// The process lock handed back by `close_for_quit`, held until the
    /// session drops (at process exit in the app).
    pub quit_lock: Option<VaultLock>,
}

impl SessionState {
    /// Wraps an opened shell.
    pub fn new(shell: Shell, backup_dir: Option<PathBuf>) -> Self {
        Self {
            shell,
            screens: Screens::default(),
            backup_dir,
            quit_lock: None,
        }
    }
}

/// An open vault, its shell and every screen's bridge state.
///
/// The vault lock is held from opening until the session drops, so a second
/// session on the same vault fails with "Tally is already running" instead of
/// racing.
#[derive(Debug, uniffi::Object)]
pub struct TallySession {
    /// The MCP bridge; declared first so it stops before the worker joins.
    bridge: std::sync::Mutex<Option<crate::app_bridge::AppBridge>>,
    observer: crate::app_bridge::ObserverSlot,
    worker: Worker,
    dev_dir: Option<PathBuf>,
    created: bool,
}

// `UniFFI` passes strings across the boundary by value, and `#[must_use]`
// means nothing to the generated Swift.
#[allow(clippy::needless_pass_by_value, clippy::must_use_candidate)]
#[uniffi::export]
impl TallySession {
    /// Opens the development vault in `dir` with the fixed dev key and the
    /// appearance file `dir/appearance`. An empty folder first gets a vault
    /// seeded with `seed` tasks (0: an empty vault). Never touches the
    /// Keychain or the real vault, and refuses the real vault's folder.
    ///
    /// Call [`crate::init_i18n`] first.
    ///
    /// # Errors
    ///
    /// Returns [`StartupError`] when the folder or vault cannot be prepared
    /// or opened.
    #[uniffi::constructor]
    pub fn open_dev(dir: String, seed: u32) -> Result<Self, StartupError> {
        let started = Instant::now();
        let dir = dev::resolve_dir(&dir)?;
        let created = dev::prepare(&dir, seed)?;
        let worker = {
            let dir = dir.clone();
            Worker::open(move || {
                let shell = Shell::load_from(
                    &dev::db_path(&dir),
                    &dev::key_provider(),
                    Some(dev::appearance_path(&dir)),
                    started,
                )?;
                Ok(SessionState::new(shell, Some(dir.join("Backups"))))
            })?
        };
        Ok(Self::with_bridge(
            worker,
            &dev::db_path(&dir),
            Some(dir),
            created,
        ))
    }

    /// Opens the real vault in `~/Library/Application Support/Tally` with the
    /// Keychain key ([`Shell::load`]). Only the release app calls this; debug
    /// builds of the app refuse to start without `TALLY_DEV_VAULT_DIR`, and no
    /// test may call it.
    ///
    /// Call [`crate::init_i18n`] first.
    ///
    /// # Errors
    ///
    /// Returns the shell's localized [`StartupError`].
    #[uniffi::constructor]
    pub fn open_production() -> Result<Self, StartupError> {
        let started = Instant::now();
        let worker = Worker::open(move || Ok(SessionState::new(Shell::load(started)?, None)))?;
        let vault = std::env::var_os("HOME")
            .map(|home| tally_platform::vault_path(std::path::Path::new(&home)));
        Ok(match vault {
            Some(vault) => Self::with_bridge(worker, &vault, None, false),
            None => Self::without_bridge(worker, None, false),
        })
    }

    /// The dev vault's database path, or `None` for the real vault.
    pub fn dev_vault_path(&self) -> Option<String> {
        self.dev_dir
            .as_deref()
            .map(|dir| dev::db_path(dir).display().to_string())
    }

    /// Registers who hears about vault changes made outside the window (an
    /// MCP client writing through the bridge). Called from the bridge thread.
    pub fn set_vault_observer(
        &self,
        observer: std::sync::Arc<dyn crate::app_bridge::VaultObserver>,
    ) {
        self.observer.set(observer);
    }

    /// Whether opening created (and possibly seeded) the dev vault.
    pub const fn created_dev_vault(&self) -> bool {
        self.created
    }

    /// The startup phases in milliseconds, one line for stderr.
    pub fn startup_trace(&self) -> String {
        self.run(|state| state.shell.trace.borrow().to_string())
            .unwrap_or_default()
    }
}

impl TallySession {
    fn with_bridge(worker: Worker, vault: &Path, dev_dir: Option<PathBuf>, created: bool) -> Self {
        let session = Self::without_bridge(worker, dev_dir, created);
        let bridge = crate::app_bridge::AppBridge::start(
            vault,
            session.worker.handle(),
            session.observer.clone(),
        );
        if let Ok(mut slot) = session.bridge.lock() {
            *slot = bridge;
        }
        session
    }

    fn without_bridge(worker: Worker, dev_dir: Option<PathBuf>, created: bool) -> Self {
        Self {
            bridge: std::sync::Mutex::new(None),
            observer: crate::app_bridge::ObserverSlot::default(),
            worker,
            dev_dir,
            created,
        }
    }

    /// Stops the MCP bridge (quit): later MCP writes wait for the lock.
    pub fn stop_bridge(&self) {
        if let Ok(mut slot) = self.bridge.lock() {
            *slot = None;
        }
    }

    /// Runs `job` against the session state on the worker thread and waits
    /// for its result. `None` only when the worker has stopped.
    ///
    /// Every screen's exports go through this.
    pub fn run<R: Send + 'static>(
        &self,
        job: impl FnOnce(&mut SessionState) -> R + Send + 'static,
    ) -> Option<R> {
        self.worker.call(job)
    }

    /// The dev folder, when this session opened one.
    pub fn dev_dir(&self) -> Option<&Path> {
        self.dev_dir.as_deref()
    }
}

/// The message calls report once the worker has stopped.
pub const STOPPED: &str = "the Rust session stopped";

#[cfg(test)]
#[path = "session_tests.rs"]
pub(crate) mod tests;

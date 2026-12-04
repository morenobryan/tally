//! The exported session object: one open spike vault and its controller.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use tally_core::{Controller, Query, State};
use tally_store::TaskStore;

use crate::error::SpikeError;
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
    /// Everything above, end to end.
    pub total_ms: u32,
}

/// Everything behind the session's lock. Wave 2 adds the list view model here,
/// next to the controller it reads, so one lock covers both.
#[derive(Debug)]
pub struct SessionState {
    /// The controller, owning the open store.
    pub controller: Controller<TaskStore>,
}

/// An open spike vault: a controller over `spike.db` in one directory.
///
/// `UniFFI` objects are shared across threads (`Send + Sync`), so the state sits
/// behind a [`Mutex`]. The store holds the vault lock until the session is
/// dropped, so a second session or a reseed of the same directory fails
/// cleanly instead of racing.
#[derive(Debug, uniffi::Object)]
pub struct SpikeSession {
    state: Mutex<SessionState>,
    dir: PathBuf,
    timing: OpenTiming,
    seeded: bool,
    warnings: Vec<String>,
}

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
    // `UniFFI` passes strings across the boundary by value.
    #[allow(clippy::needless_pass_by_value)]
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
        let open = open_task_count(&self.lock().controller);
        u32::try_from(open).unwrap_or(u32::MAX)
    }

    /// Milliseconds to open the store, build the index and run startup writes.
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
        let started = Instant::now();
        let store = vault::open_store(&dir).map_err(SpikeError::vault)?;
        let store_ms = started.elapsed().as_millis();
        let loaded = build_controller(store).map_err(SpikeError::load)?;
        let total_ms = started.elapsed().as_millis();
        let ms = |value: u128| u32::try_from(value).unwrap_or(u32::MAX);
        Ok(Self {
            state: Mutex::new(SessionState {
                controller: loaded.controller,
            }),
            dir,
            timing: OpenTiming {
                store_ms: ms(store_ms),
                index_ms: ms(loaded.phases.index_ms),
                startup_writes_ms: ms(loaded.phases.startup_writes_ms),
                total_ms: ms(total_ms),
            },
            seeded,
            warnings: loaded.warnings,
        })
    }

    /// Locks the session state. A panic while the lock was held cannot leave
    /// the controller half-written (its writes are transactional), so a
    /// poisoned lock is recovered rather than propagated across the FFI.
    pub fn lock(&self) -> MutexGuard<'_, SessionState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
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
    fn a_session_is_send_and_sync() {
        const fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<SpikeSession>();
    }
}

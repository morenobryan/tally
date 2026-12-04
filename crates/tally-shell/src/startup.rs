//! Startup phase diagnostics, not launch-to-interactive measurements.
//!
//! The shell fills the phases while it opens the vault; the app logs them to
//! stderr at launch (the bridge's `startup_trace` line).

use std::time::Instant;

/// Inside-main startup timings for opening the vault.
#[derive(Debug)]
pub struct StartupTrace {
    /// Preparing the vault path and acquiring exclusive ownership.
    pub vault_ms: u128,
    /// Keychain read, or generation and storage of a new key.
    pub key_ms: u128,
    /// Opening `SQLCipher`, verifying the key, and running migrations.
    pub open_ms: u128,
    /// Reading every task and building the in-memory index.
    pub index_ms: u128,
    /// Materialising today's template blocks, when the date was empty.
    pub template_ms: u128,
    /// Creating and refreshing the initial view model.
    pub view_model_ms: u128,
    started: Instant,
}

impl StartupTrace {
    /// Starts the clock for a process whose `main` began at `started`.
    #[must_use]
    pub const fn new(started: Instant) -> Self {
        Self {
            vault_ms: 0,
            key_ms: 0,
            open_ms: 0,
            index_ms: 0,
            template_ms: 0,
            view_model_ms: 0,
            started,
        }
    }

    /// Milliseconds since `main` began.
    #[must_use]
    pub fn elapsed_ms(&self) -> u128 {
        self.started.elapsed().as_millis()
    }
}

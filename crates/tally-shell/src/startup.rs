//! Startup phase diagnostics, not launch-to-interactive measurements.
//!
//! The shell fills the phases while it opens the vault; the app logs them to
//! stderr at launch (the bridge's `startup_trace` line).

use std::fmt;
use std::time::{Duration, Instant};

/// Inside-main startup timings for opening the vault.
#[derive(Debug)]
pub struct StartupTrace {
    /// Preparing the vault path and acquiring exclusive ownership.
    pub vault: Duration,
    /// Keychain read, or generation and storage of a new key.
    pub key: Duration,
    /// Opening `SQLCipher`, verifying the key, and running migrations.
    pub open: Duration,
    /// Reading every task and building the in-memory index.
    pub index: Duration,
    /// Materialising today's template blocks, when the date was empty.
    pub template: Duration,
    /// Creating and refreshing the initial view model.
    pub view_model: Duration,
    /// From `started` (the process's or session's own clock) until the
    /// shell finished loading: every phase above plus the work between them
    /// (and, for a dev vault, preparing and seeding it).
    pub total: Duration,
    started: Instant,
}

impl StartupTrace {
    /// Starts the clock for a process whose `main` began at `started`.
    #[must_use]
    pub const fn new(started: Instant) -> Self {
        Self {
            vault: Duration::ZERO,
            key: Duration::ZERO,
            open: Duration::ZERO,
            index: Duration::ZERO,
            template: Duration::ZERO,
            view_model: Duration::ZERO,
            total: Duration::ZERO,
            started,
        }
    }

    /// Milliseconds since `main` began.
    #[must_use]
    pub fn elapsed_ms(&self) -> u128 {
        self.started.elapsed().as_millis()
    }

    /// Stamps [`total`](Self::total) with the time since `started`.
    pub fn finish(&mut self) {
        self.total = self.started.elapsed();
    }
}

/// One stderr line, in fractional milliseconds: a small vault opens each
/// phase in well under a millisecond, which whole milliseconds report as 0.
impl fmt::Display for StartupTrace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "vault {} · key {} · open {} · index {} · template {} · view model {} · total {}",
            Ms(self.vault),
            Ms(self.key),
            Ms(self.open),
            Ms(self.index),
            Ms(self.template),
            Ms(self.view_model),
            Ms(self.total),
        )
    }
}

/// A duration printed as milliseconds with two decimals.
struct Ms(Duration);

impl fmt::Display for Ms {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.2}ms", self.0.as_secs_f64() * 1000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_keeps_sub_millisecond_phases() {
        let mut trace = StartupTrace::new(Instant::now());
        trace.open = Duration::from_micros(1_250);
        trace.index = Duration::from_micros(40);
        let line = trace.to_string();
        assert!(line.contains("open 1.25ms"), "{line}");
        assert!(line.contains("index 0.04ms"), "{line}");
    }

    #[test]
    fn finish_measures_from_the_start() {
        let started = Instant::now();
        let mut trace = StartupTrace::new(started);
        std::thread::sleep(Duration::from_millis(2));
        trace.finish();
        assert!(trace.total >= Duration::from_millis(2), "{:?}", trace.total);
    }
}

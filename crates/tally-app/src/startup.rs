//! Cold-start phase timing for the 100 ms budget.
//!
//! Tracing costs a handful of `Instant` reads and one environment lookup, and
//! uses no logging dependency: one line goes to stderr, once, only when
//! `TALLY_TRACE=1` is set.

use std::time::Instant;

/// One cold start, split into its four phases.
///
/// `first_frame_ms` runs from the top of `main`, so it is also the total. The
/// other three are durations; view-model refresh, window creation, and first
/// layout are the gap between their sum and `first_frame_ms`.
#[derive(Debug)]
pub(crate) struct StartupTrace {
    /// Keychain read, or generation and storage of a new key.
    pub(crate) key_ms: u128,
    /// Opening `SQLCipher`, verifying the key, and running migrations.
    pub(crate) open_ms: u128,
    /// Reading every task and building the in-memory index.
    pub(crate) index_ms: u128,
    /// The top of `main` to the first task-list render.
    pub(crate) first_frame_ms: u128,
    started: Instant,
    first_frame_recorded: bool,
}

impl StartupTrace {
    /// Starts the clock for a process whose `main` began at `started`.
    #[must_use]
    pub(crate) const fn new(started: Instant) -> Self {
        Self {
            key_ms: 0,
            open_ms: 0,
            index_ms: 0,
            first_frame_ms: 0,
            started,
            first_frame_recorded: false,
        }
    }

    /// Records the first render and reports whether this was the first one.
    ///
    /// Later renders return `false`, so the trace line is emitted once.
    #[must_use]
    pub(crate) fn mark_first_frame(&mut self) -> bool {
        if self.first_frame_recorded {
            return false;
        }
        self.first_frame_ms = self.started.elapsed().as_millis();
        self.first_frame_recorded = true;
        true
    }

    /// Prints one line to stderr when `TALLY_TRACE=1`; silent otherwise.
    pub(crate) fn record(&self) {
        if std::env::var_os("TALLY_TRACE").is_some_and(|value| value.to_str() == Some("1")) {
            eprintln!(
                "tally startup: key={}ms open={}ms index={}ms first_frame={}ms",
                self.key_ms, self.open_ms, self.index_ms, self.first_frame_ms
            );
        }
    }
}

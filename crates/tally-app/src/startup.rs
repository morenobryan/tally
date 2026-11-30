//! Startup phase diagnostics, not launch-to-interactive measurements.
//!
//! One line goes to stderr when `TALLY_TRACE=1`, after both window setup
//! and the first task-list render entry have been observed.

use std::time::{Duration, Instant};

/// Inside-main startup timings. Render entry is not presentation or input readiness.
#[derive(Debug)]
pub(crate) struct StartupTrace {
    /// Preparing the vault path and acquiring exclusive ownership.
    pub(crate) vault_ms: u128,
    /// Keychain read, or generation and storage of a new key.
    pub(crate) key_ms: u128,
    /// Opening `SQLCipher`, verifying the key, and running migrations.
    pub(crate) open_ms: u128,
    /// Reading every task and building the in-memory index.
    pub(crate) index_ms: u128,
    /// Materialising today's template blocks, when the date was empty.
    pub(crate) template_ms: u128,
    /// Creating and refreshing the initial view model.
    pub(crate) view_model_ms: u128,
    started: Instant,
    render_entry_ms: Option<u128>,
    setup: Option<WindowSetupPhases>,
}

/// GPUI phases can straddle render entry if the window renders during setup.
#[derive(Debug)]
#[cfg_attr(test, derive(Default))]
pub(crate) struct WindowSetupPhases {
    pub(crate) gpui_init: Duration,
    pub(crate) gpui_ready: Duration,
    pub(crate) list_window: Duration,
    pub(crate) capture_setup: Duration,
}

impl StartupTrace {
    /// Starts the clock for a process whose `main` began at `started`.
    #[must_use]
    pub(crate) const fn new(started: Instant) -> Self {
        Self {
            vault_ms: 0,
            key_ms: 0,
            open_ms: 0,
            index_ms: 0,
            template_ms: 0,
            view_model_ms: 0,
            started,
            render_entry_ms: None,
            setup: None,
        }
    }

    /// Saves first render entry and returns true if this completes the trace.
    #[must_use]
    pub(crate) fn mark_render_entry(&mut self) -> bool {
        if self.render_entry_ms.is_some() {
            return false;
        }
        self.render_entry_ms = Some(self.started.elapsed().as_millis());
        self.setup.is_some()
    }

    /// Saves setup timings and returns true if this completes the trace.
    #[must_use]
    pub(crate) const fn finish_setup(&mut self, setup: WindowSetupPhases) -> bool {
        if self.setup.is_some() {
            return false;
        }
        self.setup = Some(setup);
        self.render_entry_ms.is_some()
    }

    /// Prints one line to stderr when `TALLY_TRACE=1`; silent otherwise.
    pub(crate) fn record(&self) {
        if let (Some(render_entry_ms), Some(setup)) = (self.render_entry_ms, &self.setup)
            && trace_enabled()
        {
            eprintln!(
                "tally startup phases: vault={}ms key={}ms open={}ms index={}ms \
                 template={}ms view_model={}ms gpui_init={}ms gpui_ready={}ms \
                 list_window={}ms capture_setup={}ms render_entry={render_entry_ms}ms",
                self.vault_ms,
                self.key_ms,
                self.open_ms,
                self.index_ms,
                self.template_ms,
                self.view_model_ms,
                setup.gpui_init.as_millis(),
                setup.gpui_ready.as_millis(),
                setup.list_window.as_millis(),
                setup.capture_setup.as_millis(),
            );
        }
    }
}

pub(crate) fn record_prewarm(elapsed: Duration, prepared: bool) {
    if trace_enabled() {
        eprintln!(
            "tally capture prewarm: window={}ms prepared={prepared}",
            elapsed.as_millis()
        );
    }
}

fn trace_enabled() -> bool {
    std::env::var_os("TALLY_TRACE").is_some_and(|value| value == "1")
}

#[cfg(test)]
mod tests {
    use super::{StartupTrace, WindowSetupPhases};
    use std::time::Instant;

    #[test]
    fn trace_is_ready_once_after_render_and_setup_in_either_order() {
        let mut early_render = StartupTrace::new(Instant::now());
        assert!(!early_render.mark_render_entry());
        assert!(!early_render.mark_render_entry());
        assert!(early_render.finish_setup(WindowSetupPhases::default()));
        assert!(!early_render.mark_render_entry());
        assert!(!early_render.finish_setup(WindowSetupPhases::default()));

        let mut late_render = StartupTrace::new(Instant::now());
        assert!(!late_render.finish_setup(WindowSetupPhases::default()));
        assert!(!late_render.finish_setup(WindowSetupPhases::default()));
        assert!(late_render.mark_render_entry());
        assert!(!late_render.mark_render_entry());
    }
}

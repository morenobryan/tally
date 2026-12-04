//! The bridge for the project overview (`OverviewViewModel`, `Shell::overview_key`).
//!
//! - [`overview_snapshot`](TallySession::overview_snapshot) reads the cache
//!   (rebuilt by `shell_show(Overview)`, wakes, undo and capture).
//! - [`overview_send`](TallySession::overview_send) is `on_overview_key`. It
//!   never navigates: the window opens Focus with `focus_show_for` or leaves
//!   with `shell_show(List)`.
//!
//! The week summary arrives formatted with the app language's plural rule.

use tally_shell::screens::overview::OverviewAction;
use tally_viewmodel::view_model::OverviewKey;

use crate::session::{SessionState, TallySession};

/// One project row.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OverviewRow {
    /// The project's ULID.
    pub project: String,
    /// Its name.
    pub name: String,
    /// Open (non-terminal, unsnoozed) tasks.
    pub open: u32,
    /// Open tasks due or past deadline before today.
    pub overdue: u32,
    /// Tasks waiting on someone.
    pub waiting: u32,
}

/// Everything the overview draws.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OverviewTableSnapshot {
    /// Active projects sorted by case-folded name.
    pub rows: Vec<OverviewRow>,
    /// The selected project's ULID; `None` only for an empty table.
    pub selected: Option<String>,
    /// Started tasks.
    pub wip_started: u32,
    /// The WIP cap.
    pub wip_cap: u8,
    /// Minutes in committed blocks this week.
    pub committed_min: u32,
    /// Minutes in flexible blocks this week.
    pub flexible_min: u32,
    /// Blocks this week.
    pub block_count: u32,
    /// "{c} min committed · {f} min flexible · {n} block(s)", translated.
    pub week_summary: String,
    /// Active tasks with no block.
    pub unscheduled: u32,
}

/// A key the overview understands (`OverviewKey`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum OverviewCommand {
    /// j / ↓.
    Next,
    /// k / ↑.
    Prev,
    /// ↵.
    Open,
    /// esc.
    Escape,
}

/// What the window must do after a key.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum OverviewOutcome {
    /// The selection moved.
    Moved,
    /// Show Focus for this project with `focus_show_for`.
    OpenFocus {
        /// The project's ULID.
        project: String,
    },
    /// Return to the list.
    Leave,
    /// Nothing happened (↵ on an empty table, or a held ↵ / esc).
    Ignored,
}

/// Bridge-side state for this screen, kept in
/// [`Screens::overview`](super::Screens::overview). Empty: the shell holds it all.
#[derive(Debug, Default)]
pub struct OverviewBridge;

/// Builds the overview snapshot from the shell's cache.
pub fn overview_snapshot(state: &SessionState) -> OverviewTableSnapshot {
    let shell = &state.shell;
    let overview = &shell.overview;
    OverviewTableSnapshot {
        rows: overview
            .rows
            .iter()
            .map(|row| OverviewRow {
                project: row.project.to_string(),
                name: row.name.clone(),
                open: row.open,
                overdue: row.overdue,
                waiting: row.waiting,
            })
            .collect(),
        selected: overview.selected_project().map(|id| id.to_string()),
        wip_started: overview.wip.0,
        wip_cap: overview.wip.1,
        committed_min: overview.week.committed_min,
        flexible_min: overview.week.flexible_min,
        block_count: overview.week.block_count,
        week_summary: shell.overview_week_summary(),
        unscheduled: overview.unscheduled,
    }
}

const fn empty_snapshot() -> OverviewTableSnapshot {
    OverviewTableSnapshot {
        rows: Vec::new(),
        selected: None,
        wip_started: 0,
        wip_cap: tally_core::WIP_CAP_DEFAULT,
        committed_min: 0,
        flexible_min: 0,
        block_count: 0,
        week_summary: String::new(),
        unscheduled: 0,
    }
}

// `#[must_use]` means nothing to Swift.
#[allow(clippy::must_use_candidate)]
#[uniffi::export]
impl TallySession {
    /// The cached overview.
    pub fn overview_snapshot(&self) -> OverviewTableSnapshot {
        self.run(|state| overview_snapshot(state))
            .unwrap_or_else(empty_snapshot)
    }

    /// Rebuilds the overview's counts.
    pub fn overview_refresh(&self) -> OverviewTableSnapshot {
        self.run(|state| {
            if let Some(controller) = &state.shell.controller {
                state.shell.overview.refresh(controller, controller.today());
            }
            overview_snapshot(state)
        })
        .unwrap_or_else(empty_snapshot)
    }

    /// One overview key. `repeat` is the auto-repeat flag: only j/k/↑/↓
    /// repeat. Never navigates; see [`OverviewOutcome`].
    pub fn overview_send(&self, command: OverviewCommand, repeat: bool) -> OverviewOutcome {
        self.run(move |state| {
            let key = match command {
                OverviewCommand::Next => OverviewKey::Next,
                OverviewCommand::Prev => OverviewKey::Prev,
                OverviewCommand::Open => OverviewKey::Open,
                OverviewCommand::Escape => OverviewKey::Escape,
            };
            let action = state.shell.overview_key(key, repeat);
            if action.is_some() {
                state.screens.list.clear_notice();
            }
            match action {
                None | Some(OverviewAction::Nothing) => OverviewOutcome::Ignored,
                Some(OverviewAction::Moved) => OverviewOutcome::Moved,
                Some(OverviewAction::OpenFocus(project)) => OverviewOutcome::OpenFocus {
                    project: project.to_string(),
                },
                Some(OverviewAction::Leave) => OverviewOutcome::Leave,
            }
        })
        .unwrap_or(OverviewOutcome::Ignored)
    }
}

#[cfg(test)]
#[path = "overview_tests.rs"]
mod tests;

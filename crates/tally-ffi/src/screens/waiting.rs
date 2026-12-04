//! Waiting work by person over the bridge (`WaitingViewModel`,
//! [`Shell::handle_waiting`]), mirroring `on_waiting_key` in
//! `crates/tally-app/src/ui/task_list.rs` and `waiting_screen`'s lookups.
//!
//! - [`waiting_handle`](TallySession::waiting_handle) is
//!   [`Shell::handle_waiting`]: Escape returns to the list (`show_list`,
//!   which also drops the refusal); a successful resume or push rebuilds the
//!   list and sidebar.
//! - [`waiting_clear_error`](TallySession::waiting_clear_error) then
//!   [`waiting_refresh`](TallySession::waiting_refresh) is a fresh entry
//!   (`show_waiting` clears the refusal before rebuilding).
//!
//! Each row carries its chase state against today ([`WaitingChase`]) with
//! the date already formatted (`i18n::numeric_date`). The screen paints the
//! refusal (`error`) itself; the shell must not paint it again.

use tally_shell::Shell;
use tally_shell::screens::waiting::WaitingChase;
use tally_viewmodel::i18n::numeric_date;
use tally_viewmodel::view_model::WaitingKey;

use crate::common::{BridgeSpan, bridge_spans};
use crate::session::{STOPPED, SessionState, TallySession};

/// How a row's chase date compares with today.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum WaitingBridgeChase {
    /// No chase date: "no chase date".
    None,
    /// Before today: "chase {} · overdue".
    Overdue {
        /// The chase date, formatted.
        date: String,
    },
    /// Today: "chase today".
    Today,
    /// After today: "chase {}".
    Upcoming {
        /// The chase date, formatted.
        date: String,
    },
}

impl From<WaitingChase> for WaitingBridgeChase {
    fn from(chase: WaitingChase) -> Self {
        match chase {
            WaitingChase::None => Self::None,
            WaitingChase::Overdue(date) => Self::Overdue {
                date: numeric_date(date),
            },
            WaitingChase::Today => Self::Today,
            WaitingChase::Upcoming(date) => Self::Upcoming {
                date: numeric_date(date),
            },
        }
    }
}

/// One waiting task.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WaitingBridgeRow {
    /// The task's ULID.
    pub id: String,
    /// The title as typed.
    pub title: String,
    /// The title parsed as inline markdown.
    pub title_spans: Vec<BridgeSpan>,
    /// The person it waits on.
    pub person: String,
    /// Whole local days since delegation.
    pub days_waiting: u32,
    /// The chase state against today.
    pub chase: WaitingBridgeChase,
    /// Whether the chase is today or earlier.
    pub due: bool,
}

/// One person's header totals.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WaitingBridgePersonCount {
    /// The person's name, as on the rows.
    pub person: String,
    /// Tasks waiting on them.
    pub total: u32,
    /// Chases due today or earlier.
    pub due: u32,
}

/// Everything the Waiting screen draws.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WaitingBridgeSnapshot {
    /// Rows in person-group display order.
    pub rows: Vec<WaitingBridgeRow>,
    /// The selected task's ULID.
    pub selected: Option<String>,
    /// Per-person totals, one per group, in display order.
    pub counts: Vec<WaitingBridgePersonCount>,
    /// Rows due for a chase.
    pub due_count: u32,
    /// The last refusal ("could not resume the task: …").
    pub error: Option<String>,
}

/// A Waiting keystroke.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum WaitingBridgeKey {
    /// j / Down.
    Next,
    /// k / Up.
    Prev,
    /// r: resume the selected task.
    Resume,
    /// p: push the chase two working days.
    Push,
    /// Escape: back to the list.
    Escape,
}

impl From<WaitingBridgeKey> for WaitingKey {
    fn from(key: WaitingBridgeKey) -> Self {
        match key {
            WaitingBridgeKey::Next => Self::Next,
            WaitingBridgeKey::Prev => Self::Prev,
            WaitingBridgeKey::Resume => Self::Resume,
            WaitingBridgeKey::Push => Self::Push,
            WaitingBridgeKey::Escape => Self::Escape,
        }
    }
}

/// What one key did.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WaitingBridgeStep {
    /// The window went back to the list (re-read the shell snapshot).
    pub left: bool,
    /// The screen after the key.
    pub snapshot: WaitingBridgeSnapshot,
}

/// Bridge-side state for this screen, kept in
/// [`Screens::waiting`](super::Screens::waiting). Empty: the shell holds it all.
#[derive(Debug, Default)]
pub struct WaitingBridge;

/// Builds the snapshot.
pub fn waiting_snapshot(shell: &Shell) -> WaitingBridgeSnapshot {
    let waiting = &shell.waiting;
    let rows: Vec<WaitingBridgeRow> = waiting
        .rows
        .iter()
        .zip(shell.waiting_chases())
        .map(|(row, chase)| WaitingBridgeRow {
            id: row.task_id.to_string(),
            title: row.title.clone(),
            title_spans: bridge_spans(&row.title_spans),
            person: row.person.clone(),
            days_waiting: row.days_waiting,
            chase: chase.into(),
            due: row.due,
        })
        .collect();
    let mut counts: Vec<WaitingBridgePersonCount> = Vec::new();
    for row in &waiting.rows {
        if counts.iter().all(|count| count.person != row.person) {
            let count = waiting.person_count(&row.person);
            counts.push(WaitingBridgePersonCount {
                person: row.person.clone(),
                total: count.total,
                due: count.due,
            });
        }
    }
    WaitingBridgeSnapshot {
        rows,
        selected: waiting.selected.map(|id| id.to_string()),
        counts,
        due_count: shell.waiting_due_count(),
        error: waiting.error().map(str::to_owned),
    }
}

fn stopped_snapshot() -> WaitingBridgeSnapshot {
    WaitingBridgeSnapshot {
        rows: Vec::new(),
        selected: None,
        counts: Vec::new(),
        due_count: 0,
        error: Some(STOPPED.to_owned()),
    }
}

impl TallySession {
    /// Runs `job` on the shell and returns the next Waiting snapshot.
    fn waiting(
        &self,
        job: impl FnOnce(&mut SessionState) + Send + 'static,
    ) -> WaitingBridgeSnapshot {
        self.run(move |state| {
            job(state);
            waiting_snapshot(&state.shell)
        })
        .unwrap_or_else(stopped_snapshot)
    }
}

#[allow(clippy::must_use_candidate)]
#[uniffi::export]
impl TallySession {
    /// The Waiting screen as it stands.
    pub fn waiting_snapshot(&self) -> WaitingBridgeSnapshot {
        self.waiting(|_| {})
    }

    /// Rebuilds the rows for today, keeping a still-visible selection.
    pub fn waiting_refresh(&self) -> WaitingBridgeSnapshot {
        self.waiting(|state| state.shell.refresh_waiting())
    }

    /// Drops the last refusal (call before [`Self::waiting_refresh`] on a
    /// fresh entry, and when the screen is left).
    pub fn waiting_clear_error(&self) -> WaitingBridgeSnapshot {
        self.waiting(|state| state.shell.waiting.clear_error())
    }

    /// Applies one key ([`Shell::handle_waiting`]).
    pub fn waiting_handle(&self, key: WaitingBridgeKey) -> WaitingBridgeStep {
        self.run(move |state| {
            state.shell.handle_waiting(key.into());
            WaitingBridgeStep {
                left: key == WaitingBridgeKey::Escape,
                snapshot: waiting_snapshot(&state.shell),
            }
        })
        .unwrap_or_else(|| WaitingBridgeStep {
            left: false,
            snapshot: stopped_snapshot(),
        })
    }
}

#[cfg(test)]
#[path = "waiting_tests.rs"]
mod tests;

//! Waiting work by person over the bridge (`WaitingViewModel`,
//! [`Shell::handle_waiting`]), mirroring `on_waiting_key` in
//! the former Rust UI's `task_list.rs` and `waiting_screen`'s lookups.
//!
//! - [`waiting_handle`](TallySession::waiting_handle) is
//!   [`Shell::handle_waiting`]: Escape returns to the list (`show_list`,
//!   which also drops the refusal); a successful resume or push rebuilds the
//!   list and sidebar.
//! - [`waiting_clear_error`](TallySession::waiting_clear_error) then
//!   [`waiting_refresh`](TallySession::waiting_refresh) is a fresh entry
//!   (`show_waiting` clears the refusal before rebuilding).
//!
//! Each row carries its chase state against today ([`WaitingChase`]) and the
//! relative labels already formatted (`i18n::chase_label`, `i18n::waited_label`):
//! no absolute dates reach the screen. The screen paints the
//! refusal (`error`) itself; the shell must not paint it again.

use tally_shell::Shell;
use tally_shell::screens::waiting::WaitingChase;
use tally_viewmodel::i18n::{chase_label, lang, t, waited_label};
use tally_viewmodel::view_model::WaitingKey;

use crate::common::{BridgeSpan, bridge_spans};
use crate::session::{STOPPED, SessionState, TallySession};

/// How a row's chase date compares with today (the tone; the wording is
/// `WaitingBridgeRow::chase_label`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum WaitingBridgeChase {
    /// No chase date.
    None,
    /// Before today.
    Overdue,
    /// Today.
    Today,
    /// After today.
    Upcoming,
}

impl From<WaitingChase> for WaitingBridgeChase {
    fn from(chase: WaitingChase) -> Self {
        match chase {
            WaitingChase::None => Self::None,
            WaitingChase::Overdue(_) => Self::Overdue,
            WaitingChase::Today => Self::Today,
            WaitingChase::Upcoming(_) => Self::Upcoming,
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
    /// How long it has waited: "10 days".
    pub waited_label: String,
    /// The chase state against today.
    pub chase: WaitingBridgeChase,
    /// The chase, relative to today: "chase today", "chase Fri",
    /// "chase 2 days overdue", or "no chase date".
    pub chase_label: String,
    /// Whether the chase is today or earlier.
    pub due: bool,
    /// Priority, 1 (P1) through 4 (P4), for the row's ring.
    pub priority: u8,
    /// Started before it was delegated (resuming takes a WIP slot): the ring's half-fill.
    pub started: bool,
    /// The task's project name; empty for Inbox work.
    pub project_name: String,
    /// The repeat rule's short label ("every 3 days"); empty when the task
    /// does not repeat.
    pub repeat_label: String,
}

/// Everything the Waiting screen draws.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WaitingBridgeSnapshot {
    /// Rows in person-group display order.
    pub rows: Vec<WaitingBridgeRow>,
    /// The selected task's ULID.
    pub selected: Option<String>,
    /// Rows due for a chase.
    pub due_count: u32,
    /// The last refusal ("could not resume the task: …").
    pub error: Option<String>,
    /// Started tasks (resuming started work takes a slot).
    pub wip_started: u32,
    /// The WIP cap.
    pub wip_cap: u8,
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
    /// ⇧p: push the chase one week.
    PushWeek,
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
            WaitingBridgeKey::PushWeek => Self::PushWeek,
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
    let today = shell.today();
    let (wip_started, wip_cap) =
        shell
            .controller
            .as_ref()
            .map_or((0, tally_core::WIP_CAP_DEFAULT), |controller| {
                let (started, cap) = controller.wip();
                (started, cap.get())
            });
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
            waited_label: waited_label(lang(), row.days_waiting),
            chase_label: row.chase_on.map_or_else(
                || t("no chase date").to_owned(),
                |date| chase_label(lang(), date, today),
            ),
            chase: chase.into(),
            due: row.due,
            priority: row.priority,
            started: row.started,
            project_name: row.project_name.clone(),
            repeat_label: row.repeat_label.clone(),
        })
        .collect();
    WaitingBridgeSnapshot {
        rows,
        selected: waiting.selected.map(|id| id.to_string()),
        due_count: shell.waiting_due_count(),
        error: waiting.error().map(str::to_owned),
        wip_started,
        wip_cap,
    }
}

fn stopped_snapshot() -> WaitingBridgeSnapshot {
    WaitingBridgeSnapshot {
        rows: Vec::new(),
        selected: None,
        due_count: 0,
        error: Some(STOPPED.to_owned()),
        wip_started: 0,
        wip_cap: tally_core::WIP_CAP_DEFAULT,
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

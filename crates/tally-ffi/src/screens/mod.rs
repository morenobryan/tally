//! One module per screen.
//!
//! # Adding a screen's exports (wave 3)
//!
//! Each screen already has a file here and a field in [`Screens`], so a
//! screen agent edits only its own file:
//!
//! 1. Define the screen's records and enums in `screens/<name>.rs`
//!    (`#[derive(uniffi::Record)]` / `#[derive(uniffi::Enum)]`), named with
//!    the screen as prefix (`DaySnapshot`, `DayKey`) so names never collide
//!    in the generated Swift module.
//! 2. Put any bridge-side state the screen needs (a row table, a revision,
//!    a screen notice) in its `<Name>Bridge` struct, which lives in
//!    [`SessionState::screens`](crate::session::SessionState::screens).
//! 3. Add a `#[uniffi::export] impl TallySession { ... }` block in the same
//!    file. Prefix every method with the screen name (`day_snapshot`,
//!    `day_handle`), and run the work with
//!    [`TallySession::run`](crate::TallySession::run), which hands the
//!    closure `&mut SessionState` on the worker thread. Return a fallback
//!    when it yields `None` (the worker stopped).
//! 4. Re-read snapshots after every mutating call: the shell never pushes.
//! 5. Tests go in `screens/<name>_tests.rs` (`#[cfg(test)] #[path = ...]`),
//!    using [`crate::session`]'s dev-vault helpers.
//!
//! Records several screens share belong in [`crate::common`]; agree changes
//! there with the other screen owners.

pub mod calendar;
pub mod capture;
pub mod day;
pub mod details;
pub mod focus;
pub mod list;
pub mod management;
pub mod overview;
pub mod shell;
pub mod triage;
pub mod waiting;

/// Per-screen bridge state, one field per screen.
#[derive(Debug, Default)]
pub struct Screens {
    /// The list's row table and notice.
    pub list: list::ListBridge,
    /// Day.
    pub day: day::DayBridge,
    /// Calendar.
    pub calendar: calendar::CalendarBridge,
    /// Focus.
    pub focus: focus::FocusBridge,
    /// Overview.
    pub overview: overview::OverviewBridge,
    /// Waiting.
    pub waiting: waiting::WaitingBridge,
    /// Triage.
    pub triage: triage::TriageBridge,
    /// The details modal.
    pub details: details::DetailsBridge,
    /// The management panel.
    pub management: management::ManagementBridge,
    /// The global capture panel.
    pub capture: capture::CaptureBridge,
}

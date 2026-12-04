//! The bridge for the triage queue (`TriageViewModel`; entering and leaving are `shell_toggle_triage` / `shell_leave_triage`).
//!
//! Placeholder: the wave-3 integration agent adds this screen's records and
//! a `#[uniffi::export] impl TallySession` block of `triage_*` methods here.
//! See [`super`] for the steps.

/// Bridge-side state for this screen, kept in
/// [`Screens::triage`](super::Screens::triage). Empty until the screen needs some.
#[derive(Debug, Default)]
pub struct TriageBridge;

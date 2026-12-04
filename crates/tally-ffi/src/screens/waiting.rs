//! The bridge for waiting work by person (`WaitingViewModel`, `Shell::handle_waiting`).
//!
//! Placeholder: the wave-3 integration agent adds this screen's records and
//! a `#[uniffi::export] impl TallySession` block of `waiting_*` methods here.
//! See [`super`] for the steps.

/// Bridge-side state for this screen, kept in
/// [`Screens::waiting`](super::Screens::waiting). Empty until the screen needs some.
#[derive(Debug, Default)]
pub struct WaitingBridge;

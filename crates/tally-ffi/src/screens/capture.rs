//! The bridge for the global capture panel (`Shell::capture` with no project; the basic call is `shell_capture` in [`super::shell`]).
//!
//! Placeholder: the wave-3 integration agent adds this screen's records and
//! a `#[uniffi::export] impl TallySession` block of `capture_*` methods here.
//! See [`super`] for the steps.

/// Bridge-side state for this screen, kept in
/// [`Screens::capture`](super::Screens::capture). Empty until the screen needs some.
#[derive(Debug, Default)]
pub struct CaptureBridge;

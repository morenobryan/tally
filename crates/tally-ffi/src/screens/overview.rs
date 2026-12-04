//! The bridge for the project overview (`OverviewViewModel`, `Shell::handle_overview`).
//!
//! Placeholder: the wave-3 integration agent adds this screen's records and
//! a `#[uniffi::export] impl TallySession` block of `overview_*` methods here.
//! See [`super`] for the steps.

/// Bridge-side state for this screen, kept in
/// [`Screens::overview`](super::Screens::overview). Empty until the screen needs some.
#[derive(Debug, Default)]
pub struct OverviewBridge;

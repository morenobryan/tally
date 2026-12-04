//! The bridge for the task details modal (`tally_viewmodel::details`).
//!
//! Placeholder: the wave-3 integration agent adds this screen's records and
//! a `#[uniffi::export] impl TallySession` block of `details_*` methods here.
//! See [`super`] for the steps.

/// Bridge-side state for this screen, kept in
/// [`Screens::details`](super::Screens::details). Empty until the screen needs some.
#[derive(Debug, Default)]
pub struct DetailsBridge;

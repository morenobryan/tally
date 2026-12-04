//! The bridge for the day plan (`DayViewModel`, `Shell::show_day_at`).
//!
//! Placeholder: the wave-3 integration agent adds this screen's records and
//! a `#[uniffi::export] impl TallySession` block of `day_*` methods here.
//! See [`super`] for the steps.

/// Bridge-side state for this screen, kept in
/// [`Screens::day`](super::Screens::day). Empty until the screen needs some.
#[derive(Debug, Default)]
pub struct DayBridge;

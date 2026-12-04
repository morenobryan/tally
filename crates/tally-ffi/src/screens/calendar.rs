//! The bridge for the week calendar (`CalendarViewModel`, `Shell::handle_calendar`).
//!
//! Placeholder: the wave-3 integration agent adds this screen's records and
//! a `#[uniffi::export] impl TallySession` block of `calendar_*` methods here.
//! See [`super`] for the steps.

/// Bridge-side state for this screen, kept in
/// [`Screens::calendar`](super::Screens::calendar). Empty until the screen needs some.
#[derive(Debug, Default)]
pub struct CalendarBridge;

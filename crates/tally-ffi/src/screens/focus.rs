//! The bridge for one project's focus (`FocusViewModel`, `Shell::handle_focus`).
//!
//! Placeholder: the wave-3 integration agent adds this screen's records and
//! a `#[uniffi::export] impl TallySession` block of `focus_*` methods here.
//! See [`super`] for the steps.

/// Bridge-side state for this screen, kept in
/// [`Screens::focus`](super::Screens::focus). Empty until the screen needs some.
#[derive(Debug, Default)]
pub struct FocusBridge;

#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]
#![allow(
    clippy::must_use_candidate,
    reason = "extracted from the binary, where these were `pub(crate)` and the lint did not apply; callers drive state changes and read results selectively"
)]

//! Tally's app orchestration without a window toolkit.
//!
//! [`Shell`] owns the controller and every per-screen view model, and holds
//! the decisions that sit between them: startup (vault lock, Keychain key,
//! open, templates, rollover, held expiry), capture, undo and redo with their
//! text-editor gate, completion commits, backups, wake ticks, mode switches
//! and their refresh rules, the theme preference, and the app-wide notices.
//!
//! The GPUI app and the `SwiftUI` bridge both drive the same `Shell`, so
//! behaviour is defined once.

// Imported at the root so `crate::i18n::t`-style paths resolve here as they
// did in the binary this code came from.
use tally_viewmodel::{i18n, view_model};

pub mod backup;
pub mod error;
/// Per-screen orchestration moved out of GPUI view code, one module per screen.
pub mod screens;
pub mod shell;
pub mod startup;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod theme;

pub use backup::{backup_notice, backups_directory};
pub use error::{StartupError, template_failure_in};
pub use shell::{AppMode, Shell, WakeOutcome, database_path};
pub use startup::{StartupTrace, WindowSetupPhases, record_prewarm};
pub use theme::ThemeMode;

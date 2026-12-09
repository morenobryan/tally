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
    reason = "`#[must_use]` means nothing to the generated Swift, and the conversion helpers are plain getters"
)]

//! Tally's bridge from [`tally_shell::Shell`] to the `SwiftUI` app, generated
//! by `UniFFI` in proc-macro mode (no UDL). Generate the Swift side with
//! `scripts/build-ffi.sh`.
//!
//! # Layout
//!
//! - [`session`]: the exported [`TallySession`] object (opening, the state
//!   the worker owns). [`worker`]: the thread that owns the `!Send` shell.
//! - [`screens`]: one module per screen, each with its own records and its
//!   own `#[uniffi::export] impl TallySession` block. Methods are prefixed
//!   with the screen name (`list_send`, `day_snapshot`, ...) so blocks never
//!   collide. [`screens::shell`] holds the app-wide calls (mode switches,
//!   undo, wakes, quit, global capture).
//! - [`common`]: records more than one screen uses (sidebar rows, inline
//!   spans, id parsing).
//! - [`i18n`]: translation helpers for Swift's `L`, `LF` and `LN`.
//! - [`dev`] and [`seed`]: the development vault (`TALLY_DEV_VAULT_DIR`)
//!   and its synthetic fixtures. Nothing here touches the real vault or the
//!   Keychain except [`TallySession::open_production`].

pub mod app_bridge;
pub mod common;
pub mod dev;
pub mod error;
pub mod i18n;
pub mod screens;
pub mod seed;
pub mod session;
pub mod worker;

#[cfg(test)]
mod soak_tests;

pub use error::{BridgeError, StartupError};
pub use i18n::{init_i18n, interface_language, plural, translate, weekday_short};
pub use session::TallySession;

uniffi::setup_scaffolding!();

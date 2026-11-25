#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! macOS integration for Tally: the keychain key, the global hotkey, and
//! Accessibility permission checks.

pub mod frontmost;
pub mod hotkey;
pub mod keychain;

pub use frontmost::FrontmostApp;
pub use keychain::MacKeychain;

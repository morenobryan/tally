#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! macOS integration for Tally: Keychain, global hotkeys, and focus/input.

pub mod frontmost;
pub mod hotkey;
mod keyboard;
pub mod keychain;
pub mod locale;
mod motion;
pub mod paths;

pub use frontmost::FrontmostApp;
pub use keyboard::native_key_is_repeat;
pub use keychain::MacKeychain;
pub use motion::reduce_motion;
pub use paths::{backup_directory, support_directory, vault_path};

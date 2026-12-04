#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! macOS integration for Tally: Keychain, vault paths, and locale formatting.

pub mod keychain;
pub mod locale;
pub mod paths;

pub use keychain::MacKeychain;
pub use paths::{backup_directory, support_directory, vault_path};

//! macOS integration for Tally: the keychain key, the global hotkey, and
//! Accessibility permission checks.

pub mod keychain;

pub use keychain::MacKeychain;

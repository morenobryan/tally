//! The database key port: where a 32-byte key can be loaded from and stored.
//!
//! The trait lives here rather than in `tally-store` so a key backend (the
//! macOS Keychain in `tally-platform`) can implement it without depending on
//! the store, and so on `SQLCipher`. `tally-store` re-exports both items and
//! owns the policy for finding or generating a key (`resolve_key`).

use thiserror::Error;

/// Failures reading or writing the database key.
#[derive(Debug, Error)]
pub enum KeyError {
    /// Provisioning found an existing item and left it untouched.
    #[error("a database key already exists; it was not changed")]
    AlreadyExists,

    /// The macOS keychain refused the request.
    #[error("keychain returned status {status}")]
    Keychain {
        /// `OSStatus` code returned by the Security framework.
        status: i32,
    },

    /// The stored key was not 32 bytes long.
    #[error("stored database key is {found} bytes; expected 32")]
    InvalidLength {
        /// Length of the stored value.
        found: usize,
    },

    /// The operating system's randomness source failed.
    #[error("could not generate a database key: {0}")]
    Random(#[from] getrandom::Error),

    /// The in-memory provider was poisoned by a panicking thread.
    #[error("key provider lock was poisoned")]
    Poisoned,
}

/// Somewhere a 32-byte database key can live: a keychain, a test double, or a
/// recovery flow.
pub trait KeyProvider {
    /// Reads the key, or `None` when no key has been stored yet.
    ///
    /// # Errors
    ///
    /// Returns [`KeyError`] when the backing store exists but cannot be read,
    /// or when the stored value is not a 32-byte key.
    fn load(&self) -> Result<Option<[u8; 32]>, KeyError>;

    /// Creates a key item. This operation must never replace a previous value.
    ///
    /// # Errors
    ///
    /// Returns [`KeyError::AlreadyExists`] if an item already exists, or a
    /// provider error if the backing store cannot be written.
    fn create(&self, key: &[u8; 32]) -> Result<(), KeyError>;
}

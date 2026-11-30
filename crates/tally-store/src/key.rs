//! The database key: where it comes from, where it is stored, and how a new
//! one is generated.
//!
//! The key never leaves this process as plaintext on disk except inside the
//! operating system's keychain. Losing it means losing the database, so
//! [`resolve_key`] refuses to improvise whenever the two are out of step.

use std::sync::Mutex;

use thiserror::Error;

use crate::error::StoreError;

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

/// A provider that keeps the key in memory.
///
/// Tests must never touch the real keychain, so they use this provider. It is
/// also handy for recovery flows that already have the key in hand.
#[derive(Default)]
pub struct StaticKeyProvider {
    key: Mutex<Option<[u8; 32]>>,
}

impl core::fmt::Debug for StaticKeyProvider {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // Never format the key itself: debug output reaches logs, `dbg!`, and
        // panic messages, which are exactly the places key material must not go.
        f.write_str("StaticKeyProvider { key: <redacted> }")
    }
}

impl StaticKeyProvider {
    /// Builds a provider that already holds `key`.
    #[must_use]
    pub const fn some(key: [u8; 32]) -> Self {
        Self {
            key: Mutex::new(Some(key)),
        }
    }

    /// Builds a provider that holds nothing, like a fresh install.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            key: Mutex::new(None),
        }
    }

    /// Returns the key currently held, for assertions in tests.
    #[must_use]
    pub fn stored(&self) -> Option<[u8; 32]> {
        self.key.lock().ok().and_then(|key| *key)
    }
}

impl KeyProvider for StaticKeyProvider {
    fn load(&self) -> Result<Option<[u8; 32]>, KeyError> {
        let key = self.key.lock().map_err(|_| KeyError::Poisoned)?;
        Ok(*key)
    }

    fn create(&self, key: &[u8; 32]) -> Result<(), KeyError> {
        let mut slot = self.key.lock().map_err(|_| KeyError::Poisoned)?;
        if slot.is_some() {
            return Err(KeyError::AlreadyExists);
        }
        *slot = Some(*key);
        drop(slot);
        Ok(())
    }
}

/// Finds the key for a database, generating one only for a brand-new database.
///
/// # Errors
///
/// - [`StoreError::KeyMissing`] when `db_exists` but no key is stored: a fresh
///   key would silently make the existing data unreadable, so Tally refuses.
/// - [`StoreError::DanglingKey`] when a key is stored but the database is gone:
///   quietly making a new database would hide a deleted or unmounted file.
/// - [`StoreError::Keychain`] when the provider cannot be read or written.
pub fn resolve_key(provider: &dyn KeyProvider, db_exists: bool) -> Result<[u8; 32], StoreError> {
    match (db_exists, provider.load()?) {
        (true, Some(key)) => Ok(key),
        (true, None) => Err(StoreError::KeyMissing),
        (false, Some(_)) => Err(StoreError::DanglingKey),
        (false, None) => {
            let mut key = [0u8; 32];
            getrandom::fill(&mut key).map_err(KeyError::Random)?;
            provider.create(&key)?;
            Ok(key)
        }
    }
}

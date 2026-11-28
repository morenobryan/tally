//! Keychain-backed storage for the database key.
//!
//! The key lives in a generic password item so it is protected by the login
//! keychain rather than by a file Tally has to manage. A missing item is a
//! normal state (`Ok(None)`), not an error: a fresh install has no key yet.

use security_framework::os::macos::keychain::SecKeychain;
use security_framework::passwords::get_generic_password;
use tally_store::{KeyError, KeyProvider};

/// `errSecItemNotFound` from `Security/SecBase.h`: no matching item exists.
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25_300;
/// `errSecDuplicateItem` from `Security/SecBase.h`: the item was not changed.
const ERR_SEC_DUPLICATE_ITEM: i32 = -25_299;

/// Keychain service name for the database key.
///
/// The app must use this constant (through [`MacKeychain::tally`]) rather than
/// retyping the string: a typo would silently create a second keychain item.
pub const SERVICE: &str = "dev.tally";

/// Keychain account name for the database key.
pub const ACCOUNT: &str = "db-key";

/// Stores the 32-byte database key as a generic password.
///
/// Production uses service `dev.tally` and account `db-key`; both are fields
/// so recovery tools can point at a different item without a second type.
#[derive(Debug, Clone)]
pub struct MacKeychain {
    /// Keychain service name.
    pub service: String,
    /// Keychain account name inside the service.
    pub account: String,
}

impl MacKeychain {
    /// Returns the provider Tally uses for its database key.
    #[must_use]
    pub fn tally() -> Self {
        Self {
            service: SERVICE.to_owned(),
            account: ACCOUNT.to_owned(),
        }
    }
}

impl KeyProvider for MacKeychain {
    fn load(&self) -> Result<Option<[u8; 32]>, KeyError> {
        match get_generic_password(&self.service, &self.account) {
            Ok(bytes) => {
                let key = <[u8; 32]>::try_from(bytes.as_slice())
                    .map_err(|_| KeyError::InvalidLength { found: bytes.len() })?;
                Ok(Some(key))
            }
            Err(err) if err.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
            Err(err) => Err(KeyError::Keychain { status: err.code() }),
        }
    }

    fn create(&self, key: &[u8; 32]) -> Result<(), KeyError> {
        SecKeychain::default()
            .and_then(|keychain| keychain.add_generic_password(&self.service, &self.account, key))
            .map_err(|err| match err.code() {
                ERR_SEC_DUPLICATE_ITEM => KeyError::AlreadyExists,
                status => KeyError::Keychain { status },
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tally_uses_the_pinned_service_and_account() {
        let keychain = MacKeychain::tally();
        assert_eq!(keychain.service, SERVICE);
        assert_eq!(keychain.account, ACCOUNT);
    }
}

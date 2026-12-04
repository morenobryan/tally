//! The development vault: a throwaway vault in a folder the developer names,
//! unlocked with a fixed key, never the Keychain.
//!
//! The app opens it instead of the real vault when `TALLY_DEV_VAULT_DIR` is
//! set (the Swift side reads the variable and calls
//! [`crate::TallySession::open_dev`]). Debug builds of the app refuse to start
//! without it, so no development run can reach the real vault.
//!
//! Layout inside the folder:
//!
//! - `tally.db`: the encrypted vault, keyed with [`DEV_KEY`].
//! - `tally.db.lock`: the process lock, as for the real vault.
//! - `appearance`: the theme preference, as in Application Support.
//!
//! The folder must not be the real `~/Library/Application Support/Tally`.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use tally_store::{StaticKeyProvider, StoreError, TaskStore, VaultLock};

use crate::error::DevError;

/// The fixed development key.
///
/// Public on purpose: a dev vault only ever holds throwaway data, and a fixed
/// key lets any build reopen any dev vault without the Keychain. Never use it
/// for real data. The bytes spell `"tally-swiftui-dev-vault-key-0001"`.
pub const DEV_KEY: [u8; 32] = *b"tally-swiftui-dev-vault-key-0001";

/// The vault file inside the dev folder.
pub const DEV_DB_FILE: &str = "tally.db";

/// The theme preference file inside the dev folder.
pub const APPEARANCE_FILE: &str = "appearance";

/// The environment variable naming the dev folder.
pub const DEV_VAULT_ENV: &str = "TALLY_DEV_VAULT_DIR";

/// The environment variable asking for N seeded tasks in an empty dev folder.
pub const DEV_SEED_ENV: &str = "TALLY_DEV_SEED";

/// Creates `dir` (private to this user) and checks it is not the real vault
/// directory.
///
/// # Errors
///
/// Returns [`DevError::Vault`] when `dir` is empty, is the real vault
/// directory, or cannot be created.
pub fn resolve_dir(dir: &str) -> Result<PathBuf, DevError> {
    if dir.trim().is_empty() {
        return Err(DevError::vault(format!("{DEV_VAULT_ENV} is empty")));
    }
    let dir = PathBuf::from(dir);
    refuse_real_vault(&dir)?;
    fs::create_dir_all(&dir)
        .and_then(|()| fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)))
        .map_err(|error| DevError::vault(format!("could not create {}: {error}", dir.display())))?;
    // Checked again after creation, when symlinks resolve.
    refuse_real_vault(&dir)?;
    Ok(dir)
}

/// The dev folder must never be the real vault directory, even by mistake.
fn refuse_real_vault(dir: &Path) -> Result<(), DevError> {
    let Some(home) = std::env::var_os("HOME") else {
        return Ok(());
    };
    let real = tally_platform::support_directory(Path::new(&home));
    let canonical = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if canonical(dir) == canonical(&real) {
        return Err(DevError::vault(format!(
            "refusing to use the real Tally vault directory {}",
            real.display()
        )));
    }
    Ok(())
}

/// The vault path inside a dev folder.
#[must_use]
pub fn db_path(dir: &Path) -> PathBuf {
    dir.join(DEV_DB_FILE)
}

/// The appearance file inside a dev folder.
#[must_use]
pub fn appearance_path(dir: &Path) -> PathBuf {
    dir.join(APPEARANCE_FILE)
}

/// Whether the dev folder already holds a vault.
#[must_use]
pub fn exists(dir: &Path) -> bool {
    db_path(dir).is_file()
}

/// The key provider for a dev vault: always [`DEV_KEY`].
///
/// [`prepare`] makes sure the vault file exists before the shell resolves the
/// key, so the provider never has to create one.
#[must_use]
pub const fn key_provider() -> StaticKeyProvider {
    StaticKeyProvider::some(DEV_KEY)
}

/// Makes sure `dir` holds a vault keyed with [`DEV_KEY`].
///
/// An empty folder is seeded with `seed` tasks, or given an empty vault when
/// `seed` is 0. An existing vault is left alone. Returns whether a vault was
/// created.
///
/// # Errors
///
/// Returns [`DevError`] when the vault cannot be created or seeded.
pub fn prepare(dir: &Path, seed: u32) -> Result<bool, DevError> {
    if exists(dir) {
        return Ok(false);
    }
    if seed > 0 {
        crate::seed::seed_vault(dir, seed)?;
    } else {
        let store = recreate_store(dir)?;
        let (_lock, closed) = store.close();
        closed.map_err(DevError::vault)?;
    }
    Ok(true)
}

/// Opens (creating and migrating if needed) the dev vault in `dir` with
/// [`DEV_KEY`], taking the vault lock.
///
/// # Errors
///
/// Returns the store's error: the lock is held, the file has another key, or
/// it cannot be created.
pub fn open_store(dir: &Path) -> Result<TaskStore, StoreError> {
    TaskStore::open(&db_path(dir), &DEV_KEY)
}

/// Deletes the dev vault in `dir` and opens a fresh, empty one.
///
/// The vault lock is taken before anything is deleted, so an open session
/// makes this fail instead of pulling the file out from under it.
///
/// # Errors
///
/// Returns [`DevError::Vault`] when the lock is held elsewhere, an old file
/// cannot be removed, or the new database cannot be created.
pub fn recreate_store(dir: &Path) -> Result<TaskStore, DevError> {
    let path = db_path(dir);
    let lock = VaultLock::acquire(&path).map_err(DevError::vault)?;
    // The lock file itself is never removed: VaultLock relies on every opener
    // sharing one inode.
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut file = path.as_os_str().to_owned();
        file.push(suffix);
        match fs::remove_file(&file) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(DevError::vault(format!(
                    "could not remove {}: {error}",
                    Path::new(&file).display()
                )));
            }
        }
    }
    lock.open(&DEV_KEY).map_err(DevError::vault)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dev_key_is_32_bytes_and_documented() {
        assert_eq!(&DEV_KEY, b"tally-swiftui-dev-vault-key-0001");
    }

    #[test]
    fn resolve_dir_creates_a_private_directory() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("nested/dev");
        let resolved = resolve_dir(dir.to_str().unwrap()).unwrap();
        assert_eq!(resolved, dir);
        let mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }

    #[test]
    fn the_real_vault_directory_and_an_empty_path_are_refused() {
        // Only compares paths: nothing under the real directory is created
        // or opened.
        let home = std::env::var_os("HOME").unwrap();
        let real = tally_platform::support_directory(Path::new(&home));
        assert!(matches!(refuse_real_vault(&real), Err(DevError::Vault(_))));
        assert!(matches!(resolve_dir("  "), Err(DevError::Vault(_))));
    }

    #[test]
    fn prepare_creates_an_empty_or_seeded_vault_once() {
        let temp = tempfile::tempdir().unwrap();
        assert!(prepare(temp.path(), 0).unwrap());
        assert!(exists(temp.path()));
        assert!(
            !prepare(temp.path(), 30).unwrap(),
            "an existing vault is kept"
        );
        assert_eq!(open_store(temp.path()).unwrap().all().unwrap().len(), 0);

        let seeded = tempfile::tempdir().unwrap();
        assert!(prepare(seeded.path(), 30).unwrap());
        assert_eq!(open_store(seeded.path()).unwrap().all().unwrap().len(), 30);
    }
}

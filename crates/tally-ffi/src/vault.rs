//! Where the spike vault lives and how it is unlocked.
//!
//! The spike vault holds synthetic data only. It is a separate file
//! (`spike.db`) in a separate directory (`TallySpike`), unlocked with a fixed
//! key compiled into this crate. Nothing here resolves a key from the
//! Keychain or touches the real vault in `~/Library/Application Support/Tally`.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use tally_store::{StoreError, TaskStore, VaultLock};

use crate::error::SpikeError;

/// The fixed development key for the spike vault.
///
/// It is public on purpose: the vault only ever holds generated fixtures, and
/// a fixed key lets any spike build reopen any spike vault without the
/// Keychain. Never use it for real data. The bytes spell
/// `"tally-swiftui-spike-dev-key-0001"`.
pub const SPIKE_DEV_KEY: [u8; 32] = *b"tally-swiftui-spike-dev-key-0001";

/// The database file name inside the spike directory.
pub const SPIKE_DB_FILE: &str = "spike.db";

/// The spike directory's name under `~/Library/Application Support`.
pub const SPIKE_DIR_NAME: &str = "TallySpike";

/// The real app's directory name, which the spike refuses to use.
const REAL_DIR_NAME: &str = "Tally";

/// Returns `~/Library/Application Support/TallySpike`, without creating it.
///
/// # Errors
///
/// Returns [`SpikeError::Vault`] when `HOME` is not set.
pub fn default_dir() -> Result<PathBuf, SpikeError> {
    Ok(application_support()?.join(SPIKE_DIR_NAME))
}

fn application_support() -> Result<PathBuf, SpikeError> {
    let home = std::env::var_os("HOME")
        .ok_or_else(|| SpikeError::vault("could not find the home folder (HOME is not set)"))?;
    Ok(Path::new(&home).join("Library/Application Support"))
}

/// Resolves the spike directory a caller asked for and creates it, private to
/// this user. An empty string means [`default_dir`].
///
/// # Errors
///
/// Returns [`SpikeError::Vault`] when the directory is the real app's vault
/// directory or cannot be created.
pub fn resolve_dir(dir: &str) -> Result<PathBuf, SpikeError> {
    let dir = if dir.is_empty() {
        default_dir()?
    } else {
        PathBuf::from(dir)
    };
    refuse_real_vault(&dir)?;
    fs::create_dir_all(&dir)
        .and_then(|()| fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)))
        .map_err(|error| {
            SpikeError::vault(format!("could not create {}: {error}", dir.display()))
        })?;
    Ok(dir)
}

/// Belt and braces: the spike must never open the real vault directory, even
/// if a caller passes it by mistake.
fn refuse_real_vault(dir: &Path) -> Result<(), SpikeError> {
    let Ok(support) = application_support() else {
        return Ok(());
    };
    let real = support.join(REAL_DIR_NAME);
    let canonical = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if canonical(dir) == canonical(&real) {
        return Err(SpikeError::vault(format!(
            "refusing to use the real Tally vault directory {}",
            real.display()
        )));
    }
    Ok(())
}

/// The database path inside a spike directory.
#[must_use]
pub fn db_path(dir: &Path) -> PathBuf {
    dir.join(SPIKE_DB_FILE)
}

/// Whether the spike directory already holds a database.
#[must_use]
pub fn exists(dir: &Path) -> bool {
    db_path(dir).is_file()
}

/// Opens (creating and migrating if needed) the spike database in `dir` with
/// [`SPIKE_DEV_KEY`], taking the vault lock.
///
/// # Errors
///
/// Returns the store's error: another process or session holds the lock, the
/// file was written with another key, or it cannot be created.
pub fn open_store(dir: &Path) -> Result<TaskStore, StoreError> {
    TaskStore::open(&db_path(dir), &SPIKE_DEV_KEY)
}

/// Deletes the spike database in `dir` and opens a fresh, empty one.
///
/// The vault lock is taken before anything is deleted, so a session that
/// still has the vault open makes this fail instead of pulling the file out
/// from under it.
///
/// # Errors
///
/// Returns [`SpikeError::Vault`] when the lock is held elsewhere, an old file
/// cannot be removed, or the new database cannot be created.
pub fn recreate_store(dir: &Path) -> Result<TaskStore, SpikeError> {
    let path = db_path(dir);
    let lock = VaultLock::acquire(&path).map_err(SpikeError::vault)?;
    // The lock file itself is never removed: VaultLock relies on every opener
    // sharing one inode.
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut file = path.as_os_str().to_owned();
        file.push(suffix);
        match fs::remove_file(&file) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(SpikeError::vault(format!(
                    "could not remove {}: {error}",
                    Path::new(&file).display()
                )));
            }
        }
    }
    lock.open(&SPIKE_DEV_KEY).map_err(SpikeError::vault)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dev_key_is_32_bytes_and_documented() {
        assert_eq!(&SPIKE_DEV_KEY, b"tally-swiftui-spike-dev-key-0001");
    }

    #[test]
    fn resolve_dir_creates_a_private_directory() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("nested/spike");
        let resolved = resolve_dir(dir.to_str().unwrap()).unwrap();
        assert_eq!(resolved, dir);
        let mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }

    #[test]
    fn the_real_vault_directory_is_refused() {
        let real = application_support().unwrap().join(REAL_DIR_NAME);
        assert!(matches!(
            refuse_real_vault(&real),
            Err(SpikeError::Vault { .. })
        ));
    }
}

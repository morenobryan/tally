//! Exclusive ownership of an on-disk Tally vault.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use crate::{KeyProvider, StoreError, TaskStore, resolve_key};

/// An exclusive process lock associated with a database path. The operating
/// system releases it when the file descriptor closes, even on process exit.
#[derive(Debug)]
pub struct VaultLock {
    path: PathBuf,
    file: File,
}

impl Drop for VaultLock {
    fn drop(&mut self) {
        // `flock` belongs to the open file description, and a child forked
        // while this lock is held inherits that description. The descriptor is
        // close-on-exec, so the child's copy disappears at exec, but closing
        // ours first would otherwise leave the lock held until that exec
        // completes. Unlocking explicitly releases it immediately, independent
        // of any concurrent short-lived child (such as the store's subprocess
        // integration test).
        if let Err(error) = self.file.unlock() {
            eprintln!("tally: could not release the vault lock: {error}");
        }
    }
}

impl VaultLock {
    /// Acquires ownership without waiting, before inspecting the database.
    /// The lock file is intentionally never unlinked, so competing opens use
    /// the same inode even if they arrive during shutdown.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::AlreadyRunning`] if another owner has the lock,
    /// or [`StoreError::Io`] if it cannot be acquired for another reason.
    pub fn acquire(path: &Path) -> Result<Self, StoreError> {
        let mut lock_path = path.as_os_str().to_owned();
        lock_path.push(".lock");
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(lock_path)?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::other("the vault lock is not a regular file").into());
        }
        match file.try_lock() {
            Ok(()) => Ok(Self {
                path: path.to_owned(),
                file,
            }),
            Err(TryLockError::WouldBlock) => Err(StoreError::AlreadyRunning),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    /// Inspects the database before asking the provider for a key. Only a
    /// genuinely absent database can qualify for first-run provisioning.
    ///
    /// # Errors
    ///
    /// Returns an I/O error for an invalid vault or a stat failure (other
    /// than `NotFound`), or the errors from [`resolve_key`].
    pub fn resolve_key(&self, provider: &dyn KeyProvider) -> Result<[u8; 32], StoreError> {
        resolve_key(provider, self.database_exists()?)
    }

    /// Opens the database, transferring ownership to the live store.
    ///
    /// # Errors
    ///
    /// Returns an I/O error for an invalid vault, or an error if the encrypted
    /// database could not be opened.
    pub fn open(self, key: &[u8; 32]) -> Result<TaskStore, StoreError> {
        TaskStore::open_locked(self, key)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn database_exists(&self) -> Result<bool, StoreError> {
        match fs::symlink_metadata(&self.path) {
            Ok(metadata) if metadata.is_file() && metadata.nlink() == 1 => Ok(true),
            Ok(_) => {
                Err(io::Error::other("the vault must be a regular, unlinked database file").into())
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                for suffix in ["-wal", "-shm", "-journal"] {
                    let mut sidecar = self.path.as_os_str().to_owned();
                    sidecar.push(suffix);
                    match fs::symlink_metadata(sidecar) {
                        Ok(_) => {
                            return Err(io::Error::other(
                                "the database is missing but a SQLite sidecar remains",
                            )
                            .into());
                        }
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                        Err(error) => return Err(error.into()),
                    }
                }
                Ok(false)
            }
            Err(error) => Err(error.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::VaultLock;

    /// A forked child inherits the lock's open file description until `exec`
    /// closes the descriptor. Dropping the guard must release the lock even
    /// while such a copy exists, or an immediate reopen reports
    /// [`StoreError::AlreadyRunning`](crate::StoreError::AlreadyRunning).
    #[test]
    fn dropping_the_lock_releases_it_even_when_a_copy_shares_the_description() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tally.db");
        let lock = VaultLock::acquire(&path).unwrap();
        // `try_clone` duplicates the descriptor, which shares the `flock`
        // open file description exactly as a pre-exec fork child would.
        let inherited = lock.file.try_clone().unwrap();

        drop(lock);

        let reacquired = VaultLock::acquire(&path);
        assert!(
            reacquired.is_ok(),
            "the dropped lock must be released immediately: {reacquired:?}"
        );
        drop(reacquired);
        drop(inherited);
    }
}

#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! A read-only MCP diagnostics server for the Tally vault.
//!
//! The server opens the same encrypted database the app uses, with
//! `SQLITE_OPEN_READ_ONLY` and `PRAGMA query_only`, and speaks newline-delimited
//! JSON-RPC over stdio. It never migrates, never takes the vault lock, and
//! never writes: the app remains the only writer.

pub mod protocol;

use std::fmt;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use tally_store::{KeyProvider, StoreError, TaskStore, resolve_key};

/// A startup or transport failure with an actionable recovery hint.
#[derive(Debug, Clone)]
pub struct StartupError {
    /// What went wrong, in one sentence.
    pub message: String,
    /// What the person can do about it.
    pub hint: String,
}

impl StartupError {
    /// Builds a failure from a message and a recovery hint.
    #[must_use]
    pub fn new(message: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            hint: hint.into(),
        }
    }
}

impl fmt::Display for StartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.message, self.hint)
    }
}

impl std::error::Error for StartupError {}

/// Returns `~/Library/Application Support/Tally/tally.db`.
///
/// # Errors
///
/// Returns [`StartupError`] when `HOME` is not set.
pub fn database_path() -> Result<PathBuf, StartupError> {
    let home = std::env::var_os("HOME").ok_or_else(|| {
        StartupError::new(
            "tally-mcp could not find your home folder.",
            "Set the HOME environment variable and try again.",
        )
    })?;
    Ok(database_path_in(Path::new(&home)))
}

/// Returns the vault path inside `home`.
#[must_use]
pub fn database_path_in(home: &Path) -> PathBuf {
    home.join("Library")
        .join("Application Support")
        .join("Tally")
        .join("tally.db")
}

/// Opens the vault read-only, resolving its key through `provider`.
///
/// The database must already exist: this server never provisions a key or a
/// fresh vault, because a new key would make existing data unreadable.
///
/// # Errors
///
/// Returns [`StartupError`] when the database is missing, the key is missing or
/// wrong, or the vault cannot be opened read-only.
pub fn open_vault(path: &Path, provider: &dyn KeyProvider) -> Result<TaskStore, StartupError> {
    if !path.is_file() {
        return Err(StartupError::new(
            format!("Tally's database was not found at {}.", path.display()),
            "Launch Tally once so it creates the vault, then try again.",
        ));
    }
    let key = resolve_key(provider, true).map_err(|error| store_error(path, &error))?;
    TaskStore::open_readonly(path, &key).map_err(|error| store_error(path, &error))
}

/// Serves newline-delimited JSON-RPC until `reader` ends.
///
/// One response line is written and flushed per request. Malformed requests are
/// answered with `-32700` and the loop continues.
///
/// # Errors
///
/// Returns an I/O error when reading a line or writing or flushing a response
/// fails. A bad request is not an error.
pub fn run<R: BufRead, W: Write>(reader: R, writer: W, store: &TaskStore) -> std::io::Result<()> {
    let mut writer = writer;
    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(response) = protocol::handle_line(&line, store) {
            writeln!(writer, "{response}")?;
            writer.flush()?;
        }
    }
    Ok(())
}

/// Turns a store failure into a message and a recovery hint.
fn store_error(path: &Path, error: &StoreError) -> StartupError {
    match error {
        StoreError::KeyMissing => StartupError::new(
            "The database exists, but its key is missing from the keychain.",
            "Restore the db-key item (service dev.tally, account db-key) from a backup. \
             tally-mcp never creates a new key or an empty vault over existing data.",
        ),
        StoreError::BadKey => StartupError::new(
            "The keychain key does not unlock the database.",
            "Restore the matching db-key item (service dev.tally) from a backup; without \
             it the encrypted data cannot be read.",
        ),
        StoreError::SchemaTooNew { found, supported } => StartupError::new(
            format!(
                "The database was written by a newer Tally (schema {found}; this build \
                 supports {supported})."
            ),
            "Update Tally and this MCP server to a version that understands the database, \
             or restore an older backup.",
        ),
        StoreError::Keychain(_) => StartupError::new(
            format!("tally-mcp could not read the database key from the keychain: {error}"),
            "Unlock your login keychain, allow access to the db-key item (service \
             dev.tally), and try again.",
        ),
        StoreError::NotEncrypted => StartupError::new(
            "This copy of tally-mcp cannot read an encrypted database.",
            "Install a tally-mcp build that links SQLCipher; refusing to open plaintext \
             would otherwise hide the problem.",
        ),
        other => StartupError::new(
            format!("tally-mcp could not open {}: {other}", path.display()),
            "Check that the database is readable and that Tally has created it, then try \
             again.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::path::Path;

    use tally_store::StaticKeyProvider;

    use super::{database_path_in, open_vault};

    #[test]
    fn database_path_is_inside_application_support() {
        let path = database_path_in(Path::new("/Users/example"));
        assert_eq!(
            path,
            Path::new("/Users/example/Library/Application Support/Tally/tally.db")
        );
    }

    #[test]
    fn a_missing_key_is_actionable_and_never_creates_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tally.db");
        File::create(&path).unwrap();
        let provider = StaticKeyProvider::none();

        let error = open_vault(&path, &provider).unwrap_err();
        assert!(
            error.message.contains("key"),
            "the message must name the missing key: {error}"
        );
        assert!(
            error.hint.contains("db-key") && error.hint.contains("dev.tally"),
            "the hint must say where the key comes from: {error}"
        );
        assert_eq!(provider.stored(), None);
    }

    #[test]
    fn a_missing_database_is_actionable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tally.db");

        let error = open_vault(&path, &StaticKeyProvider::some([1; 32])).unwrap_err();
        assert!(error.message.contains("not found"), "{error}");
        assert!(error.hint.contains("Launch Tally"), "{error}");
    }
}

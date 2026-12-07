#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! An MCP server for the Tally vault.
//!
//! The server opens the same encrypted database the app uses, with
//! `SQLITE_OPEN_READ_ONLY` and `PRAGMA query_only`, and speaks newline-delimited
//! JSON-RPC over stdio. Read tools use that connection; write tools take the
//! exclusive vault lock and use the domain controller while the app is closed.

pub mod app_bridge;
pub mod protocol;
pub mod tools;
pub mod writes;

use std::fmt;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};

use tally_store::{KeyProvider, StoreError, TaskStore, resolve_key};

use crate::tools::ToolService;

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
    tally_platform::vault_path(home)
}

/// Returns `~/Library/Application Support/Tally/mcp-audit.log`.
///
/// # Errors
///
/// Returns [`StartupError`] when `HOME` is not set.
pub fn audit_path() -> Result<PathBuf, StartupError> {
    let home = std::env::var_os("HOME").ok_or_else(|| {
        StartupError::new(
            "tally-mcp could not find your home folder for the audit log.",
            "Set the HOME environment variable and try again.",
        )
    })?;
    Ok(audit_path_in(Path::new(&home)))
}

/// Returns the audit log path inside `home`.
#[must_use]
pub fn audit_path_in(home: &Path) -> PathBuf {
    tools::audit_path_in(home)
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
    // Never qualify for first-run provisioning: only a brand-new file plus a
    // missing key may create anything, and that path is closed here.
    let db_exists = true;
    let key = resolve_key(provider, db_exists).map_err(|error| store_error(path, &error))?;
    TaskStore::open_readonly(path, &key).map_err(|error| store_error(path, &error))
}

/// Serves newline-delimited JSON-RPC until `reader` ends.
///
/// Lines are read as bytes: a line that is not UTF-8, is over
/// [`MAX_LINE_BYTES`], or is malformed JSON is answered with `-32700` and the
/// loop continues. Only the end of input or a closed output ends the loop.
///
/// # Errors
///
/// Returns an I/O error when reading or writing fails for a reason other than
/// the client closing its end of the pipe.
pub fn run<R: BufRead, W: Write>(reader: R, writer: W, store: &TaskStore) -> std::io::Result<()> {
    let path = audit_path().unwrap_or_else(|_| PathBuf::from("mcp-audit.log"));
    let tools = ToolService::new(store, path);
    run_with(reader, writer, &tools)
}

/// Serves newline-delimited JSON-RPC with an explicit tool dispatcher.
///
/// The dispatcher names the audit log, so tests can keep their writes inside a
/// temporary directory instead of the person's application-support folder.
///
/// # Errors
///
/// Returns an I/O error when reading or writing fails for a reason other than
/// the client closing its end of the pipe.
pub fn run_with<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
    tools: &ToolService<'_>,
) -> std::io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = (&mut reader)
            .take(MAX_LINE_BYTES as u64 + 1)
            .read_until(b'\n', &mut line)?;
        if read == 0 {
            return Ok(());
        }
        if line.len() > MAX_LINE_BYTES {
            skip_line(&mut reader)?;
            if !write_line(&mut writer, &protocol::parse_error())? {
                return Ok(());
            }
            continue;
        }
        let Ok(text) = std::str::from_utf8(&line) else {
            if !write_line(&mut writer, &protocol::parse_error())? {
                return Ok(());
            }
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        if let Some(response) = protocol::handle_line(text, tools)
            && !write_line(&mut writer, &response)?
        {
            return Ok(());
        }
    }
}

/// Longest request line the server will buffer. A longer line is refused with
/// `-32700` and discarded, so a client cannot exhaust memory.
const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;

/// Discards the rest of an over-long line without buffering it.
fn skip_line<R: BufRead>(reader: &mut R) -> std::io::Result<()> {
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(());
        }
        let newline = available.iter().position(|&byte| byte == b'\n');
        let consumed = newline.map_or(available.len(), |position| position + 1);
        reader.consume(consumed);
        if newline.is_some() {
            return Ok(());
        }
    }
}

/// Writes and flushes one response. Returns `false` when the client closed the
/// pipe, which ends the loop cleanly.
fn write_line<W: Write>(writer: &mut W, line: &str) -> std::io::Result<bool> {
    match writeln!(writer, "{line}").and_then(|()| writer.flush()) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(false),
        Err(error) => Err(error),
    }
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
        StoreError::NotAVault => StartupError::new(
            format!(
                "The file at {} is not a Tally vault (schema version 0).",
                path.display()
            ),
            "Launch Tally once so it creates or initializes the vault, then try again.",
        ),
        StoreError::SchemaTooOld { found, supported } => StartupError::new(
            format!(
                "The database schema version {found} is older than this build supports \
                 ({supported})."
            ),
            "Launch Tally once to finish updating the vault, then try again.",
        ),
        StoreError::NotEncrypted => StartupError::new(
            "This build of tally-mcp lacks SQLCipher support.",
            "Install a tally-mcp build linked with SQLCipher; a plain SQLite file is not \
             a Tally vault.",
        ),
        StoreError::PlaintextDatabase => StartupError::new(
            format!(
                "The file at {} is a plaintext SQLite database, not an encrypted Tally vault.",
                path.display()
            ),
            "Restore the encrypted vault and its matching key from a backup; Tally never \
             stores tasks in plaintext.",
        ),
        StoreError::Io(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            StartupError::new(
                format!("tally-mcp could not read {}: {error}", path.display()),
                "Check that the Tally folder and its -wal/-shm sidecars are readable. Open \
                 Tally once to recover the WAL, or restore a writable copy of the database.",
            )
        }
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
    use std::io::Cursor;
    use std::path::Path;

    use tally_store::{StaticKeyProvider, TaskStore};

    use super::{MAX_LINE_BYTES, audit_path_in, database_path_in, open_vault, run};

    #[test]
    fn database_path_is_inside_application_support() {
        let path = database_path_in(Path::new("/Users/example"));
        assert_eq!(
            path,
            Path::new("/Users/example/Library/Application Support/Tally/tally.db")
        );
    }

    #[test]
    fn audit_path_is_inside_application_support() {
        let path = audit_path_in(Path::new("/Users/example"));
        assert_eq!(
            path,
            Path::new("/Users/example/Library/Application Support/Tally/mcp-audit.log")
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
    fn a_missing_database_is_actionable_and_is_not_created() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tally.db");
        let provider = StaticKeyProvider::none();

        let error = open_vault(&path, &provider).unwrap_err();
        assert!(error.message.contains("not found"), "{error}");
        assert!(error.hint.contains("Launch Tally"), "{error}");
        assert!(!path.exists(), "a missing vault must not be created");
        assert_eq!(
            provider.stored(),
            None,
            "a missing vault must not mint a key"
        );
    }

    #[test]
    fn an_empty_file_is_not_a_vault_and_is_left_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tally.db");
        File::create(&path).unwrap();

        let error = open_vault(&path, &StaticKeyProvider::some([3; 32])).unwrap_err();
        assert!(
            error.message.contains("not a Tally vault"),
            "the message must say the file is not a vault: {error}"
        );
        assert!(
            error.hint.contains("Launch Tally"),
            "the hint must say to launch Tally once: {error}"
        );
        assert_eq!(
            std::fs::metadata(&path).unwrap().len(),
            0,
            "an empty file must not be rewritten"
        );
    }

    fn store(dir: &tempfile::TempDir) -> TaskStore {
        TaskStore::open(&dir.path().join("tally.db"), &[7u8; 32]).unwrap()
    }

    #[test]
    fn invalid_utf8_is_a_parse_error_and_the_loop_continues() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        let mut input = vec![0xff, b'\n'];
        input.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":11,\"method\":\"ping\"}\n");

        let mut output = Vec::new();
        run(Cursor::new(input), &mut output, &store).unwrap();
        let responses: Vec<serde_json::Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();

        assert_eq!(responses.len(), 2);
        assert_eq!(responses[0]["error"]["code"], -32700);
        assert_eq!(responses[0]["id"], serde_json::Value::Null);
        assert_eq!(responses[1]["id"], 11);
        assert_eq!(responses[1]["result"], serde_json::json!({}));
    }

    #[test]
    fn an_over_long_line_is_refused_and_the_loop_continues() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        let mut input = vec![b'x'; MAX_LINE_BYTES + 32];
        input.push(b'\n');
        input.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":12,\"method\":\"ping\"}\n");

        let mut output = Vec::new();
        run(Cursor::new(input), &mut output, &store).unwrap();
        let responses: Vec<serde_json::Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();

        assert_eq!(responses.len(), 2);
        assert_eq!(responses[0]["error"]["code"], -32700);
        assert_eq!(responses[1]["id"], 12);
    }
}

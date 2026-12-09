//! Opening the encrypted database and keeping its schema current.

use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension};

use crate::error::StoreError;
use crate::migrations::MIGRATIONS;

/// Opens the encrypted database at `path`, creating it if it does not exist.
///
/// The key is applied before any statement reads the file, encryption is
/// verified, WAL, full synchronous commits, and foreign keys are enabled, and
/// pending migrations run. The caller owns the connection; closing it is the
/// last write barrier.
///
/// This is a low-level connection initializer, not a vault opener. Use
/// [`crate::VaultLock`] for the app vault, including before key resolution.
///
/// # Errors
///
/// Returns [`StoreError::BadKey`] when `key` does not decrypt an existing file,
/// [`StoreError::Io`] when the location cannot be created or written,
/// [`StoreError::NotEncrypted`] if the linked SQLite is not `SQLCipher`,
/// [`StoreError::PlaintextDatabase`] when the file is an ordinary plaintext
/// SQLite database, and [`StoreError::SchemaTooNew`] when the file was written
/// by a newer Tally.
pub fn open(path: &Path, key: &[u8; 32]) -> Result<Connection, StoreError> {
    let conn = Connection::open(path).map_err(map_sqlite_error)?;

    let key_hex = hex(key);
    conn.execute_batch(&format!("PRAGMA key = \"x'{key_hex}'\";"))
        .map_err(map_sqlite_error)?;
    check_encryption(&conn)?;
    verify_key(&conn, path)?;

    conn.execute_batch("PRAGMA journal_mode = WAL;")
        .map_err(map_sqlite_error)?;
    // FULL makes every commit sync the WAL before returning. Do not let a
    // build default (which may be NORMAL in WAL mode) weaken that. On macOS a
    // plain fsync only reaches the drive's volatile cache, so a power loss
    // can still drop a "synced" commit: `fullfsync` makes commits use
    // F_FULLFSYNC, and `checkpoint_fullfsync` does the same for WAL
    // checkpoints. Together they let a successful capture/complete/drop/
    // snooze write survive a crash or power loss. Elsewhere SQLite ignores
    // both.
    conn.execute_batch(
        "PRAGMA synchronous = FULL; PRAGMA fullfsync = ON; PRAGMA checkpoint_fullfsync = ON;",
    )
    .map_err(map_sqlite_error)?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(map_sqlite_error)?;
    ensure_schema(&conn)?;
    Ok(conn)
}

/// Opens the encrypted database at `path` without the ability to write.
///
/// The key is applied before any statement reads the file, `SQLCipher` is
/// verified, `query_only` forbids writes for the life of the connection, and
/// the stored schema version is checked. A file without a Tally schema, an
/// older schema, and a newer schema are all refused; no migration runs and no
/// vault lock is taken, so a read-only reader coexists with the running app.
///
/// # Errors
///
/// Returns [`StoreError::BadKey`] when `key` does not decrypt the file,
/// [`StoreError::Io`] when the file is missing or unreadable,
/// [`StoreError::NotEncrypted`] if the linked SQLite is not `SQLCipher`,
/// [`StoreError::PlaintextDatabase`] when the file is an ordinary plaintext
/// SQLite database, [`StoreError::NotAVault`] when the file has no schema,
/// [`StoreError::SchemaTooOld`] when the app has not finished updating it, and
/// [`StoreError::SchemaTooNew`] when it was written by a newer Tally.
pub fn open_readonly(path: &Path, key: &[u8; 32]) -> Result<Connection, StoreError> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(map_sqlite_error)?;
    // WAL readers may need to wait for a writer to finish a checkpoint; give
    // them a bounded wait instead of failing immediately with `SQLITE_BUSY`.
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(map_sqlite_error)?;

    let key_hex = hex(key);
    conn.execute_batch(&format!("PRAGMA key = \"x'{key_hex}'\";"))
        .map_err(map_sqlite_error)?;
    check_encryption(&conn)?;
    verify_key(&conn, path)?;

    // `query_only` blocks writes even if a caller later finds a connection
    // handle that is not behind [`crate::TaskStore`].
    conn.execute_batch("PRAGMA query_only = ON;")
        .map_err(map_sqlite_error)?;
    require_current_schema(&conn)?;
    Ok(conn)
}

/// Refuses a file this binary cannot read as-is: an empty SQLite file has no
/// Tally schema, and an older schema is completed by launching Tally, not by
/// this read-only server.
fn require_current_schema(conn: &Connection) -> Result<(), StoreError> {
    let found = check_schema_version(conn)?;
    let supported = supported_schema_version();
    if found == 0 {
        return Err(StoreError::NotAVault);
    }
    if found < supported {
        return Err(StoreError::SchemaTooOld { found, supported });
    }
    Ok(())
}

/// Brings `conn` up to the newest schema version this binary knows.
///
/// Each pending migration runs in its own transaction together with the
/// `user_version` bump, so a crash either applies both or neither.
///
/// # Errors
///
/// Returns [`StoreError::SchemaTooNew`] when the stored version is newer than
/// this binary supports, and [`StoreError::Sqlite`] when a migration fails.
pub fn ensure_schema(conn: &Connection) -> Result<(), StoreError> {
    let found = check_schema_version(conn)?;
    let mut version = found.max(0);
    let start = usize::try_from(version).unwrap_or(MIGRATIONS.len());
    let pending = MIGRATIONS.get(start..).unwrap_or_default();
    for sql in pending {
        let next = version + 1;
        let tx = conn.unchecked_transaction().map_err(map_sqlite_error)?;
        tx.execute_batch(sql).map_err(map_sqlite_error)?;
        tx.pragma_update(None, "user_version", next)
            .map_err(map_sqlite_error)?;
        tx.commit().map_err(map_sqlite_error)?;
        version = next;
    }
    Ok(())
}

/// Reads `PRAGMA user_version`, refusing a database from a newer Tally.
///
/// The version is returned so [`ensure_schema`] can start migrating from it.
fn check_schema_version(conn: &Connection) -> Result<i64, StoreError> {
    let found: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(map_sqlite_error)?;
    let supported = supported_schema_version();
    if found > supported {
        return Err(StoreError::SchemaTooNew { found, supported });
    }
    Ok(found)
}

/// Highest schema version this binary knows how to migrate to.
fn supported_schema_version() -> i64 {
    i64::try_from(MIGRATIONS.len()).unwrap_or(i64::MAX)
}

/// Confirms that the linked SQLite really is `SQLCipher`.
fn check_encryption(conn: &Connection) -> Result<(), StoreError> {
    let version: Option<String> = conn
        .query_row("PRAGMA cipher_version", [], |row| row.get(0))
        .optional()
        .map_err(map_sqlite_error)?;
    match version.as_deref() {
        Some(version) if !version.trim().is_empty() => Ok(()),
        _ => Err(StoreError::NotEncrypted),
    }
}

/// Reads the schema table, which forces `SQLCipher` to decrypt the first page.
fn verify_key(conn: &Connection, path: &Path) -> Result<(), StoreError> {
    let _tables: i64 = conn
        .query_row("SELECT count(*) FROM sqlite_master", [], |row| row.get(0))
        .map_err(|error| classify_read_error(error, path))?;
    Ok(())
}

/// Maps a failed first read to the error the caller can act on.
fn classify_read_error(err: rusqlite::Error, path: &Path) -> StoreError {
    match err.sqlite_error_code() {
        Some(ErrorCode::NotADatabase) if has_plaintext_sqlite_header(path) => {
            StoreError::PlaintextDatabase
        }
        Some(ErrorCode::NotADatabase) => StoreError::BadKey,
        _ => map_sqlite_error(err),
    }
}

/// Returns whether `path` starts with SQLite's plaintext file signature.
fn has_plaintext_sqlite_header(path: &Path) -> bool {
    use std::io::Read as _;

    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut header = [0_u8; 16];
    file.read_exact(&mut header).is_ok() && &header == b"SQLite format 3\0"
}

/// Maps file-level SQLite failures to [`StoreError::Io`] so the UI can say
/// "this folder is not writable" rather than showing a raw SQLite code.
fn map_sqlite_error(err: rusqlite::Error) -> StoreError {
    match err.sqlite_error_code() {
        Some(ErrorCode::CannotOpen | ErrorCode::ReadOnly | ErrorCode::PermissionDenied) => {
            StoreError::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                err,
            ))
        }
        _ => StoreError::Sqlite(err),
    }
}

/// Renders the key as lowercase hex for the `PRAGMA key = "x'...'"` literal.
fn hex(key: &[u8; 32]) -> String {
    let mut out = String::with_capacity(key.len() * 2);
    for byte in key {
        // Writing to a `String` cannot fail.
        let _ = write!(out, "{byte:02x}");
    }
    out
}

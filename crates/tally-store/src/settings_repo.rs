//! Key/value settings, including the persisted WIP cap.
//!
//! Settings are opaque strings. Interpretation, such as parsing
//! [`tally_core::settings_key`] as a WIP cap, belongs to the caller.

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::StoreError;

/// Returns the stored value for `key`, or `None` when it is unset.
///
/// # Errors
///
/// Returns [`StoreError::Sqlite`] when the row cannot be read.
pub fn get_setting(conn: &Connection, key: &str) -> Result<Option<String>, StoreError> {
    let value = conn
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(value)
}

/// Stores `value` under `key`, replacing any current value.
///
/// # Errors
///
/// Returns [`StoreError::Sqlite`] when the write fails.
pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/// Removes `key` when it is present.
///
/// # Errors
///
/// Returns [`StoreError::Sqlite`] when the write fails.
pub(crate) fn clear_setting(conn: &Connection, key: &str) -> Result<(), StoreError> {
    conn.execute("DELETE FROM settings WHERE key = ?1", [key])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use rusqlite::Connection;

    fn open() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let conn = crate::db::open(&dir.path().join("t.db"), &[5u8; 32]).unwrap();
        (dir, conn)
    }

    #[test]
    fn a_missing_setting_is_none() {
        let (_dir, conn) = open();
        assert_eq!(get_setting(&conn, "theme").unwrap(), None);
    }

    #[test]
    fn a_setting_round_trips_and_overwrites() {
        let (_dir, conn) = open();
        set_setting(&conn, "theme", "dark").unwrap();
        assert_eq!(
            get_setting(&conn, "theme").unwrap().as_deref(),
            Some("dark")
        );
        set_setting(&conn, "theme", "light").unwrap();
        assert_eq!(
            get_setting(&conn, "theme").unwrap().as_deref(),
            Some("light")
        );
    }

    #[test]
    fn keys_are_independent() {
        let (_dir, conn) = open();
        set_setting(&conn, tally_core::settings_key(), "5").unwrap();
        set_setting(&conn, "theme", "dark").unwrap();
        assert_eq!(
            get_setting(&conn, tally_core::settings_key())
                .unwrap()
                .as_deref(),
            Some("5")
        );
        assert_eq!(
            get_setting(&conn, "theme").unwrap().as_deref(),
            Some("dark")
        );
    }

    #[test]
    fn values_are_stored_verbatim() {
        let (_dir, conn) = open();
        let value = "line one\nline two · 日本語";
        set_setting(&conn, "notes", value).unwrap();
        assert_eq!(get_setting(&conn, "notes").unwrap().as_deref(), Some(value));
        set_setting(&conn, "empty", "").unwrap();
        assert_eq!(get_setting(&conn, "empty").unwrap().as_deref(), Some(""));
    }
}

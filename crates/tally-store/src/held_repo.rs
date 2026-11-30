//! Held items: interruptions waiting on the manager before they change the plan.
//!
//! Instants are RFC 3339 text and options stay `NULL`. The proposed action is
//! stored by its lowercase name; it is not one of Task 1's integer
//! discriminants.

use rusqlite::{Connection, Row, params};

use tally_core::{HeldId, HeldItem, ProposedAction, TaskId, Timestamp};

use crate::error::StoreError;

/// Inserts `item`.
///
/// # Errors
///
/// Returns [`StoreError::Sqlite`] when the row cannot be written, including a
/// duplicate id.
pub fn insert_held(conn: &Connection, item: &HeldItem) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO held_items (id, task_id, arrived_at, expires_at, proposed_action, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            item.id.to_string(),
            item.task_id.to_string(),
            item.arrived_at.to_string(),
            item.expires_at.to_string(),
            proposed_action_str(item.proposed_action),
            item.created_at.to_string(),
        ],
    )?;
    Ok(())
}

/// Inserts `item`, or rewrites every column when the id already exists.
///
/// Undo restores a held row that resolution deleted, so this is the one path
/// that must create or overwrite by id.
///
/// # Errors
///
/// Returns [`StoreError::Sqlite`] when the row cannot be written.
pub(crate) fn upsert_held(conn: &Connection, item: &HeldItem) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO held_items (id, task_id, arrived_at, expires_at, proposed_action, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
         ON CONFLICT(id) DO UPDATE SET task_id = excluded.task_id, \
         arrived_at = excluded.arrived_at, expires_at = excluded.expires_at, \
         proposed_action = excluded.proposed_action, created_at = excluded.created_at",
        params![
            item.id.to_string(),
            item.task_id.to_string(),
            item.arrived_at.to_string(),
            item.expires_at.to_string(),
            proposed_action_str(item.proposed_action),
            item.created_at.to_string(),
        ],
    )?;
    Ok(())
}

/// Returns every held item, ordered by arrival instant, then id.
///
/// # Errors
///
/// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded, and
/// [`StoreError::Sqlite`] when the query fails.
pub fn held_items(conn: &Connection) -> Result<Vec<HeldItem>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, task_id, arrived_at, expires_at, proposed_action, created_at FROM held_items",
    )?;
    let rows = stmt.query_map([], RawHeld::from_row)?;
    let mut items = Vec::new();
    for row in rows {
        items.push(decode_held(&row?)?);
    }
    // RFC 3339 text is not fixed-width, so order after decoding.
    items.sort_by_key(|item| (item.arrived_at, item.id));
    Ok(items)
}

/// Deletes `id`.
///
/// # Errors
///
/// Returns [`StoreError::NotFound`] when the item does not exist and
/// [`StoreError::Sqlite`] when the write fails.
pub fn delete_held(conn: &Connection, id: HeldId) -> Result<(), StoreError> {
    let changed = conn.execute("DELETE FROM held_items WHERE id = ?1", [id.to_string()])?;
    if changed == 0 {
        return Err(StoreError::NotFound { id: id.to_string() });
    }
    Ok(())
}

/// Deletes `id` when it exists, and does nothing when it does not.
///
/// This is the cleanup path for a task that finished while it was held: the
/// task update must not fail because a stale row was already gone.
///
/// # Errors
///
/// Returns [`StoreError::Sqlite`] when the write fails.
pub fn delete_held_if_present(conn: &Connection, id: HeldId) -> Result<(), StoreError> {
    conn.execute("DELETE FROM held_items WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

/// A held row before decoding, so type conversion happens outside rusqlite.
struct RawHeld {
    id: String,
    task_id: String,
    arrived_at: String,
    expires_at: String,
    proposed_action: String,
    created_at: String,
}

impl RawHeld {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            task_id: row.get(1)?,
            arrived_at: row.get(2)?,
            expires_at: row.get(3)?,
            proposed_action: row.get(4)?,
            created_at: row.get(5)?,
        })
    }
}

fn decode_held(raw: &RawHeld) -> Result<HeldItem, StoreError> {
    Ok(HeldItem {
        id: raw.id.parse::<HeldId>().map_err(|_| corrupt("id"))?,
        task_id: raw
            .task_id
            .parse::<TaskId>()
            .map_err(|_| corrupt("task_id"))?,
        arrived_at: raw
            .arrived_at
            .parse::<Timestamp>()
            .map_err(|_| corrupt("arrived_at"))?,
        expires_at: raw
            .expires_at
            .parse::<Timestamp>()
            .map_err(|_| corrupt("expires_at"))?,
        proposed_action: decode_proposed_action(&raw.proposed_action)?,
        created_at: raw
            .created_at
            .parse::<Timestamp>()
            .map_err(|_| corrupt("created_at"))?,
    })
}

const fn proposed_action_str(action: ProposedAction) -> &'static str {
    match action {
        ProposedAction::Swap => "swap",
        ProposedAction::Defer => "defer",
    }
}

fn decode_proposed_action(value: &str) -> Result<ProposedAction, StoreError> {
    match value {
        "swap" => Ok(ProposedAction::Swap),
        "defer" => Ok(ProposedAction::Defer),
        _ => Err(corrupt("proposed_action")),
    }
}

const fn corrupt(column: &'static str) -> StoreError {
    StoreError::Corrupt { column }
}

#[cfg(test)]
mod tests {
    use super::*;

    use tally_core::test_support::ts;
    use tally_core::{HeldId, HeldItem, ProposedAction, TaskId};

    use crate::error::StoreError;

    fn open() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let conn = crate::db::open(&dir.path().join("t.db"), &[5u8; 32]).unwrap();
        (dir, conn)
    }

    fn held(arrived_at: i64) -> HeldItem {
        HeldItem {
            id: HeldId::new(),
            task_id: TaskId::new(),
            arrived_at: ts(arrived_at),
            expires_at: ts(arrived_at + 10),
            proposed_action: ProposedAction::Swap,
            created_at: ts(arrived_at),
        }
    }

    #[test]
    fn held_items_round_trip_every_field() {
        let (_dir, conn) = open();
        let mut item = held(1);
        item.proposed_action = ProposedAction::Defer;
        insert_held(&conn, &item).unwrap();
        assert_eq!(held_items(&conn).unwrap(), vec![item]);
    }

    #[test]
    fn held_items_are_ordered_by_arrival_then_id() {
        let (_dir, conn) = open();
        let later = held(20);
        let mut first = held(10);
        let mut same_instant = held(10);
        for item in [&later, &first, &same_instant] {
            insert_held(&conn, item).unwrap();
        }
        if same_instant.id < first.id {
            std::mem::swap(&mut first, &mut same_instant);
        }
        assert_eq!(held_items(&conn).unwrap(), vec![first, same_instant, later]);
    }

    #[test]
    fn deleting_a_held_item_removes_it() {
        let (_dir, conn) = open();
        let item = held(1);
        insert_held(&conn, &item).unwrap();
        delete_held(&conn, item.id).unwrap();
        assert_eq!(held_items(&conn).unwrap(), Vec::new());
    }

    #[test]
    fn deleting_a_missing_held_item_is_not_found() {
        let (_dir, conn) = open();
        assert!(matches!(
            delete_held(&conn, HeldId::new()),
            Err(StoreError::NotFound { .. })
        ));
    }

    #[test]
    fn a_row_with_a_bad_proposed_action_is_corrupt() {
        let (_dir, conn) = open();
        let id = HeldId::new();
        conn.execute(
            "INSERT INTO held_items (id, task_id, arrived_at, expires_at, proposed_action, \
             created_at) \
             VALUES (?1, ?2, '2026-01-01T00:00:00Z', '2026-01-01T01:00:00Z', 'bogus', \
             '2026-01-01T00:00:00Z')",
            [id.to_string(), TaskId::new().to_string()],
        )
        .unwrap();
        assert!(matches!(
            held_items(&conn),
            Err(StoreError::Corrupt {
                column: "proposed_action"
            })
        ));
    }
}

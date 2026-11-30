//! The undo journal: typed operation batches and their durable log.
//!
//! Each journal row stores the inverse and forward operations for one command
//! as JSON. `push_undo` assigns the next sequence, clears the redo side (a new
//! command invalidates it), and prunes everything beyond the newest
//! [`UNDO_LIMIT`] entries in one transaction. `apply_ops` runs a whole batch in
//! one transaction, so a failed undo leaves every row exactly as it was.

use rusqlite::{Connection, Row, params};

use tally_core::{UndoEntry, UndoId, UndoOp};

use crate::error::StoreError;
use crate::{day_repo, held_repo, settings_repo, task_repo};

/// Number of journal entries kept across restarts.
pub const UNDO_LIMIT: usize = 50;

/// One undo journal row before its JSON payloads are decoded.
struct RawEntry {
    id: String,
    seq: i64,
    at: String,
    label: String,
    undo_json: String,
    redo_json: String,
    undone: i64,
}

impl RawEntry {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            seq: row.get(1)?,
            at: row.get(2)?,
            label: row.get(3)?,
            undo_json: row.get(4)?,
            redo_json: row.get(5)?,
            undone: row.get(6)?,
        })
    }
}

/// Appends `entry` as the newest journal entry and prunes the journal.
///
/// The store owns `seq`; the value on `entry` is ignored. Any entry still on
/// the redo side is deleted first, because a new command invalidates redo.
///
/// # Errors
///
/// Returns [`StoreError::Corrupt`] when an operation cannot be serialized, and
/// [`StoreError::Sqlite`] when any statement fails; nothing is kept.
pub fn push_undo(conn: &Connection, entry: &UndoEntry) -> Result<(), StoreError> {
    let undo_json = encode_ops(&entry.undo_ops, "undo_json")?;
    let redo_json = encode_ops(&entry.redo_ops, "redo_json")?;
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM undo_log WHERE undone <> 0", [])?;
    let seq: i64 = tx.query_row(
        "SELECT COALESCE(MAX(seq), 0) + 1 FROM undo_log",
        [],
        |row| row.get(0),
    )?;
    tx.execute(
        "INSERT INTO undo_log (id, seq, at, label, undo_json, redo_json, undone) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            entry.id.to_string(),
            seq,
            entry.at.to_string(),
            entry.label,
            undo_json,
            redo_json,
            i64::from(entry.undone),
        ],
    )?;
    prune(&tx)?;
    tx.commit()?;
    Ok(())
}

/// Returns up to `limit` journal entries, newest first.
///
/// # Errors
///
/// Returns [`StoreError::Corrupt`] when a stored entry cannot be decoded, and
/// [`StoreError::Sqlite`] when the query fails.
pub fn undo_entries(conn: &Connection, limit: usize) -> Result<Vec<UndoEntry>, StoreError> {
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let mut stmt = conn.prepare(
        "SELECT id, seq, at, label, undo_json, redo_json, undone FROM undo_log \
         ORDER BY seq DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map([limit], RawEntry::from_row)?;
    let mut entries = Vec::new();
    for row in rows {
        entries.push(decode_entry(row?)?);
    }
    Ok(entries)
}

/// Moves `id` between the undo and redo sides.
///
/// # Errors
///
/// Returns [`StoreError::NotFound`] when the entry does not exist, and
/// [`StoreError::Sqlite`] when the write fails.
pub fn mark_undone(conn: &Connection, id: UndoId, undone: bool) -> Result<(), StoreError> {
    let changed = conn.execute(
        "UPDATE undo_log SET undone = ?1 WHERE id = ?2",
        params![i64::from(undone), id.to_string()],
    )?;
    if changed == 0 {
        return Err(StoreError::NotFound { id: id.to_string() });
    }
    Ok(())
}

/// Applies every operation in `ops`, in order, in one transaction.
///
/// # Errors
///
/// Returns any error an individual operation reports; the transaction is
/// dropped without committing, so no operation in the batch is kept.
pub fn apply_ops(conn: &Connection, ops: &[UndoOp]) -> Result<(), StoreError> {
    let tx = conn.unchecked_transaction()?;
    for op in ops {
        apply_op(&tx, op)?;
    }
    tx.commit()?;
    Ok(())
}

/// Applies one operation on a connection inside `apply_ops`' transaction.
fn apply_op(conn: &Connection, op: &UndoOp) -> Result<(), StoreError> {
    match op {
        UndoOp::RestoreTask(task) => task_repo::upsert_task(conn, task),
        UndoOp::DeleteTask(id) => {
            conn.execute("DELETE FROM tasks WHERE id = ?1", [id.to_string()])?;
            Ok(())
        }
        UndoOp::RestoreBlock(block) => {
            if day_repo::block_exists(conn, block.id)? {
                day_repo::rewrite_block(conn, block)
            } else {
                day_repo::write_block(conn, block)
            }
        }
        UndoOp::DeleteBlock(id) => {
            if day_repo::block_exists(conn, *id)? {
                day_repo::delete_block_in(conn, *id)?;
            }
            Ok(())
        }
        UndoOp::RestoreHeld(item) => held_repo::upsert_held(conn, item),
        UndoOp::DeleteHeld(id) => held_repo::delete_held_if_present(conn, *id),
        UndoOp::RestoreSetting { key, value } => value.as_deref().map_or_else(
            || settings_repo::clear_setting(conn, key),
            |value| settings_repo::set_setting(conn, key, value),
        ),
    }
}

/// Deletes every entry beyond the newest [`UNDO_LIMIT`] rows.
fn prune(conn: &Connection) -> Result<(), StoreError> {
    conn.execute(
        "DELETE FROM undo_log WHERE id NOT IN \
         (SELECT id FROM undo_log ORDER BY seq DESC LIMIT ?1)",
        [i64::try_from(UNDO_LIMIT).unwrap_or(i64::MAX)],
    )?;
    Ok(())
}

fn encode_ops(ops: &[UndoOp], column: &'static str) -> Result<String, StoreError> {
    serde_json::to_string(ops).map_err(|_| StoreError::Corrupt { column })
}

fn decode_entry(raw: RawEntry) -> Result<UndoEntry, StoreError> {
    Ok(UndoEntry {
        id: raw.id.parse::<UndoId>().map_err(|_| corrupt("id"))?,
        seq: raw.seq,
        at: raw
            .at
            .parse()
            .map_err(|_| StoreError::Corrupt { column: "at" })?,
        label: raw.label,
        undo_ops: decode_ops(&raw.undo_json, "undo_json")?,
        redo_ops: decode_ops(&raw.redo_json, "redo_json")?,
        undone: match raw.undone {
            0 => false,
            1 => true,
            _ => return Err(corrupt("undone")),
        },
    })
}

fn decode_ops(json: &str, column: &'static str) -> Result<Vec<UndoOp>, StoreError> {
    serde_json::from_str(json).map_err(|_| corrupt(column))
}

const fn corrupt(column: &'static str) -> StoreError {
    StoreError::Corrupt { column }
}

#[cfg(test)]
mod tests {
    use super::*;

    use tally_core::test_support::{date, ts};
    use tally_core::{
        Block, BlockId, BlockKind, Flexibility, HeldId, HeldItem, Kind, Priority, Project,
        ProposedAction, Section, State, Task, TaskId,
    };

    use crate::TaskStore;

    fn open(dir: &tempfile::TempDir) -> TaskStore {
        TaskStore::open(&dir.path().join("t.db"), &[5u8; 32]).unwrap()
    }

    fn entry(label: &str) -> UndoEntry {
        UndoEntry {
            id: UndoId::new(),
            seq: 0,
            at: ts(1),
            label: label.into(),
            undo_ops: Vec::new(),
            redo_ops: Vec::new(),
            undone: false,
        }
    }

    fn block() -> Block {
        Block::new(
            date(2026, 12, 1),
            540,
            660,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap()
    }

    fn held(task_id: TaskId) -> HeldItem {
        HeldItem {
            id: HeldId::new(),
            task_id,
            arrived_at: ts(2),
            expires_at: ts(3),
            proposed_action: ProposedAction::Swap,
            created_at: ts(2),
        }
    }

    fn full_task(task_id: TaskId, section: &Section, block: &Block) -> Task {
        Task {
            id: task_id,
            title: "restore me 日本語".into(),
            notes: Some("line one\nline two".into()),
            state: State::Active,
            priority: Priority::P2,
            kind: Kind::Deep,
            project_id: Some(section.project_id),
            section_id: Some(section.id),
            block_id: Some(block.id),
            planned_order: Some(3),
            due_on: Some(date(2026, 12, 2)),
            deadline_on: Some(date(2026, 12, 3)),
            estimate_min: Some(45),
            snooze_until: Some(ts(500)),
            started_at: Some(ts(10)),
            activated_at: Some(ts(10)),
            completed_at: None,
            dropped_at: None,
            created_at: ts(1),
            updated_at: ts(20),
        }
    }

    #[test]
    fn journal_round_trips_every_op_variant() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let task = Task::new("journal", ts(1)).unwrap();
        let item = held(TaskId::new());
        let ops = vec![
            UndoOp::RestoreTask(task.clone()),
            UndoOp::DeleteTask(TaskId::new()),
            UndoOp::RestoreBlock(block()),
            UndoOp::DeleteBlock(BlockId::new()),
            UndoOp::RestoreHeld(item),
            UndoOp::DeleteHeld(HeldId::new()),
            UndoOp::RestoreSetting {
                key: "wip_cap".into(),
                value: Some("5".into()),
            },
            UndoOp::RestoreSetting {
                key: "wip_cap".into(),
                value: None,
            },
        ];
        let mut pushed = entry("all ops");
        pushed.undo_ops = ops;
        pushed.redo_ops = vec![UndoOp::DeleteTask(task.id)];

        store.push_undo(&pushed).unwrap();

        let mut expected = pushed;
        expected.seq = 1;
        assert_eq!(store.undo_entries(10).unwrap(), vec![expected]);
    }

    #[test]
    fn push_assigns_increasing_sequence_numbers_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        store.push_undo(&entry("first")).unwrap();
        store.push_undo(&entry("second")).unwrap();

        let entries = store.undo_entries(10).unwrap();
        assert_eq!(
            entries.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(),
            vec!["second", "first"]
        );
        assert_eq!(
            entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
            vec![2, 1]
        );
    }

    #[test]
    fn restore_task_recreates_every_field_exactly() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let project = Project::new("Work", ts(1)).unwrap();
        store.insert_project(&project).unwrap();
        let section = Section::new(project.id, "Now", 0).unwrap();
        store.insert_section(&section).unwrap();
        let b = block();
        store.insert_block(&b).unwrap();
        let task = full_task(TaskId::new(), &section, &b);
        store.insert(&task).unwrap();

        store.apply_ops(&[UndoOp::DeleteTask(task.id)]).unwrap();
        assert_eq!(store.get(&task.id).unwrap(), None);

        store
            .apply_ops(&[UndoOp::RestoreTask(task.clone())])
            .unwrap();
        assert_eq!(store.get(&task.id).unwrap(), Some(task.clone()));

        // Restoring over an existing row rewrites it back byte-for-byte.
        let mut changed = task.clone();
        changed.title = "changed".into();
        changed.state = State::Inbox;
        changed.notes = None;
        changed.updated_at = ts(99);
        store.update(&changed).unwrap();
        store
            .apply_ops(&[UndoOp::RestoreTask(task.clone())])
            .unwrap();
        assert_eq!(store.get(&task.id).unwrap(), Some(task));
    }

    #[test]
    fn restore_block_upserts_and_delete_block_removes_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let mut b = block();
        b.note = Some("focus".into());
        store.insert_block(&b).unwrap();

        store.apply_ops(&[UndoOp::DeleteBlock(b.id)]).unwrap();
        assert_eq!(store.all_blocks().unwrap(), Vec::new());
        store.apply_ops(&[UndoOp::RestoreBlock(b.clone())]).unwrap();
        assert_eq!(store.all_blocks().unwrap(), vec![b.clone()]);

        let mut changed = b.clone();
        changed.set_times(600, 700).unwrap();
        changed.note = None;
        store.update_block(&changed).unwrap();
        store.apply_ops(&[UndoOp::RestoreBlock(b.clone())]).unwrap();
        assert_eq!(store.all_blocks().unwrap(), vec![b]);
    }

    #[test]
    fn restore_held_upserts_and_delete_held_removes_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let item = held(TaskId::new());
        store.insert_held(&item).unwrap();

        store.apply_ops(&[UndoOp::DeleteHeld(item.id)]).unwrap();
        assert_eq!(store.held_items().unwrap(), Vec::new());
        store
            .apply_ops(&[UndoOp::RestoreHeld(item.clone())])
            .unwrap();
        assert_eq!(store.held_items().unwrap(), vec![item.clone()]);

        let mut changed = item;
        changed.proposed_action = ProposedAction::Defer;
        changed.expires_at = ts(9);
        store
            .apply_ops(&[UndoOp::RestoreHeld(changed.clone())])
            .unwrap();
        assert_eq!(store.held_items().unwrap(), vec![changed]);
    }

    #[test]
    fn restore_setting_sets_and_clears_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        store.set_setting("wip_cap", "5").unwrap();

        store
            .apply_ops(&[UndoOp::RestoreSetting {
                key: "wip_cap".into(),
                value: Some("8".into()),
            }])
            .unwrap();
        assert_eq!(store.get_setting("wip_cap").unwrap().as_deref(), Some("8"));

        store
            .apply_ops(&[UndoOp::RestoreSetting {
                key: "wip_cap".into(),
                value: None,
            }])
            .unwrap();
        assert_eq!(store.get_setting("wip_cap").unwrap(), None);

        // Clearing a key that is already absent is a no-op.
        store
            .apply_ops(&[UndoOp::RestoreSetting {
                key: "absent".into(),
                value: None,
            }])
            .unwrap();
    }

    #[test]
    fn push_keeps_only_the_newest_fifty_entries() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        for index in 0..55 {
            store.push_undo(&entry(&index.to_string())).unwrap();
        }

        let entries = store.undo_entries(100).unwrap();
        assert_eq!(entries.len(), UNDO_LIMIT);
        assert_eq!(entries.first().unwrap().label, "54");
        assert_eq!(entries.first().unwrap().seq, 55);
        assert_eq!(entries.last().unwrap().label, "5");
        assert_eq!(entries.last().unwrap().seq, 6);
        assert_eq!(
            entries
                .first()
                .unwrap()
                .seq
                .checked_sub(entries.last().unwrap().seq),
            Some(49)
        );
    }

    #[test]
    fn push_clears_entries_on_the_redo_side() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let first = entry("first");
        let second = entry("second");
        store.push_undo(&first).unwrap();
        store.push_undo(&second).unwrap();
        store.mark_undone(second.id, true).unwrap();

        store.push_undo(&entry("third")).unwrap();

        let entries = store.undo_entries(10).unwrap();
        assert_eq!(
            entries.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(),
            vec!["third", "first"]
        );
    }

    #[test]
    fn mark_undone_toggles_the_stored_flag() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let pushed = entry("toggle");
        store.push_undo(&pushed).unwrap();

        store.mark_undone(pushed.id, true).unwrap();
        assert!(store.undo_entries(10).unwrap()[0].undone);
        store.mark_undone(pushed.id, false).unwrap();
        assert!(!store.undo_entries(10).unwrap()[0].undone);

        assert!(matches!(
            store.mark_undone(UndoId::new(), true),
            Err(StoreError::NotFound { .. })
        ));
    }

    #[test]
    fn applying_unknown_rows_is_a_noop() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        store
            .apply_ops(&[
                UndoOp::DeleteTask(TaskId::new()),
                UndoOp::DeleteBlock(BlockId::new()),
                UndoOp::DeleteHeld(HeldId::new()),
                UndoOp::RestoreSetting {
                    key: "absent".into(),
                    value: None,
                },
            ])
            .unwrap();
        assert_eq!(store.all().unwrap(), Vec::new());
    }

    #[test]
    fn a_failing_op_rolls_back_the_whole_batch() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let task = Task::new("kept", ts(1)).unwrap();
        store.insert(&task).unwrap();
        store.set_setting("wip_cap", "5").unwrap();

        let mut invalid = task.clone();
        invalid.planned_order = Some(1);
        invalid.block_id = None;
        let result = store.apply_ops(&[
            UndoOp::RestoreSetting {
                key: "wip_cap".into(),
                value: Some("9".into()),
            },
            UndoOp::DeleteTask(task.id),
            UndoOp::RestoreTask(invalid),
        ]);

        assert!(matches!(result, Err(StoreError::BlockOrderRequiresBlock)));
        assert_eq!(store.get(&task.id).unwrap(), Some(task));
        assert_eq!(store.get_setting("wip_cap").unwrap().as_deref(), Some("5"));
    }

    #[test]
    fn undo_entries_honors_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        for label in ["a", "b", "c"] {
            store.push_undo(&entry(label)).unwrap();
        }
        assert_eq!(store.undo_entries(2).unwrap().len(), 2);
        assert_eq!(store.undo_entries(0).unwrap(), Vec::new());
    }
}

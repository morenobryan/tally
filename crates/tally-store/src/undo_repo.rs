//! The undo journal: typed operation batches and their durable log.
//!
//! Each journal row stores the inverse and forward operations for one command
//! as JSON. `push_undo` assigns the next sequence, clears the redo side (a new
//! command invalidates it), and prunes everything beyond the newest
//! [`UNDO_LIMIT`] entries in one transaction. `apply_ops` runs a whole batch in
//! one transaction, so a failed undo leaves every row exactly as it was.

use std::collections::BTreeSet;

use rusqlite::{Connection, Row, params};

pub use tally_core::UNDO_LIMIT;
use tally_core::{Event, UndoEntry, UndoId, UndoOp};

use crate::error::StoreError;
use crate::{day_repo, event_repo, folder_repo, held_repo, settings_repo, task_repo};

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
/// The store owns `seq`; the value on `entry` is ignored and the returned copy
/// carries the assigned sequence. Any entry still on the redo side is deleted
/// first, because a new command invalidates redo.
///
/// # Errors
///
/// Returns [`StoreError::Corrupt`] when an operation cannot be serialized, and
/// [`StoreError::Sqlite`] when any statement fails; nothing is kept.
pub fn push_undo(conn: &Connection, entry: &UndoEntry) -> Result<UndoEntry, StoreError> {
    let tx = conn.unchecked_transaction()?;
    let stored = insert_entry(&tx, entry)?;
    tx.commit()?;
    Ok(stored)
}

/// Deletes every entry on the redo side in one transaction.
///
/// This is the best-effort cleanup used when a command commits but its journal
/// append fails: the command still invalidates redo, and memory has already
/// dropped those entries.
///
/// # Errors
///
/// Returns [`StoreError::Sqlite`] when the delete or commit fails.
pub fn clear_redo(conn: &Connection) -> Result<(), StoreError> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM undo_log WHERE undone <> 0", [])?;
    tx.commit()?;
    Ok(())
}

/// Pushes `entry` and appends `event` as one transaction.
///
/// The caller supplies the `Undone`/`Redone` audit event; the journal row and
/// the event land together, so the log cannot disagree with the journal.
///
/// # Errors
///
/// Returns [`StoreError::Corrupt`] when an operation cannot be serialized, and
/// [`StoreError::Sqlite`] when the journal or event write fails, including a
/// duplicate event id; nothing is kept.
pub fn commit_undo(
    conn: &mut Connection,
    entry: &UndoEntry,
    event: &Event,
) -> Result<UndoEntry, StoreError> {
    let tx = conn.transaction()?;
    let stored = insert_entry(&tx, entry)?;
    event_repo::append(&tx, event)?;
    tx.commit()?;
    Ok(stored)
}

/// Writes `entry` into the journal on a connection inside a transaction.
///
/// Assigns `seq`, clears the redo side, inserts, and prunes.
fn insert_entry(conn: &Connection, entry: &UndoEntry) -> Result<UndoEntry, StoreError> {
    let undo_json = encode_ops(&entry.undo_ops, "undo_json")?;
    let redo_json = encode_ops(&entry.redo_ops, "redo_json")?;
    conn.execute("DELETE FROM undo_log WHERE undone <> 0", [])?;
    let seq: i64 = conn.query_row(
        "SELECT COALESCE(MAX(seq), 0) + 1 FROM undo_log",
        [],
        |row| row.get(0),
    )?;
    conn.execute(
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
    prune(conn)?;
    let mut stored = entry.clone();
    stored.seq = seq;
    Ok(stored)
}

/// Returns up to `limit` decodable journal entries, newest first.
///
/// A row that cannot be decoded is deleted in the same read transaction and
/// reported on stderr, so it cannot take a prune slot or break LIFO; the rest
/// of the journal stays readable. The limit applies to the entries returned.
///
/// # Errors
///
/// Returns [`StoreError::Sqlite`] when the query, cleanup, or commit fails.
pub fn undo_entries(conn: &Connection, limit: usize) -> Result<Vec<UndoEntry>, StoreError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let tx = conn.unchecked_transaction()?;
    let raw_rows = {
        let mut stmt = tx.prepare(
            "SELECT id, seq, at, label, undo_json, redo_json, undone FROM undo_log \
             ORDER BY seq DESC",
        )?;
        let rows = stmt.query_map([], RawEntry::from_row)?;
        let mut batch = Vec::new();
        for row in rows {
            batch.push(row?);
        }
        batch
    };
    let mut entries = Vec::new();
    for raw in raw_rows {
        let id = raw.id.clone();
        let seq = raw.seq;
        match decode_entry(raw) {
            Ok(entry) => entries.push(entry),
            Err(error) => {
                eprintln!("tally-store: deleting undecodable undo entry {id} (seq {seq}): {error}");
                tx.execute("DELETE FROM undo_log WHERE id = ?1", [&id])?;
            }
        }
    }
    tx.commit()?;
    entries.truncate(limit);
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

/// Applies every operation in `ops`, in one transaction.
///
/// Operations are grouped and applied in this order regardless of where they
/// appear in `ops`: block restores, task restores, block deletes, task
/// deletes, held restores, held deletes, then setting restores. Within a group
/// the caller's relative order is preserved.
///
/// The order is chosen so that both directions of a plan change work in one
/// batch. Restoring a block before the task that names it satisfies the task's
/// block reference. Restoring a task before deleting its block unhooks the
/// task first, so [`crate::day_repo::delete_block_in`] no longer sees it as
/// populated. A defer undo relies on the second ordering: it restores the
/// unplanned task and deletes the blocks materialised for it.
///
/// Block restores skip the per-row overlap check: a batch can move several
/// blocks at once and its intermediate states may overlap. Once every
/// operation has run, the final layout of each touched date is validated for
/// valid times and non-overlap, so an overlapping result still rolls back.
///
/// # Errors
///
/// Returns any error an individual operation reports, including
/// [`StoreError::BlockOverlap`] or [`StoreError::InvalidBlockTime`] from the
/// final layout check; the transaction is dropped without committing, so no
/// operation in the batch is kept.
pub fn apply_ops(conn: &Connection, ops: &[UndoOp]) -> Result<(), StoreError> {
    let tx = conn.unchecked_transaction()?;
    apply_ops_in(&tx, ops)?;
    tx.commit()?;
    Ok(())
}

/// Applies `ops` and sets `id`'s `undone` flag in one transaction.
///
/// This is the undo/redo path: the row changes and the journal move land
/// together or not at all. A missing journal entry rolls the batch back.
///
/// # Errors
///
/// Returns [`StoreError::NotFound`] when the entry does not exist, any error an
/// operation reports, or [`StoreError::Sqlite`] when the write fails; nothing
/// is kept.
pub fn apply_ops_and_mark(
    conn: &mut Connection,
    id: UndoId,
    undone: bool,
    ops: &[UndoOp],
) -> Result<(), StoreError> {
    let tx = conn.transaction()?;
    apply_ops_in(&tx, ops)?;
    let changed = tx.execute(
        "UPDATE undo_log SET undone = ?1 WHERE id = ?2",
        params![i64::from(undone), id.to_string()],
    )?;
    if changed == 0 {
        return Err(StoreError::NotFound { id: id.to_string() });
    }
    tx.commit()?;
    Ok(())
}

/// Applies `ops`, sets `id`'s `undone` flag, and appends `event` in one
/// transaction.
///
/// This is the controller's undo/redo path: the row changes, the journal move,
/// and the audit event land together or not at all. A missing journal entry or
/// a failing event write rolls the whole batch back.
///
/// # Errors
///
/// Returns [`StoreError::NotFound`] when the entry does not exist, any error an
/// operation reports, or [`StoreError::Sqlite`] when the flag or event write
/// fails; nothing is kept.
pub fn apply_ops_mark_and_event(
    conn: &mut Connection,
    id: UndoId,
    undone: bool,
    ops: &[UndoOp],
    event: &Event,
) -> Result<(), StoreError> {
    let tx = conn.transaction()?;
    apply_ops_in(&tx, ops)?;
    let changed = tx.execute(
        "UPDATE undo_log SET undone = ?1 WHERE id = ?2",
        params![i64::from(undone), id.to_string()],
    )?;
    if changed == 0 {
        return Err(StoreError::NotFound { id: id.to_string() });
    }
    event_repo::append(&tx, event)?;
    tx.commit()?;
    Ok(())
}

/// One predicate selecting a phase of [`apply_ops_in`].
type Phase = fn(&UndoOp) -> bool;

/// Phases in application order after the person, section and block restores
/// that `apply_ops_in` runs first: task restores, block deletes, task deletes,
/// person and section deletes (nothing names them any more), held restores,
/// held deletes, then setting restores.
const PHASES: [Phase; 15] = [
    |op| matches!(op, UndoOp::RestoreProject(_)),
    |op| matches!(op, UndoOp::RestoreFolder(_)),
    |op| matches!(op, UndoOp::RestoreTask(_)),
    |op| matches!(op, UndoOp::SetProjectFolder { .. }),
    |op| matches!(op, UndoOp::SetProjectPositions(_)),
    |op| matches!(op, UndoOp::RestoreTemplate { .. }),
    |op| matches!(op, UndoOp::SetIcon { .. }),
    |op| matches!(op, UndoOp::DeleteBlock(_)),
    |op| matches!(op, UndoOp::DeleteTask(_)),
    |op| matches!(op, UndoOp::DeletePerson(_)),
    |op| matches!(op, UndoOp::DeleteSection(_)),
    |op| matches!(op, UndoOp::DeleteFolder(_)),
    |op| matches!(op, UndoOp::RestoreHeld(_)),
    |op| matches!(op, UndoOp::DeleteHeld(_)),
    |op| matches!(op, UndoOp::RestoreSetting { .. }),
];

/// Applies `ops` in phase order on a connection inside a transaction.
///
/// Block restores are written first without overlap checks and their dates are
/// collected; after every other phase the final layout of each such date is
/// validated, so the batch cannot commit an overlap the individual writes did
/// not see.
fn apply_ops_in(conn: &Connection, ops: &[UndoOp]) -> Result<(), StoreError> {
    let mut dates = BTreeSet::new();
    // A task or block may name a restored person or section, so those rows go
    // in before anything that could refer to them.
    for op in ops {
        match op {
            UndoOp::RestorePerson(person) => crate::person_repo::upsert_person(conn, person)?,
            UndoOp::RestoreSection { section, icon } => {
                crate::project_repo::upsert_section(conn, section, icon.as_deref())?;
            }
            _ => {}
        }
    }
    for op in ops {
        if let UndoOp::RestoreBlock(block) = op {
            day_repo::restore_block_unchecked(conn, block)?;
            dates.insert(block.date);
        }
    }
    for in_phase in PHASES {
        for op in ops.iter().filter(|op| in_phase(op)) {
            apply_op(conn, op)?;
        }
    }
    for date in dates {
        day_repo::validate_day_layout(conn, date)?;
    }
    Ok(())
}

/// Applies one operation on a connection inside an `apply_ops` transaction.
fn apply_op(conn: &Connection, op: &UndoOp) -> Result<(), StoreError> {
    match op {
        UndoOp::RestoreTask(task) => {
            // A journal entry written before v5 may still hold a waiting
            // snapshot without delegation fields. Normalize it exactly as the
            // migration does before the invariant check runs.
            let mut task = task.as_ref().clone();
            task.normalize_legacy_waiting();
            task_repo::upsert_task(conn, &task)
        }
        UndoOp::DeleteTask(id) => {
            conn.execute(
                "DELETE FROM held_items WHERE task_id = ?1",
                [id.to_string()],
            )?;
            conn.execute("DELETE FROM tasks WHERE id = ?1", [id.to_string()])?;
            Ok(())
        }
        // Block, person and section restores are handled by `apply_ops_in`
        // before the phases.
        UndoOp::RestoreBlock(_) | UndoOp::RestorePerson(_) | UndoOp::RestoreSection { .. } => {
            Ok(())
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
        UndoOp::RestoreProject(project) => crate::project_repo::upsert_project(conn, project),
        UndoOp::DeletePerson(id) => crate::person_repo::delete_person_in(conn, *id),
        UndoOp::DeleteSection(id) => crate::project_repo::delete_section_in(conn, *id),
        UndoOp::RestoreFolder(folder) => folder_repo::upsert_folder(conn, folder),
        UndoOp::DeleteFolder(id) => {
            if folder_exists(conn, *id)? {
                folder_repo::delete_folder_in(conn, *id)?;
            }
            Ok(())
        }
        UndoOp::SetProjectFolder { project, folder } => {
            folder_repo::set_project_folder(conn, *project, *folder)
        }
        UndoOp::SetProjectPositions(positions) => {
            folder_repo::set_project_positions(conn, positions)
        }
        UndoOp::RestoreTemplate { weekday, blocks } => {
            let day =
                jiff::civil::Weekday::from_monday_one_offset(i8::try_from(*weekday).unwrap_or(1))
                    .map_err(|_| StoreError::Corrupt {
                    column: "undo_log.template_weekday",
                })?;
            crate::day_repo::replace_template(conn, day, blocks)
        }
        UndoOp::SetIcon { target, icon } => folder_repo::set_icon(conn, *target, icon.as_deref()),
    }
}

fn folder_exists(conn: &Connection, id: tally_core::FolderId) -> Result<bool, StoreError> {
    let count: i64 = conn.query_row(
        "SELECT count(*) FROM folders WHERE id = ?1",
        [id.to_string()],
        |row| row.get(0),
    )?;
    Ok(count > 0)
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
        Block, BlockId, BlockKind, EventKind, Flexibility, HeldId, HeldItem, Kind, Person,
        Priority, Project, ProposedAction, Section, State, Task, TaskId,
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
            assignee_id: None,
            delegated_at: None,
            chase_on: None,
            recurrence: None,
            recur_anchor: None,
            series_id: None,
            pref_block: None,
            pref_block_offered_on: None,
            due_hold_checked_on: None,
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
            UndoOp::RestoreTask(Box::new(task.clone())),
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
            UndoOp::RestoreFolder(Box::new(tally_core::Folder::new("Work", 0, ts(1)).unwrap())),
            UndoOp::DeleteFolder(tally_core::FolderId::new()),
            UndoOp::RestoreProject(Box::new(tally_core::Project::new("Work", ts(1)).unwrap())),
            UndoOp::RestorePerson(Box::new(Person::new("Priya", None, ts(1)).unwrap())),
            UndoOp::DeletePerson(tally_core::PersonId::new()),
            UndoOp::RestoreSection {
                section: Box::new(Section::new(tally_core::ProjectId::new(), "Ops", 0).unwrap()),
                icon: Some("tabler:star".into()),
            },
            UndoOp::DeleteSection(tally_core::SectionId::new()),
            UndoOp::SetProjectFolder {
                project: tally_core::ProjectId::new(),
                folder: None,
            },
            UndoOp::SetIcon {
                target: tally_core::IconTarget::Project(tally_core::ProjectId::new()),
                icon: Some("tabler:home".into()),
            },
        ];
        let mut pushed = entry("all ops");
        pushed.undo_ops = ops;
        pushed.redo_ops = vec![UndoOp::DeleteTask(task.id)];

        let mut expected = pushed.clone();
        expected.seq = 1;
        let stored = store.push_undo(&pushed).unwrap();
        assert_eq!(stored, expected);
        assert_eq!(store.undo_entries(10).unwrap(), vec![stored]);
    }

    #[test]
    fn restore_project_round_trips_through_store() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let active = tally_core::Project::new("Work", ts(1)).unwrap();
        store.insert_project(&active).unwrap();
        let mut archived = active.clone();
        archived.archive(ts(5));
        store
            .apply_ops(&[UndoOp::RestoreProject(Box::new(archived.clone()))])
            .unwrap();
        assert_eq!(store.all_projects().unwrap(), vec![archived.clone()]);

        let mut pushed = entry("archive project");
        pushed.undo_ops = vec![UndoOp::RestoreProject(Box::new(active.clone()))];
        pushed.redo_ops = vec![UndoOp::RestoreProject(Box::new(archived))];
        let stored = store.push_undo(&pushed).unwrap();
        assert_eq!(store.undo_entries(10).unwrap(), vec![stored.clone()]);

        store.apply_ops(&stored.undo_ops).unwrap();
        assert_eq!(store.all_projects().unwrap(), vec![active]);
    }

    #[test]
    fn person_ops_round_trip_through_store() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let mut renamed = Person::new("Priya", None, ts(1)).unwrap();
        store.insert_person(&renamed).unwrap();
        renamed.rename("Priya Raman", ts(5)).unwrap();

        store
            .apply_ops(&[UndoOp::RestorePerson(Box::new(renamed.clone()))])
            .unwrap();
        assert_eq!(store.all_persons().unwrap(), vec![renamed.clone()]);

        let mut pushed = entry("delete person");
        pushed.undo_ops = vec![UndoOp::RestorePerson(Box::new(renamed.clone()))];
        pushed.redo_ops = vec![UndoOp::DeletePerson(renamed.id)];
        let stored = store.push_undo(&pushed).unwrap();
        assert_eq!(store.undo_entries(10).unwrap(), vec![stored.clone()]);

        store.apply_ops(&stored.redo_ops).unwrap();
        assert_eq!(store.all_persons().unwrap(), vec![]);
        store.apply_ops(&stored.undo_ops).unwrap();
        assert_eq!(store.all_persons().unwrap(), vec![renamed]);
    }

    #[test]
    fn section_ops_round_trip_and_delete_unsections_tasks_and_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let project = Project::new("Work", ts(1)).unwrap();
        store.insert_project(&project).unwrap();
        let section = Section::new(project.id, "Now", 0).unwrap();
        store.insert_section(&section).unwrap();
        store
            .apply_ops(&[UndoOp::SetIcon {
                target: tally_core::IconTarget::Section(section.id),
                icon: Some("tabler:star".into()),
            }])
            .unwrap();
        let mut b = block();
        b.section_id = Some(section.id);
        b.project_id = Some(project.id);
        store.insert_block(&b).unwrap();
        let task = full_task(TaskId::new(), &section, &{
            let mut plain = block();
            plain.id = BlockId::new();
            plain.date = date(2026, 12, 2);
            store.insert_block(&plain).unwrap();
            plain
        });
        let mut store = store;
        store.insert(&task).unwrap();

        store
            .apply_ops(&[UndoOp::DeleteSection(section.id)])
            .unwrap();
        assert_eq!(store.all_sections().unwrap(), vec![]);
        assert_eq!(store.get(&task.id).unwrap().unwrap().section_id, None);
        assert!(
            store
                .all_blocks()
                .unwrap()
                .iter()
                .all(|b| b.section_id.is_none())
        );
        assert!(store.section_icons().unwrap().is_empty());

        // One batch puts the section back before the rows that name it, even
        // though blocks are restored ahead of every other phase.
        store
            .apply_ops(&[
                UndoOp::RestoreBlock(b.clone()),
                UndoOp::RestoreTask(Box::new(task.clone())),
                UndoOp::RestoreSection {
                    section: Box::new(section.clone()),
                    icon: Some("tabler:star".into()),
                },
            ])
            .unwrap();
        assert_eq!(store.all_sections().unwrap(), vec![section.clone()]);
        assert_eq!(store.get(&task.id).unwrap(), Some(task));
        assert_eq!(
            store
                .section_icons()
                .unwrap()
                .get(&section.id)
                .map(String::as_str),
            Some("tabler:star")
        );
        assert!(
            store
                .all_blocks()
                .unwrap()
                .iter()
                .any(|stored| stored.id == b.id && stored.section_id == Some(section.id))
        );

        // A rename restores the row in place and keeps the icon.
        let mut renamed = section;
        renamed.rename("Later").unwrap();
        store
            .apply_ops(&[UndoOp::RestoreSection {
                section: Box::new(renamed.clone()),
                icon: Some("tabler:star".into()),
            }])
            .unwrap();
        assert_eq!(store.all_sections().unwrap(), vec![renamed]);
    }

    #[test]
    fn push_assigns_increasing_sequence_numbers_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let first = store.push_undo(&entry("first")).unwrap();
        let second = store.push_undo(&entry("second")).unwrap();
        assert_eq!((first.seq, second.seq), (1, 2));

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
    fn commit_undo_writes_the_entry_and_event_together() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let event = Event {
            id: TaskId::new().into(),
            task_id: None,
            kind: EventKind::Captured,
            at: ts(2),
            reason: None,
            before: None,
            after: None,
        };
        let stored = store.commit_undo(&entry("undo capture"), &event).unwrap();
        assert_eq!(stored.seq, 1);
        assert_eq!(store.undo_entries(10).unwrap(), vec![stored.clone()]);
        assert_eq!(store.events().unwrap(), vec![event.clone()]);

        // A duplicate event id rolls the journal insert back.
        assert!(store.commit_undo(&entry("second"), &event).is_err());
        assert_eq!(store.undo_entries(10).unwrap(), vec![stored]);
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
            .apply_ops(&[UndoOp::RestoreTask(Box::new(task.clone()))])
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
            .apply_ops(&[UndoOp::RestoreTask(Box::new(task.clone()))])
            .unwrap();
        assert_eq!(store.get(&task.id).unwrap(), Some(task));
    }

    #[test]
    fn restore_task_recreates_a_delegated_task_exactly() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let person = Person::new("Priya", None, ts(1)).unwrap();
        store.insert_person(&person).unwrap();
        let mut task = Task::new("waiting on priya", ts(1)).unwrap();
        task.delegate(person.id, date(2026, 12, 2), date(2026, 12, 1), ts(2))
            .unwrap();
        store.insert(&task).unwrap();

        // A later command completes the task; undo restores the delegated
        // snapshot, including all three new columns.
        let mut completed = task.clone();
        completed.complete(ts(3)).unwrap();
        store.update(&completed).unwrap();

        let mut entry = entry("delegate");
        entry.undo_ops = vec![UndoOp::RestoreTask(Box::new(task.clone()))];
        entry.redo_ops = vec![UndoOp::RestoreTask(Box::new(completed))];
        let stored = store.push_undo(&entry).unwrap();
        assert_eq!(
            store.undo_entries(10).unwrap(),
            vec![stored.clone()],
            "the journal must encode the delegation fields exactly"
        );

        store.apply_ops(&stored.undo_ops).unwrap();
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
    fn capture_undo_removes_a_held_row_and_redo_restores_both() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let task = Task::new("captured while held", ts(1)).unwrap();
        store.insert(&task).unwrap();
        let item = held(task.id);
        store.insert_held(&item).unwrap();

        store.apply_ops(&[UndoOp::DeleteTask(task.id)]).unwrap();

        assert_eq!(store.get(&task.id).unwrap(), None);
        assert_eq!(
            store.held_items().unwrap(),
            Vec::new(),
            "capture undo stranded a held row"
        );

        // The redo side is RestoreHeld plus RestoreTask.
        store
            .apply_ops(&[
                UndoOp::RestoreTask(Box::new(task.clone())),
                UndoOp::RestoreHeld(item.clone()),
            ])
            .unwrap();
        assert_eq!(store.get(&task.id).unwrap(), Some(task));
        assert_eq!(store.held_items().unwrap(), vec![item]);
    }

    #[test]
    fn blocks_are_restored_before_tasks_even_when_listed_after_them() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let b = block();
        let mut task = Task::new("planned", ts(1)).unwrap();
        task.block_id = Some(b.id);
        task.planned_order = Some(0);
        task.updated_at = ts(2);

        // Neither row exists yet, so only blocks-first ordering satisfies the
        // task's block reference.
        store
            .apply_ops(&[
                UndoOp::RestoreTask(Box::new(task.clone())),
                UndoOp::RestoreBlock(b.clone()),
            ])
            .unwrap();

        assert_eq!(store.all_blocks().unwrap(), vec![b]);
        assert_eq!(store.get(&task.id).unwrap(), Some(task));
    }

    #[test]
    fn unplanning_a_task_and_deleting_its_block_succeeds_in_one_batch() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let b = block();
        let mut planned = Task::new("planned", ts(1)).unwrap();
        planned.block_id = Some(b.id);
        planned.planned_order = Some(0);
        planned.updated_at = ts(2);
        store.insert_block(&b).unwrap();
        store.insert(&planned).unwrap();

        let mut unplanned = planned.clone();
        unplanned.block_id = None;
        unplanned.planned_order = None;
        unplanned.updated_at = ts(3);

        // The block is listed first, but the task restore must run before the
        // delete so the block is no longer populated when it is removed.
        store
            .apply_ops(&[
                UndoOp::DeleteBlock(b.id),
                UndoOp::RestoreTask(Box::new(unplanned.clone())),
            ])
            .unwrap();

        assert_eq!(store.all_blocks().unwrap(), Vec::new());
        assert_eq!(store.get(&planned.id).unwrap(), Some(unplanned));
    }

    #[test]
    fn restoring_a_block_and_its_planned_task_succeeds_in_one_batch() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let b = block();
        let mut planned = Task::new("planned", ts(1)).unwrap();
        planned.block_id = Some(b.id);
        planned.planned_order = Some(0);
        planned.updated_at = ts(2);

        store
            .apply_ops(&[
                UndoOp::RestoreTask(Box::new(planned.clone())),
                UndoOp::RestoreBlock(b.clone()),
            ])
            .unwrap();

        assert_eq!(store.all_blocks().unwrap(), vec![b]);
        assert_eq!(store.get(&planned.id).unwrap(), Some(planned));
    }

    #[test]
    fn a_block_restore_batch_may_overlap_only_transiently() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let day = date(2026, 12, 1);
        // The re-flowed layout: the first block sits where the second used to
        // be. Restoring in id order moves the first back onto the second's
        // current interval before the second has moved away.
        let first =
            Block::new(day, 420, 480, BlockKind::Deep, Flexibility::Flexible, ts(1)).unwrap();
        let second = Block::new(
            day,
            540,
            600,
            BlockKind::Admin,
            Flexibility::Flexible,
            ts(2),
        )
        .unwrap();
        store.insert_block(&first).unwrap();
        store.insert_block(&second).unwrap();

        let mut first_target = first;
        first_target.start_min = 540;
        first_target.end_min = 600;
        let mut second_target = second;
        second_target.start_min = 600;
        second_target.end_min = 660;

        store
            .apply_ops(&[
                UndoOp::RestoreBlock(first_target.clone()),
                UndoOp::RestoreBlock(second_target.clone()),
            ])
            .unwrap();

        assert_eq!(
            store.blocks_for_date(day).unwrap(),
            vec![first_target, second_target]
        );
    }

    #[test]
    fn an_overlapping_final_block_layout_rolls_the_batch_back() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let day = date(2026, 12, 1);
        let first =
            Block::new(day, 420, 480, BlockKind::Deep, Flexibility::Flexible, ts(1)).unwrap();
        let second = Block::new(
            day,
            540,
            600,
            BlockKind::Admin,
            Flexibility::Flexible,
            ts(2),
        )
        .unwrap();
        store.insert_block(&first).unwrap();
        store.insert_block(&second).unwrap();

        let mut first_target = first.clone();
        first_target.start_min = 540;
        first_target.end_min = 600;
        let mut second_target = second.clone();
        second_target.start_min = 570;
        second_target.end_min = 630;

        let result = store.apply_ops(&[
            UndoOp::RestoreBlock(first_target),
            UndoOp::RestoreBlock(second_target),
        ]);

        assert!(matches!(result, Err(StoreError::BlockOverlap)));
        assert_eq!(store.blocks_for_date(day).unwrap(), vec![first, second]);
    }

    #[test]
    fn an_invalid_restored_block_time_rolls_the_batch_back() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let day = date(2026, 12, 1);
        let stored = block();
        store.insert_block(&stored).unwrap();
        let mut invalid = stored.clone();
        invalid.end_min = 1441;

        let result = store.apply_ops(&[UndoOp::RestoreBlock(invalid)]);

        assert!(matches!(result, Err(StoreError::InvalidBlockTime)));
        assert_eq!(store.blocks_for_date(day).unwrap(), vec![stored]);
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
    fn clear_redo_removes_only_undone_rows() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let first = store.push_undo(&entry("first")).unwrap();
        let second = store.push_undo(&entry("second")).unwrap();
        let third = store.push_undo(&entry("third")).unwrap();
        store.mark_undone(second.id, true).unwrap();
        store.mark_undone(third.id, true).unwrap();

        store.clear_redo().unwrap();

        let entries = store.undo_entries(10).unwrap();
        assert_eq!(entries, vec![first]);
        assert!(entries.iter().all(|entry| !entry.undone));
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
            UndoOp::RestoreTask(Box::new(invalid)),
        ]);

        assert!(matches!(result, Err(StoreError::BlockOrderRequiresBlock)));
        assert_eq!(store.get(&task.id).unwrap(), Some(task));
        assert_eq!(store.get_setting("wip_cap").unwrap().as_deref(), Some("5"));
    }

    #[test]
    fn apply_ops_and_mark_commits_rows_and_flag_together() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let task = Task::new("undone", ts(1)).unwrap();
        store.insert(&task).unwrap();
        let pushed = store.push_undo(&entry("capture")).unwrap();

        store
            .apply_ops_and_mark(pushed.id, true, &[UndoOp::DeleteTask(task.id)])
            .unwrap();

        assert_eq!(store.get(&task.id).unwrap(), None);
        assert!(store.undo_entries(10).unwrap()[0].undone);
    }

    #[test]
    fn apply_ops_and_mark_rolls_back_rows_and_flag_on_failure() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let task = Task::new("kept", ts(1)).unwrap();
        store.insert(&task).unwrap();
        let pushed = store.push_undo(&entry("capture")).unwrap();
        let mut invalid = task.clone();
        invalid.planned_order = Some(1);
        invalid.block_id = None;

        let result = store.apply_ops_and_mark(
            pushed.id,
            true,
            &[
                UndoOp::DeleteTask(task.id),
                UndoOp::RestoreTask(Box::new(invalid)),
            ],
        );

        assert!(matches!(result, Err(StoreError::BlockOrderRequiresBlock)));
        assert_eq!(store.get(&task.id).unwrap(), Some(task));
        assert!(!store.undo_entries(10).unwrap()[0].undone);
    }

    #[test]
    fn apply_ops_and_mark_rolls_back_when_the_journal_entry_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let task = Task::new("kept", ts(1)).unwrap();
        store.insert(&task).unwrap();

        let result = store.apply_ops_and_mark(UndoId::new(), true, &[UndoOp::DeleteTask(task.id)]);

        assert!(matches!(result, Err(StoreError::NotFound { .. })));
        assert_eq!(store.get(&task.id).unwrap(), Some(task));
    }

    #[test]
    fn apply_ops_mark_and_event_commits_rows_flag_and_event_together() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let task = Task::new("undone", ts(1)).unwrap();
        store.insert(&task).unwrap();
        let pushed = store.push_undo(&entry("complete task")).unwrap();
        let event = Event {
            id: TaskId::new().into(),
            task_id: None,
            kind: EventKind::Undone,
            at: ts(2),
            reason: None,
            before: None,
            after: None,
        };

        store
            .apply_ops_mark_and_event(pushed.id, true, &[UndoOp::DeleteTask(task.id)], &event)
            .unwrap();

        assert_eq!(store.get(&task.id).unwrap(), None);
        assert!(store.undo_entries(10).unwrap()[0].undone);
        assert_eq!(store.events().unwrap(), vec![event]);
    }

    #[test]
    fn apply_ops_mark_and_event_rolls_back_when_the_event_is_duplicate() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let task = Task::new("kept", ts(1)).unwrap();
        store.insert(&task).unwrap();
        let pushed = store.push_undo(&entry("complete task")).unwrap();
        let event = Event {
            id: TaskId::new().into(),
            task_id: None,
            kind: EventKind::Undone,
            at: ts(2),
            reason: None,
            before: None,
            after: None,
        };
        store.append(&event).unwrap();

        let result =
            store.apply_ops_mark_and_event(pushed.id, true, &[UndoOp::DeleteTask(task.id)], &event);

        assert!(result.is_err());
        assert_eq!(store.get(&task.id).unwrap(), Some(task));
        assert!(!store.undo_entries(10).unwrap()[0].undone);
    }

    #[test]
    fn undo_entries_deletes_an_undecodable_row() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        let store = TaskStore::open(&path, &[5u8; 32]).unwrap();
        let valid = store.push_undo(&entry("valid")).unwrap();
        drop(store);

        let conn = crate::db::open(&path, &[5u8; 32]).unwrap();
        conn.execute(
            "INSERT INTO undo_log (id, seq, at, label, undo_json, redo_json, undone) \
             VALUES (?1, ?2, ?3, 'corrupt', 'not json', '[]', 0)",
            rusqlite::params![UndoId::new().to_string(), valid.seq + 1, ts(2).to_string()],
        )
        .unwrap();
        drop(conn);

        let store = TaskStore::open(&path, &[5u8; 32]).unwrap();
        assert_eq!(store.undo_entries(10).unwrap(), vec![valid.clone()]);
        // The corrupt newest row must not consume the caller's limit.
        assert_eq!(store.undo_entries(1).unwrap(), vec![valid]);
        drop(store);

        let conn = crate::db::open(&path, &[5u8; 32]).unwrap();
        let remaining: i64 = conn
            .query_row("SELECT count(*) FROM undo_log", [], |row| row.get(0))
            .unwrap();
        assert_eq!(remaining, 1);
        let label: String = conn
            .query_row("SELECT label FROM undo_log", [], |row| row.get(0))
            .unwrap();
        assert_eq!(label, "valid");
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

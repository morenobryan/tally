//! Task rows and the [`TaskSink`] implementation backed by `SQLCipher`.
//!
//! Column encodings are pinned by the schema migration: dates are
//! `YYYY-MM-DD`, timestamps are RFC 3339, `state` is lowercase, `priority` is
//! `1..=4`, and `kind` is `0..=2`. A value that does not decode is reported as
//! [`StoreError::Corrupt`] rather than defaulted, so a damaged row is never
//! silently rewritten.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use jiff::civil::Weekday;
use rusqlite::{Connection, OptionalExtension, Row, params};

use tally_core::{
    Block, BlockId, BlockKind, Event, HeldId, HeldItem, Kind, LocalDate, Person, PreferredBlock,
    Priority, Project, ProjectId, Recurrence, Section, SectionId, SinkError, State, Task, TaskId,
    TaskSink, TemplateBlock, Timestamp, UndoEntry, UndoId, UndoOp,
};

use crate::error::StoreError;
use crate::event_repo;
use crate::person_repo;
use crate::project_repo;
use crate::settings_repo;
use crate::vault::VaultLock;
use crate::{day_repo, folder_repo, held_repo, undo_repo};

/// All task columns, in the order [`RawTask::from_row`] expects them.
const TASK_COLUMNS: &str = "id, title, notes, state, priority, kind, due_on, deadline_on, \
     estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at, \
     project_id, section_id, activated_at, block_id, planned_order, assignee_id, delegated_at, \
     chase_on, recur_rule, recur_anchor, series_id, pref_block_start_min, pref_block_kind, \
     pref_block_offered_on, due_hold_checked_on";

#[cfg(test)]
struct InjectedAfterTaskRow;

/// Reads and writes tasks in the encrypted database.
#[derive(Debug)]
pub struct TaskStore {
    // Fields drop in order: close SQLite (including any final checkpoint)
    // before another process can acquire the lock.
    conn: Connection,
    /// The database file writable stores may copy for a backup. A read-only
    /// store has no path and therefore refuses to back itself up.
    db_path: Option<PathBuf>,
    /// The vault lock, held only by read-write stores. A read-only reader takes
    /// no lock and coexists with the running app.
    _vault: Option<VaultLock>,
    /// Test-only: panic after the task row and before its event (R9).
    #[cfg(test)]
    fault_after_row: bool,
    /// Test-only: fail after writing the temp backup and before its rename.
    #[cfg(test)]
    fail_after_temp: bool,
}

impl TaskStore {
    /// Opens the database at `path` and returns a repository over it.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`crate::open`]: a wrong key, an unwritable
    /// location, a schema from the future, or a database that is not encrypted,
    /// as well as failure to acquire the vault lock.
    pub fn open(path: &Path, key: &[u8; 32]) -> Result<Self, StoreError> {
        VaultLock::acquire(path)?.open(key)
    }

    /// Opens the database at `path` for reading only, without the vault lock.
    ///
    /// The connection refuses writes (`query_only`), runs no migrations, and
    /// takes no lock, so it can run beside the app. The schema version is still
    /// checked, and a database from a newer Tally is refused.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`crate::open_readonly`]: a wrong key, a
    /// missing or unreadable file, a schema from the future, or a database that
    /// is not encrypted.
    pub fn open_readonly(path: &Path, key: &[u8; 32]) -> Result<Self, StoreError> {
        let conn = crate::db::open_readonly(path, key)?;
        Ok(Self {
            conn,
            db_path: None,
            _vault: None,
            #[cfg(test)]
            fault_after_row: false,
            #[cfg(test)]
            fail_after_temp: false,
        })
    }

    pub(crate) fn open_locked(vault: VaultLock, key: &[u8; 32]) -> Result<Self, StoreError> {
        vault.database_exists()?;
        let db_path = vault.path().to_owned();
        let conn = crate::db::open(&db_path, key)?;
        Ok(Self {
            conn,
            db_path: Some(db_path),
            _vault: Some(vault),
            #[cfg(test)]
            fault_after_row: false,
            #[cfg(test)]
            fail_after_temp: false,
        })
    }

    /// Closes SQLite explicitly, returning the ownership guard separately.
    /// This lets the app keep excluding other processes during final teardown,
    /// including if closing the connection reports an error. The guard is
    /// `None` for a read-only store, which never held the lock.
    pub fn close(self) -> (Option<VaultLock>, Result<(), StoreError>) {
        let Self {
            conn,
            _vault: vault,
            ..
        } = self;
        let closed = conn
            .close()
            .map_err(|(_conn, error)| StoreError::from(error));
        (vault, closed)
    }

    /// Test-only switch that injects a panic between the task row and its
    /// event, the exact window the transactional commit must cover (R24).
    ///
    /// The next [`TaskSink::commit_insert`] panics after writing the row. The
    /// test catches the panic, drops the store, and reopens the file to prove
    /// the transaction rolled back. Compiled only for unit tests, so it never
    /// ships (R9).
    #[cfg(test)]
    pub(crate) const fn begin_fault_injection(&mut self) {
        self.fault_after_row = true;
    }

    /// Test-only switch that fails a backup after its temp copy is complete.
    ///
    /// The failure flows through the same cleanup a failed rename uses, proving
    /// no temp or final-name file survives.
    #[cfg(test)]
    pub(crate) const fn fail_backup_after_temp(&mut self) {
        self.fail_after_temp = true;
    }

    /// Returns the task with `id`, or `None` when no row matches.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded,
    /// or when the task's section does not belong to its project.
    pub fn get(&self, id: &TaskId) -> Result<Option<Task>, StoreError> {
        let sql = format!("SELECT {TASK_COLUMNS} FROM tasks WHERE id = ?1");
        let raw = self
            .conn
            .query_row(&sql, [id.to_string()], RawTask::from_row)
            .optional()?;
        let Some(task) = raw.map(decode_task).transpose()? else {
            return Ok(None);
        };
        validate_task_sections(&self.conn, std::slice::from_ref(&task))?;
        Ok(Some(task))
    }

    /// Returns every task ordered chronologically by creation instant, then id.
    ///
    /// The sort happens after decoding because RFC 3339 text is not
    /// fixed-width: a timestamp without a fraction sorts after one with a
    /// fraction of the same second when compared as text.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded,
    /// or when a task's section does not belong to its project.
    pub fn all(&self) -> Result<Vec<Task>, StoreError> {
        let sql = format!("SELECT {TASK_COLUMNS} FROM tasks");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], RawTask::from_row)?;
        let mut tasks = Vec::new();
        for row in rows {
            tasks.push(decode_task(row?)?);
        }
        validate_task_sections(&self.conn, &tasks)?;
        tasks.sort_by_key(|task| (task.created_at, task.id));
        Ok(tasks)
    }

    /// Returns the schema version stored in `PRAGMA user_version`.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Sqlite`] when the pragma cannot be read.
    pub fn schema_version(&self) -> Result<i64, StoreError> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    /// Returns how many rows this store has inserted, updated, or deleted
    /// since it opened (`sqlite3_total_changes`). Comparing two readings
    /// tells whether an operation wrote anything, even one that then failed.
    #[must_use]
    pub fn total_changes(&self) -> u64 {
        self.conn.total_changes()
    }

    /// Returns the event log, newest last, in insertion order.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded.
    pub fn events(&self) -> Result<Vec<Event>, StoreError> {
        event_repo::read_all(&self.conn)
    }

    /// Writes an encrypted, self-contained copy of the vault to `dest`.
    ///
    /// The WAL is checkpointed and the database must pass `PRAGMA
    /// integrity_check` before anything is copied, so the backup is a
    /// consistent byte-for-byte encrypted image readable with the same key.
    /// The copy goes to `<dest>.tmp`, is fsynced, and is then renamed into
    /// place; a failure removes the temp file and leaves no final-name file.
    /// The parent directory is created mode `0700` if needed and synced after
    /// the rename.
    ///
    /// Path resolution fails closed: the live database is canonicalised and the
    /// destination is resolved through its canonical parent before any copy.
    /// A destination that cannot be resolved, or that names the live database,
    /// its `-wal`, `-shm`, or `.lock`, is refused.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::NoBackupSource`] for a read-only store,
    /// [`StoreError::BackupInvalidTarget`] when either path cannot be resolved,
    /// [`StoreError::BackupTargetIsLive`] when `dest` is the live database or
    /// one of its sidecars, [`StoreError::BackupBusy`] when a writer prevents
    /// the checkpoint, [`StoreError::BackupUnhealthy`] when the integrity check
    /// does not return `ok`, [`StoreError::Sqlite`] when a pragma fails, and
    /// [`StoreError::Io`] when the copy, sync, or rename fails.
    pub fn backup_to(&self, dest: &Path) -> Result<(), StoreError> {
        let Some(source) = self.db_path.as_deref() else {
            return Err(StoreError::NoBackupSource);
        };
        let parent = usable_parent(dest);
        create_private_directory(parent)?;
        let target = resolve_destination(dest)?;
        refuse_live_target(source, &target)?;

        // Only copy after both pragmas succeed: the checkpoint folds the WAL
        // into the main file and the integrity check proves it is readable.
        let (busy, _log, _checkpointed): (i64, i64, i64) =
            self.conn
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?;
        if busy != 0 {
            return Err(StoreError::BackupBusy);
        }
        let result: String = self
            .conn
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
        if result != "ok" {
            return Err(StoreError::BackupUnhealthy { result });
        }

        let temp = backup_temp_path(dest);
        // A stale temp from an interrupted run must not be renamed into place.
        match fs::remove_file(&temp) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        write_backup_copy(source, &temp)?;
        // Test-only injection reuses the cleanup branch a failed rename needs.
        #[cfg(test)]
        let injected = self
            .fail_after_temp
            .then(|| StoreError::Io(io::Error::other("injected backup failure after temp")));
        #[cfg(not(test))]
        let injected: Option<StoreError> = None;
        let placed =
            injected.map_or_else(|| fs::rename(&temp, dest).map_err(StoreError::from), Err);
        if let Err(error) = placed {
            // Best effort: the original error is the one worth reporting.
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        sync_directory(parent)?;
        Ok(())
    }

    /// Inserts `project` without an audit event.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::DuplicateName`] when the name is taken ignoring
    /// case, and [`StoreError::Sqlite`] for any other write failure.
    pub fn insert_project(&self, project: &Project) -> Result<(), StoreError> {
        project_repo::insert_project(&self.conn, project)
    }

    /// Rewrites every non-key column of `project`, clearing absent options.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::NotFound`] when the project does not exist and
    /// [`StoreError::DuplicateName`] when another project holds the name.
    pub fn update_project(&self, project: &Project) -> Result<(), StoreError> {
        project_repo::update_project(&self.conn, project)
    }

    /// Returns every project, archived or not, ordered case-insensitively by
    /// name.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded.
    pub fn all_folders(&self) -> Result<Vec<tally_core::Folder>, StoreError> {
        folder_repo::all_folders(&self.conn)
    }

    /// Returns folder and icon metadata for every project.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Corrupt`] when a stored id cannot be decoded.
    pub fn project_meta(
        &self,
    ) -> Result<std::collections::HashMap<tally_core::ProjectId, tally_core::ProjectMeta>, StoreError>
    {
        folder_repo::project_meta(&self.conn)
    }

    /// Returns every section icon, keyed by section.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Corrupt`] when a stored id cannot be decoded.
    pub fn section_icons(
        &self,
    ) -> Result<std::collections::HashMap<tally_core::SectionId, String>, StoreError> {
        folder_repo::section_icons(&self.conn)
    }

    /// Returns every project, archived or not, ordered by folded name.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded.
    pub fn all_projects(&self) -> Result<Vec<Project>, StoreError> {
        project_repo::all_projects(&self.conn)
    }

    /// Inserts `section` without an audit event.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::DuplicateName`] when the project already has a
    /// section with the name ignoring case, and [`StoreError::Sqlite`] for any
    /// other write failure, including a missing project.
    pub fn insert_section(&self, section: &Section) -> Result<(), StoreError> {
        project_repo::insert_section(&self.conn, section)
    }

    /// Rewrites every non-key column of `section`.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::NotFound`] when the section does not exist and
    /// [`StoreError::DuplicateName`] when the project already has a section
    /// with the name ignoring case.
    pub fn update_section(&self, section: &Section) -> Result<(), StoreError> {
        project_repo::update_section(&self.conn, section)
    }

    /// Returns every section ordered by project id, then position, then id.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded.
    pub fn all_sections(&self) -> Result<Vec<Section>, StoreError> {
        project_repo::all_sections(&self.conn)
    }

    /// Inserts `person` without an audit event.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::DuplicateName`] when the name is taken ignoring
    /// case, and [`StoreError::Sqlite`] for any other write failure.
    pub fn insert_person(&self, person: &Person) -> Result<(), StoreError> {
        person_repo::insert_person(&self.conn, person)
    }

    /// Rewrites every non-key column of `person`, clearing absent options.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::NotFound`] when the person does not exist and
    /// [`StoreError::DuplicateName`] when another person holds the name.
    pub fn update_person(&self, person: &Person) -> Result<(), StoreError> {
        person_repo::update_person(&self.conn, person)
    }

    /// Returns every person ordered case-insensitively by name.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded.
    pub fn all_persons(&self) -> Result<Vec<Person>, StoreError> {
        person_repo::all_persons(&self.conn)
    }

    /// Inserts `block` when it does not overlap another block on its date.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::InvalidBlockTime`] when the block is not a
    /// half-open interval ending by the end of the day,
    /// [`StoreError::BlockOverlap`] when it shares a minute with an existing
    /// block on the same date, and [`StoreError::Sqlite`] for any other write
    /// failure.
    pub fn insert_block(&self, block: &Block) -> Result<(), StoreError> {
        day_repo::insert_block(&self.conn, block)
    }

    /// Rewrites every non-key column of `block`.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::NotFound`] when the block does not exist,
    /// [`StoreError::InvalidBlockTime`] when its times are invalid,
    /// [`StoreError::BlockOverlap`] when the new times share a minute with
    /// another block on the same date, and [`StoreError::Sqlite`] for any
    /// other write failure.
    pub fn update_block(&self, block: &Block) -> Result<(), StoreError> {
        day_repo::update_block(&self.conn, block)
    }

    /// Deletes `id` when no task is planned into it.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::BlockNotEmpty`] when a task still references the
    /// block, [`StoreError::NotFound`] when the block does not exist, and
    /// [`StoreError::Sqlite`] when the write fails.
    pub fn delete_block(&self, id: BlockId) -> Result<(), StoreError> {
        day_repo::delete_block(&self.conn, id)
    }

    /// Returns the blocks on `date`, ordered by start minute, then id.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded.
    pub fn blocks_for_date(&self, date: LocalDate) -> Result<Vec<Block>, StoreError> {
        day_repo::blocks_for_date(&self.conn, date)
    }

    /// Returns every block, ordered by date, start minute, then id.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded.
    pub fn all_blocks(&self) -> Result<Vec<Block>, StoreError> {
        day_repo::all_blocks(&self.conn)
    }

    /// Returns the template rows for `weekday`, ordered by position.
    ///
    /// Weekends and weekdays with no seeded rows return an empty list.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded.
    pub fn template_for(&self, weekday: Weekday) -> Result<Vec<TemplateBlock>, StoreError> {
        day_repo::template_for(&self.conn, weekday)
    }

    /// Seeds the default Monday-through-Friday template when none exists, then
    /// returns every weekday's template, Monday through Sunday.
    ///
    /// Seeding is part of the read so a fresh vault can never look like a
    /// weekend on a weekday. Existing rows are never changed.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Sqlite`] when seeding fails and
    /// [`StoreError::Corrupt`] when a stored template row cannot be decoded.
    pub fn day_templates(&self) -> Result<Vec<(Weekday, Vec<TemplateBlock>)>, StoreError> {
        self.seed_default_template_if_empty()?;
        let weekdays = [
            Weekday::Monday,
            Weekday::Tuesday,
            Weekday::Wednesday,
            Weekday::Thursday,
            Weekday::Friday,
            Weekday::Saturday,
            Weekday::Sunday,
        ];
        let mut templates = Vec::with_capacity(weekdays.len());
        for weekday in weekdays {
            templates.push((weekday, self.template_for(weekday)?));
        }
        Ok(templates)
    }

    /// Seeds the default Monday-through-Friday template when none exists.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Sqlite`] when the write fails.
    pub fn seed_default_template_if_empty(&self) -> Result<(), StoreError> {
        day_repo::seed_default_template_if_empty(&self.conn)
    }

    /// Inserts `item` into the held lane.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Sqlite`] when the row cannot be written.
    pub fn insert_held(&self, item: &HeldItem) -> Result<(), StoreError> {
        held_repo::insert_held(&self.conn, item)
    }

    /// Returns every held item, ordered by arrival instant, then id.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded.
    pub fn held_items(&self) -> Result<Vec<HeldItem>, StoreError> {
        held_repo::held_items(&self.conn)
    }

    /// Deletes `id` from the held lane.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::NotFound`] when the item does not exist.
    pub fn delete_held(&self, id: HeldId) -> Result<(), StoreError> {
        held_repo::delete_held(&self.conn, id)
    }

    /// Returns the tasks planned into `id`, ordered by `planned_order`, then
    /// id.
    ///
    /// A task with a block but no order sorts after every ordered task.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded,
    /// or when a task's section does not belong to its project.
    pub fn tasks_in_block(&self, id: BlockId) -> Result<Vec<Task>, StoreError> {
        let sql = format!(
            "SELECT {TASK_COLUMNS} FROM tasks WHERE block_id = ?1 \
             ORDER BY planned_order IS NULL, planned_order, id"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([id.to_string()], RawTask::from_row)?;
        let mut tasks = Vec::new();
        for row in rows {
            tasks.push(decode_task(row?)?);
        }
        validate_task_sections(&self.conn, &tasks)?;
        Ok(tasks)
    }

    /// Returns the stored value for `key`, or `None` when it is unset.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Sqlite`] when the row cannot be read.
    pub fn get_setting(&self, key: &str) -> Result<Option<String>, StoreError> {
        settings_repo::get_setting(&self.conn, key)
    }

    /// Stores `value` under `key`, replacing any current value.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Sqlite`] when the write fails.
    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), StoreError> {
        settings_repo::set_setting(&self.conn, key, value)
    }

    /// Inserts `task` without an audit event.
    ///
    /// The [`TaskSink`] port should be used for command-driven writes, where
    /// the task and its event commit together.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError::Backend`] when the row cannot be written, including
    /// a duplicate id or a section that does not belong to the task's project.
    pub fn insert(&mut self, task: &Task) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        write_task(&tx, task).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    /// Rewrites `task` without an audit event, clearing absent options.
    ///
    /// The [`TaskSink`] port should be used for command-driven writes, where
    /// the task and its event commit together.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError::Backend`] when the row cannot be found or written,
    /// including a section that does not belong to the task's project.
    pub fn update(&mut self, task: &Task) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        rewrite_task(&tx, task).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    /// Appends `event` without a task change.
    ///
    /// The [`TaskSink`] port should be used for command-driven writes, where
    /// the task and its event commit together.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError::Backend`] when the event cannot be appended,
    /// including a duplicate id.
    pub fn append(&self, event: &Event) -> Result<(), SinkError> {
        event_repo::append(&self.conn, event).map_err(|error| sink_error(&error))
    }

    /// Appends `entry` to the undo journal as the newest entry.
    ///
    /// The store assigns `seq`, clears any entries on the redo side, and
    /// deletes everything beyond the newest [`undo_repo::UNDO_LIMIT`] entries,
    /// all in one transaction with the insert. The returned entry is the stored
    /// copy with its assigned [`UndoEntry::seq`].
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Sqlite`] when the journal cannot be written, or
    /// [`StoreError::Corrupt`] when an operation cannot be serialized.
    pub fn push_undo(&self, entry: &UndoEntry) -> Result<UndoEntry, StoreError> {
        undo_repo::push_undo(&self.conn, entry)
    }

    /// Deletes every entry on the redo side in one transaction.
    ///
    /// This is the best-effort cleanup after a journal append fails: the
    /// command itself already committed and still invalidates redo.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Sqlite`] when the delete fails.
    pub fn clear_redo(&self) -> Result<(), StoreError> {
        undo_repo::clear_redo(&self.conn)
    }

    /// Pushes `entry` and appends its `Undone`/`Redone` event in one
    /// transaction.
    ///
    /// The caller passes the audit event. The journal row and the event land
    /// together or not at all; the returned entry carries its assigned
    /// [`UndoEntry::seq`].
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Corrupt`] when an operation cannot be serialized,
    /// and [`StoreError::Sqlite`] when the journal or event write fails,
    /// including a duplicate event id; nothing is kept.
    pub fn commit_undo(
        &mut self,
        entry: &UndoEntry,
        event: &Event,
    ) -> Result<UndoEntry, StoreError> {
        undo_repo::commit_undo(&mut self.conn, entry, event)
    }

    /// Returns up to `limit` decodable journal entries, newest first.
    ///
    /// Rows that cannot be decoded are deleted in the same transaction and
    /// reported on stderr, so one stale entry cannot take a prune slot or brick
    /// undo.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Sqlite`] when the query, cleanup, or commit fails.
    pub fn undo_entries(&self, limit: usize) -> Result<Vec<UndoEntry>, StoreError> {
        undo_repo::undo_entries(&self.conn, limit)
    }

    /// Moves `id` between the undo and redo sides.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::NotFound`] when the entry does not exist, and
    /// [`StoreError::Sqlite`] when the write fails.
    pub fn mark_undone(&self, id: UndoId, undone: bool) -> Result<(), StoreError> {
        undo_repo::mark_undone(&self.conn, id, undone)
    }

    /// Applies every operation in `ops` in the documented phase order, in one
    /// transaction.
    ///
    /// Block restores run first, then task restores → block deletes → task
    /// deletes → held restores/deletes → setting restores. A restored task
    /// therefore requires its block to exist already or to be restored in the
    /// same batch. Block restores skip the per-row overlap check so a batch
    /// can move several blocks at once; the final layout of every touched date
    /// is validated before the transaction commits. Any failure rolls the
    /// whole batch back. Missing rows are no-ops for the delete variants, while
    /// [`UndoOp::RestoreTask`] and [`UndoOp::RestoreBlock`] insert when the row
    /// is absent.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when an operation is rejected, such as a restored
    /// task with an invalid section, or when the final block layout overlaps or
    /// has an invalid time; nothing from the batch is kept.
    pub fn apply_ops(&self, ops: &[UndoOp]) -> Result<(), StoreError> {
        undo_repo::apply_ops(&self.conn, ops)
    }

    /// Applies `ops` and moves `id` between the undo and redo sides in one
    /// transaction.
    ///
    /// This is the undo/redo path. The row changes and the journal flag land
    /// together; if an operation fails or `id` is missing, neither is kept.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::NotFound`] when the entry does not exist, any
    /// error an operation reports, or [`StoreError::Sqlite`] when the write
    /// fails.
    pub fn apply_ops_and_mark(
        &mut self,
        id: UndoId,
        undone: bool,
        ops: &[UndoOp],
    ) -> Result<(), StoreError> {
        undo_repo::apply_ops_and_mark(&mut self.conn, id, undone, ops)
    }

    /// Applies `ops`, moves `id` between the undo and redo sides, and appends
    /// `event` in one transaction.
    ///
    /// This is the controller's undo/redo path. The row changes, the journal
    /// flag, and the audit event land together; if an operation fails, `id` is
    /// missing, or the event cannot be written, none of them is kept.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::NotFound`] when the entry does not exist, any
    /// error an operation reports, or [`StoreError::Sqlite`] when the write
    /// fails.
    pub fn apply_ops_mark_and_event(
        &mut self,
        id: UndoId,
        undone: bool,
        ops: &[UndoOp],
        event: &Event,
    ) -> Result<(), StoreError> {
        undo_repo::apply_ops_mark_and_event(&mut self.conn, id, undone, ops, event)
    }
}

impl TaskSink for TaskStore {
    fn commit_insert(&mut self, task: &Task, event: &Event) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        write_task(&tx, task).map_err(|error| sink_error(&error))?;
        #[cfg(test)]
        if self.fault_after_row {
            std::panic::panic_any(InjectedAfterTaskRow);
        }
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn commit_update(&mut self, task: &Task, event: &Event) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        rewrite_task(&tx, task).map_err(|error| sink_error(&error))?;
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn commit_update_unhold(
        &mut self,
        task: &Task,
        held: Option<HeldId>,
        event: &Event,
    ) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        rewrite_task(&tx, task).map_err(|error| sink_error(&error))?;
        if let Some(held) = held {
            held_repo::delete_held_if_present(&tx, held).map_err(|error| sink_error(&error))?;
        }
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn commit_project(&mut self, project: &Project, event: &Event) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        if project_exists(&tx, project.id).map_err(|error| sink_error(&error))? {
            project_repo::rewrite_project(&tx, project).map_err(|error| sink_error(&error))?;
        } else {
            project_repo::write_project(&tx, project).map_err(|error| sink_error(&error))?;
        }
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn commit_section(&mut self, section: &Section, event: &Event) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        project_repo::write_section(&tx, section).map_err(|error| sink_error(&error))?;
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn insert_section(
        &mut self,
        section: &Section,
        shifted: &[Section],
        event: &Event,
    ) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        for sibling in shifted {
            project_repo::rewrite_section(&tx, sibling).map_err(|error| sink_error(&error))?;
        }
        project_repo::write_section(&tx, section).map_err(|error| sink_error(&error))?;
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn commit_person(&mut self, person: &Person, event: &Event) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        person_repo::upsert_person(&tx, person).map_err(|error| sink_error(&error))?;
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn delete_person(&mut self, id: tally_core::PersonId, event: &Event) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        person_repo::delete_person_in(&tx, id).map_err(|error| sink_error(&error))?;
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn commit_sections(&mut self, sections: &[Section], event: &Event) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        for section in sections {
            project_repo::rewrite_section(&tx, section).map_err(|error| sink_error(&error))?;
        }
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn delete_section(
        &mut self,
        id: tally_core::SectionId,
        event: &Event,
    ) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        project_repo::delete_section_in(&tx, id).map_err(|error| sink_error(&error))?;
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn commit_folders(
        &mut self,
        folders: &[tally_core::Folder],
        event: &Event,
    ) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        for folder in folders {
            folder_repo::upsert_folder(&tx, folder).map_err(|error| sink_error(&error))?;
        }
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn delete_folder(&mut self, id: tally_core::FolderId, event: &Event) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        folder_repo::delete_folder_in(&tx, id).map_err(|error| sink_error(&error))?;
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn set_project_folder(
        &mut self,
        project: ProjectId,
        folder: Option<tally_core::FolderId>,
        event: &Event,
    ) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        folder_repo::set_project_folder(&tx, project, folder)
            .map_err(|error| sink_error(&error))?;
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn replace_templates(
        &mut self,
        templates: &[(jiff::civil::Weekday, Vec<tally_core::TemplateBlock>)],
        event: &Event,
    ) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        for (weekday, blocks) in templates {
            day_repo::replace_template(&tx, *weekday, blocks)
                .map_err(|error| sink_error(&error))?;
        }
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn place_project(
        &mut self,
        refile: Option<(ProjectId, Option<tally_core::FolderId>)>,
        positions: &[(ProjectId, u32)],
        event: &Event,
    ) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        if let Some((project, folder)) = refile {
            folder_repo::set_project_folder(&tx, project, folder)
                .map_err(|error| sink_error(&error))?;
        }
        folder_repo::set_project_positions(&tx, positions).map_err(|error| sink_error(&error))?;
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn set_icon(
        &mut self,
        target: tally_core::IconTarget,
        icon: Option<&str>,
        event: &Event,
    ) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        folder_repo::set_icon(&tx, target, icon).map_err(|error| sink_error(&error))?;
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn set_setting(&mut self, key: &str, value: &str, event: &Event) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        settings_repo::set_setting(&tx, key, value).map_err(|error| sink_error(&error))?;
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn commit_plan(
        &mut self,
        assignments: &[(TaskId, BlockId, u16)],
        event: &Event,
    ) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        validate_plan_assignments(assignments).map_err(|error| sink_error(&error))?;
        for (task_id, block_id, order) in assignments {
            write_assignment(&tx, *task_id, *block_id, *order, event.at)
                .map_err(|error| sink_error(&error))?;
        }
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn commit_block(&mut self, block: &Block, event: &Event) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        let existing = day_repo::block_exists(&tx, block.id).map_err(|error| sink_error(&error))?;
        let written = if existing {
            day_repo::rewrite_block(&tx, block)
        } else {
            day_repo::write_block(&tx, block)
        };
        written.map_err(|error| block_sink_error(&error))?;
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn delete_block(&mut self, id: BlockId, event: &Event) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        day_repo::delete_block_in(&tx, id).map_err(|error| block_sink_error(&error))?;
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn commit_hold(&mut self, item: &HeldItem, event: &Event) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        held_repo::insert_held(&tx, item).map_err(|error| sink_error(&error))?;
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn commit_held_resolution(
        &mut self,
        id: HeldId,
        unplan: &[TaskId],
        assignments: &[(TaskId, BlockId, u16)],
        event: &Event,
    ) -> Result<(), SinkError> {
        let tx = self.conn.transaction().map_err(sink_error)?;
        validate_plan_assignments(assignments).map_err(|error| sink_error(&error))?;
        for task_id in unplan {
            let changed = tx
                .execute(
                    "UPDATE tasks SET block_id = NULL, planned_order = NULL, updated_at = ?1 \
                     WHERE id = ?2",
                    params![event.at.to_string(), task_id.to_string()],
                )
                .map_err(|error| sink_error(&error))?;
            if changed == 0 {
                return Err(sink_error(&StoreError::NotFound {
                    id: task_id.to_string(),
                }));
            }
        }
        for (task_id, block_id, order) in assignments {
            write_assignment(&tx, *task_id, *block_id, *order, event.at)
                .map_err(|error| sink_error(&error))?;
        }
        held_repo::delete_held(&tx, id).map_err(|error| sink_error(&error))?;
        event_repo::append(&tx, event).map_err(|error| sink_error(&error))?;
        tx.commit().map_err(|error| sink_error(&error))
    }

    fn push_undo(&mut self, entry: &UndoEntry) -> Result<UndoEntry, SinkError> {
        Self::push_undo(self, entry).map_err(|error| sink_error(&error))
    }

    fn clear_redo(&mut self) -> Result<(), SinkError> {
        Self::clear_redo(self).map_err(|error| sink_error(&error))
    }

    fn commit_undo(&mut self, entry: &UndoEntry, event: &Event) -> Result<UndoEntry, SinkError> {
        Self::commit_undo(self, entry, event).map_err(|error| sink_error(&error))
    }

    fn apply_undo(
        &mut self,
        id: UndoId,
        undone: bool,
        ops: &[UndoOp],
        event: &Event,
    ) -> Result<(), SinkError> {
        Self::apply_ops_mark_and_event(self, id, undone, ops, event)
            .map_err(|error| sink_error(&error))
    }
}

/// Writes one plan assignment, failing when the task row does not exist.
fn write_assignment(
    conn: &Connection,
    task_id: TaskId,
    block_id: BlockId,
    order: u16,
    at: Timestamp,
) -> Result<(), StoreError> {
    let changed = conn.execute(
        "UPDATE tasks SET block_id = ?1, planned_order = ?2, updated_at = ?3 WHERE id = ?4",
        params![
            block_id.to_string(),
            i64::from(order),
            at.to_string(),
            task_id.to_string(),
        ],
    )?;
    if changed == 0 {
        return Err(StoreError::NotFound {
            id: task_id.to_string(),
        });
    }
    Ok(())
}

/// Refuses a plan that names one task twice or lists a block's orders in
/// anything but strictly increasing order.
fn validate_plan_assignments(assignments: &[(TaskId, BlockId, u16)]) -> Result<(), StoreError> {
    let mut tasks: HashSet<TaskId> = HashSet::new();
    let mut last_order: HashMap<BlockId, u16> = HashMap::new();
    for (task_id, block_id, order) in assignments {
        if !tasks.insert(*task_id) {
            return Err(StoreError::BlockOrderConflict);
        }
        if let Some(previous) = last_order.get(block_id)
            && *order <= *previous
        {
            return Err(StoreError::BlockOrderConflict);
        }
        last_order.insert(*block_id, *order);
    }
    Ok(())
}

/// Maps a block write failure to the matching sink error.
fn block_sink_error(error: &StoreError) -> SinkError {
    match error {
        StoreError::BlockNotEmpty => SinkError::BlockNotEmpty,
        StoreError::BlockOverlap => SinkError::BlockOverlap,
        other => sink_error(other),
    }
}

/// Returns the temp sibling `backup_to` writes before renaming into place.
fn backup_temp_path(dest: &Path) -> PathBuf {
    let mut name = dest.as_os_str().to_owned();
    name.push(".tmp");
    PathBuf::from(name)
}

/// Returns the folder holding `dest`, using the current directory for a bare
/// file name.
fn usable_parent(dest: &Path) -> &Path {
    dest.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// Creates `directory` and any missing parents mode `0700`.
fn create_private_directory(directory: &Path) -> Result<(), StoreError> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    builder.create(directory)?;
    Ok(())
}

/// Canonicalises `dest`, failing closed when it cannot be resolved.
///
/// An existing destination is resolved through its own canonical path, so a
/// symlink or a `..` spelling cannot hide the live database. A new file is
/// resolved through its canonical parent plus the file name.
fn resolve_destination(dest: &Path) -> Result<PathBuf, StoreError> {
    match fs::symlink_metadata(dest) {
        Ok(_) => {
            let resolved = dest
                .canonicalize()
                .map_err(|_| StoreError::BackupInvalidTarget)?;
            if !resolved.is_file() {
                return Err(StoreError::BackupInvalidTarget);
            }
            Ok(resolved)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let name = dest.file_name().ok_or(StoreError::BackupInvalidTarget)?;
            let parent = usable_parent(dest)
                .canonicalize()
                .map_err(|_| StoreError::BackupInvalidTarget)?;
            Ok(parent.join(name))
        }
        Err(_) => Err(StoreError::BackupInvalidTarget),
    }
}

/// Refuses a resolved destination that names the live database or a sidecar.
fn refuse_live_target(source: &Path, dest: &Path) -> Result<(), StoreError> {
    let source = source
        .canonicalize()
        .map_err(|_| StoreError::BackupInvalidTarget)?;
    if dest == source {
        return Err(StoreError::BackupTargetIsLive);
    }
    for suffix in ["-wal", "-shm", ".lock"] {
        let mut sidecar = source.as_os_str().to_owned();
        sidecar.push(suffix);
        if dest.as_os_str() == sidecar.as_os_str() {
            return Err(StoreError::BackupTargetIsLive);
        }
    }
    Ok(())
}

/// Flushes the destination directory so the rename survives a crash.
fn sync_directory(directory: &Path) -> Result<(), StoreError> {
    File::open(directory)?.sync_all()?;
    Ok(())
}

/// Copies `source` to a fresh `temp` file and flushes it to disk.
///
/// The mode is private, and `create_new` never truncates an unrelated file. A
/// failure after the temp is created removes it, so no partial copy remains.
fn write_backup_copy(source: &Path, temp: &Path) -> Result<(), StoreError> {
    let mut input = File::open(source)?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(temp)?;
    let copied = io::copy(&mut input, &mut output).and_then(|_| output.sync_all());
    if copied.is_err() {
        let _ = fs::remove_file(temp);
    }
    copied?;
    Ok(())
}

/// Returns whether a project row with `id` already exists.
fn project_exists(conn: &Connection, id: ProjectId) -> Result<bool, StoreError> {
    let count: i64 = conn.query_row(
        "SELECT count(*) FROM projects WHERE id = ?1",
        [id.to_string()],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

fn sink_error(error: impl std::fmt::Display) -> SinkError {
    SinkError::Backend(error.to_string())
}

/// Refuses to write `task` when its section is missing or belongs to another
/// project, so the read-side invariant is never the first line of defence.
fn validate_task_section_owner(conn: &Connection, task: &Task) -> Result<(), StoreError> {
    let Some(section) = task.section_id else {
        return Ok(());
    };
    let owner: Option<String> = conn
        .query_row(
            "SELECT project_id FROM sections WHERE id = ?1",
            [section.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    let Some(owner) = owner else {
        return Err(StoreError::SectionProjectMismatch);
    };
    let owner: ProjectId = owner.parse().map_err(|_| corrupt("project_id"))?;
    if task.project_id != Some(owner) {
        return Err(StoreError::SectionProjectMismatch);
    }
    Ok(())
}

/// Inserts `task` when it does not exist and rewrites it when it does.
///
/// Undo recreates a captured task's deleted row, so this is the one write path
/// that must choose between insert and rewrite by id. Both branches run the
/// usual validation, so a restored row cannot bypass the section and plan
/// invariants.
pub(crate) fn upsert_task(conn: &Connection, task: &Task) -> Result<(), StoreError> {
    let existing: i64 = conn.query_row(
        "SELECT count(*) FROM tasks WHERE id = ?1",
        [task.id.to_string()],
        |row| row.get(0),
    )?;
    if existing == 0 {
        write_task(conn, task)
    } else {
        rewrite_task(conn, task)
    }
}

/// Inserts `task` on `conn`, which must already be inside a transaction.
fn write_task(conn: &Connection, task: &Task) -> Result<(), StoreError> {
    validate_task_section_owner(conn, task)?;
    validate_task_plan(task)?;
    validate_waiting(task)?;
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at, \
         project_id, section_id, activated_at, block_id, planned_order, assignee_id, delegated_at, \
         chase_on, recur_rule, recur_anchor, series_id, pref_block_start_min, pref_block_kind, \
         pref_block_offered_on, due_hold_checked_on) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, \
         ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30)",
        params![
            task.id.to_string(),
            task.title,
            task.notes,
            state_str(task.state),
            task.priority.as_u8(),
            task.kind.as_u8(),
            task.due_on.map(|date| date.to_string()),
            task.deadline_on.map(|date| date.to_string()),
            task.estimate_min,
            task.snooze_until.map(|at| at.to_string()),
            task.started_at.map(|at| at.to_string()),
            task.completed_at.map(|at| at.to_string()),
            task.dropped_at.map(|at| at.to_string()),
            task.created_at.to_string(),
            task.updated_at.to_string(),
            task.project_id.map(|id| id.to_string()),
            task.section_id.map(|id| id.to_string()),
            task.activated_at.map(|at| at.to_string()),
            task.block_id.map(|id| id.to_string()),
            task.planned_order,
            task.assignee_id.map(|id| id.to_string()),
            task.delegated_at.map(|at| at.to_string()),
            task.chase_on.map(|date| date.to_string()),
            task.recurrence.map(Recurrence::to_canonical),
            task.recur_anchor.map(|date| date.to_string()),
            task.series_id.map(|id| id.to_string()),
            task.pref_block.map(|block| block.start_min),
            task.pref_block.map(|block| block_kind_str(block.kind)),
            task.pref_block_offered_on.map(|date| date.to_string()),
            task.due_hold_checked_on.map(|date| date.to_string()),
        ],
    )?;
    Ok(())
}

/// Rewrites every non-key column of `task` on `conn`, which must already be
/// inside a transaction.
fn rewrite_task(conn: &Connection, task: &Task) -> Result<(), StoreError> {
    validate_task_section_owner(conn, task)?;
    validate_task_plan(task)?;
    validate_waiting(task)?;
    let changed = conn.execute(
        "UPDATE tasks SET title = ?1, notes = ?2, state = ?3, priority = ?4, kind = ?5, \
         due_on = ?6, deadline_on = ?7, estimate_min = ?8, snooze_until = ?9, started_at = ?10, \
         completed_at = ?11, dropped_at = ?12, created_at = ?13, updated_at = ?14, \
         project_id = ?15, section_id = ?16, activated_at = ?17, block_id = ?18, \
         planned_order = ?19, assignee_id = ?20, delegated_at = ?21, chase_on = ?22, \
         recur_rule = ?23, recur_anchor = ?24, series_id = ?25, pref_block_start_min = ?26, \
         pref_block_kind = ?27, pref_block_offered_on = ?28, due_hold_checked_on = ?29 \
         WHERE id = ?30",
        params![
            task.title,
            task.notes,
            state_str(task.state),
            task.priority.as_u8(),
            task.kind.as_u8(),
            task.due_on.map(|date| date.to_string()),
            task.deadline_on.map(|date| date.to_string()),
            task.estimate_min,
            task.snooze_until.map(|at| at.to_string()),
            task.started_at.map(|at| at.to_string()),
            task.completed_at.map(|at| at.to_string()),
            task.dropped_at.map(|at| at.to_string()),
            task.created_at.to_string(),
            task.updated_at.to_string(),
            task.project_id.map(|id| id.to_string()),
            task.section_id.map(|id| id.to_string()),
            task.activated_at.map(|at| at.to_string()),
            task.block_id.map(|id| id.to_string()),
            task.planned_order,
            task.assignee_id.map(|id| id.to_string()),
            task.delegated_at.map(|at| at.to_string()),
            task.chase_on.map(|date| date.to_string()),
            task.recurrence.map(Recurrence::to_canonical),
            task.recur_anchor.map(|date| date.to_string()),
            task.series_id.map(|id| id.to_string()),
            task.pref_block.map(|block| block.start_min),
            task.pref_block.map(|block| block_kind_str(block.kind)),
            task.pref_block_offered_on.map(|date| date.to_string()),
            task.due_hold_checked_on.map(|date| date.to_string()),
            task.id.to_string(),
        ],
    )?;
    if changed == 0 {
        return Err(StoreError::NotFound {
            id: task.id.to_string(),
        });
    }
    Ok(())
}

/// Refuses a planned order that has no block to hold it.
const fn validate_task_plan(task: &Task) -> Result<(), StoreError> {
    if task.block_id.is_none() && task.planned_order.is_some() {
        return Err(StoreError::BlockOrderRequiresBlock);
    }
    Ok(())
}

/// Refuses to write a waiting task missing its person, delegation, or chase.
const fn validate_waiting(task: &Task) -> Result<(), StoreError> {
    if matches!(task.state, State::Waiting) {
        if task.assignee_id.is_none() {
            return Err(corrupt("assignee_id"));
        }
        if task.delegated_at.is_none() {
            return Err(corrupt("delegated_at"));
        }
        if task.chase_on.is_none() {
            return Err(corrupt("chase_on"));
        }
    }
    Ok(())
}

/// A task row before decoding, so type conversion happens outside rusqlite.
struct RawTask {
    id: String,
    title: String,
    notes: Option<String>,
    state: String,
    priority: i64,
    kind: i64,
    due_on: Option<String>,
    deadline_on: Option<String>,
    estimate_min: Option<i64>,
    snooze_until: Option<String>,
    started_at: Option<String>,
    completed_at: Option<String>,
    dropped_at: Option<String>,
    created_at: String,
    updated_at: String,
    project_id: Option<String>,
    section_id: Option<String>,
    activated_at: Option<String>,
    block_id: Option<String>,
    planned_order: Option<i64>,
    assignee_id: Option<String>,
    delegated_at: Option<String>,
    chase_on: Option<String>,
    recur_rule: Option<String>,
    recur_anchor: Option<String>,
    series_id: Option<String>,
    pref_block_start_min: Option<i64>,
    pref_block_kind: Option<String>,
    pref_block_offered_on: Option<String>,
    due_hold_checked_on: Option<String>,
}

impl RawTask {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            title: row.get(1)?,
            notes: row.get(2)?,
            state: row.get(3)?,
            priority: row.get(4)?,
            kind: row.get(5)?,
            due_on: row.get(6)?,
            deadline_on: row.get(7)?,
            estimate_min: row.get(8)?,
            snooze_until: row.get(9)?,
            started_at: row.get(10)?,
            completed_at: row.get(11)?,
            dropped_at: row.get(12)?,
            created_at: row.get(13)?,
            updated_at: row.get(14)?,
            project_id: row.get(15)?,
            section_id: row.get(16)?,
            activated_at: row.get(17)?,
            block_id: row.get(18)?,
            planned_order: row.get(19)?,
            assignee_id: row.get(20)?,
            delegated_at: row.get(21)?,
            chase_on: row.get(22)?,
            recur_rule: row.get(23)?,
            recur_anchor: row.get(24)?,
            series_id: row.get(25)?,
            pref_block_start_min: row.get(26)?,
            pref_block_kind: row.get(27)?,
            pref_block_offered_on: row.get(28)?,
            due_hold_checked_on: row.get(29)?,
        })
    }
}

const fn block_kind_str(kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Deep => "deep",
        BlockKind::Reactive => "reactive",
        BlockKind::Admin => "admin",
    }
}

/// Decodes the preferred-block pair. Both columns are set together or neither is.
fn decode_pref_block(
    start_min: Option<i64>,
    kind: Option<&str>,
) -> Result<Option<PreferredBlock>, StoreError> {
    let (Some(start_min), Some(kind)) = (start_min, kind) else {
        return if start_min.is_none() && kind.is_none() {
            Ok(None)
        } else {
            Err(corrupt("pref_block_kind"))
        };
    };
    let start_min = u16::try_from(start_min)
        .ok()
        .filter(|minute| *minute < 1440)
        .ok_or_else(|| corrupt("pref_block_start_min"))?;
    let kind = match kind {
        "deep" => BlockKind::Deep,
        "reactive" => BlockKind::Reactive,
        "admin" => BlockKind::Admin,
        _ => return Err(corrupt("pref_block_kind")),
    };
    Ok(Some(PreferredBlock { start_min, kind }))
}

fn decode_task(raw: RawTask) -> Result<Task, StoreError> {
    let state = decode_state(&raw.state)?;
    let assignee_id = decode_id(raw.assignee_id.as_deref(), "assignee_id")?;
    // R10/R12: waiting requires someone to wait on, when it was delegated, and
    // when to chase. A row that escaped the v5 migration normalization is
    // damage, not a task to reinterpret silently.
    if state == State::Waiting {
        if assignee_id.is_none() {
            return Err(corrupt("assignee_id"));
        }
        if raw.delegated_at.is_none() {
            return Err(corrupt("delegated_at"));
        }
        if raw.chase_on.is_none() {
            return Err(corrupt("chase_on"));
        }
    }
    Ok(Task {
        id: raw.id.parse().map_err(|_| corrupt("id"))?,
        title: raw.title,
        notes: raw.notes,
        state,
        priority: decode_priority(raw.priority)?,
        kind: decode_kind(raw.kind)?,
        project_id: decode_id(raw.project_id.as_deref(), "project_id")?,
        section_id: decode_id(raw.section_id.as_deref(), "section_id")?,
        block_id: decode_id(raw.block_id.as_deref(), "block_id")?,
        planned_order: decode_planned_order(raw.planned_order)?,
        due_on: decode_date(raw.due_on.as_deref(), "due_on")?,
        deadline_on: decode_date(raw.deadline_on.as_deref(), "deadline_on")?,
        estimate_min: decode_estimate(raw.estimate_min)?,
        snooze_until: decode_timestamp(raw.snooze_until.as_deref(), "snooze_until")?,
        started_at: decode_timestamp(raw.started_at.as_deref(), "started_at")?,
        activated_at: decode_timestamp(raw.activated_at.as_deref(), "activated_at")?,
        completed_at: decode_timestamp(raw.completed_at.as_deref(), "completed_at")?,
        dropped_at: decode_timestamp(raw.dropped_at.as_deref(), "dropped_at")?,
        assignee_id,
        delegated_at: decode_timestamp(raw.delegated_at.as_deref(), "delegated_at")?,
        chase_on: decode_date(raw.chase_on.as_deref(), "chase_on")?,
        recurrence: raw
            .recur_rule
            .as_deref()
            .map(|rule| Recurrence::from_canonical(rule).ok_or_else(|| corrupt("recur_rule")))
            .transpose()?,
        recur_anchor: decode_date(raw.recur_anchor.as_deref(), "recur_anchor")?,
        series_id: decode_id(raw.series_id.as_deref(), "series_id")?,
        pref_block: decode_pref_block(raw.pref_block_start_min, raw.pref_block_kind.as_deref())?,
        pref_block_offered_on: decode_date(
            raw.pref_block_offered_on.as_deref(),
            "pref_block_offered_on",
        )?,
        due_hold_checked_on: decode_date(
            raw.due_hold_checked_on.as_deref(),
            "due_hold_checked_on",
        )?,
        created_at: decode_required_timestamp(&raw.created_at, "created_at")?,
        updated_at: decode_required_timestamp(&raw.updated_at, "updated_at")?,
    })
}

/// Reads every task row's section owner, then checks that each task's
/// `section_id`, when set, belongs to the task's `project_id`.
///
/// The section-to-project map is read once for the whole batch, so reading
/// tasks never runs a query per row. A section that is missing, owned by
/// another project, or set without a project is reported as corrupt in
/// `section_id`.
fn validate_task_sections(conn: &Connection, tasks: &[Task]) -> Result<(), StoreError> {
    if tasks.iter().all(|task| task.section_id.is_none()) {
        return Ok(());
    }
    let owners = section_owners(conn)?;
    for task in tasks {
        if let Some(section) = task.section_id {
            let Some(owner) = owners.get(&section) else {
                return Err(corrupt("section_id"));
            };
            if task.project_id.as_ref() != Some(owner) {
                return Err(corrupt("section_id"));
            }
        }
    }
    Ok(())
}

/// Returns the owning project for every section, in one query.
///
/// A row whose ids do not decode cannot match any task's parsed `section_id`,
/// so it is skipped here; reading sections reports that corruption directly.
fn section_owners(conn: &Connection) -> Result<HashMap<SectionId, ProjectId>, StoreError> {
    let mut stmt = conn.prepare("SELECT id, project_id FROM sections")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut owners = HashMap::new();
    for row in rows {
        let (id, project_id) = row?;
        if let (Ok(id), Ok(project_id)) = (id.parse(), project_id.parse()) {
            owners.insert(id, project_id);
        }
    }
    Ok(owners)
}

fn decode_state(value: &str) -> Result<State, StoreError> {
    match value {
        "inbox" => Ok(State::Inbox),
        "active" => Ok(State::Active),
        "waiting" => Ok(State::Waiting),
        "done" => Ok(State::Done),
        "dropped" => Ok(State::Dropped),
        _ => Err(corrupt("state")),
    }
}

fn decode_priority(value: i64) -> Result<Priority, StoreError> {
    u8::try_from(value)
        .ok()
        .and_then(Priority::from_u8)
        .ok_or_else(|| corrupt("priority"))
}

fn decode_kind(value: i64) -> Result<Kind, StoreError> {
    u8::try_from(value)
        .ok()
        .and_then(Kind::from_u8)
        .ok_or_else(|| corrupt("kind"))
}

fn decode_estimate(value: Option<i64>) -> Result<Option<u16>, StoreError> {
    value
        .map(|minutes| u16::try_from(minutes).map_err(|_| corrupt("estimate_min")))
        .transpose()
}

fn decode_planned_order(value: Option<i64>) -> Result<Option<u16>, StoreError> {
    value
        .map(|order| u16::try_from(order).map_err(|_| corrupt("planned_order")))
        .transpose()
}

fn decode_date(value: Option<&str>, column: &'static str) -> Result<Option<LocalDate>, StoreError> {
    value
        .map(|text| text.parse().map_err(|_| corrupt(column)))
        .transpose()
}

fn decode_id<T>(value: Option<&str>, column: &'static str) -> Result<Option<T>, StoreError>
where
    T: std::str::FromStr,
{
    value
        .map(|text| text.parse().map_err(|_| corrupt(column)))
        .transpose()
}

fn decode_timestamp(
    value: Option<&str>,
    column: &'static str,
) -> Result<Option<Timestamp>, StoreError> {
    value
        .map(|text| text.parse().map_err(|_| corrupt(column)))
        .transpose()
}

fn decode_required_timestamp(value: &str, column: &'static str) -> Result<Timestamp, StoreError> {
    value.parse().map_err(|_| corrupt(column))
}

const fn state_str(state: State) -> &'static str {
    match state {
        State::Inbox => "inbox",
        State::Active => "active",
        State::Waiting => "waiting",
        State::Done => "done",
        State::Dropped => "dropped",
    }
}

const fn corrupt(column: &'static str) -> StoreError {
    StoreError::Corrupt { column }
}

#[cfg(test)]
mod tests {
    use super::*;

    use tally_core::test_support::date;
    use tally_core::{
        Block, BlockKind, Event, EventKind, Flexibility, HeldId, HeldItem, Kind, Person,
        PreferredBlock, Priority, Project, ProjectId, ProposedAction, Recurrence, Section,
        SectionId, SinkError, State, Task, Timestamp, WeekdaySet,
    };

    use crate::error::StoreError;

    use proptest::prelude::*;

    fn ts(millis: i64) -> Timestamp {
        Timestamp::from_millisecond(millis).unwrap()
    }

    fn open(dir: &tempfile::TempDir) -> TaskStore {
        TaskStore::open(&dir.path().join("t.db"), &[5u8; 32]).unwrap()
    }

    fn audit_event(kind: EventKind, at: i64) -> Event {
        Event {
            id: TaskId::new().into(),
            task_id: None,
            kind,
            at: ts(at),
            reason: None,
            before: None,
            after: None,
        }
    }

    fn active_task(title: &str) -> Task {
        let mut task = Task::new(title, ts(1)).unwrap();
        task.state = State::Active;
        task.activated_at = Some(ts(1));
        task
    }

    fn held_item(task_id: TaskId, at: i64) -> HeldItem {
        HeldItem {
            id: HeldId::new(),
            task_id,
            arrived_at: ts(at),
            expires_at: ts(at + 60),
            proposed_action: ProposedAction::Swap,
            created_at: ts(at),
        }
    }

    #[test]
    fn pref_block_columns_decode_together_and_in_range() {
        assert_eq!(decode_pref_block(None, None).unwrap(), None);
        assert!(decode_pref_block(Some(540), None).is_err(), "kind missing");
        assert!(
            decode_pref_block(None, Some("deep")).is_err(),
            "start missing"
        );
        assert_eq!(
            decode_pref_block(Some(1439), Some("reactive")).unwrap(),
            Some(PreferredBlock {
                start_min: 1439,
                kind: BlockKind::Reactive
            })
        );
        assert!(
            decode_pref_block(Some(1440), Some("deep")).is_err(),
            "a start must fall within the day"
        );
        assert!(decode_pref_block(Some(-1), Some("deep")).is_err());
        assert!(decode_pref_block(Some(540), Some("nap")).is_err());
    }

    fn recurring_task(
        recurrence: Recurrence,
        pref_block: PreferredBlock,
        anchor: LocalDate,
        offered: LocalDate,
    ) -> Task {
        let mut t = Task::new("recurring", ts(1)).unwrap();
        t.recurrence = Some(recurrence);
        t.recur_anchor = Some(anchor);
        t.series_id = Some(TaskId::new());
        t.pref_block = Some(pref_block);
        t.pref_block_offered_on = Some(offered);
        t.due_hold_checked_on = Some(offered);
        t
    }

    #[test]
    fn recurring_task_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let t = recurring_task(
            Recurrence::EveryWeeks {
                interval: 2,
                days: WeekdaySet::from_days(&[Weekday::Monday, Weekday::Friday]),
            },
            PreferredBlock {
                start_min: 540,
                kind: BlockKind::Deep,
            },
            date(2026, 12, 7),
            date(2026, 12, 8),
        );
        store.insert(&t).unwrap();
        assert_eq!(store.get(&t.id).unwrap(), Some(t.clone()));
        assert_eq!(store.all().unwrap(), vec![t]);
    }

    #[test]
    fn malformed_recurrence_columns_are_corrupt() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let t = Task::new("damaged", ts(1)).unwrap();
        store.insert(&t).unwrap();
        for (column, value) in [
            ("recur_rule", "'every blue moon'"),
            ("recur_anchor", "'2026-13-40'"),
            ("series_id", "'not-an-id'"),
            ("pref_block_start_min", "5000"),
            ("pref_block_kind", "'sideways'"),
            ("pref_block_offered_on", "'nope'"),
            ("due_hold_checked_on", "'2026-02-30'"),
        ] {
            store
                .conn
                .execute_batch(&format!(
                    "UPDATE tasks SET recur_rule = NULL, recur_anchor = NULL, series_id = NULL, \
                     pref_block_start_min = 0, pref_block_kind = 'deep', \
                     pref_block_offered_on = NULL, due_hold_checked_on = NULL; \
                     UPDATE tasks SET {column} = {value}"
                ))
                .unwrap();
            let err = store.get(&t.id).unwrap_err();
            assert!(
                matches!(err, StoreError::Corrupt { column: c } if c == column),
                "{column}: {err:?}"
            );
        }
    }

    #[test]
    fn round_trips_every_task_field() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let mut t = Task::new("unicode 日本語 👨‍👩‍👧‍👦", ts(1)).unwrap();
        t.priority = Priority::P2;
        t.kind = Kind::Reactive;
        t.due_on = Some(date(2026, 12, 1));
        t.estimate_min = Some(15);
        t.snooze_until = Some(ts(500));
        t.notes = Some("line one\nline two".into());
        store.insert(&t).unwrap();
        assert_eq!(store.get(&t.id).unwrap().as_ref(), Some(&t));
    }

    #[test]
    fn round_trips_a_delegated_task_exactly() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let person = Person::new("Priya", Some("@priya".into()), ts(1)).unwrap();
        store.insert_person(&person).unwrap();

        let mut t = active_task("waiting on priya");
        t.started_at = Some(ts(2));
        t.delegate(person.id, date(2026, 12, 1), date(2026, 11, 27), ts(3))
            .unwrap();
        store.insert(&t).unwrap();

        assert_eq!(store.get(&t.id).unwrap().as_ref(), Some(&t));
        let all = store.all().unwrap();
        assert_eq!(all.first(), Some(&t));
    }

    #[test]
    fn malformed_delegation_columns_are_corrupt() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let t = Task::new("damaged", ts(1)).unwrap();
        store.insert(&t).unwrap();
        // Simulate damage behind the validated write path. Foreign keys are
        // off so an unknown assignee can reach the row at all.
        store
            .conn
            .execute_batch("PRAGMA foreign_keys = OFF")
            .unwrap();

        let cases: [(&str, &str, &str); 3] = [
            ("assignee_id", "'not-an-id'", "assignee_id"),
            ("delegated_at", "'not-an-instant'", "delegated_at"),
            ("chase_on", "'2026-13-40'", "chase_on"),
        ];
        for (column, value, expected) in cases {
            store
                .conn
                .execute_batch(&format!(
                    "UPDATE tasks SET assignee_id = NULL, delegated_at = NULL, chase_on = NULL, \
                     {column} = {value} WHERE id = '{}'",
                    t.id
                ))
                .unwrap();
            assert!(
                matches!(
                    store.get(&t.id),
                    Err(StoreError::Corrupt { column }) if column == expected
                ),
                "{column} should decode as corrupt"
            );
        }
    }

    #[test]
    fn waiting_without_an_assignee_is_corrupt() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let t = Task::new("orphaned waiting", ts(1)).unwrap();
        store.insert(&t).unwrap();
        // Simulate a row that escaped the v5 migration or was written behind
        // the repository: waiting no longer has a meaning without an assignee.
        store
            .conn
            .execute(
                "UPDATE tasks SET state = 'waiting', assignee_id = NULL WHERE id = ?1",
                [t.id.to_string()],
            )
            .unwrap();

        assert!(matches!(
            store.get(&t.id),
            Err(StoreError::Corrupt {
                column: "assignee_id"
            })
        ));
        assert!(matches!(
            store.all(),
            Err(StoreError::Corrupt {
                column: "assignee_id"
            })
        ));
    }

    #[test]
    fn waiting_without_delegation_fields_is_corrupt() {
        for (column, sql) in [
            ("delegated_at", "delegated_at = NULL"),
            ("chase_on", "chase_on = NULL"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mut store = open(&dir);
            let person = Person::new("Priya", None, ts(1)).unwrap();
            store.insert_person(&person).unwrap();
            let mut t = Task::new("waiting on Priya", ts(1)).unwrap();
            t.state = State::Waiting;
            t.assignee_id = Some(person.id);
            t.delegated_at = Some(ts(2));
            t.chase_on = Some(date(2026, 1, 2));
            store.insert(&t).unwrap();
            // Simulate a row written behind the repository: waiting needs all
            // three delegation fields to mean anything.
            store
                .conn
                .execute(&format!("UPDATE tasks SET {sql} WHERE id = '{}'", t.id), [])
                .unwrap();

            assert!(
                matches!(
                    store.get(&t.id),
                    Err(StoreError::Corrupt { column: found }) if found == column
                ),
                "{column} should decode as corrupt"
            );
            assert!(matches!(
                store.all(),
                Err(StoreError::Corrupt { column: found }) if found == column
            ));
        }
    }

    #[test]
    fn round_trips_project_and_section() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let project = Project::new("Work", ts(1)).unwrap();
        store.insert_project(&project).unwrap();
        let section = Section::new(project.id, "Now", 0).unwrap();
        store.insert_section(&section).unwrap();

        let mut t = Task::new("assigned", ts(1)).unwrap();
        t.assign_section(Some(section.id), Some(project.id), ts(2))
            .unwrap();
        store.insert(&t).unwrap();

        assert_eq!(store.get(&t.id).unwrap(), Some(t));
    }

    #[test]
    fn a_section_from_another_project_is_a_corrupt_section_id() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let owner = Project::new("Work", ts(1)).unwrap();
        let stranger = Project::new("Home", ts(1)).unwrap();
        store.insert_project(&owner).unwrap();
        store.insert_project(&stranger).unwrap();
        let section = Section::new(owner.id, "Now", 0).unwrap();
        store.insert_section(&section).unwrap();

        // Simulate damage: write the bad pairing behind the validated path.
        let mut t = Task::new("mismatch", ts(1)).unwrap();
        t.project_id = Some(stranger.id);
        t.section_id = Some(section.id);
        store
            .conn
            .execute(
                "INSERT INTO tasks (id,title,state,priority,kind,created_at,updated_at,project_id,section_id) \
                 VALUES (?1,'mismatch','inbox',4,2,'1970-01-01T00:00:00Z','1970-01-01T00:00:00Z',?2,?3)",
                params![
                    t.id.to_string(),
                    stranger.id.to_string(),
                    section.id.to_string()
                ],
            )
            .unwrap();

        assert!(matches!(
            store.get(&t.id),
            Err(StoreError::Corrupt {
                column: "section_id"
            })
        ));
        assert!(matches!(
            store.all(),
            Err(StoreError::Corrupt {
                column: "section_id"
            })
        ));
    }

    #[test]
    fn a_section_without_a_project_is_a_corrupt_section_id() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let project = Project::new("Work", ts(1)).unwrap();
        store.insert_project(&project).unwrap();
        let section = Section::new(project.id, "Now", 0).unwrap();
        store.insert_section(&section).unwrap();

        // Simulate damage: write the bad pairing behind the validated path.
        let t = Task::new("orphan", ts(1)).unwrap();
        store
            .conn
            .execute(
                "INSERT INTO tasks (id,title,state,priority,kind,created_at,updated_at,section_id) \
                 VALUES (?1,'orphan','inbox',4,2,'1970-01-01T00:00:00Z','1970-01-01T00:00:00Z',?2)",
                params![t.id.to_string(), section.id.to_string()],
            )
            .unwrap();

        assert!(matches!(
            store.get(&t.id),
            Err(StoreError::Corrupt {
                column: "section_id"
            })
        ));
    }

    #[test]
    fn a_missing_section_without_a_project_is_a_corrupt_section_id() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let id = tally_core::TaskId::new();
        // Both sides are absent, which the old check accepted by comparing
        // None with None. A section that does not exist is still damage.
        store
            .conn
            .execute_batch("PRAGMA foreign_keys = OFF")
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO tasks (id,title,state,priority,kind,created_at,updated_at,section_id) \
                 VALUES (?1,'dangling','inbox',4,2,'1970-01-01T00:00:00Z','1970-01-01T00:00:00Z',?2)",
                params![id.to_string(), SectionId::new().to_string()],
            )
            .unwrap();

        assert!(matches!(
            store.get(&id),
            Err(StoreError::Corrupt {
                column: "section_id"
            })
        ));
        assert!(matches!(
            store.all(),
            Err(StoreError::Corrupt {
                column: "section_id"
            })
        ));
    }

    #[test]
    fn inserting_a_section_without_a_project_is_refused_and_leaves_no_row() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let project = Project::new("Work", ts(1)).unwrap();
        store.insert_project(&project).unwrap();
        let section = Section::new(project.id, "Now", 0).unwrap();
        store.insert_section(&section).unwrap();

        let mut t = Task::new("orphan", ts(1)).unwrap();
        t.section_id = Some(section.id);
        let err = store.insert(&t).unwrap_err();
        assert!(
            matches!(&err, SinkError::Backend(message) if message.contains("does not belong")),
            "unexpected error: {err:?}"
        );
        assert_eq!(store.all().unwrap(), Vec::new());
    }

    #[test]
    fn inserting_a_cross_project_section_is_refused_and_leaves_no_row() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let owner = Project::new("Work", ts(1)).unwrap();
        let stranger = Project::new("Home", ts(1)).unwrap();
        store.insert_project(&owner).unwrap();
        store.insert_project(&stranger).unwrap();
        let section = Section::new(owner.id, "Now", 0).unwrap();
        store.insert_section(&section).unwrap();

        let mut t = Task::new("mismatch", ts(1)).unwrap();
        t.project_id = Some(stranger.id);
        t.section_id = Some(section.id);
        let err = store.insert(&t).unwrap_err();
        assert!(
            matches!(&err, SinkError::Backend(message) if message.contains("does not belong")),
            "unexpected error: {err:?}"
        );
        assert_eq!(store.all().unwrap(), Vec::new());
    }

    #[test]
    fn updating_to_a_foreign_section_is_refused_and_keeps_the_row() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let owner = Project::new("Work", ts(1)).unwrap();
        let stranger = Project::new("Home", ts(1)).unwrap();
        store.insert_project(&owner).unwrap();
        store.insert_project(&stranger).unwrap();
        let section = Section::new(owner.id, "Now", 0).unwrap();
        store.insert_section(&section).unwrap();

        let mut t = Task::new("before", ts(1)).unwrap();
        t.project_id = Some(owner.id);
        store.insert(&t).unwrap();

        let mut bad = t.clone();
        bad.project_id = Some(stranger.id);
        bad.section_id = Some(section.id);
        let err = store.update(&bad).unwrap_err();
        assert!(
            matches!(&err, SinkError::Backend(message) if message.contains("does not belong")),
            "unexpected error: {err:?}"
        );
        assert_eq!(store.get(&t.id).unwrap(), Some(t));
    }

    #[test]
    fn a_malformed_project_id_is_a_corrupt_column_error() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let id = tally_core::TaskId::new();
        // Simulate damage: bypass the foreign key so a non-ULID id can land.
        store
            .conn
            .execute_batch("PRAGMA foreign_keys = OFF")
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO tasks (id,title,state,priority,kind,created_at,updated_at,project_id) \
                 VALUES (?1,'x','inbox',4,2,'1970-01-01T00:00:00Z','1970-01-01T00:00:00Z','nope')",
                [id.to_string()],
            )
            .unwrap();
        assert!(matches!(
            store.get(&id),
            Err(StoreError::Corrupt {
                column: "project_id"
            })
        ));
    }

    #[test]
    fn a_malformed_section_id_is_a_corrupt_column_error() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let id = tally_core::TaskId::new();
        // Simulate damage: bypass the foreign key so a non-ULID id can land.
        store
            .conn
            .execute_batch("PRAGMA foreign_keys = OFF")
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO tasks (id,title,state,priority,kind,created_at,updated_at,section_id) \
                 VALUES (?1,'x','inbox',4,2,'1970-01-01T00:00:00Z','1970-01-01T00:00:00Z','nope')",
                [id.to_string()],
            )
            .unwrap();
        assert!(matches!(
            store.get(&id),
            Err(StoreError::Corrupt {
                column: "section_id"
            })
        ));
    }

    #[test]
    fn failed_write_leaves_no_partial_row() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let t = Task::new("x", ts(1)).unwrap();
        store.insert(&t).unwrap();
        assert!(store.insert(&t).is_err()); // duplicate primary key
        assert_eq!(store.all().unwrap().len(), 1);
    }

    #[test]
    fn unwind_between_task_row_and_event_rolls_back_transaction() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        let mut store = TaskStore::open(&path, &[6u8; 32]).unwrap();
        store.begin_fault_injection();

        let task = Task::new("partial", ts(1)).unwrap();
        let event = Event {
            id: TaskId::new().into(),
            task_id: Some(task.id),
            kind: EventKind::Captured,
            at: ts(1),
            reason: None,
            before: None,
            after: None,
        };
        // Unwinding drops the transaction and tests its rollback (R24).
        // This is not evidence for abrupt process termination or power loss.
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            TaskSink::commit_insert(&mut store, &task, &event)
        }))
        .expect_err("fault injection did not fire");
        assert!(
            panic.is::<InjectedAfterTaskRow>(),
            "unexpected panic before rollback assertion"
        );
        drop(store);

        let reopened = TaskStore::open(&path, &[6u8; 32]).unwrap();
        assert!(reopened.all().unwrap().is_empty(), "task row survived");
        assert!(reopened.events().unwrap().is_empty(), "event survived");
    }

    #[test]
    fn entity_sink_methods_commit_rows_and_events_together() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let event = |kind: EventKind, at: i64| Event {
            id: tally_core::TaskId::new().into(),
            task_id: None,
            kind,
            at: ts(at),
            reason: None,
            before: None,
            after: None,
        };

        let project = Project::new("Work", ts(1)).unwrap();
        let mut archived = project.clone();
        archived.archive(ts(2));
        let section = Section::new(project.id, "Now", 0).unwrap();
        let person = tally_core::Person::new("Priya", Some("@priya".into()), ts(3)).unwrap();

        TaskSink::commit_project(&mut store, &project, &event(EventKind::ProjectCreated, 1))
            .unwrap();
        TaskSink::commit_project(&mut store, &archived, &event(EventKind::ProjectArchived, 2))
            .unwrap();
        TaskSink::commit_section(&mut store, &section, &event(EventKind::SectionCreated, 3))
            .unwrap();
        TaskSink::commit_person(&mut store, &person, &event(EventKind::PersonCreated, 4)).unwrap();
        TaskSink::set_setting(
            &mut store,
            tally_core::settings_key(),
            "5",
            &event(EventKind::SettingChanged, 5),
        )
        .unwrap();

        assert_eq!(store.all_projects().unwrap(), vec![archived]);
        assert_eq!(store.all_sections().unwrap(), vec![section]);
        assert_eq!(store.all_persons().unwrap(), vec![person]);
        assert_eq!(
            store
                .get_setting(tally_core::settings_key())
                .unwrap()
                .as_deref(),
            Some("5")
        );
        let kinds: Vec<EventKind> = store
            .events()
            .unwrap()
            .iter()
            .map(|event| event.kind)
            .collect();
        assert_eq!(
            kinds,
            vec![
                EventKind::ProjectCreated,
                EventKind::ProjectArchived,
                EventKind::SectionCreated,
                EventKind::PersonCreated,
                EventKind::SettingChanged,
            ]
        );
    }

    #[test]
    fn a_failed_entity_commit_leaves_no_row_or_event() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let section = Section::new(ProjectId::new(), "Orphan", 0).unwrap();
        let event = Event {
            id: tally_core::TaskId::new().into(),
            task_id: None,
            kind: EventKind::SectionCreated,
            at: ts(1),
            reason: None,
            before: None,
            after: None,
        };

        assert!(TaskSink::commit_section(&mut store, &section, &event).is_err());
        assert_eq!(store.all_sections().unwrap().len(), 0);
        assert_eq!(store.events().unwrap().len(), 0);
    }

    #[test]
    fn commit_plan_writes_every_row_and_one_event() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let day = date(2026, 12, 1);
        let block = Block::new(
            day,
            540,
            660,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();
        store.insert_block(&block).unwrap();
        let first = active_task("first");
        let second = active_task("second");
        store.insert(&first).unwrap();
        store.insert(&second).unwrap();
        let event = audit_event(EventKind::PlanAccepted, 2);

        TaskSink::commit_plan(
            &mut store,
            &[(first.id, block.id, 0), (second.id, block.id, 1)],
            &event,
        )
        .unwrap();

        let stored = store.get(&first.id).unwrap().unwrap();
        assert_eq!(stored.block_id, Some(block.id));
        assert_eq!(stored.planned_order, Some(0));
        assert_eq!(stored.updated_at, ts(2));
        let order: Vec<TaskId> = store
            .tasks_in_block(block.id)
            .unwrap()
            .iter()
            .map(|task| task.id)
            .collect();
        assert_eq!(order, vec![first.id, second.id]);
        let events = store.events().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, EventKind::PlanAccepted);
    }

    #[test]
    fn commit_plan_rolls_back_every_row_when_one_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let day = date(2026, 12, 1);
        let block = Block::new(
            day,
            540,
            660,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();
        store.insert_block(&block).unwrap();
        let first = active_task("first");
        store.insert(&first).unwrap();
        let ghost = TaskId::new();

        let result = TaskSink::commit_plan(
            &mut store,
            &[(first.id, block.id, 0), (ghost, block.id, 1)],
            &audit_event(EventKind::PlanAccepted, 2),
        );

        assert!(result.is_err());
        assert_eq!(store.get(&first.id).unwrap().unwrap().block_id, None);
        assert_eq!(store.events().unwrap().len(), 0);
    }

    #[test]
    fn commit_plan_rejects_duplicate_slots_and_out_of_order_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let day = date(2026, 12, 1);
        let block = Block::new(
            day,
            540,
            660,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();
        store.insert_block(&block).unwrap();
        let first = active_task("first");
        let second = active_task("second");
        store.insert(&first).unwrap();
        store.insert(&second).unwrap();
        let event = audit_event(EventKind::PlanAccepted, 2);

        assert!(
            TaskSink::commit_plan(
                &mut store,
                &[(first.id, block.id, 0), (second.id, block.id, 0)],
                &event,
            )
            .is_err()
        );
        assert!(
            TaskSink::commit_plan(
                &mut store,
                &[(first.id, block.id, 1), (second.id, block.id, 0)],
                &event,
            )
            .is_err()
        );
        assert_eq!(store.events().unwrap().len(), 0);
        assert_eq!(store.get(&first.id).unwrap().unwrap().block_id, None);
        assert_eq!(store.get(&second.id).unwrap().unwrap().block_id, None);
    }

    #[test]
    fn commit_hold_writes_the_item_and_event() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let task = active_task("urgent");
        store.insert(&task).unwrap();
        let item = held_item(task.id, 2);
        let event = audit_event(EventKind::HeldArrived, 2);

        TaskSink::commit_hold(&mut store, &item, &event).unwrap();

        assert_eq!(store.held_items().unwrap(), vec![item]);
        let events = store.events().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, EventKind::HeldArrived);
    }

    #[test]
    fn commit_update_unhold_removes_the_held_row_in_the_same_write() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let mut task = active_task("finish me");
        store.insert(&task).unwrap();
        let item = held_item(task.id, 2);
        TaskSink::commit_hold(&mut store, &item, &audit_event(EventKind::HeldArrived, 2)).unwrap();

        task.complete(ts(3)).unwrap();
        TaskSink::commit_update_unhold(
            &mut store,
            &task,
            Some(item.id),
            &audit_event(EventKind::Completed, 3),
        )
        .unwrap();

        assert_eq!(store.held_items().unwrap(), Vec::new());
        assert_eq!(store.get(&task.id).unwrap().unwrap().state, State::Done);
        assert_eq!(
            store.events().unwrap().last().unwrap().kind,
            EventKind::Completed
        );
    }

    #[test]
    fn commit_held_resolution_unplans_and_plans_in_one_write() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let day = date(2026, 12, 1);
        let first_block = Block::new(
            day,
            540,
            600,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();
        let second_block = Block::new(
            day,
            600,
            660,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();
        store.insert_block(&first_block).unwrap();
        store.insert_block(&second_block).unwrap();

        let mut displaced = active_task("displaced");
        displaced.block_id = Some(first_block.id);
        displaced.planned_order = Some(0);
        store.insert(&displaced).unwrap();
        let incoming = active_task("incoming");
        store.insert(&incoming).unwrap();
        let item = held_item(incoming.id, 2);
        TaskSink::commit_hold(&mut store, &item, &audit_event(EventKind::HeldArrived, 2)).unwrap();
        let events_before = store.events().unwrap().len();

        TaskSink::commit_held_resolution(
            &mut store,
            item.id,
            &[displaced.id],
            &[(incoming.id, second_block.id, 0)],
            &audit_event(EventKind::HeldResolved, 3),
        )
        .unwrap();

        assert_eq!(store.held_items().unwrap(), Vec::new());
        assert_eq!(store.get(&displaced.id).unwrap().unwrap().block_id, None);
        let planned = store.get(&incoming.id).unwrap().unwrap();
        assert_eq!(planned.block_id, Some(second_block.id));
        assert_eq!(planned.planned_order, Some(0));
        let events = store.events().unwrap();
        assert_eq!(events.len(), events_before + 1);
        assert_eq!(events.last().unwrap().kind, EventKind::HeldResolved);
    }

    #[test]
    fn commit_held_resolution_rolls_back_when_a_task_or_item_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let task = active_task("incoming");
        store.insert(&task).unwrap();
        let item = held_item(task.id, 2);
        TaskSink::commit_hold(&mut store, &item, &audit_event(EventKind::HeldArrived, 2)).unwrap();
        let events_before = store.events().unwrap().len();
        let ghost = TaskId::new();

        let result = TaskSink::commit_held_resolution(
            &mut store,
            item.id,
            &[],
            &[(ghost, BlockId::new(), 0)],
            &audit_event(EventKind::HeldResolved, 3),
        );
        assert!(result.is_err());
        assert_eq!(store.held_items().unwrap(), vec![item.clone()]);
        assert_eq!(store.events().unwrap().len(), events_before);

        let missing = HeldId::new();
        let result = TaskSink::commit_held_resolution(
            &mut store,
            missing,
            &[],
            &[],
            &audit_event(EventKind::HeldResolved, 3),
        );
        assert!(result.is_err());
        assert_eq!(store.held_items().unwrap(), vec![item]);
        assert_eq!(store.events().unwrap().len(), events_before);
    }

    #[test]
    fn commit_block_inserts_moves_and_deletes_with_events() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let day = date(2026, 12, 1);
        let block = Block::new(
            day,
            540,
            600,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();

        TaskSink::commit_block(&mut store, &block, &audit_event(EventKind::BlockCreated, 1))
            .unwrap();
        let mut moved = block.clone();
        moved.set_times(600, 660).unwrap();
        TaskSink::commit_block(&mut store, &moved, &audit_event(EventKind::BlockMoved, 2)).unwrap();
        assert_eq!(store.blocks_for_date(day).unwrap(), vec![moved.clone()]);
        let kinds: Vec<EventKind> = store
            .events()
            .unwrap()
            .iter()
            .map(|event| event.kind)
            .collect();
        assert_eq!(kinds, vec![EventKind::BlockCreated, EventKind::BlockMoved]);

        TaskSink::delete_block(
            &mut store,
            moved.id,
            &audit_event(EventKind::BlockDeleted, 3),
        )
        .unwrap();
        assert_eq!(store.blocks_for_date(day).unwrap(), Vec::new());
        assert_eq!(store.events().unwrap().len(), 3);
    }

    #[test]
    fn commit_block_refuses_an_overlap_and_keeps_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let day = date(2026, 12, 1);
        let first = Block::new(
            day,
            540,
            600,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();
        TaskSink::commit_block(&mut store, &first, &audit_event(EventKind::BlockCreated, 1))
            .unwrap();
        let overlapping = Block::new(
            day,
            570,
            630,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();

        let result = TaskSink::commit_block(
            &mut store,
            &overlapping,
            &audit_event(EventKind::BlockCreated, 2),
        );
        assert!(matches!(result, Err(SinkError::BlockOverlap)));
        assert_eq!(store.blocks_for_date(day).unwrap(), vec![first]);
        assert_eq!(store.events().unwrap().len(), 1);
    }

    #[test]
    fn delete_block_sink_refuses_a_populated_block() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let day = date(2026, 12, 1);
        let block = Block::new(
            day,
            540,
            600,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();
        TaskSink::commit_block(&mut store, &block, &audit_event(EventKind::BlockCreated, 1))
            .unwrap();
        let mut task = active_task("planned");
        task.block_id = Some(block.id);
        task.planned_order = Some(0);
        store.insert(&task).unwrap();

        let result = TaskSink::delete_block(
            &mut store,
            block.id,
            &audit_event(EventKind::BlockDeleted, 2),
        );
        assert!(matches!(result, Err(SinkError::BlockNotEmpty)));
        assert_eq!(store.blocks_for_date(day).unwrap(), vec![block]);
        assert_eq!(store.events().unwrap().len(), 1);
    }

    fn recurrence_strategy() -> impl Strategy<Value = Option<Recurrence>> {
        prop_oneof![
            Just(None),
            (1u16..=365).prop_map(|n| Some(Recurrence::EveryDays(n))),
            (1u8..=52, 1u8..128).prop_map(|(interval, mask)| {
                let days: Vec<Weekday> = [
                    Weekday::Monday,
                    Weekday::Tuesday,
                    Weekday::Wednesday,
                    Weekday::Thursday,
                    Weekday::Friday,
                    Weekday::Saturday,
                    Weekday::Sunday,
                ]
                .into_iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, d)| d)
                .collect();
                Some(Recurrence::EveryWeeks {
                    interval,
                    days: WeekdaySet::from_days(&days),
                })
            }),
            (1u8..=31).prop_map(|day| Some(Recurrence::Monthly { day })),
        ]
    }

    fn optional_date() -> impl Strategy<Value = Option<LocalDate>> {
        proptest::option::of(
            (2020i16..2040, 1i8..=12, 1i8..=28).prop_map(|(y, m, d)| date(y, m, d)),
        )
    }

    proptest! {
        #[test]
        fn prop_recurring_task_round_trips(
            recurrence in recurrence_strategy(),
            anchor in optional_date(),
            offered in optional_date(),
            checked in optional_date(),
            has_series in any::<bool>(),
            pref in proptest::option::of((0u16..1440, 0u8..3)),
        ) {
            let dir = tempfile::tempdir().unwrap();
            let mut store = TaskStore::open(&dir.path().join("t.db"), &[5u8; 32]).unwrap();
            let mut t = Task::new("prop", ts(1)).unwrap();
            t.recurrence = recurrence;
            t.recur_anchor = anchor;
            t.series_id = has_series.then(TaskId::new);
            t.pref_block = pref.map(|(start_min, kind)| PreferredBlock {
                start_min,
                kind: BlockKind::from_u8(kind).unwrap(),
            });
            t.pref_block_offered_on = offered;
            t.due_hold_checked_on = checked;
            store.insert(&t).unwrap();
            prop_assert_eq!(store.get(&t.id).unwrap(), Some(t.clone()));
            let mut changed = t.clone();
            changed.recurrence = None;
            changed.pref_block = None;
            changed.due_hold_checked_on = checked.map_or(Some(date(2026, 12, 8)), |_| None);
            store.update(&changed).unwrap();
            prop_assert_eq!(store.get(&t.id).unwrap(), Some(changed));
        }

        #[test]
        fn store_round_trip_is_lossless(title in "\\S{1,80}", assignment in 0u8..3) {
            let dir = tempfile::tempdir().unwrap();
            let mut store = TaskStore::open(&dir.path().join("t.db"), &[5u8; 32]).unwrap();
            let mut t = Task::new(&title, ts(1)).unwrap();
            t.notes = Some(title.clone());
            match assignment {
                // Project only.
                1 => {
                    let project = Project::new("Work", ts(1)).unwrap();
                    store.insert_project(&project).unwrap();
                    t.assign_project(Some(project.id), ts(2)).unwrap();
                }
                // Project and section.
                2 => {
                    let project = Project::new("Work", ts(1)).unwrap();
                    store.insert_project(&project).unwrap();
                    let section = Section::new(project.id, "Now", 0).unwrap();
                    store.insert_section(&section).unwrap();
                    t.assign_section(Some(section.id), Some(project.id), ts(2))
                        .unwrap();
                }
                // Neither.
                _ => {}
            }
            store.insert(&t).unwrap();
            let stored = store.get(&t.id).unwrap().unwrap();
            prop_assert_eq!(stored.title, t.title);
            prop_assert_eq!(stored.notes.as_deref(), Some(title.as_str()));
            prop_assert_eq!(stored.project_id, t.project_id);
            prop_assert_eq!(stored.section_id, t.section_id);
        }
    }

    #[test]
    fn all_orders_chronologically_across_fractional_widths_and_ties_by_id() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);

        let mut whole = Task::new("whole", ts(1)).unwrap();
        whole.created_at = "2026-01-01T10:00:00Z".parse().unwrap();
        let mut half = Task::new("half", ts(1)).unwrap();
        half.created_at = "2026-01-01T10:00:00.500Z".parse().unwrap();
        let mut twelfth = Task::new("twelfth", ts(1)).unwrap();
        twelfth.created_at = "2026-01-01T10:00:00.12Z".parse().unwrap();
        let mut twelfth_precise = Task::new("twelfth-precise", ts(1)).unwrap();
        twelfth_precise.created_at = "2026-01-01T10:00:00.1205Z".parse().unwrap();
        let mut half_tie = Task::new("half-tie", ts(1)).unwrap();
        half_tie.created_at = "2026-01-01T10:00:00.500Z".parse().unwrap();
        let mut twelfth_tie = Task::new("twelfth-tie", ts(1)).unwrap();
        twelfth_tie.created_at = "2026-01-01T10:00:00.12Z".parse().unwrap();

        // Insert out of order; `all()` must sort by instant, then id.
        for task in [
            &half_tie,
            &twelfth_precise,
            &whole,
            &twelfth_tie,
            &half,
            &twelfth,
        ] {
            store.insert(task).unwrap();
        }

        let expected = [
            whole.id,
            twelfth.id,
            twelfth_tie.id,
            twelfth_precise.id,
            half.id,
            half_tie.id,
        ];
        let actual: Vec<_> = store.all().unwrap().iter().map(|task| task.id).collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn update_rewrites_every_mutable_column_and_clears_options() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let project = Project::new("Work", ts(1)).unwrap();
        store.insert_project(&project).unwrap();
        let section = Section::new(project.id, "Now", 0).unwrap();
        store.insert_section(&section).unwrap();
        let person = Person::new("Priya", None, ts(1)).unwrap();
        store.insert_person(&person).unwrap();
        let mut t = Task::new("before", ts(1)).unwrap();
        t.notes = Some("note".into());
        t.state = State::Active;
        t.priority = Priority::P1;
        t.kind = Kind::Deep;
        t.project_id = Some(project.id);
        t.section_id = Some(section.id);
        t.due_on = Some(date(2026, 1, 2));
        t.deadline_on = Some(date(2026, 2, 3));
        t.estimate_min = Some(45);
        t.snooze_until = Some(ts(100));
        t.started_at = Some(ts(2));
        t.completed_at = Some(ts(3));
        t.dropped_at = Some(ts(4));
        t.updated_at = ts(5);
        store.insert(&t).unwrap();

        let mut changed = t.clone();
        changed.title = "after".into();
        changed.notes = None;
        changed.state = State::Waiting;
        changed.assignee_id = Some(person.id);
        changed.delegated_at = Some(ts(6));
        changed.chase_on = Some(date(2026, 1, 3));
        changed.priority = Priority::P4;
        changed.kind = Kind::Admin;
        changed.project_id = None;
        changed.section_id = None;
        changed.due_on = None;
        changed.deadline_on = None;
        changed.estimate_min = None;
        changed.snooze_until = None;
        changed.started_at = None;
        changed.completed_at = None;
        changed.dropped_at = None;
        changed.created_at = ts(9);
        changed.updated_at = ts(10);
        store.update(&changed).unwrap();

        assert_eq!(store.get(&t.id).unwrap(), Some(changed));
    }

    #[test]
    fn updating_a_missing_task_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let t = Task::new("ghost", ts(1)).unwrap();
        let err = store.update(&t).unwrap_err();
        assert!(
            matches!(&err, SinkError::Backend(message) if message.contains("no row with id")),
            "unexpected error: {err:?}"
        );
        assert_eq!(store.all().unwrap(), Vec::new());
    }

    #[test]
    fn a_malformed_state_is_a_corrupt_column_error() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let id = tally_core::TaskId::new();
        store
            .conn
            .execute(
                "INSERT INTO tasks (id,title,state,priority,kind,created_at,updated_at) \
                 VALUES (?1,'x','bogus',4,2,'1970-01-01T00:00:00Z','1970-01-01T00:00:00Z')",
                [id.to_string()],
            )
            .unwrap();
        assert!(matches!(
            store.get(&id),
            Err(StoreError::Corrupt { column: "state" })
        ));
    }

    #[test]
    fn a_malformed_timestamp_is_a_corrupt_column_error() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let id = tally_core::TaskId::new();
        store
            .conn
            .execute(
                "INSERT INTO tasks (id,title,state,priority,kind,created_at,updated_at) \
                 VALUES (?1,'x','inbox',4,2,'yesterday','1970-01-01T00:00:00Z')",
                [id.to_string()],
            )
            .unwrap();
        assert!(matches!(
            store.get(&id),
            Err(StoreError::Corrupt {
                column: "created_at"
            })
        ));
    }

    #[test]
    fn stores_pinned_discriminants_and_text_formats() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let mut t = Task::new("pinned", ts(1)).unwrap();
        t.priority = Priority::P1;
        t.kind = Kind::Deep;
        t.state = State::Done;
        t.due_on = Some(date(2026, 12, 1));
        store.insert(&t).unwrap();

        let (priority, kind, state, due_on, created_at): (i64, i64, String, String, String) = store
            .conn
            .query_row(
                "SELECT priority, kind, state, due_on, created_at FROM tasks WHERE id = ?1",
                [t.id.to_string()],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!((priority, kind), (1, 0));
        assert_eq!(state, "done");
        assert_eq!(due_on, "2026-12-01");
        assert_eq!(created_at, ts(1).to_string());
    }

    #[test]
    fn task_store_reads_the_event_log() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let event = Event {
            id: tally_core::TaskId::new().into(),
            task_id: None,
            kind: EventKind::Captured,
            at: ts(1),
            reason: None,
            before: None,
            after: None,
        };
        store.append(&event).unwrap();
        assert_eq!(store.events().unwrap(), vec![event]);
    }

    fn block(start_min: u16, end_min: u16) -> Block {
        Block::new(
            date(2026, 12, 1),
            start_min,
            end_min,
            BlockKind::Deep,
            Flexibility::Flexible,
            ts(1),
        )
        .unwrap()
    }

    #[test]
    fn round_trips_activation_plan_and_planned_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let b = block(540, 660);
        store.insert_block(&b).unwrap();

        let mut t = Task::new("planned", ts(1)).unwrap();
        t.activated_at = Some(ts(2));
        t.plan(Some(b.id), Some(3), ts(3));
        store.insert(&t).unwrap();

        assert_eq!(store.get(&t.id).unwrap(), Some(t));
    }

    #[test]
    fn plan_columns_are_written_in_their_pinned_formats() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let b = block(540, 660);
        store.insert_block(&b).unwrap();
        let mut t = Task::new("planned", ts(1)).unwrap();
        t.activated_at = Some(ts(2));
        t.plan(Some(b.id), Some(5), ts(3));
        store.insert(&t).unwrap();

        let (block_id, planned_order, activated_at): (String, i64, String) = store
            .conn
            .query_row(
                "SELECT block_id, planned_order, activated_at FROM tasks WHERE id = ?1",
                [t.id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(block_id, b.id.to_string());
        assert_eq!(planned_order, 5);
        assert_eq!(activated_at, ts(2).to_string());
    }

    #[test]
    fn tasks_in_block_order_by_planned_order_then_id_with_unordered_last() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let b = block(540, 660);
        let other = block(700, 760);
        store.insert_block(&b).unwrap();
        store.insert_block(&other).unwrap();

        let mut second = Task::new("second", ts(1)).unwrap();
        second.plan(Some(b.id), Some(2), ts(1));
        let mut first = Task::new("first", ts(1)).unwrap();
        first.plan(Some(b.id), Some(0), ts(1));
        let mut unordered = Task::new("unordered", ts(1)).unwrap();
        unordered.plan(Some(b.id), None, ts(1));
        let mut elsewhere = Task::new("elsewhere", ts(1)).unwrap();
        elsewhere.plan(Some(other.id), Some(0), ts(1));

        for task in [&second, &unordered, &elsewhere, &first] {
            store.insert(task).unwrap();
        }

        let ids: Vec<_> = store
            .tasks_in_block(b.id)
            .unwrap()
            .iter()
            .map(|task| task.id)
            .collect();
        assert_eq!(ids, vec![first.id, second.id, unordered.id]);
        assert_eq!(store.tasks_in_block(other.id).unwrap(), vec![elsewhere]);
    }

    #[test]
    fn update_rewrites_and_clears_the_plan_columns() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let old = block(540, 660);
        let new = block(700, 760);
        store.insert_block(&old).unwrap();
        store.insert_block(&new).unwrap();
        let mut t = Task::new("planned", ts(1)).unwrap();
        t.plan(Some(old.id), Some(0), ts(1));
        store.insert(&t).unwrap();

        let mut moved = t.clone();
        moved.plan(Some(new.id), Some(1), ts(2));
        store.update(&moved).unwrap();
        assert_eq!(store.get(&t.id).unwrap(), Some(moved.clone()));

        let mut cleared = moved.clone();
        cleared.plan(None, None, ts(3));
        store.update(&cleared).unwrap();
        assert_eq!(store.get(&t.id).unwrap(), Some(cleared));
    }

    #[test]
    fn an_order_without_a_block_is_refused_and_leaves_no_row() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let mut t = Task::new("unmoored", ts(1)).unwrap();
        t.planned_order = Some(1);
        let err = store.insert(&t).unwrap_err();
        assert!(
            matches!(&err, SinkError::Backend(message) if message.contains("planned order")),
            "unexpected error: {err:?}"
        );
        assert_eq!(store.all().unwrap(), Vec::new());
    }

    #[test]
    fn a_malformed_block_id_is_a_corrupt_column_error() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let id = tally_core::TaskId::new();
        store
            .conn
            .execute_batch("PRAGMA foreign_keys = OFF")
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO tasks (id,title,state,priority,kind,created_at,updated_at,block_id) \
                 VALUES (?1,'x','inbox',4,2,'1970-01-01T00:00:00Z','1970-01-01T00:00:00Z','nope')",
                [id.to_string()],
            )
            .unwrap();
        assert!(matches!(
            store.get(&id),
            Err(StoreError::Corrupt { column: "block_id" })
        ));
    }

    #[test]
    fn a_malformed_planned_order_is_a_corrupt_column_error() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let id = tally_core::TaskId::new();
        store
            .conn
            .execute(
                "INSERT INTO tasks (id,title,state,priority,kind,created_at,updated_at,planned_order) \
                 VALUES (?1,'x','inbox',4,2,'1970-01-01T00:00:00Z','1970-01-01T00:00:00Z',-1)",
                [id.to_string()],
            )
            .unwrap();
        assert!(matches!(
            store.get(&id),
            Err(StoreError::Corrupt {
                column: "planned_order"
            })
        ));
    }

    #[test]
    fn a_failure_after_the_temp_copy_removes_it_and_writes_no_backup() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        store.fail_backup_after_temp();
        let dest = dir.path().join("Backups").join("tally-20261201-080000.db");

        let err = store.backup_to(&dest).unwrap_err();

        assert!(
            matches!(err, StoreError::Io(_)),
            "unexpected error: {err:?}"
        );
        assert!(
            !dest.exists(),
            "a failed backup must not leave the final file"
        );
        assert!(
            !backup_temp_path(&dest).exists(),
            "a failed backup must remove its temp copy"
        );
    }

    #[test]
    fn an_unresolvable_destination_is_refused_before_a_copy() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);

        assert!(matches!(
            store.backup_to(&dir.path().join("Backups").join("..")),
            Err(StoreError::BackupInvalidTarget)
        ));
        assert!(matches!(
            store.backup_to(Path::new("")),
            Err(StoreError::BackupInvalidTarget)
        ));
    }
}

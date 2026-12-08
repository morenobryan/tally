//! Numbered schema migrations.
//!
//! `MIGRATIONS[n - 1]` upgrades the database from version `n - 1` to `n`.
//! `PRAGMA user_version` records the applied version. A migration that has
//! shipped is never edited; append a new one instead, because an existing
//! database will never run an older entry twice.
//!
//! # Version 1
//!
//! Tasks keep their storage discriminants: `priority` is `1..=4` for
//! `P1..=P4`, and `kind` is `0` for `Deep`, `1` for `Reactive`, and `2` for
//! `Admin`. Dates are `YYYY-MM-DD` text, timestamps are RFC 3339 text, and
//! nulls mean "not set".
//!
//! # Version 2
//!
//! Adds projects, sections, persons, and key/value settings. Each entity row
//! stores `name_folded`, the Unicode `to_lowercase` form computed in Rust (not
//! full case folding); unique indexes on that column make names
//! case-insensitive for the lowercase forms, section names are unique within
//! their project, and a partial unique index leaves archived project names
//! reusable. Tasks gain nullable `project_id` and `section_id` references with
//! indexes for list filters. Timestamps stay RFC 3339 text, optional values
//! stay `NULL`, and the settings table stores opaque strings.
//!
//! # Version 3
//!
//! Adds day blocks, the weekday template, and the held lane. Block and
//! template kinds and flexibilities store Task 1's integer discriminants;
//! times are minutes from local midnight, dates are `YYYY-MM-DD`, and
//! instants are RFC 3339. Tasks gain nullable `block_id`, `planned_order`, and
//! `activated_at`. A task's planned order is meaningless without a block, and
//! blocks on the same date may not share a minute; both rules are enforced by
//! the repository inside its write transactions.
//!
//! # Version 4
//!
//! Adds the undo journal. Each row stores one entry's typed inverse and forward
//! operations as JSON, ordered by `seq`; `undone` marks an entry that currently
//! sits on the redo side. The store prunes entries beyond the newest 50 when a
//! new one is pushed, so the journal cannot grow without bound.
//!
//! # Version 6
//!
//! Adds folders, one display level above projects, plus an optional `icon`
//! column on folders, projects, and sections. A folder name is a display name:
//! spaces are allowed, and `name_folded` keeps names unique ignoring case.
//! `projects.folder_id` is nullable and a project belongs to at most one
//! folder; deleting a folder unfiles its projects rather than deleting them.
//! Icons store `NULL` or `tabler:<slug>`; the app resolves unknown slugs to no
//! glyph.
//!
//! # Version 5
//!
//! Adds delegation: `assignee_id` references `persons(id)`, `delegated_at` is
//! the RFC 3339 instant of the most recent delegation, and `chase_on` is the
//! local civil chase date. Rows written before delegation existed start with
//! all three `NULL`. Waiting now requires an assignee (R10), so a legacy
//! `waiting` row without one becomes `active`; its `started_at` is kept and its
//! delegation fields stay empty. This normalization is a schema repair: it
//! writes no audit event and preserves every stored event unchanged.
//! `tasks_chase` indexes the chase date for the derived chase lane.

//!
//! # Version 7
//!
//! Adds `projects.position`, the sidebar's manual order: one sequence across
//! every project (archived ones keep theirs), and inside a folder projects
//! follow it. Existing projects are numbered by name, the order the sidebar
//! showed before, so an upgrade changes nothing on screen.

//!
//! # Version 8
//!
//! Adds recurring tasks: `recur_rule` (canonical rule text), `recur_anchor`
//! (civil date), `series_id` (the first copy's task id), the preferred block
//! (`pref_block_start_min` minutes after midnight and `pref_block_kind`, the
//! lowercase block kind name) and `pref_block_offered_on` (civil date). Every
//! column is nullable and existing rows start with all of them `NULL`.

//!
//! # Version 9
//!
//! Adds `due_hold_checked_on` (civil date): the day a recurring copy that had
//! fallen due was checked against the auto-hold rule at launch or midnight,
//! so it is checked once. Nullable; existing rows start `NULL` and are checked
//! at the next launch.

/// Upgrades indexed by target version, starting at 1.
// `pub(crate)` is the widest visibility that is useful here: the module is
// private, so `pub` would only widen the crate's public API by accident.
#[allow(clippy::redundant_pub_crate)]
pub(crate) const MIGRATIONS: &[&str] = &[
    r"
CREATE TABLE tasks (
  id TEXT PRIMARY KEY, title TEXT NOT NULL, notes TEXT,
  state TEXT NOT NULL, priority INTEGER NOT NULL, kind INTEGER NOT NULL,
  due_on TEXT, deadline_on TEXT, estimate_min INTEGER, snooze_until TEXT,
  started_at TEXT, completed_at TEXT, dropped_at TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);
CREATE INDEX tasks_state ON tasks(state);
CREATE INDEX tasks_due ON tasks(due_on);
CREATE TABLE events (
  id TEXT PRIMARY KEY, task_id TEXT, kind TEXT NOT NULL, at TEXT NOT NULL,
  reason TEXT, before_json TEXT, after_json TEXT
);
",
    r"
CREATE TABLE projects (id TEXT PRIMARY KEY, name TEXT NOT NULL, name_folded TEXT NOT NULL,
  color TEXT, archived_at TEXT, created_at TEXT NOT NULL);
CREATE UNIQUE INDEX projects_name_unique ON projects(name_folded) WHERE archived_at IS NULL;
CREATE TABLE sections (id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id),
  name TEXT NOT NULL, name_folded TEXT NOT NULL, position INTEGER NOT NULL);
CREATE UNIQUE INDEX sections_name_unique ON sections(project_id, name_folded);
CREATE TABLE persons (id TEXT PRIMARY KEY, name TEXT NOT NULL, name_folded TEXT NOT NULL,
  handle TEXT, notes TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE UNIQUE INDEX persons_name_unique ON persons(name_folded);
ALTER TABLE tasks ADD COLUMN project_id TEXT REFERENCES projects(id);
ALTER TABLE tasks ADD COLUMN section_id TEXT REFERENCES sections(id);
CREATE INDEX tasks_project_id ON tasks(project_id);
CREATE INDEX tasks_section_id ON tasks(section_id);
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
",
    r"
CREATE TABLE blocks (id TEXT PRIMARY KEY, date TEXT NOT NULL, start_min INTEGER NOT NULL,
  end_min INTEGER NOT NULL, kind INTEGER NOT NULL, project_id TEXT REFERENCES projects(id),
  section_id TEXT REFERENCES sections(id), flexibility INTEGER NOT NULL, note TEXT,
  created_at TEXT NOT NULL);
CREATE INDEX blocks_date ON blocks(date);
CREATE TABLE day_templates (weekday INTEGER NOT NULL, position INTEGER NOT NULL,
  start_min INTEGER NOT NULL, end_min INTEGER NOT NULL, kind INTEGER NOT NULL,
  flexibility INTEGER NOT NULL, PRIMARY KEY (weekday, position));
CREATE TABLE held_items (id TEXT PRIMARY KEY, task_id TEXT NOT NULL, arrived_at TEXT NOT NULL,
  expires_at TEXT NOT NULL, proposed_action TEXT NOT NULL, created_at TEXT NOT NULL);
ALTER TABLE tasks ADD COLUMN activated_at TEXT;
ALTER TABLE tasks ADD COLUMN block_id TEXT REFERENCES blocks(id);
ALTER TABLE tasks ADD COLUMN planned_order INTEGER;
CREATE INDEX tasks_block ON tasks(block_id);
",
    r"
CREATE TABLE undo_log (
  id TEXT PRIMARY KEY, seq INTEGER NOT NULL, at TEXT NOT NULL, label TEXT NOT NULL,
  undo_json TEXT NOT NULL, redo_json TEXT NOT NULL, undone INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX undo_seq ON undo_log(seq DESC);
",
    r"
ALTER TABLE tasks ADD COLUMN assignee_id TEXT REFERENCES persons(id);
ALTER TABLE tasks ADD COLUMN delegated_at TEXT;
ALTER TABLE tasks ADD COLUMN chase_on TEXT;
CREATE INDEX tasks_chase ON tasks(chase_on);
UPDATE tasks SET state = 'active', assignee_id = NULL, delegated_at = NULL, chase_on = NULL
  WHERE state = 'waiting' AND assignee_id IS NULL;
",
    r"
CREATE TABLE folders (
  id TEXT PRIMARY KEY, name TEXT NOT NULL, name_folded TEXT NOT NULL,
  icon TEXT, position INTEGER NOT NULL, created_at TEXT NOT NULL
);
CREATE UNIQUE INDEX folders_name_unique ON folders(name_folded);
ALTER TABLE projects ADD COLUMN folder_id TEXT REFERENCES folders(id);
ALTER TABLE projects ADD COLUMN icon TEXT;
ALTER TABLE sections ADD COLUMN icon TEXT;
CREATE INDEX projects_folder_id ON projects(folder_id);
",
    r"
ALTER TABLE projects ADD COLUMN position INTEGER NOT NULL DEFAULT 0;
UPDATE projects SET position = (
  SELECT COUNT(*) FROM projects AS other
  WHERE other.name_folded < projects.name_folded
     OR (other.name_folded = projects.name_folded AND other.id < projects.id)
);
",
    r"
ALTER TABLE tasks ADD COLUMN recur_rule TEXT;
ALTER TABLE tasks ADD COLUMN recur_anchor TEXT;
ALTER TABLE tasks ADD COLUMN series_id TEXT;
ALTER TABLE tasks ADD COLUMN pref_block_start_min INTEGER;
ALTER TABLE tasks ADD COLUMN pref_block_kind TEXT;
ALTER TABLE tasks ADD COLUMN pref_block_offered_on TEXT;
",
    r"
ALTER TABLE tasks ADD COLUMN due_hold_checked_on TEXT;
",
];

#[cfg(test)]
mod tests {
    use super::MIGRATIONS;

    #[test]
    fn version_seven_numbers_existing_projects_by_name() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        for migration in &MIGRATIONS[..6] {
            conn.execute_batch(migration).unwrap();
        }
        for row in [["01C", "garden"], ["01A", "work"], ["01B", "admin"]] {
            conn.execute(
                "INSERT INTO projects (id, name, name_folded, created_at) \
                 VALUES (?1, ?2, ?2, '2026-01-01T00:00:00Z')",
                row,
            )
            .unwrap();
        }
        conn.execute_batch(MIGRATIONS[6]).unwrap();
        let mut stmt = conn
            .prepare("SELECT name, position FROM projects ORDER BY position")
            .unwrap();
        let rows: Vec<(String, i64)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            rows,
            [
                ("admin".into(), 0),
                ("garden".into(), 1),
                ("work".into(), 2)
            ]
        );
    }

    #[test]
    fn version_nine_adds_a_nullable_due_hold_marker() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v8.db");
        let key = [0x06u8; 32];
        {
            // Build a vault at schema 8 by applying only the first eight steps.
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(&format!("PRAGMA key = \"x'{}'\";", "06".repeat(32)))
                .unwrap();
            for migration in &MIGRATIONS[..8] {
                conn.execute_batch(migration).unwrap();
            }
            conn.pragma_update(None, "user_version", 8).unwrap();
            conn.execute(
                "INSERT INTO tasks (id, title, state, priority, kind, created_at, updated_at, \
                 recur_rule, recur_anchor, pref_block_offered_on) \
                 VALUES ('01ARZ3NDEKTSV4RRFFQ69G5FAV', 'chore', 'active', 4, 2, \
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 'd:3', '2026-12-08', \
                 '2026-12-08')",
                [],
            )
            .unwrap();
        }
        let store = crate::TaskStore::open(&path, &key).unwrap();
        assert_eq!(store.schema_version().unwrap(), 9);
        let tasks = store.all().unwrap();
        assert_eq!(tasks.len(), 1);
        let task = &tasks[0];
        assert_eq!(task.due_hold_checked_on, None);
        assert_eq!(task.recurrence, Some(tally_core::Recurrence::EveryDays(3)));
        assert_eq!(
            task.pref_block_offered_on,
            Some(tally_core::test_support::date(2026, 12, 8)),
            "older columns survive"
        );
    }

    #[test]
    fn version_eight_adds_nullable_recurrence_columns() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v7.db");
        let key = [0x05u8; 32];
        {
            // Build a vault at schema 7 by applying only the first seven steps.
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(&format!("PRAGMA key = \"x'{}'\";", "05".repeat(32)))
                .unwrap();
            for migration in &MIGRATIONS[..7] {
                conn.execute_batch(migration).unwrap();
            }
            conn.pragma_update(None, "user_version", 7).unwrap();
            conn.execute(
                "INSERT INTO tasks (id, title, state, priority, kind, created_at, updated_at) \
                 VALUES ('01ARZ3NDEKTSV4RRFFQ69G5FAV', 'old', 'inbox', 4, 2, \
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                [],
            )
            .unwrap();
        }
        let store = crate::TaskStore::open(&path, &key).unwrap();
        assert_eq!(store.schema_version().unwrap(), 9);
        let tasks = store.all().unwrap();
        assert_eq!(tasks.len(), 1);
        let task = &tasks[0];
        assert_eq!(task.recurrence, None);
        assert_eq!(task.recur_anchor, None);
        assert_eq!(task.series_id, None);
        assert_eq!(task.pref_block, None);
        assert_eq!(task.pref_block_offered_on, None);
    }
}

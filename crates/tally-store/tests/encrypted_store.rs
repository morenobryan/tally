//! The encrypted store's public surface, exercised against real files.
//!
//! These are integration tests, so they cannot use the crate's `cfg(test)`
//! lint relaxations; allow the test-only conveniences here instead.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::type_complexity
)]

use std::os::unix::fs::PermissionsExt as _;

use jiff::civil::Weekday;
use tally_core::test_support::{FixedClock, date, ts_within};
use tally_core::{
    Block, BlockKind, Change, Command, Controller, ControllerSeed, Event, EventKind, Flexibility,
    HeldId, HeldItem, HeldResolution, Kind, LocalDate, Person, PersonId, PreferredBlock, Priority,
    Project, ProposedAction, Recurrence, Section, SinkError, State, Task, TaskId, TaskSink,
    Timestamp, UndoEntry, UndoId, UndoOp, WipCap, default_template, settings_key,
};
use tally_store::{
    KeyError, KeyProvider, StaticKeyProvider, StoreError, TaskStore, VaultLock, open, resolve_key,
};

fn ts(millis: i64) -> Timestamp {
    Timestamp::from_millisecond(millis).unwrap()
}

/// Raw version-1 schema, copied here on purpose: a migration test must build
/// the old shape from the historical DDL, not from the code being migrated
/// (R9). This helper never touches a user database.
const V1_SCHEMA: &str = "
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
";

/// Opens a keyed version-1 (v0) database with the historical schema and no rows.
fn create_v0_database(path: &std::path::Path) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open(path).unwrap();
    let key = "04".repeat(32);
    conn.execute_batch(&format!("PRAGMA key = \"x'{key}'\";"))
        .unwrap();
    conn.execute_batch(V1_SCHEMA).unwrap();
    conn
}

/// Builds the minimal one-task, one-event v0 fixture.
fn create_v0_fixture(path: &std::path::Path) {
    let conn = create_v0_database(path);
    conn.execute_batch(
        "INSERT INTO tasks (id, title, state, priority, kind, created_at, updated_at)
           VALUES ('01ARZ3NDEKTSV4RRFFQ69G5FAV', 'synthetic v1 task', 'inbox', 4, 2,
                   '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
         INSERT INTO events (id, task_id, kind, at)
           VALUES ('01ARZ3NDEKTSV4RRFFQ69G5FAW', '01ARZ3NDEKTSV4RRFFQ69G5FAV',
                   'captured', '2026-01-01T00:00:00Z');
         PRAGMA user_version = 1;",
    )
    .unwrap();
}

/// Builds a realistic v0 vault: varied task states, Unicode notes, a snooze, an
/// unstarted waiting task, and only the four event kinds that v0 could write
/// (`captured`, `completed`, `dropped`, `snoozed`). Raw SQL only, so the
/// fixture cannot lean on the code under test. Newer `started`, `triaged`, and
/// entity events belong to the v2 round-trip test.
fn create_v0_rich_fixture(path: &std::path::Path) {
    use rusqlite::params;

    let conn = create_v0_database(path);
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            "01ARZ3NDEKTSV4RRFFQ69G5FAV",
            "Plan the 日本語 offsite 🎌",
            "Line one\nLine two — emoji 👨‍👩‍👧‍👦 and accents é",
            "inbox",
            2,
            0,
            "2026-05-01",
            "2026-05-03",
            90,
            None::<String>,
            None::<String>,
            None::<String>,
            None::<String>,
            "2026-01-02T03:04:05Z",
            "2026-01-02T03:04:06Z",
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            "01ARZ3NDEKTSV4RRFFQ69G5FAW",
            "Waiting on Priya",
            None::<String>,
            "active",
            1,
            1,
            None::<String>,
            None::<String>,
            15,
            "2026-06-01T09:00:00Z",
            "2026-01-03T08:00:00Z",
            None::<String>,
            None::<String>,
            "2026-01-03T07:00:00Z",
            "2026-01-03T08:30:00Z",
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            "01ARZ3NDEKTSV4RRFFQ69G5FAX",
            "Waiting, not started",
            None::<String>,
            "waiting",
            3,
            2,
            "2026-05-04",
            None::<String>,
            None::<i64>,
            None::<String>,
            None::<String>,
            None::<String>,
            None::<String>,
            "2026-01-04T09:00:00Z",
            "2026-01-04T09:00:00Z",
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            "01ARZ3NDEKTSV4RRFFQ69G5FAY",
            "Finished thing",
            None::<String>,
            "done",
            4,
            2,
            None::<String>,
            None::<String>,
            None::<i64>,
            None::<String>,
            "2026-01-05T10:30:00Z",
            "2026-01-05T12:00:00Z",
            None::<String>,
            "2026-01-05T10:00:00Z",
            "2026-01-05T12:00:00Z",
        ],
    )
    .unwrap();

    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            "01ARZ3NDEKTSV4RRFFQ69G5FAZ",
            "Dropped thing",
            None::<String>,
            "dropped",
            3,
            1,
            None::<String>,
            None::<String>,
            None::<i64>,
            None::<String>,
            None::<String>,
            None::<String>,
            "2026-01-06T11:00:00Z",
            "2026-01-06T10:00:00Z",
            "2026-01-06T11:00:00Z",
        ],
    )
    .unwrap();

    let events: [(
        &str,
        &str,
        &str,
        &str,
        Option<&str>,
        Option<&str>,
        Option<&str>,
    ); 4] = [
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FB0",
            "01ARZ3NDEKTSV4RRFFQ69G5FAV",
            "captured",
            "2026-01-02T03:04:05Z",
            None,
            None,
            Some(r#"{"state":"inbox","priority":"P4"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FB2",
            "01ARZ3NDEKTSV4RRFFQ69G5FAW",
            "snoozed",
            "2026-01-03T08:30:00Z",
            Some("until later"),
            Some(r#"{"snooze_until":null}"#),
            Some(r#"{"snooze_until":"2026-06-01T09:00:00Z"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FB4",
            "01ARZ3NDEKTSV4RRFFQ69G5FAY",
            "completed",
            "2026-01-05T12:00:00Z",
            None,
            Some(r#"{"state":"active"}"#),
            Some(r#"{"state":"done","completed_at":"2026-01-05T12:00:00Z"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FB5",
            "01ARZ3NDEKTSV4RRFFQ69G5FAZ",
            "dropped",
            "2026-01-06T11:00:00Z",
            None,
            Some(r#"{"state":"waiting"}"#),
            Some(r#"{"state":"dropped","dropped_at":"2026-01-06T11:00:00Z"}"#),
        ),
    ];
    for (id, task_id, kind, at, reason, before, after) in events {
        conn.execute(
            "INSERT INTO events (id, task_id, kind, at, reason, before_json, after_json) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, task_id, kind, at, reason, before, after],
        )
        .unwrap();
    }
    conn.execute_batch("PRAGMA user_version = 1;").unwrap();
}

/// Historical version-2 additions, copied from the shipped v2 DDL. Combined
/// with [`V1_SCHEMA`], this builds the shape a v2 binary left on disk.
const V2_ADDITIONS: &str = "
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
";

/// Historical version-3 additions, copied from the shipped v3 DDL. Combined
/// with [`V1_SCHEMA`] and [`V2_ADDITIONS`], this builds the shape a v3 binary
/// left on disk.
const V3_ADDITIONS: &str = "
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
";

/// Historical version-4 additions, copied from the shipped v4 DDL. Combined
/// with [`V1_SCHEMA`], [`V2_ADDITIONS`], and [`V3_ADDITIONS`], this builds the
/// shape a v4 binary left on disk.
const V4_ADDITIONS: &str = "
CREATE TABLE undo_log (
  id TEXT PRIMARY KEY, seq INTEGER NOT NULL, at TEXT NOT NULL, label TEXT NOT NULL,
  undo_json TEXT NOT NULL, redo_json TEXT NOT NULL, undone INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX undo_seq ON undo_log(seq DESC);
";

/// Builds a realistic v2 vault: five tasks across the v0 states and kinds,
/// Unicode notes, a snooze, a waiting task, finished and dropped work, the v1
/// and v2 event kinds, two projects (one archived), two sections, two people,
/// and a persisted WIP cap. Raw SQL only: the migration test never copies a
/// user database or leans on the code under test.
fn create_v2_fixture(path: &std::path::Path) {
    use rusqlite::params;

    let conn = create_v0_database(path);
    conn.execute_batch(V2_ADDITIONS).unwrap();
    conn.execute(
        "INSERT INTO projects (id, name, name_folded, color, archived_at, created_at) \
         VALUES (?1, 'Work', 'work', '#3355ff', NULL, '2026-01-01T00:00:00Z')",
        ["01ARZ3NDEKTSV4RRFFQ69G5FB1"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO projects (id, name, name_folded, color, archived_at, created_at) \
         VALUES (?1, 'Old', 'old', NULL, '2026-06-01T00:00:00Z', \
         '2026-01-01T00:20:00Z')",
        ["01ARZ3NDEKTSV4RRFFQ69G5FC1"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sections (id, project_id, name, name_folded, position) \
         VALUES (?1, ?2, 'Now', 'now', 0)",
        params!["01ARZ3NDEKTSV4RRFFQ69G5FB2", "01ARZ3NDEKTSV4RRFFQ69G5FB1"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sections (id, project_id, name, name_folded, position) \
         VALUES (?1, ?2, 'Later', 'later', 1)",
        params!["01ARZ3NDEKTSV4RRFFQ69G5FC2", "01ARZ3NDEKTSV4RRFFQ69G5FB1"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO persons (id, name, name_folded, handle, notes, created_at, updated_at) \
         VALUES (?1, 'Priya', 'priya', '@priya', NULL, '2026-01-01T00:00:00Z', \
         '2026-01-01T00:00:00Z')",
        ["01ARZ3NDEKTSV4RRFFQ69G5FB3"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO persons (id, name, name_folded, handle, notes, created_at, updated_at) \
         VALUES (?1, 'Élodie', 'élodie', NULL, 'design lead', '2026-01-01T00:10:00Z', \
         '2026-01-06T12:05:00Z')",
        ["01ARZ3NDEKTSV4RRFFQ69G5FC3"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at, \
         project_id, section_id) \
         VALUES (?1, ?2, ?3, 'active', 1, 0, '2026-05-01', '2026-05-03', 90, NULL, \
         '2026-01-02T04:00:00Z', NULL, NULL, '2026-01-02T03:04:05Z', \
         '2026-01-02T04:00:00Z', ?4, ?5)",
        params![
            "01ARZ3NDEKTSV4RRFFQ69G5FAV",
            "Plan the 日本語 offsite 🎌",
            "Line one\nLine two — emoji 👨‍👩‍👧‍👦 and accents é",
            "01ARZ3NDEKTSV4RRFFQ69G5FB1",
            "01ARZ3NDEKTSV4RRFFQ69G5FB2",
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at, \
         project_id, section_id) \
         VALUES (?1, 'Inbox thing', NULL, 'inbox', 4, 2, NULL, NULL, NULL, \
         '2026-06-01T09:00:00Z', NULL, NULL, NULL, '2026-01-03T07:00:00Z', \
         '2026-01-03T08:30:00Z', NULL, NULL)",
        ["01ARZ3NDEKTSV4RRFFQ69G5FAW"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at, \
         project_id, section_id) \
         VALUES (?1, 'Waiting on Priya', NULL, 'waiting', 2, 1, '2026-05-04', NULL, 15, NULL, \
         NULL, NULL, NULL, '2026-01-04T06:00:00Z', '2026-01-04T07:00:00Z', ?2, ?3)",
        params![
            "01ARZ3NDEKTSV4RRFFQ69G5FAX",
            "01ARZ3NDEKTSV4RRFFQ69G5FB1",
            "01ARZ3NDEKTSV4RRFFQ69G5FC2",
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at, \
         project_id, section_id) \
         VALUES (?1, 'Finished thing', NULL, 'done', 3, 2, NULL, NULL, 45, NULL, \
         '2026-01-05T10:30:00Z', '2026-01-05T12:00:00Z', NULL, '2026-01-05T10:00:00Z', \
         '2026-01-05T12:00:00Z', ?2, NULL)",
        params!["01ARZ3NDEKTSV4RRFFQ69G5FAY", "01ARZ3NDEKTSV4RRFFQ69G5FB1"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at, \
         project_id, section_id) \
         VALUES (?1, 'Dropped thing', NULL, 'dropped', 4, 0, NULL, NULL, NULL, NULL, \
         NULL, NULL, '2026-01-06T11:00:00Z', '2026-01-06T10:00:00Z', \
         '2026-01-06T11:00:00Z', NULL, NULL)",
        ["01ARZ3NDEKTSV4RRFFQ69G5FAZ"],
    )
    .unwrap();

    let events: [(
        &str,
        Option<&str>,
        &str,
        &str,
        Option<&str>,
        Option<&str>,
        Option<&str>,
    ); 16] = [
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FC5",
            None,
            "projectcreated",
            "2026-01-01T00:00:00Z",
            None,
            None,
            Some(r#"{"name":"Work"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FC6",
            None,
            "sectioncreated",
            "2026-01-01T00:05:00Z",
            None,
            None,
            Some(r#"{"name":"Now"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FC7",
            None,
            "personcreated",
            "2026-01-01T00:10:00Z",
            None,
            None,
            Some(r#"{"name":"Priya"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FC8",
            None,
            "projectcreated",
            "2026-01-01T00:20:00Z",
            None,
            None,
            Some(r#"{"name":"Old"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FB4",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            "captured",
            "2026-01-02T03:04:05Z",
            None,
            None,
            Some(r#"{"state":"inbox","priority":"P4"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FB6",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            "started",
            "2026-01-02T04:00:00Z",
            None,
            Some(r#"{"state":"active","started_at":null}"#),
            Some(r#"{"state":"active","started_at":"2026-01-02T04:00:00Z"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FB5",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAW"),
            "snoozed",
            "2026-01-03T08:30:00Z",
            Some("until later"),
            Some(r#"{"snooze_until":null}"#),
            Some(r#"{"snooze_until":"2026-06-01T09:00:00Z"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FB7",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAX"),
            "triaged",
            "2026-01-04T07:00:00Z",
            None,
            Some(r#"{"state":"inbox"}"#),
            Some(r#"{"state":"waiting"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FB8",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAY"),
            "completed",
            "2026-01-05T12:00:00Z",
            None,
            Some(r#"{"state":"active"}"#),
            Some(r#"{"state":"done","completed_at":"2026-01-05T12:00:00Z"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FB9",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAZ"),
            "dropped",
            "2026-01-06T11:00:00Z",
            None,
            Some(r#"{"state":"waiting"}"#),
            Some(r#"{"state":"dropped","dropped_at":"2026-01-06T11:00:00Z"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FBA",
            None,
            "settingchanged",
            "2026-01-06T12:00:00Z",
            None,
            None,
            Some(r#"{"key":"wip_cap","value":"5"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FC9",
            None,
            "personcreated",
            "2026-01-06T12:05:00Z",
            None,
            None,
            Some(r#"{"name":"Élodie"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FCA",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            "assigned",
            "2026-01-02T04:05:00Z",
            None,
            Some(r#"{"project_id":null,"section_id":null}"#),
            Some(
                r#"{"project_id":"01ARZ3NDEKTSV4RRFFQ69G5FB1","section_id":"01ARZ3NDEKTSV4RRFFQ69G5FB2"}"#,
            ),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FCB",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAX"),
            "prioritychanged",
            "2026-01-04T07:05:00Z",
            None,
            Some(r#"{"priority":"P2"}"#),
            Some(r#"{"priority":"P1"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FCC",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAX"),
            "duechanged",
            "2026-01-04T07:10:00Z",
            None,
            Some(r#"{"due_on":"2026-05-04"}"#),
            Some(r#"{"due_on":"2026-05-05"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FCD",
            None,
            "projectarchived",
            "2026-06-01T00:00:00Z",
            None,
            None,
            Some(r#"{"archived_at":"2026-06-01T00:00:00Z"}"#),
        ),
    ];
    for (id, task_id, kind, at, reason, before, after) in events {
        conn.execute(
            "INSERT INTO events (id, task_id, kind, at, reason, before_json, after_json) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, task_id, kind, at, reason, before, after],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, '5')",
        [settings_key()],
    )
    .unwrap();
    conn.execute_batch("PRAGMA user_version = 2;").unwrap();
}

/// Builds a synthetic superset of a v3 vault: two projects (one archived), two
/// sections, two people, two blocks, six tasks covering every state and every
/// plan field, two held rows, two weekday templates, two settings, and the
/// audit events a v3 binary could have written. Every row is decodable by the
/// shipped v3 schema, but some combinations (for example a theme setting) are
/// not reachable through the v2a UI. Raw SQL only, against the shipped v3 DDL,
/// so the migration test never leans on the code under test.
fn create_v3_fixture(path: &std::path::Path) {
    use rusqlite::params;

    let conn = create_v0_database(path);
    conn.execute_batch(V2_ADDITIONS).unwrap();
    conn.execute_batch(V3_ADDITIONS).unwrap();
    conn.execute(
        "INSERT INTO projects (id, name, name_folded, color, archived_at, created_at) \
         VALUES (?1, 'Work', 'work', '#3355ff', NULL, '2026-01-01T00:00:00Z')",
        ["01ARZ3NDEKTSV4RRFFQ69G5FB1"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO projects (id, name, name_folded, color, archived_at, created_at) \
         VALUES (?1, 'Old', 'old', NULL, '2026-06-01T00:00:00Z', \
         '2026-01-01T00:20:00Z')",
        ["01ARZ3NDEKTSV4RRFFQ69G5FC1"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sections (id, project_id, name, name_folded, position) \
         VALUES (?1, ?2, 'Now', 'now', 0)",
        params!["01ARZ3NDEKTSV4RRFFQ69G5FB2", "01ARZ3NDEKTSV4RRFFQ69G5FB1"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sections (id, project_id, name, name_folded, position) \
         VALUES (?1, ?2, 'Later', 'later', 1)",
        params!["01ARZ3NDEKTSV4RRFFQ69G5FC2", "01ARZ3NDEKTSV4RRFFQ69G5FB1"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO persons (id, name, name_folded, handle, notes, created_at, updated_at) \
         VALUES (?1, 'Priya', 'priya', '@priya', NULL, '2026-01-01T00:00:00Z', \
         '2026-01-01T00:00:00Z')",
        ["01ARZ3NDEKTSV4RRFFQ69G5FB3"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO persons (id, name, name_folded, handle, notes, created_at, updated_at) \
         VALUES (?1, 'Élodie', 'élodie', NULL, 'design lead', '2026-01-01T00:10:00Z', \
         '2026-01-06T12:05:00Z')",
        ["01ARZ3NDEKTSV4RRFFQ69G5FC3"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO blocks (id, date, start_min, end_min, kind, project_id, section_id, \
         flexibility, note, created_at) \
         VALUES (?1, '2026-12-01', 540, 660, 0, ?2, ?3, 0, 'deep work', \
         '2026-12-01T05:00:00Z')",
        params![
            "01ARZ3NDEKTSV4RRFFQ69G5FD1",
            "01ARZ3NDEKTSV4RRFFQ69G5FB1",
            "01ARZ3NDEKTSV4RRFFQ69G5FB2"
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO blocks (id, date, start_min, end_min, kind, project_id, section_id, \
         flexibility, note, created_at) \
         VALUES (?1, '2026-12-01', 660, 720, 2, NULL, NULL, 1, NULL, \
         '2026-12-01T06:00:00Z')",
        ["01ARZ3NDEKTSV4RRFFQ69G5FD2"],
    )
    .unwrap();
    // Planned, with every plan field set and Unicode notes.
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at, \
         project_id, section_id, activated_at, block_id, planned_order) \
         VALUES (?1, 'Migrated v3 task', ?2, 'active', 1, 0, '2026-12-02', NULL, 90, NULL, \
         NULL, NULL, NULL, '2026-12-01T06:00:00Z', '2026-12-01T08:00:00Z', ?3, ?4, \
         '2026-12-01T07:00:00Z', ?5, 0)",
        params![
            "01ARZ3NDEKTSV4RRFFQ69G5FAV",
            "Line one — 日本語 👨‍👩‍👧‍👦 and accents é",
            "01ARZ3NDEKTSV4RRFFQ69G5FB1",
            "01ARZ3NDEKTSV4RRFFQ69G5FB2",
            "01ARZ3NDEKTSV4RRFFQ69G5FD1",
        ],
    )
    .unwrap();
    // Inbox with a future snooze and no plan.
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at, \
         project_id, section_id, activated_at, block_id, planned_order) \
         VALUES (?1, 'Inbox thing', NULL, 'inbox', 4, 2, NULL, NULL, NULL, \
         '2026-12-02T09:00:00Z', NULL, NULL, NULL, '2026-12-01T06:10:00Z', \
         '2026-12-01T06:20:00Z', NULL, NULL, NULL, NULL, NULL)",
        ["01ARZ3NDEKTSV4RRFFQ69G5FAW"],
    )
    .unwrap();
    // Waiting, assigned to a project section, with a due date and estimate.
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at, \
         project_id, section_id, activated_at, block_id, planned_order) \
         VALUES (?1, 'Waiting on Priya', NULL, 'waiting', 2, 1, '2026-12-03', NULL, 15, NULL, \
         NULL, NULL, NULL, '2026-12-01T06:30:00Z', '2026-12-01T07:20:00Z', ?2, ?3, \
         NULL, NULL, NULL)",
        params![
            "01ARZ3NDEKTSV4RRFFQ69G5FAX",
            "01ARZ3NDEKTSV4RRFFQ69G5FB1",
            "01ARZ3NDEKTSV4RRFFQ69G5FC2",
        ],
    )
    .unwrap();
    // Done, with start and completion instants.
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at, \
         project_id, section_id, activated_at, block_id, planned_order) \
         VALUES (?1, 'Finished thing', NULL, 'done', 3, 2, NULL, NULL, 45, NULL, \
         '2026-11-30T10:30:00Z', '2026-11-30T12:00:00Z', NULL, '2026-11-30T10:00:00Z', \
         '2026-11-30T12:00:00Z', ?2, NULL, NULL, NULL, NULL)",
        params!["01ARZ3NDEKTSV4RRFFQ69G5FAY", "01ARZ3NDEKTSV4RRFFQ69G5FB1"],
    )
    .unwrap();
    // Dropped, with no project and no plan.
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at, \
         project_id, section_id, activated_at, block_id, planned_order) \
         VALUES (?1, 'Dropped thing', NULL, 'dropped', 4, 0, NULL, NULL, NULL, NULL, \
         NULL, NULL, '2026-11-30T13:00:00Z', '2026-11-30T12:30:00Z', \
         '2026-11-30T13:00:00Z', NULL, NULL, NULL, NULL, NULL)",
        ["01ARZ3NDEKTSV4RRFFQ69G5FAZ"],
    )
    .unwrap();
    // A second planned task in the other block, with a deadline and estimate.
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at, \
         project_id, section_id, activated_at, block_id, planned_order) \
         VALUES (?1, 'Second planned', NULL, 'active', 3, 2, NULL, '2026-12-04', 30, NULL, \
         NULL, NULL, NULL, '2026-12-01T06:40:00Z', '2026-12-01T07:25:00Z', ?2, NULL, \
         NULL, ?3, 0)",
        params![
            "01ARZ3NDEKTSV4RRFFQ69G5FBA",
            "01ARZ3NDEKTSV4RRFFQ69G5FB1",
            "01ARZ3NDEKTSV4RRFFQ69G5FD2",
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO held_items (id, task_id, arrived_at, expires_at, proposed_action, created_at) \
         VALUES (?1, ?2, '2026-12-01T08:05:00Z', '2026-12-01T08:35:00Z', 'swap', \
         '2026-12-01T08:05:00Z')",
        params!["01ARZ3NDEKTSV4RRFFQ69G5FE1", "01ARZ3NDEKTSV4RRFFQ69G5FAV"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO held_items (id, task_id, arrived_at, expires_at, proposed_action, created_at) \
         VALUES (?1, ?2, '2026-12-01T08:10:00Z', '2026-12-01T08:40:00Z', 'defer', \
         '2026-12-01T08:10:00Z')",
        params!["01ARZ3NDEKTSV4RRFFQ69G5FE2", "01ARZ3NDEKTSV4RRFFQ69G5FAX"],
    )
    .unwrap();
    let templates: [(i64, i64, i64, i64, i64, i64); 6] = [
        (1, 0, 540, 660, 0, 0),
        (1, 1, 660, 720, 1, 1),
        (1, 2, 780, 900, 0, 0),
        (1, 3, 900, 1020, 2, 1),
        (2, 0, 600, 660, 0, 0),
        (2, 1, 660, 720, 2, 1),
    ];
    for (weekday, position, start_min, end_min, kind, flexibility) in templates {
        conn.execute(
            "INSERT INTO day_templates (weekday, position, start_min, end_min, kind, flexibility) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![weekday, position, start_min, end_min, kind, flexibility],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('wip_cap', '5')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('theme', 'dark')",
        [],
    )
    .unwrap();

    let events: [(
        &str,
        Option<&str>,
        &str,
        &str,
        Option<&str>,
        Option<&str>,
        Option<&str>,
    ); 28] = [
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FC5",
            None,
            "projectcreated",
            "2026-01-01T00:00:00Z",
            None,
            None,
            Some(r#"{"name":"Work"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FC6",
            None,
            "sectioncreated",
            "2026-01-01T00:05:00Z",
            None,
            None,
            Some(r#"{"name":"Now"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FC7",
            None,
            "personcreated",
            "2026-01-01T00:10:00Z",
            None,
            None,
            Some(r#"{"name":"Priya"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FC9",
            None,
            "personcreated",
            "2026-01-01T00:15:00Z",
            None,
            None,
            Some(r#"{"name":"Élodie"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FC8",
            None,
            "projectcreated",
            "2026-01-01T00:20:00Z",
            None,
            None,
            Some(r#"{"name":"Old"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FCC",
            None,
            "projectarchived",
            "2026-06-01T00:00:00Z",
            None,
            None,
            Some(r#"{"archived_at":"2026-06-01T00:00:00Z"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FB8",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAY"),
            "completed",
            "2026-11-30T12:00:00Z",
            None,
            Some(r#"{"state":"active"}"#),
            Some(r#"{"state":"done","completed_at":"2026-11-30T12:00:00Z"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FB9",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAZ"),
            "dropped",
            "2026-11-30T13:00:00Z",
            None,
            Some(r#"{"state":"active"}"#),
            Some(r#"{"state":"dropped","dropped_at":"2026-11-30T13:00:00Z"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FCF",
            None,
            "block_created",
            "2026-12-01T05:00:00Z",
            None,
            None,
            Some(r#"{"date":"2026-12-01","start_min":540,"end_min":660}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FB4",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            "captured",
            "2026-12-01T06:00:00Z",
            None,
            None,
            Some(r#"{"state":"inbox","priority":"P4"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FD3",
            None,
            "block_created",
            "2026-12-01T06:00:00Z",
            None,
            None,
            Some(r#"{"date":"2026-12-01","start_min":660,"end_min":720}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FCA",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            "assigned",
            "2026-12-01T06:05:00Z",
            None,
            Some(r#"{"project_id":null,"section_id":null}"#),
            Some(
                r#"{"project_id":"01ARZ3NDEKTSV4RRFFQ69G5FB1","section_id":"01ARZ3NDEKTSV4RRFFQ69G5FB2"}"#,
            ),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FDA",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAW"),
            "snoozed",
            "2026-12-01T06:15:00Z",
            Some("until tomorrow"),
            Some(r#"{"snooze_until":null}"#),
            Some(r#"{"snooze_until":"2026-12-02T09:00:00Z"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FDC",
            None,
            "block_moved",
            "2026-12-01T06:30:00Z",
            None,
            Some(r#"{"start_min":600,"end_min":720}"#),
            Some(r#"{"start_min":540,"end_min":660}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FDD",
            None,
            "block_changed",
            "2026-12-01T06:35:00Z",
            None,
            Some(r#"{"kind":0,"flexibility":0}"#),
            Some(r#"{"kind":2,"flexibility":1}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FDE",
            None,
            "block_deleted",
            "2026-12-01T06:40:00Z",
            Some("replaced by a shorter block"),
            None,
            Some(r#"{"date":"2026-11-30","start_min":900,"end_min":960}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FB6",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            "started",
            "2026-12-01T07:00:00Z",
            None,
            Some(r#"{"state":"active","started_at":null}"#),
            Some(r#"{"state":"active","started_at":"2026-12-01T07:00:00Z"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FB7",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAX"),
            "triaged",
            "2026-12-01T07:05:00Z",
            None,
            Some(r#"{"state":"inbox"}"#),
            Some(r#"{"state":"waiting"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FCB",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAX"),
            "prioritychanged",
            "2026-12-01T07:10:00Z",
            None,
            Some(r#"{"priority":"P3"}"#),
            Some(r#"{"priority":"P2"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FCD",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAX"),
            "duechanged",
            "2026-12-01T07:15:00Z",
            None,
            Some(r#"{"due_on":null}"#),
            Some(r#"{"due_on":"2026-12-03"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FCE",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            "task_planned",
            "2026-12-01T07:20:00Z",
            None,
            Some(r#"{"block_id":null,"planned_order":null}"#),
            Some(r#"{"block_id":"01ARZ3NDEKTSV4RRFFQ69G5FD1","planned_order":0}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FDB",
            None,
            "plan_accepted",
            "2026-12-01T07:22:00Z",
            Some("accepted the morning plan"),
            None,
            Some(r#"{"assignments":2}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FF2",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FBA"),
            "task_planned",
            "2026-12-01T07:25:00Z",
            None,
            Some(r#"{"block_id":null,"planned_order":null}"#),
            Some(r#"{"block_id":"01ARZ3NDEKTSV4RRFFQ69G5FD2","planned_order":0}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FBA",
            None,
            "settingchanged",
            "2026-12-01T07:30:00Z",
            None,
            None,
            Some(r#"{"key":"wip_cap","value":"5"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FD4",
            None,
            "settingchanged",
            "2026-12-01T07:35:00Z",
            None,
            None,
            Some(r#"{"key":"theme","value":"dark"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FDF",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            "held_resolved",
            "2026-12-01T08:00:00Z",
            None,
            None,
            Some(r#"{"held_id":"01ARZ3NDEKTSV4RRFFQ69G5FE9","action":"dismiss"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FE3",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            "held_arrived",
            "2026-12-01T08:05:00Z",
            None,
            None,
            Some(r#"{"held_id":"01ARZ3NDEKTSV4RRFFQ69G5FE1","proposed_action":"swap"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FE4",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAX"),
            "held_arrived",
            "2026-12-01T08:10:00Z",
            None,
            None,
            Some(r#"{"held_id":"01ARZ3NDEKTSV4RRFFQ69G5FE2","proposed_action":"defer"}"#),
        ),
    ];
    for (id, task_id, kind, at, reason, before, after) in events {
        conn.execute(
            "INSERT INTO events (id, task_id, kind, at, reason, before_json, after_json) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, task_id, kind, at, reason, before, after],
        )
        .unwrap();
    }
    conn.execute_batch("PRAGMA user_version = 3;").unwrap();
}

/// Builds a small v4 vault from the shipped v4 DDL: one person, two tasks, two
/// events, and one undo entry. The waiting row predates delegation, so it has
/// no assignee and is the orphan the v5 migration must normalize.
fn create_v4_fixture(path: &std::path::Path) {
    use rusqlite::params;

    let conn = create_v0_database(path);
    conn.execute_batch(V2_ADDITIONS).unwrap();
    conn.execute_batch(V3_ADDITIONS).unwrap();
    conn.execute_batch(V4_ADDITIONS).unwrap();
    conn.execute(
        "INSERT INTO persons (id, name, name_folded, handle, notes, created_at, updated_at) \
         VALUES (?1, 'Priya', 'priya', '@priya', NULL, '2026-01-01T00:00:00Z', \
         '2026-01-01T00:00:00Z')",
        ["01ARZ3NDEKTSV4RRFFQ69G5FB3"],
    )
    .unwrap();
    // Waiting before delegation existed: no assignee, but work had started.
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at, \
         project_id, section_id, activated_at, block_id, planned_order) \
         VALUES (?1, 'Legacy waiting 日本語', 'kept notes 🎌', 'waiting', 1, 0, '2026-12-03', NULL, \
         30, NULL, '2026-11-28T09:00:00Z', NULL, NULL, '2026-12-01T06:00:00Z', \
         '2026-12-01T06:10:00Z', NULL, NULL, NULL, NULL, NULL)",
        ["01ARZ3NDEKTSV4RRFFQ69G5FAV"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at, \
         project_id, section_id, activated_at, block_id, planned_order) \
         VALUES (?1, 'Active thing', NULL, 'active', 4, 2, NULL, NULL, NULL, NULL, \
         NULL, NULL, NULL, '2026-12-01T06:05:00Z', '2026-12-01T06:05:00Z', NULL, NULL, NULL, \
         NULL, NULL)",
        ["01ARZ3NDEKTSV4RRFFQ69G5FAW"],
    )
    .unwrap();
    let events: [(&str, Option<&str>, &str, &str, Option<&str>, Option<&str>); 2] = [
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FB4",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            "triaged",
            "2026-12-01T06:10:00Z",
            Some(r#"{"state":"inbox"}"#),
            Some(r#"{"state":"waiting"}"#),
        ),
        (
            "01ARZ3NDEKTSV4RRFFQ69G5FB5",
            Some("01ARZ3NDEKTSV4RRFFQ69G5FAW"),
            "captured",
            "2026-12-01T06:05:00Z",
            None,
            Some(r#"{"state":"inbox","priority":"P4"}"#),
        ),
    ];
    for (id, task_id, kind, at, before, after) in events {
        conn.execute(
            "INSERT INTO events (id, task_id, kind, at, reason, before_json, after_json) \
             VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?6)",
            params![id, task_id, kind, at, before, after],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO undo_log (id, seq, at, label, undo_json, redo_json, undone) \
         VALUES (?1, 1, '2026-12-01T06:20:00Z', 'legacy entry', '[]', '[]', 0)",
        ["01ARZ3NDEKTSV4RRFFQ69G5FC1"],
    )
    .unwrap();
    conn.execute_batch("PRAGMA user_version = 4;").unwrap();
}

struct UntouchableProvider;

impl KeyProvider for UntouchableProvider {
    fn load(&self) -> Result<Option<[u8; 32]>, KeyError> {
        panic!("key provider reached before vault validation");
    }

    fn create(&self, _key: &[u8; 32]) -> Result<(), KeyError> {
        panic!("key provider reached before vault validation");
    }
}

#[test]
fn ownership_precedes_inspection_and_lasts_until_the_store_closes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let provider = StaticKeyProvider::none();
    let lock = VaultLock::acquire(&path).unwrap();
    assert!(matches!(
        VaultLock::acquire(&path),
        Err(StoreError::AlreadyRunning)
    ));
    let key = lock.resolve_key(&provider).unwrap();
    let store = lock.open(&key).unwrap();
    assert!(matches!(
        VaultLock::acquire(&path),
        Err(StoreError::AlreadyRunning)
    ));
    assert!(matches!(
        TaskStore::open(&path, &key),
        Err(StoreError::AlreadyRunning)
    ));

    let other = dir.path().join("other.db");
    drop(VaultLock::acquire(&other).unwrap());
    drop(store);
    let lock = VaultLock::acquire(&path).unwrap();
    assert_eq!(lock.resolve_key(&provider).unwrap(), key);
}

#[test]
fn stat_error_is_not_a_missing_vault() {
    let dir = tempfile::tempdir().unwrap();
    let vault_dir = dir.path().join("vault");
    std::fs::create_dir(&vault_dir).unwrap();
    let path = vault_dir.join("tally.db");
    let lock = VaultLock::acquire(&path).unwrap();
    // Simulate the location becoming inaccessible after lock acquisition.
    // Following the parent now produces ELOOP even for symlink_metadata.
    std::fs::rename(&vault_dir, dir.path().join("parked")).unwrap();
    std::os::unix::fs::symlink(&vault_dir, &vault_dir).unwrap();
    assert!(matches!(
        lock.resolve_key(&UntouchableProvider),
        Err(StoreError::Io(_))
    ));
}

#[test]
fn interrupted_first_run_can_finish_initializing_an_empty_database_with_the_same_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let provider = StaticKeyProvider::some([6; 32]);
    std::fs::File::create(&path).unwrap();
    let lock = VaultLock::acquire(&path).unwrap();
    let key = lock.resolve_key(&provider).unwrap();
    assert_eq!(key, [6; 32]);
    assert_eq!(lock.open(&key).unwrap().all().unwrap(), Vec::new());
    assert_eq!(provider.stored(), Some([6; 32]));
}

#[test]
fn clean_close_finishes_the_connection_before_releasing_ownership() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let key = [21; 32];
    let mut store = TaskStore::open(&path, &key).unwrap();
    let task = Task::new("closed synthetic fixture", ts(1)).unwrap();
    store.insert(&task).unwrap();
    let wal = path.with_extension("db-wal");
    assert!(std::fs::metadata(&wal).unwrap().len() > 32);

    let (guard, closed) = store.close();
    closed.unwrap();
    assert!(!wal.exists(), "the last connection did not finish its WAL");
    assert!(matches!(
        VaultLock::acquire(&path),
        Err(StoreError::AlreadyRunning)
    ));
    drop(guard);
    let reopened = TaskStore::open(&path, &key).unwrap();
    assert_eq!(reopened.get(&task.id).unwrap(), Some(task));
}

#[test]
fn interrupted_first_run_preserves_the_key_and_refuses_to_create_a_db() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let provider = StaticKeyProvider::none();
    let lock = VaultLock::acquire(&path).unwrap();
    let key = lock.resolve_key(&provider).unwrap();
    drop(lock); // The process stopped before SQLite created the database.
    let lock = VaultLock::acquire(&path).unwrap();
    assert!(matches!(
        lock.resolve_key(&provider),
        Err(StoreError::DanglingKey)
    ));
    assert_eq!(provider.stored(), Some(key));
    assert!(!path.exists());
}

#[test]
fn create_only_provider_rejects_a_second_key() {
    let provider = StaticKeyProvider::some([7; 32]);
    assert!(matches!(
        provider.create(&[8; 32]),
        Err(KeyError::AlreadyExists)
    ));
    assert_eq!(provider.stored(), Some([7; 32]));
}

#[test]
fn opening_the_database_enables_full_synchronous_commits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let conn = open(&path, &[7u8; 32]).unwrap();
    let synchronous: i64 = conn
        .query_row("PRAGMA synchronous", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        synchronous, 2,
        "commits must fsync the WAL before returning"
    );
    // On macOS fsync alone stops at the drive cache; F_FULLFSYNC reaches the
    // platter, for commits and for WAL checkpoints alike.
    for pragma in ["fullfsync", "checkpoint_fullfsync"] {
        let on: i64 = conn
            .query_row(&format!("PRAGMA {pragma}"), [], |row| row.get(0))
            .unwrap();
        assert_eq!(on, 1, "{pragma} must be on");
    }
}

#[test]
fn wrong_key_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let k1 = [7u8; 32];
    let k2 = [9u8; 32];
    drop(open(&path, &k1).unwrap());
    assert!(matches!(open(&path, &k2), Err(StoreError::BadKey)));
}

#[test]
fn live_wal_and_checkpointed_database_contain_no_plaintext_title() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let conn = open(&path, &[1u8; 32]).unwrap();
    conn.execute(
        "INSERT INTO tasks (id,title,state,priority,kind,created_at,updated_at) \
         VALUES ('01','CANARY-123','inbox',4,2,'t','t')",
        [],
    )
    .unwrap();
    let wal = std::fs::read(path.with_extension("db-wal")).expect("live WAL is required");
    assert!(
        wal.len() > 32,
        "live WAL must contain frames, not just a header"
    );
    assert!(!wal.windows(b"CANARY-123".len()).any(|w| w == b"CANARY-123"));
    drop(conn);
    let db = std::fs::read(&path).unwrap();
    assert!(db.len() > 100, "database must contain pages");
    assert!(!db.windows(b"CANARY-123".len()).any(|w| w == b"CANARY-123"));
    let reopened = open(&path, &[1u8; 32]).unwrap();
    let title: String = reopened
        .query_row("SELECT title FROM tasks", [], |row| row.get(0))
        .unwrap();
    assert_eq!(title, "CANARY-123");
}

#[test]
fn existing_db_without_key_errors_instead_of_resetting() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    drop(open(&path, &[3u8; 32]).unwrap());
    let empty = StaticKeyProvider::none();
    assert!(matches!(
        resolve_key(&empty, path.exists()),
        Err(StoreError::KeyMissing)
    ));
}

#[test]
fn unwritable_location_is_a_clean_error() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let readonly = dir.path().join("locked");
    std::fs::create_dir(&readonly).unwrap();
    let original = std::fs::metadata(&readonly).unwrap().permissions();
    let mut locked = original.clone();
    locked.set_mode(0o555);
    std::fs::set_permissions(&readonly, locked).unwrap();
    let result = open(&readonly.join("tally.db"), &[1u8; 32]);
    // Restore before `TempDir` drops, or its cleanup fails and masks the test.
    std::fs::set_permissions(&readonly, original).unwrap();
    assert!(matches!(result, Err(StoreError::Io(_))));
}

#[test]
fn fresh_database_gets_schema_version_seven() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let conn = open(&path, &[4u8; 32]).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 9);
    let tables: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' \
             AND name IN ('tasks', 'events', 'projects', 'sections', 'persons', 'settings', \
             'blocks', 'day_templates', 'held_items', 'undo_log', 'folders')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(tables, 11);
    let undo_columns: i64 = conn
        .query_row(
            "SELECT count(*) FROM pragma_table_info('undo_log') \
             WHERE name IN ('id', 'seq', 'at', 'label', 'undo_json', 'redo_json', 'undone')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(undo_columns, 7);
    let undo_index: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = 'undo_seq'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(undo_index, 1);
    let added_columns: i64 = conn
        .query_row(
            "SELECT count(*) FROM pragma_table_info('tasks') \
             WHERE name IN ('project_id', 'section_id', 'activated_at', 'block_id', 'planned_order', \
             'assignee_id', 'delegated_at', 'chase_on')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(added_columns, 8);
    let task_indexes: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'index' \
             AND name IN ('tasks_project_id', 'tasks_section_id', 'tasks_block', 'tasks_chase')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(task_indexes, 4);
}

#[test]
fn reopening_with_the_same_key_keeps_the_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let key = [5u8; 32];
    let conn = open(&path, &key).unwrap();
    conn.execute(
        "INSERT INTO tasks (id,title,state,priority,kind,created_at,updated_at) \
         VALUES ('01','survives','inbox',4,2,'t','t')",
        [],
    )
    .unwrap();
    drop(conn);

    let conn = open(&path, &key).unwrap();
    let title: String = conn
        .query_row("SELECT title FROM tasks WHERE id = '01'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(title, "survives");
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 9);
}

#[test]
fn schema_newer_than_this_binary_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let key = [6u8; 32];
    let conn = open(&path, &key).unwrap();
    conn.execute_batch("PRAGMA user_version = 99;").unwrap();
    drop(conn);

    assert!(matches!(
        open(&path, &key),
        Err(StoreError::SchemaTooNew {
            found: 99,
            supported: 9
        })
    ));
}

#[test]
fn a_failed_event_append_rolls_back_the_task_row() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = TaskStore::open(&dir.path().join("tally.db"), &[5u8; 32]).unwrap();

    let first = Task::new("first", ts(1)).unwrap();
    let event = Event {
        id: TaskId::new().into(),
        task_id: Some(first.id),
        kind: EventKind::Captured,
        at: ts(1),
        reason: None,
        before: None,
        after: None,
    };
    store.commit_insert(&first, &event).unwrap();

    // Reusing the event id makes the append fail after the row write.
    let second = Task::new("second", ts(2)).unwrap();
    let err = store.commit_insert(&second, &event);
    assert!(
        matches!(err, Err(SinkError::Backend(_))),
        "a duplicate event id must fail the commit: {err:?}"
    );
    assert!(store.get(&second.id).unwrap().is_none());
    assert_eq!(store.all().unwrap().len(), 1);
    assert_eq!(store.events().unwrap(), vec![event]);
}

#[test]
fn a_failed_update_event_rolls_back_the_rewrite_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let key = [5; 32];
    let mut store = TaskStore::open(&path, &key).unwrap();
    let task = Task::new("synthetic original", ts(1)).unwrap();
    let event = Event {
        id: TaskId::new().into(),
        task_id: Some(task.id),
        kind: EventKind::Captured,
        at: ts(1),
        reason: None,
        before: None,
        after: None,
    };
    store.commit_insert(&task, &event).unwrap();
    let mut done = task.clone();
    done.complete(ts(2)).unwrap();
    assert!(matches!(
        store.commit_update(&done, &event),
        Err(SinkError::Backend(_))
    ));
    drop(store);

    let reopened = TaskStore::open(&path, &key).unwrap();
    assert_eq!(reopened.get(&task.id).unwrap(), Some(task));
    assert_eq!(reopened.events().unwrap(), vec![event]);
}

#[test]
fn subprocess_excludes_a_second_owner_and_recovers_a_committed_wal_after_exit() {
    const MODE: &str = "TALLY_TEST_PROCESS_VAULT";
    const MARKER: &str = "tally-synthetic-process-fixture";
    const DB: &str = "subprocess-fixture.db";
    const KEY: [u8; 32] = [17; 32];

    if let Ok(mode) = std::env::var(MODE) {
        assert_eq!(
            std::fs::read(MARKER).unwrap(),
            b"synthetic integration test"
        );
        let path = std::path::Path::new(DB);
        match mode.as_str() {
            "contend" => {
                assert!(matches!(
                    VaultLock::acquire(path),
                    Err(StoreError::AlreadyRunning)
                ));
                std::process::exit(40);
            }
            "commit" => {
                let mut store = TaskStore::open(path, &KEY).unwrap();
                let task = Task::new("synthetic committed before exit", ts(1)).unwrap();
                let event = Event {
                    id: TaskId::new().into(),
                    task_id: Some(task.id),
                    kind: EventKind::Captured,
                    at: ts(1),
                    reason: None,
                    before: None,
                    after: None,
                };
                store.commit_insert(&task, &event).unwrap();
                std::process::exit(41); // Deliberately skips SQLite and vault-lock destructors.
            }
            _ => panic!("unknown subprocess mode"),
        }
    }

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(MARKER), "synthetic integration test").unwrap();
    let path = dir.path().join(DB);
    let child = |mode: &str, code| {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "subprocess_excludes_a_second_owner_and_recovers_a_committed_wal_after_exit",
            ])
            .env(MODE, mode)
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(code), "{result:?}");
    };

    let owner = TaskStore::open(&path, &KEY).unwrap();
    child("contend", 40);
    drop(owner);
    child("commit", 41);
    assert!(
        std::fs::metadata(path.with_extension("db-wal"))
            .unwrap()
            .len()
            > 32
    );
    let reopened = TaskStore::open(&path, &KEY).unwrap();
    let tasks = reopened.all().unwrap();
    let events = reopened.events().unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].title, "synthetic committed before exit");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].task_id, Some(tasks[0].id));
}

#[test]
fn resolve_key_generates_and_remembers_a_key_for_a_new_database() {
    let provider = StaticKeyProvider::none();
    let generated = resolve_key(&provider, false).unwrap();
    assert_eq!(provider.stored(), Some(generated));
    // Once the file exists, the same key is handed back rather than remade.
    assert_eq!(resolve_key(&provider, true).unwrap(), generated);
}

#[test]
fn resolve_key_returns_the_stored_key_for_an_existing_database() {
    let provider = StaticKeyProvider::some([8u8; 32]);
    assert_eq!(resolve_key(&provider, true).unwrap(), [8u8; 32]);
}

#[test]
fn resolve_key_refuses_a_key_without_a_database() {
    let provider = StaticKeyProvider::some([8u8; 32]);
    assert!(matches!(
        resolve_key(&provider, false),
        Err(StoreError::DanglingKey)
    ));
}

#[test]
fn debug_output_never_contains_the_database_key() {
    let provider = StaticKeyProvider::some([0xAB; 32]);
    let rendered = format!("{provider:?}");
    assert!(rendered.contains("<redacted>"));
    assert!(
        !rendered.contains(&"ab".repeat(32)),
        "Debug leaked the key: {rendered}"
    );
}

#[test]
fn v0_database_migrates_to_v7_without_losing_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    create_v0_fixture(&path);
    let store = TaskStore::open(&path, &[4u8; 32]).unwrap();
    let expected = Task {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap(),
        title: "synthetic v1 task".into(),
        notes: None,
        state: State::Inbox,
        priority: Priority::P4,
        kind: Kind::Admin,
        project_id: None,
        section_id: None,
        block_id: None,
        planned_order: None,
        due_on: None,
        deadline_on: None,
        estimate_min: None,
        snooze_until: None,
        started_at: None,
        activated_at: None,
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
        created_at: "2026-01-01T00:00:00Z".parse().unwrap(),
        updated_at: "2026-01-01T00:00:00Z".parse().unwrap(),
    };
    assert_eq!(store.all().unwrap(), vec![expected]);
    assert_eq!(store.events().unwrap().len(), 1);
    assert_eq!(store.schema_version().unwrap(), 9);
    drop(store);
    assert_eq!(
        TaskStore::open(&path, &[4u8; 32])
            .unwrap()
            .schema_version()
            .unwrap(),
        9
    );
}

#[test]
fn v0_fixture_with_events_and_snoozes_survives_migration() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    create_v0_rich_fixture(&path);

    let store = TaskStore::open(&path, &[4u8; 32]).unwrap();

    let expected_tasks = vec![
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap(),
            title: "Plan the 日本語 offsite 🎌".into(),
            notes: Some("Line one\nLine two — emoji 👨‍👩‍👧‍👦 and accents é".into()),
            state: State::Inbox,
            priority: Priority::P2,
            kind: Kind::Deep,
            project_id: None,
            section_id: None,
            block_id: None,
            planned_order: None,
            due_on: Some("2026-05-01".parse().unwrap()),
            deadline_on: Some("2026-05-03".parse().unwrap()),
            estimate_min: Some(90),
            snooze_until: None,
            started_at: None,
            activated_at: None,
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
            created_at: "2026-01-02T03:04:05Z".parse().unwrap(),
            updated_at: "2026-01-02T03:04:06Z".parse().unwrap(),
        },
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap(),
            title: "Waiting on Priya".into(),
            notes: None,
            state: State::Active,
            priority: Priority::P1,
            kind: Kind::Reactive,
            project_id: None,
            section_id: None,
            block_id: None,
            planned_order: None,
            due_on: None,
            deadline_on: None,
            estimate_min: Some(15),
            snooze_until: Some("2026-06-01T09:00:00Z".parse().unwrap()),
            started_at: Some("2026-01-03T08:00:00Z".parse().unwrap()),
            activated_at: None,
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
            created_at: "2026-01-03T07:00:00Z".parse().unwrap(),
            updated_at: "2026-01-03T08:30:00Z".parse().unwrap(),
        },
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAX".parse().unwrap(),
            title: "Waiting, not started".into(),
            notes: None,
            state: State::Active,
            priority: Priority::P3,
            kind: Kind::Admin,
            project_id: None,
            section_id: None,
            block_id: None,
            planned_order: None,
            due_on: Some("2026-05-04".parse().unwrap()),
            deadline_on: None,
            estimate_min: None,
            snooze_until: None,
            started_at: None,
            activated_at: None,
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
            created_at: "2026-01-04T09:00:00Z".parse().unwrap(),
            updated_at: "2026-01-04T09:00:00Z".parse().unwrap(),
        },
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAY".parse().unwrap(),
            title: "Finished thing".into(),
            notes: None,
            state: State::Done,
            priority: Priority::P4,
            kind: Kind::Admin,
            project_id: None,
            section_id: None,
            block_id: None,
            planned_order: None,
            due_on: None,
            deadline_on: None,
            estimate_min: None,
            snooze_until: None,
            started_at: Some("2026-01-05T10:30:00Z".parse().unwrap()),
            activated_at: None,
            completed_at: Some("2026-01-05T12:00:00Z".parse().unwrap()),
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
            created_at: "2026-01-05T10:00:00Z".parse().unwrap(),
            updated_at: "2026-01-05T12:00:00Z".parse().unwrap(),
        },
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAZ".parse().unwrap(),
            title: "Dropped thing".into(),
            notes: None,
            state: State::Dropped,
            priority: Priority::P3,
            kind: Kind::Reactive,
            project_id: None,
            section_id: None,
            block_id: None,
            planned_order: None,
            due_on: None,
            deadline_on: None,
            estimate_min: None,
            snooze_until: None,
            started_at: None,
            activated_at: None,
            completed_at: None,
            dropped_at: Some("2026-01-06T11:00:00Z".parse().unwrap()),
            assignee_id: None,
            delegated_at: None,
            chase_on: None,
            recurrence: None,
            recur_anchor: None,
            series_id: None,
            pref_block: None,
            pref_block_offered_on: None,
            due_hold_checked_on: None,
            created_at: "2026-01-06T10:00:00Z".parse().unwrap(),
            updated_at: "2026-01-06T11:00:00Z".parse().unwrap(),
        },
    ];
    let expected_events = vec![
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FB0".parse().unwrap(),
            task_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()),
            kind: EventKind::Captured,
            at: "2026-01-02T03:04:05Z".parse().unwrap(),
            reason: None,
            before: None,
            after: Some(serde_json::json!({"state": "inbox", "priority": "P4"})),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FB2".parse().unwrap(),
            task_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap()),
            kind: EventKind::Snoozed,
            at: "2026-01-03T08:30:00Z".parse().unwrap(),
            reason: Some("until later".into()),
            before: Some(serde_json::json!({"snooze_until": null})),
            after: Some(serde_json::json!({"snooze_until": "2026-06-01T09:00:00Z"})),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FB4".parse().unwrap(),
            task_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FAY".parse().unwrap()),
            kind: EventKind::Completed,
            at: "2026-01-05T12:00:00Z".parse().unwrap(),
            reason: None,
            before: Some(serde_json::json!({"state": "active"})),
            after: Some(
                serde_json::json!({"state": "done", "completed_at": "2026-01-05T12:00:00Z"}),
            ),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FB5".parse().unwrap(),
            task_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FAZ".parse().unwrap()),
            kind: EventKind::Dropped,
            at: "2026-01-06T11:00:00Z".parse().unwrap(),
            reason: None,
            before: Some(serde_json::json!({"state": "waiting"})),
            after: Some(
                serde_json::json!({"state": "dropped", "dropped_at": "2026-01-06T11:00:00Z"}),
            ),
        },
    ];

    assert_eq!(store.all().unwrap(), expected_tasks);
    assert_eq!(store.events().unwrap(), expected_events);
    assert_eq!(store.schema_version().unwrap(), 9);
    for task in store.all().unwrap() {
        assert_eq!(task.project_id, None);
        assert_eq!(task.section_id, None);
    }

    // New v2 entities are writable and readable immediately after migration.
    let project = Project::new("Migrated-日本語-Project", ts(1_800_000_000_000)).unwrap();
    let section = Section::new(project.id, "Now", 0).unwrap();
    let person = Person::new("Priya", Some("@priya".into()), ts(1_800_000_001_000)).unwrap();
    store.insert_project(&project).unwrap();
    store.insert_section(&section).unwrap();
    store.insert_person(&person).unwrap();
    store.set_setting(settings_key(), "8").unwrap();
    assert_eq!(store.all_projects().unwrap(), vec![project.clone()]);
    assert_eq!(store.all_sections().unwrap(), vec![section.clone()]);
    assert_eq!(store.all_persons().unwrap(), vec![person.clone()]);
    assert_eq!(
        store.get_setting(settings_key()).unwrap().as_deref(),
        Some("8")
    );
    drop(store);

    // Reopening must not migrate again, duplicate anything, or lose rows.
    let reopened = TaskStore::open(&path, &[4u8; 32]).unwrap();
    assert_eq!(reopened.schema_version().unwrap(), 9);
    assert_eq!(reopened.all().unwrap(), expected_tasks);
    assert_eq!(reopened.events().unwrap(), expected_events);
    assert_eq!(reopened.all_projects().unwrap(), vec![project]);
    assert_eq!(reopened.all_sections().unwrap(), vec![section]);
    assert_eq!(reopened.all_persons().unwrap(), vec![person]);
    assert_eq!(
        reopened.get_setting(settings_key()).unwrap().as_deref(),
        Some("8")
    );
}

#[test]
fn v2_event_kinds_and_entity_events_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = TaskStore::open(&dir.path().join("tally.db"), &[5u8; 32]).unwrap();
    let event = |kind: EventKind, at: i64, task_id: Option<TaskId>| Event {
        id: TaskId::new().into(),
        task_id,
        kind,
        at: ts(at),
        reason: None,
        before: Some(serde_json::json!({"state": "before"})),
        after: Some(serde_json::json!({"state": "after"})),
    };

    let mut task = Task::new("v2 events", ts(1)).unwrap();
    TaskSink::commit_insert(
        &mut store,
        &task,
        &event(EventKind::Captured, 1, Some(task.id)),
    )
    .unwrap();
    task.state = State::Active;
    task.started_at = Some(ts(2));
    TaskSink::commit_update(
        &mut store,
        &task,
        &event(EventKind::Started, 2, Some(task.id)),
    )
    .unwrap();
    task.state = State::Active;
    TaskSink::commit_update(
        &mut store,
        &task,
        &event(EventKind::Triaged, 3, Some(task.id)),
    )
    .unwrap();

    let project = Project::new("Events", ts(3)).unwrap();
    let section = Section::new(project.id, "Later", 0).unwrap();
    let person = Person::new("Priya Patel", Some("@priya".into()), ts(4)).unwrap();
    TaskSink::commit_project(
        &mut store,
        &project,
        &event(EventKind::ProjectCreated, 4, None),
    )
    .unwrap();
    TaskSink::commit_section(
        &mut store,
        &section,
        &event(EventKind::SectionCreated, 5, None),
    )
    .unwrap();
    TaskSink::commit_person(
        &mut store,
        &person,
        &event(EventKind::PersonCreated, 6, None),
    )
    .unwrap();
    TaskSink::set_setting(
        &mut store,
        settings_key(),
        "9",
        &event(EventKind::SettingChanged, 7, None),
    )
    .unwrap();

    let events = store.events().unwrap();
    let kinds: Vec<EventKind> = events.iter().map(|event| event.kind).collect();
    assert_eq!(
        kinds,
        vec![
            EventKind::Captured,
            EventKind::Started,
            EventKind::Triaged,
            EventKind::ProjectCreated,
            EventKind::SectionCreated,
            EventKind::PersonCreated,
            EventKind::SettingChanged,
        ]
    );
    assert_eq!(events[1].task_id, Some(task.id));
    assert_eq!(events[1].kind, EventKind::Started);
    assert_eq!(events[1].after, Some(serde_json::json!({"state": "after"})));
    assert_eq!(events[5].kind, EventKind::PersonCreated);
    assert_eq!(store.all_projects().unwrap(), vec![project]);
    assert_eq!(store.all_sections().unwrap(), vec![section]);
    assert_eq!(store.all_persons().unwrap(), vec![person]);
}

#[test]
fn duplicate_project_names_are_case_insensitive() {
    let dir = tempfile::tempdir().unwrap();
    let store = TaskStore::open(&dir.path().join("tally.db"), &[5u8; 32]).unwrap();
    store
        .insert_project(&Project::new("Work", ts(1)).unwrap())
        .unwrap();
    assert!(matches!(
        store.insert_project(&Project::new("work", ts(2)).unwrap()),
        Err(StoreError::DuplicateName { entity: "project" })
    ));
}

#[test]
fn duplicate_names_are_case_insensitive_across_unicode() {
    let dir = tempfile::tempdir().unwrap();
    let store = TaskStore::open(&dir.path().join("tally.db"), &[5u8; 32]).unwrap();
    store
        .insert_project(&Project::new("Équipe", ts(1)).unwrap())
        .unwrap();
    assert!(matches!(
        store.insert_project(&Project::new("équipe", ts(2)).unwrap()),
        Err(StoreError::DuplicateName { entity: "project" })
    ));
    store
        .insert_person(&Person::new("Élodie", None, ts(3)).unwrap())
        .unwrap();
    assert!(matches!(
        store.insert_person(&Person::new("élodie", None, ts(4)).unwrap()),
        Err(StoreError::DuplicateName { entity: "person" })
    ));
}

#[test]
fn sections_round_trip_in_project_order() {
    let dir = tempfile::tempdir().unwrap();
    let store = TaskStore::open(&dir.path().join("tally.db"), &[5u8; 32]).unwrap();
    let first = Project::new("Alpha", ts(1)).unwrap();
    let second = Project::new("Beta", ts(2)).unwrap();
    store.insert_project(&first).unwrap();
    store.insert_project(&second).unwrap();

    let later = Section::new(first.id, "Later", 2).unwrap();
    let second_project = Section::new(second.id, "Only", 0).unwrap();
    let now = Section::new(first.id, "Now", 1).unwrap();
    for section in [&later, &second_project, &now] {
        store.insert_section(section).unwrap();
    }

    assert_eq!(
        store.all_sections().unwrap(),
        vec![now, later, second_project]
    );
}

#[test]
fn settings_round_trip_through_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let store = TaskStore::open(&dir.path().join("tally.db"), &[5u8; 32]).unwrap();
    assert_eq!(store.get_setting(settings_key()).unwrap(), None);
    store.set_setting(settings_key(), "6").unwrap();
    assert_eq!(
        store.get_setting(settings_key()).unwrap().as_deref(),
        Some("6")
    );
    store.set_setting(settings_key(), "10").unwrap();
    assert_eq!(
        store.get_setting(settings_key()).unwrap().as_deref(),
        Some("10")
    );
    store.set_setting("theme", "dark").unwrap();
    assert_eq!(store.get_setting("theme").unwrap().as_deref(), Some("dark"));
}

#[test]
fn person_and_project_updates_are_visible_immediately() {
    let dir = tempfile::tempdir().unwrap();
    let store = TaskStore::open(&dir.path().join("tally.db"), &[5u8; 32]).unwrap();
    let mut project = Project::new("Work", ts(1)).unwrap();
    store.insert_project(&project).unwrap();
    project.rename("  Work-2026  ").unwrap();
    project.color = Some("#336699".into());
    project.archive(ts(2));
    store.update_project(&project).unwrap();
    assert_eq!(store.all_projects().unwrap(), vec![project]);

    let mut person = Person::new("Priya", Some("@priya".into()), ts(3)).unwrap();
    store.insert_person(&person).unwrap();
    person.notes = Some("design lead".into());
    person.rename("Priya Patel", ts(4)).unwrap();
    store.update_person(&person).unwrap();
    assert_eq!(store.all_persons().unwrap(), vec![person]);
}

#[test]
fn v2_fixture_migrates_to_v7_without_losing_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    create_v2_fixture(&path);

    let store = TaskStore::open(&path, &[4u8; 32]).unwrap();

    let expected_tasks = vec![
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap(),
            title: "Plan the 日本語 offsite 🎌".into(),
            notes: Some("Line one\nLine two — emoji 👨‍👩‍👧‍👦 and accents é".into()),
            state: State::Active,
            priority: Priority::P1,
            kind: Kind::Deep,
            project_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FB1".parse().unwrap()),
            section_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FB2".parse().unwrap()),
            block_id: None,
            planned_order: None,
            due_on: Some("2026-05-01".parse().unwrap()),
            deadline_on: Some("2026-05-03".parse().unwrap()),
            estimate_min: Some(90),
            snooze_until: None,
            started_at: Some("2026-01-02T04:00:00Z".parse().unwrap()),
            activated_at: None,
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
            created_at: "2026-01-02T03:04:05Z".parse().unwrap(),
            updated_at: "2026-01-02T04:00:00Z".parse().unwrap(),
        },
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap(),
            title: "Inbox thing".into(),
            notes: None,
            state: State::Inbox,
            priority: Priority::P4,
            kind: Kind::Admin,
            project_id: None,
            section_id: None,
            block_id: None,
            planned_order: None,
            due_on: None,
            deadline_on: None,
            estimate_min: None,
            snooze_until: Some("2026-06-01T09:00:00Z".parse().unwrap()),
            started_at: None,
            activated_at: None,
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
            created_at: "2026-01-03T07:00:00Z".parse().unwrap(),
            updated_at: "2026-01-03T08:30:00Z".parse().unwrap(),
        },
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAX".parse().unwrap(),
            title: "Waiting on Priya".into(),
            notes: None,
            state: State::Active,
            priority: Priority::P2,
            kind: Kind::Reactive,
            project_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FB1".parse().unwrap()),
            section_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FC2".parse().unwrap()),
            block_id: None,
            planned_order: None,
            due_on: Some("2026-05-04".parse().unwrap()),
            deadline_on: None,
            estimate_min: Some(15),
            snooze_until: None,
            started_at: None,
            activated_at: None,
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
            created_at: "2026-01-04T06:00:00Z".parse().unwrap(),
            updated_at: "2026-01-04T07:00:00Z".parse().unwrap(),
        },
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAY".parse().unwrap(),
            title: "Finished thing".into(),
            notes: None,
            state: State::Done,
            priority: Priority::P3,
            kind: Kind::Admin,
            project_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FB1".parse().unwrap()),
            section_id: None,
            block_id: None,
            planned_order: None,
            due_on: None,
            deadline_on: None,
            estimate_min: Some(45),
            snooze_until: None,
            started_at: Some("2026-01-05T10:30:00Z".parse().unwrap()),
            activated_at: None,
            completed_at: Some("2026-01-05T12:00:00Z".parse().unwrap()),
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
            created_at: "2026-01-05T10:00:00Z".parse().unwrap(),
            updated_at: "2026-01-05T12:00:00Z".parse().unwrap(),
        },
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAZ".parse().unwrap(),
            title: "Dropped thing".into(),
            notes: None,
            state: State::Dropped,
            priority: Priority::P4,
            kind: Kind::Deep,
            project_id: None,
            section_id: None,
            block_id: None,
            planned_order: None,
            due_on: None,
            deadline_on: None,
            estimate_min: None,
            snooze_until: None,
            started_at: None,
            activated_at: None,
            completed_at: None,
            dropped_at: Some("2026-01-06T11:00:00Z".parse().unwrap()),
            assignee_id: None,
            delegated_at: None,
            chase_on: None,
            recurrence: None,
            recur_anchor: None,
            series_id: None,
            pref_block: None,
            pref_block_offered_on: None,
            due_hold_checked_on: None,
            created_at: "2026-01-06T10:00:00Z".parse().unwrap(),
            updated_at: "2026-01-06T11:00:00Z".parse().unwrap(),
        },
    ];
    let expected_events = vec![
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FC5".parse().unwrap(),
            task_id: None,
            kind: EventKind::ProjectCreated,
            at: "2026-01-01T00:00:00Z".parse().unwrap(),
            reason: None,
            before: None,
            after: Some(serde_json::json!({"name": "Work"})),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FC6".parse().unwrap(),
            task_id: None,
            kind: EventKind::SectionCreated,
            at: "2026-01-01T00:05:00Z".parse().unwrap(),
            reason: None,
            before: None,
            after: Some(serde_json::json!({"name": "Now"})),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FC7".parse().unwrap(),
            task_id: None,
            kind: EventKind::PersonCreated,
            at: "2026-01-01T00:10:00Z".parse().unwrap(),
            reason: None,
            before: None,
            after: Some(serde_json::json!({"name": "Priya"})),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FC8".parse().unwrap(),
            task_id: None,
            kind: EventKind::ProjectCreated,
            at: "2026-01-01T00:20:00Z".parse().unwrap(),
            reason: None,
            before: None,
            after: Some(serde_json::json!({"name": "Old"})),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FB4".parse().unwrap(),
            task_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()),
            kind: EventKind::Captured,
            at: "2026-01-02T03:04:05Z".parse().unwrap(),
            reason: None,
            before: None,
            after: Some(serde_json::json!({"state": "inbox", "priority": "P4"})),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FB6".parse().unwrap(),
            task_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()),
            kind: EventKind::Started,
            at: "2026-01-02T04:00:00Z".parse().unwrap(),
            reason: None,
            before: Some(serde_json::json!({"state": "active", "started_at": null})),
            after: Some(serde_json::json!({
                "state": "active",
                "started_at": "2026-01-02T04:00:00Z",
            })),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FB5".parse().unwrap(),
            task_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap()),
            kind: EventKind::Snoozed,
            at: "2026-01-03T08:30:00Z".parse().unwrap(),
            reason: Some("until later".into()),
            before: Some(serde_json::json!({"snooze_until": null})),
            after: Some(serde_json::json!({"snooze_until": "2026-06-01T09:00:00Z"})),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FB7".parse().unwrap(),
            task_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FAX".parse().unwrap()),
            kind: EventKind::Triaged,
            at: "2026-01-04T07:00:00Z".parse().unwrap(),
            reason: None,
            before: Some(serde_json::json!({"state": "inbox"})),
            after: Some(serde_json::json!({"state": "waiting"})),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FB8".parse().unwrap(),
            task_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FAY".parse().unwrap()),
            kind: EventKind::Completed,
            at: "2026-01-05T12:00:00Z".parse().unwrap(),
            reason: None,
            before: Some(serde_json::json!({"state": "active"})),
            after: Some(serde_json::json!({
                "state": "done",
                "completed_at": "2026-01-05T12:00:00Z",
            })),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FB9".parse().unwrap(),
            task_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FAZ".parse().unwrap()),
            kind: EventKind::Dropped,
            at: "2026-01-06T11:00:00Z".parse().unwrap(),
            reason: None,
            before: Some(serde_json::json!({"state": "waiting"})),
            after: Some(serde_json::json!({
                "state": "dropped",
                "dropped_at": "2026-01-06T11:00:00Z",
            })),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FBA".parse().unwrap(),
            task_id: None,
            kind: EventKind::SettingChanged,
            at: "2026-01-06T12:00:00Z".parse().unwrap(),
            reason: None,
            before: None,
            after: Some(serde_json::json!({"key": settings_key(), "value": "5"})),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FC9".parse().unwrap(),
            task_id: None,
            kind: EventKind::PersonCreated,
            at: "2026-01-06T12:05:00Z".parse().unwrap(),
            reason: None,
            before: None,
            after: Some(serde_json::json!({"name": "Élodie"})),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FCA".parse().unwrap(),
            task_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()),
            kind: EventKind::Assigned,
            at: "2026-01-02T04:05:00Z".parse().unwrap(),
            reason: None,
            before: Some(serde_json::json!({"project_id": null, "section_id": null})),
            after: Some(serde_json::json!({
                "project_id": "01ARZ3NDEKTSV4RRFFQ69G5FB1",
                "section_id": "01ARZ3NDEKTSV4RRFFQ69G5FB2",
            })),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FCB".parse().unwrap(),
            task_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FAX".parse().unwrap()),
            kind: EventKind::PriorityChanged,
            at: "2026-01-04T07:05:00Z".parse().unwrap(),
            reason: None,
            before: Some(serde_json::json!({"priority": "P2"})),
            after: Some(serde_json::json!({"priority": "P1"})),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FCC".parse().unwrap(),
            task_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FAX".parse().unwrap()),
            kind: EventKind::DueChanged,
            at: "2026-01-04T07:10:00Z".parse().unwrap(),
            reason: None,
            before: Some(serde_json::json!({"due_on": "2026-05-04"})),
            after: Some(serde_json::json!({"due_on": "2026-05-05"})),
        },
        Event {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FCD".parse().unwrap(),
            task_id: None,
            kind: EventKind::ProjectArchived,
            at: "2026-06-01T00:00:00Z".parse().unwrap(),
            reason: None,
            before: None,
            after: Some(serde_json::json!({"archived_at": "2026-06-01T00:00:00Z"})),
        },
    ];
    let expected_work = Project {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FB1".parse().unwrap(),
        name: "Work".into(),
        color: Some("#3355ff".into()),
        archived_at: None,
        created_at: "2026-01-01T00:00:00Z".parse().unwrap(),
    };
    let expected_old = Project {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FC1".parse().unwrap(),
        name: "Old".into(),
        color: None,
        archived_at: Some("2026-06-01T00:00:00Z".parse().unwrap()),
        created_at: "2026-01-01T00:20:00Z".parse().unwrap(),
    };
    let expected_now = Section {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FB2".parse().unwrap(),
        project_id: expected_work.id,
        name: "Now".into(),
        position: 0,
    };
    let expected_later = Section {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FC2".parse().unwrap(),
        project_id: expected_work.id,
        name: "Later".into(),
        position: 1,
    };
    let expected_priya = Person {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FB3".parse::<PersonId>().unwrap(),
        name: "Priya".into(),
        handle: Some("@priya".into()),
        notes: None,
        created_at: "2026-01-01T00:00:00Z".parse().unwrap(),
        updated_at: "2026-01-01T00:00:00Z".parse().unwrap(),
    };
    let expected_elodie = Person {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FC3".parse::<PersonId>().unwrap(),
        name: "Élodie".into(),
        handle: None,
        notes: Some("design lead".into()),
        created_at: "2026-01-01T00:10:00Z".parse().unwrap(),
        updated_at: "2026-01-06T12:05:00Z".parse().unwrap(),
    };

    assert_eq!(store.schema_version().unwrap(), 9);
    assert_eq!(store.all().unwrap(), expected_tasks);
    assert_eq!(store.events().unwrap(), expected_events);
    assert_eq!(store.all_blocks().unwrap(), Vec::new());
    assert_eq!(store.blocks_for_date(date(2026, 1, 2)).unwrap(), Vec::new());
    for weekday in [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ] {
        assert_eq!(store.template_for(weekday).unwrap(), Vec::new());
    }
    assert_eq!(store.held_items().unwrap(), Vec::new());
    assert_eq!(
        store.all_projects().unwrap(),
        vec![expected_old.clone(), expected_work.clone()]
    );
    assert_eq!(
        store.all_sections().unwrap(),
        vec![expected_now.clone(), expected_later.clone()]
    );
    assert_eq!(
        store.all_persons().unwrap(),
        vec![expected_priya.clone(), expected_elodie.clone()]
    );
    assert_eq!(
        store.get_setting(settings_key()).unwrap().as_deref(),
        Some("5")
    );
    drop(store);

    // A migrated vault accepts day-planning writes: a block that focuses a
    // project and section, and a task that owns both and is planned into it.
    let mut store = TaskStore::open(&path, &[4u8; 32]).unwrap();
    let day = date(2026, 12, 1);
    let mut block = Block::new(
        day,
        540,
        660,
        BlockKind::Deep,
        Flexibility::Committed,
        "2026-12-01T08:00:00Z".parse().unwrap(),
    )
    .unwrap();
    block.project_id = Some(expected_work.id);
    block.section_id = Some(expected_now.id);
    block.note = Some("first day after migration".into());
    store.insert_block(&block).unwrap();

    let mut planned = Task::new(
        "Post-migration block task",
        "2026-12-01T08:01:00Z".parse().unwrap(),
    )
    .unwrap();
    planned
        .assign_section(
            Some(expected_now.id),
            Some(expected_work.id),
            "2026-12-01T08:02:00Z".parse().unwrap(),
        )
        .unwrap();
    planned.plan(
        Some(block.id),
        Some(0),
        "2026-12-01T08:03:00Z".parse().unwrap(),
    );
    store.insert(&planned).unwrap();

    assert_eq!(store.blocks_for_date(day).unwrap(), vec![block.clone()]);
    assert_eq!(
        store.tasks_in_block(block.id).unwrap(),
        vec![planned.clone()]
    );
    let mut expected_after = expected_tasks;
    expected_after.push(planned.clone());
    assert_eq!(store.all().unwrap(), expected_after);
    drop(store);

    // Reopening must not migrate again or change any row.
    let reopened = TaskStore::open(&path, &[4u8; 32]).unwrap();
    assert_eq!(reopened.schema_version().unwrap(), 9);
    assert_eq!(reopened.all().unwrap(), expected_after);
    assert_eq!(reopened.events().unwrap(), expected_events);
    assert_eq!(reopened.all_blocks().unwrap(), vec![block.clone()]);
    assert_eq!(reopened.tasks_in_block(block.id).unwrap(), vec![planned]);
    assert_eq!(reopened.held_items().unwrap(), Vec::new());
    assert_eq!(
        reopened.all_projects().unwrap(),
        vec![expected_old, expected_work]
    );
    assert_eq!(
        reopened.all_sections().unwrap(),
        vec![expected_now, expected_later]
    );
    assert_eq!(
        reopened.all_persons().unwrap(),
        vec![expected_priya, expected_elodie]
    );
    assert_eq!(
        reopened.get_setting(settings_key()).unwrap().as_deref(),
        Some("5")
    );
}

#[test]
fn overlapping_blocks_are_refused_and_leave_no_row() {
    let dir = tempfile::tempdir().unwrap();
    let store = TaskStore::open(&dir.path().join("tally.db"), &[5u8; 32]).unwrap();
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
    store.insert_block(&first).unwrap();

    let overlapping = Block::new(
        day,
        570,
        630,
        BlockKind::Admin,
        Flexibility::Flexible,
        ts(2),
    )
    .unwrap();
    assert!(matches!(
        store.insert_block(&overlapping),
        Err(StoreError::BlockOverlap)
    ));
    assert_eq!(store.blocks_for_date(day).unwrap(), vec![first]);
}

#[test]
fn deleting_a_populated_block_is_refused_and_keeps_its_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = TaskStore::open(&dir.path().join("tally.db"), &[5u8; 32]).unwrap();
    let block = Block::new(
        date(2026, 12, 1),
        540,
        600,
        BlockKind::Deep,
        Flexibility::Committed,
        ts(1),
    )
    .unwrap();
    store.insert_block(&block).unwrap();
    let mut task = Task::new("planned", ts(1)).unwrap();
    task.plan(Some(block.id), Some(0), ts(2));
    store.insert(&task).unwrap();

    assert!(matches!(
        store.delete_block(block.id),
        Err(StoreError::BlockNotEmpty)
    ));
    assert_eq!(store.all_blocks().unwrap(), vec![block.clone()]);
    assert_eq!(store.tasks_in_block(block.id).unwrap(), vec![task]);
}

#[test]
fn default_template_is_seeded_once() {
    let dir = tempfile::tempdir().unwrap();
    let store = TaskStore::open(&dir.path().join("tally.db"), &[5u8; 32]).unwrap();
    let weekdays = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
    ];
    store.seed_default_template_if_empty().unwrap();
    for weekday in weekdays {
        assert_eq!(
            store.template_for(weekday).unwrap(),
            default_template(Weekday::Monday)
        );
    }
    assert_eq!(store.template_for(Weekday::Saturday).unwrap(), Vec::new());
    assert_eq!(store.template_for(Weekday::Sunday).unwrap(), Vec::new());

    store.seed_default_template_if_empty().unwrap();
    let total: usize = weekdays
        .into_iter()
        .map(|weekday| store.template_for(weekday).unwrap().len())
        .sum();
    assert_eq!(total, 20);
}

#[test]
fn day_templates_seeds_on_first_read_and_returns_all_seven() {
    let dir = tempfile::tempdir().unwrap();
    let store = TaskStore::open(&dir.path().join("tally.db"), &[5u8; 32]).unwrap();

    let templates = store.day_templates().unwrap();

    assert_eq!(templates.len(), 7);
    let wednesday = templates
        .iter()
        .find(|(weekday, _)| *weekday == Weekday::Wednesday)
        .unwrap();
    assert_eq!(wednesday.1, default_template(Weekday::Monday));
    let saturday = templates
        .iter()
        .find(|(weekday, _)| *weekday == Weekday::Saturday)
        .unwrap();
    assert_eq!(saturday.1.len(), 0);
    assert_eq!(store.day_templates().unwrap(), templates);
}

#[test]
fn block_round_trips_through_the_store_and_tasks_in_block_follow_order() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = TaskStore::open(&dir.path().join("tally.db"), &[5u8; 32]).unwrap();
    let day = date(2026, 12, 1);
    let mut block = Block::new(
        day,
        540,
        660,
        BlockKind::Deep,
        Flexibility::Committed,
        ts(1),
    )
    .unwrap();
    block.note = Some("deep work".into());
    store.insert_block(&block).unwrap();

    let mut second = Task::new("second", ts(1)).unwrap();
    second.plan(Some(block.id), Some(1), ts(2));
    let mut first = Task::new("first", ts(1)).unwrap();
    first.plan(Some(block.id), Some(0), ts(2));
    let unplanned = Task::new("unplanned", ts(1)).unwrap();
    for task in [&second, &unplanned, &first] {
        store.insert(task).unwrap();
    }

    let ids: Vec<_> = store
        .tasks_in_block(block.id)
        .unwrap()
        .iter()
        .map(|task| task.id)
        .collect();
    assert_eq!(ids, vec![first.id, second.id]);
    assert_eq!(store.all_blocks().unwrap(), vec![block]);
}

/// Builds an event with no reason and no snapshots.
fn event_of(id: &str, task_id: Option<&str>, kind: EventKind, at: &str) -> Event {
    Event {
        id: id.parse().unwrap(),
        task_id: task_id.map(|task_id| task_id.parse().unwrap()),
        kind,
        at: at.parse().unwrap(),
        reason: None,
        before: None,
        after: None,
    }
}

#[test]
fn v4_fixture_migrates_to_v7_without_losing_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    create_v4_fixture(&path);

    let store = TaskStore::open(&path, &[4u8; 32]).unwrap();
    assert_eq!(store.schema_version().unwrap(), 9);
    assert_eq!(store.all_folders().unwrap(), [] as [tally_core::Folder; 0]);
    store.project_meta().unwrap();

    let expected_tasks = vec![
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap(),
            title: "Legacy waiting 日本語".into(),
            notes: Some("kept notes 🎌".into()),
            // R10: a waiting row without an assignee becomes active, keeping
            // the start instant and leaving delegation empty.
            state: State::Active,
            priority: Priority::P1,
            kind: Kind::Deep,
            project_id: None,
            section_id: None,
            block_id: None,
            planned_order: None,
            due_on: Some("2026-12-03".parse().unwrap()),
            deadline_on: None,
            estimate_min: Some(30),
            snooze_until: None,
            started_at: Some("2026-11-28T09:00:00Z".parse().unwrap()),
            activated_at: None,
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
            created_at: "2026-12-01T06:00:00Z".parse().unwrap(),
            updated_at: "2026-12-01T06:10:00Z".parse().unwrap(),
        },
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap(),
            title: "Active thing".into(),
            notes: None,
            state: State::Active,
            priority: Priority::P4,
            kind: Kind::Admin,
            project_id: None,
            section_id: None,
            block_id: None,
            planned_order: None,
            due_on: None,
            deadline_on: None,
            estimate_min: None,
            snooze_until: None,
            started_at: None,
            activated_at: None,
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
            created_at: "2026-12-01T06:05:00Z".parse().unwrap(),
            updated_at: "2026-12-01T06:05:00Z".parse().unwrap(),
        },
    ];
    let expected_events = vec![
        Event {
            before: Some(serde_json::json!({"state": "inbox"})),
            after: Some(serde_json::json!({"state": "waiting"})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FB4",
                Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
                EventKind::Triaged,
                "2026-12-01T06:10:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({"state": "inbox", "priority": "P4"})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FB5",
                Some("01ARZ3NDEKTSV4RRFFQ69G5FAW"),
                EventKind::Captured,
                "2026-12-01T06:05:00Z",
            )
        },
    ];
    let expected_person = Person {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FB3".parse().unwrap(),
        name: "Priya".into(),
        handle: Some("@priya".into()),
        notes: None,
        created_at: "2026-01-01T00:00:00Z".parse().unwrap(),
        updated_at: "2026-01-01T00:00:00Z".parse().unwrap(),
    };
    let expected_undo = UndoEntry {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FC1".parse().unwrap(),
        seq: 1,
        at: "2026-12-01T06:20:00Z".parse().unwrap(),
        label: "legacy entry".into(),
        undo_ops: Vec::new(),
        redo_ops: Vec::new(),
        undone: false,
    };

    assert_eq!(store.all().unwrap(), expected_tasks);
    assert_eq!(store.events().unwrap(), expected_events);
    assert_eq!(store.all_persons().unwrap(), vec![expected_person.clone()]);
    assert_eq!(store.undo_entries(10).unwrap(), vec![expected_undo.clone()]);
    drop(store);

    // Reopening is a no-op: the version is already current and no row changes.
    let reopened = TaskStore::open(&path, &[4u8; 32]).unwrap();
    assert_eq!(reopened.schema_version().unwrap(), 9);
    assert_eq!(reopened.all().unwrap(), expected_tasks);
    assert_eq!(reopened.events().unwrap(), expected_events);
    assert_eq!(reopened.all_persons().unwrap(), vec![expected_person]);
    assert_eq!(reopened.undo_entries(10).unwrap(), vec![expected_undo]);
}

#[test]
fn v4_legacy_waiting_restore_task_normalizes_on_undo_and_redo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    create_v4_fixture(&path);

    let mut undo_task = Task::new("legacy waiting undo", ts(1)).unwrap();
    undo_task.id = "01ARZ3NDEKTSV4RRFFQ69G5FAY".parse().unwrap();
    undo_task.state = State::Waiting;
    let mut redo_task = Task::new("legacy waiting redo", ts(1)).unwrap();
    redo_task.id = "01ARZ3NDEKTSV4RRFFQ69G5FAZ".parse().unwrap();
    redo_task.state = State::Waiting;
    let undo_json =
        serde_json::to_string(&vec![UndoOp::RestoreTask(Box::new(undo_task.clone()))]).unwrap();
    let redo_json =
        serde_json::to_string(&vec![UndoOp::RestoreTask(Box::new(redo_task.clone()))]).unwrap();
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(&format!("PRAGMA key = \"x'{}'\";", "04".repeat(32)))
            .unwrap();
        conn.execute(
            "UPDATE undo_log SET undo_json = ?1, redo_json = ?2 WHERE id = ?3",
            rusqlite::params![undo_json, redo_json, "01ARZ3NDEKTSV4RRFFQ69G5FC1"],
        )
        .unwrap();
    }

    let store = TaskStore::open(&path, &[4u8; 32]).unwrap();
    let tasks = store.all().unwrap();
    let undo_entries = store.undo_entries(50).unwrap();
    let templates = store.day_templates().unwrap();
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries,
            templates,
            tasks,
            projects: store.all_projects().unwrap(),
            sections: store.all_sections().unwrap(),
            persons: store.all_persons().unwrap(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        store,
        Box::new(FixedClock::at(date(2026, 12, 1))),
    );

    let undone = controller.undo().unwrap();
    assert_eq!(undone.label, "legacy entry");
    let restored = controller.get(undo_task.id).unwrap();
    assert_eq!(restored.state, State::Active, "legacy waiting undo");
    assert_eq!(restored.assignee_id, None);
    assert_eq!(restored.delegated_at, None);
    assert_eq!(restored.chase_on, None);

    let redone = controller.redo().unwrap();
    assert_eq!(redone.label, "legacy entry");
    let restored = controller.get(redo_task.id).unwrap();
    assert_eq!(restored.state, State::Active, "legacy waiting redo");
    assert_eq!(restored.assignee_id, None);
    assert_eq!(restored.delegated_at, None);
    assert_eq!(restored.chase_on, None);
}

#[test]
fn v3_fixture_migrates_to_v7_without_losing_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    create_v3_fixture(&path);

    let store = TaskStore::open(&path, &[4u8; 32]).unwrap();
    assert_eq!(store.schema_version().unwrap(), 9);
    assert_eq!(store.all_folders().unwrap(), [] as [tally_core::Folder; 0]);
    store.project_meta().unwrap();

    let expected_tasks = vec![
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAY".parse().unwrap(),
            title: "Finished thing".into(),
            notes: None,
            state: State::Done,
            priority: Priority::P3,
            kind: Kind::Admin,
            project_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FB1".parse().unwrap()),
            section_id: None,
            block_id: None,
            planned_order: None,
            due_on: None,
            deadline_on: None,
            estimate_min: Some(45),
            snooze_until: None,
            started_at: Some("2026-11-30T10:30:00Z".parse().unwrap()),
            activated_at: None,
            completed_at: Some("2026-11-30T12:00:00Z".parse().unwrap()),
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
            created_at: "2026-11-30T10:00:00Z".parse().unwrap(),
            updated_at: "2026-11-30T12:00:00Z".parse().unwrap(),
        },
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAZ".parse().unwrap(),
            title: "Dropped thing".into(),
            notes: None,
            state: State::Dropped,
            priority: Priority::P4,
            kind: Kind::Deep,
            project_id: None,
            section_id: None,
            block_id: None,
            planned_order: None,
            due_on: None,
            deadline_on: None,
            estimate_min: None,
            snooze_until: None,
            started_at: None,
            activated_at: None,
            completed_at: None,
            dropped_at: Some("2026-11-30T13:00:00Z".parse().unwrap()),
            assignee_id: None,
            delegated_at: None,
            chase_on: None,
            recurrence: None,
            recur_anchor: None,
            series_id: None,
            pref_block: None,
            pref_block_offered_on: None,
            due_hold_checked_on: None,
            created_at: "2026-11-30T12:30:00Z".parse().unwrap(),
            updated_at: "2026-11-30T13:00:00Z".parse().unwrap(),
        },
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap(),
            title: "Migrated v3 task".into(),
            notes: Some("Line one — 日本語 👨‍👩‍👧‍👦 and accents é".into()),
            state: State::Active,
            priority: Priority::P1,
            kind: Kind::Deep,
            project_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FB1".parse().unwrap()),
            section_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FB2".parse().unwrap()),
            block_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FD1".parse().unwrap()),
            planned_order: Some(0),
            due_on: Some("2026-12-02".parse().unwrap()),
            deadline_on: None,
            estimate_min: Some(90),
            snooze_until: None,
            started_at: None,
            activated_at: Some("2026-12-01T07:00:00Z".parse().unwrap()),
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
            created_at: "2026-12-01T06:00:00Z".parse().unwrap(),
            updated_at: "2026-12-01T08:00:00Z".parse().unwrap(),
        },
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap(),
            title: "Inbox thing".into(),
            notes: None,
            state: State::Inbox,
            priority: Priority::P4,
            kind: Kind::Admin,
            project_id: None,
            section_id: None,
            block_id: None,
            planned_order: None,
            due_on: None,
            deadline_on: None,
            estimate_min: None,
            snooze_until: Some("2026-12-02T09:00:00Z".parse().unwrap()),
            started_at: None,
            activated_at: None,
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
            created_at: "2026-12-01T06:10:00Z".parse().unwrap(),
            updated_at: "2026-12-01T06:20:00Z".parse().unwrap(),
        },
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAX".parse().unwrap(),
            title: "Waiting on Priya".into(),
            notes: None,
            state: State::Active,
            priority: Priority::P2,
            kind: Kind::Reactive,
            project_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FB1".parse().unwrap()),
            section_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FC2".parse().unwrap()),
            block_id: None,
            planned_order: None,
            due_on: Some("2026-12-03".parse().unwrap()),
            deadline_on: None,
            estimate_min: Some(15),
            snooze_until: None,
            started_at: None,
            activated_at: None,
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
            created_at: "2026-12-01T06:30:00Z".parse().unwrap(),
            updated_at: "2026-12-01T07:20:00Z".parse().unwrap(),
        },
        Task {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FBA".parse().unwrap(),
            title: "Second planned".into(),
            notes: None,
            state: State::Active,
            priority: Priority::P3,
            kind: Kind::Admin,
            project_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FB1".parse().unwrap()),
            section_id: None,
            block_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FD2".parse().unwrap()),
            planned_order: Some(0),
            due_on: None,
            deadline_on: Some("2026-12-04".parse().unwrap()),
            estimate_min: Some(30),
            snooze_until: None,
            started_at: None,
            activated_at: None,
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
            created_at: "2026-12-01T06:40:00Z".parse().unwrap(),
            updated_at: "2026-12-01T07:25:00Z".parse().unwrap(),
        },
    ];
    let expected_events = vec![
        Event {
            after: Some(serde_json::json!({"name": "Work"})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FC5",
                None,
                EventKind::ProjectCreated,
                "2026-01-01T00:00:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({"name": "Now"})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FC6",
                None,
                EventKind::SectionCreated,
                "2026-01-01T00:05:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({"name": "Priya"})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FC7",
                None,
                EventKind::PersonCreated,
                "2026-01-01T00:10:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({"name": "Élodie"})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FC9",
                None,
                EventKind::PersonCreated,
                "2026-01-01T00:15:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({"name": "Old"})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FC8",
                None,
                EventKind::ProjectCreated,
                "2026-01-01T00:20:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({"archived_at": "2026-06-01T00:00:00Z"})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FCC",
                None,
                EventKind::ProjectArchived,
                "2026-06-01T00:00:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({
                "state": "done",
                "completed_at": "2026-11-30T12:00:00Z"
            })),
            before: Some(serde_json::json!({"state": "active"})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FB8",
                Some("01ARZ3NDEKTSV4RRFFQ69G5FAY"),
                EventKind::Completed,
                "2026-11-30T12:00:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({
                "state": "dropped",
                "dropped_at": "2026-11-30T13:00:00Z"
            })),
            before: Some(serde_json::json!({"state": "active"})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FB9",
                Some("01ARZ3NDEKTSV4RRFFQ69G5FAZ"),
                EventKind::Dropped,
                "2026-11-30T13:00:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({
                "date": "2026-12-01",
                "start_min": 540,
                "end_min": 660
            })),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FCF",
                None,
                EventKind::BlockCreated,
                "2026-12-01T05:00:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({"state": "inbox", "priority": "P4"})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FB4",
                Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
                EventKind::Captured,
                "2026-12-01T06:00:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({
                "date": "2026-12-01",
                "start_min": 660,
                "end_min": 720
            })),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FD3",
                None,
                EventKind::BlockCreated,
                "2026-12-01T06:00:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({
                "project_id": "01ARZ3NDEKTSV4RRFFQ69G5FB1",
                "section_id": "01ARZ3NDEKTSV4RRFFQ69G5FB2"
            })),
            before: Some(serde_json::json!({"project_id": null, "section_id": null})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FCA",
                Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
                EventKind::Assigned,
                "2026-12-01T06:05:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({"snooze_until": "2026-12-02T09:00:00Z"})),
            before: Some(serde_json::json!({"snooze_until": null})),
            reason: Some("until tomorrow".into()),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FDA",
                Some("01ARZ3NDEKTSV4RRFFQ69G5FAW"),
                EventKind::Snoozed,
                "2026-12-01T06:15:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({"start_min": 540, "end_min": 660})),
            before: Some(serde_json::json!({"start_min": 600, "end_min": 720})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FDC",
                None,
                EventKind::BlockMoved,
                "2026-12-01T06:30:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({"kind": 2, "flexibility": 1})),
            before: Some(serde_json::json!({"kind": 0, "flexibility": 0})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FDD",
                None,
                EventKind::BlockChanged,
                "2026-12-01T06:35:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({
                "date": "2026-11-30",
                "start_min": 900,
                "end_min": 960
            })),
            reason: Some("replaced by a shorter block".into()),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FDE",
                None,
                EventKind::BlockDeleted,
                "2026-12-01T06:40:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({
                "state": "active",
                "started_at": "2026-12-01T07:00:00Z"
            })),
            before: Some(serde_json::json!({"state": "active", "started_at": null})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FB6",
                Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
                EventKind::Started,
                "2026-12-01T07:00:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({"state": "waiting"})),
            before: Some(serde_json::json!({"state": "inbox"})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FB7",
                Some("01ARZ3NDEKTSV4RRFFQ69G5FAX"),
                EventKind::Triaged,
                "2026-12-01T07:05:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({"priority": "P2"})),
            before: Some(serde_json::json!({"priority": "P3"})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FCB",
                Some("01ARZ3NDEKTSV4RRFFQ69G5FAX"),
                EventKind::PriorityChanged,
                "2026-12-01T07:10:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({"due_on": "2026-12-03"})),
            before: Some(serde_json::json!({"due_on": null})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FCD",
                Some("01ARZ3NDEKTSV4RRFFQ69G5FAX"),
                EventKind::DueChanged,
                "2026-12-01T07:15:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({
                "block_id": "01ARZ3NDEKTSV4RRFFQ69G5FD1",
                "planned_order": 0
            })),
            before: Some(serde_json::json!({"block_id": null, "planned_order": null})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FCE",
                Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
                EventKind::TaskPlanned,
                "2026-12-01T07:20:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({"assignments": 2})),
            reason: Some("accepted the morning plan".into()),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FDB",
                None,
                EventKind::PlanAccepted,
                "2026-12-01T07:22:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({
                "block_id": "01ARZ3NDEKTSV4RRFFQ69G5FD2",
                "planned_order": 0
            })),
            before: Some(serde_json::json!({"block_id": null, "planned_order": null})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FF2",
                Some("01ARZ3NDEKTSV4RRFFQ69G5FBA"),
                EventKind::TaskPlanned,
                "2026-12-01T07:25:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({"key": "wip_cap", "value": "5"})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FBA",
                None,
                EventKind::SettingChanged,
                "2026-12-01T07:30:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({"key": "theme", "value": "dark"})),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FD4",
                None,
                EventKind::SettingChanged,
                "2026-12-01T07:35:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({
                "held_id": "01ARZ3NDEKTSV4RRFFQ69G5FE9",
                "action": "dismiss"
            })),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FDF",
                Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
                EventKind::HeldResolved,
                "2026-12-01T08:00:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({
                "held_id": "01ARZ3NDEKTSV4RRFFQ69G5FE1",
                "proposed_action": "swap"
            })),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FE3",
                Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
                EventKind::HeldArrived,
                "2026-12-01T08:05:00Z",
            )
        },
        Event {
            after: Some(serde_json::json!({
                "held_id": "01ARZ3NDEKTSV4RRFFQ69G5FE2",
                "proposed_action": "defer"
            })),
            ..event_of(
                "01ARZ3NDEKTSV4RRFFQ69G5FE4",
                Some("01ARZ3NDEKTSV4RRFFQ69G5FAX"),
                EventKind::HeldArrived,
                "2026-12-01T08:10:00Z",
            )
        },
    ];
    let expected_block_one = Block {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FD1".parse().unwrap(),
        date: date(2026, 12, 1),
        start_min: 540,
        end_min: 660,
        kind: BlockKind::Deep,
        project_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FB1".parse().unwrap()),
        section_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FB2".parse().unwrap()),
        flexibility: Flexibility::Committed,
        note: Some("deep work".into()),
        created_at: "2026-12-01T05:00:00Z".parse().unwrap(),
    };
    let expected_block_two = Block {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FD2".parse().unwrap(),
        date: date(2026, 12, 1),
        start_min: 660,
        end_min: 720,
        kind: BlockKind::Admin,
        project_id: None,
        section_id: None,
        flexibility: Flexibility::Flexible,
        note: None,
        created_at: "2026-12-01T06:00:00Z".parse().unwrap(),
    };
    let expected_held = vec![
        HeldItem {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FE1".parse().unwrap(),
            task_id: "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap(),
            arrived_at: "2026-12-01T08:05:00Z".parse().unwrap(),
            expires_at: "2026-12-01T08:35:00Z".parse().unwrap(),
            proposed_action: ProposedAction::Swap,
            created_at: "2026-12-01T08:05:00Z".parse().unwrap(),
        },
        HeldItem {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FE2".parse().unwrap(),
            task_id: "01ARZ3NDEKTSV4RRFFQ69G5FAX".parse().unwrap(),
            arrived_at: "2026-12-01T08:10:00Z".parse().unwrap(),
            expires_at: "2026-12-01T08:40:00Z".parse().unwrap(),
            proposed_action: ProposedAction::Defer,
            created_at: "2026-12-01T08:10:00Z".parse().unwrap(),
        },
    ];

    assert_eq!(store.all().unwrap(), expected_tasks);
    assert_eq!(store.events().unwrap(), expected_events);
    assert_eq!(
        store.all_blocks().unwrap(),
        vec![expected_block_one.clone(), expected_block_two.clone()]
    );
    assert_eq!(
        store.blocks_for_date(date(2026, 12, 1)).unwrap(),
        vec![expected_block_one.clone(), expected_block_two.clone()]
    );
    assert_eq!(store.held_items().unwrap(), expected_held);
    assert_eq!(
        store.tasks_in_block(expected_block_one.id).unwrap(),
        vec![expected_tasks[2].clone()]
    );
    assert_eq!(
        store.tasks_in_block(expected_block_two.id).unwrap(),
        vec![expected_tasks[5].clone()]
    );
    let expected_old = Project {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FC1".parse().unwrap(),
        name: "Old".into(),
        color: None,
        archived_at: Some("2026-06-01T00:00:00Z".parse().unwrap()),
        created_at: "2026-01-01T00:20:00Z".parse().unwrap(),
    };
    let expected_work = Project {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FB1".parse().unwrap(),
        name: "Work".into(),
        color: Some("#3355ff".into()),
        archived_at: None,
        created_at: "2026-01-01T00:00:00Z".parse().unwrap(),
    };
    let expected_now = Section {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FB2".parse().unwrap(),
        project_id: expected_work.id,
        name: "Now".into(),
        position: 0,
    };
    let expected_later = Section {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FC2".parse().unwrap(),
        project_id: expected_work.id,
        name: "Later".into(),
        position: 1,
    };
    let expected_priya = Person {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FB3".parse::<PersonId>().unwrap(),
        name: "Priya".into(),
        handle: Some("@priya".into()),
        notes: None,
        created_at: "2026-01-01T00:00:00Z".parse().unwrap(),
        updated_at: "2026-01-01T00:00:00Z".parse().unwrap(),
    };
    let expected_elodie = Person {
        id: "01ARZ3NDEKTSV4RRFFQ69G5FC3".parse::<PersonId>().unwrap(),
        name: "Élodie".into(),
        handle: None,
        notes: Some("design lead".into()),
        created_at: "2026-01-01T00:10:00Z".parse().unwrap(),
        updated_at: "2026-01-06T12:05:00Z".parse().unwrap(),
    };
    assert_eq!(
        store.all_projects().unwrap(),
        vec![expected_old.clone(), expected_work.clone()]
    );
    assert_eq!(
        store.all_sections().unwrap(),
        vec![expected_now.clone(), expected_later.clone()]
    );
    assert_eq!(
        store.all_persons().unwrap(),
        vec![expected_priya.clone(), expected_elodie.clone()]
    );
    assert_eq!(
        store.get_setting(settings_key()).unwrap().as_deref(),
        Some("5")
    );
    assert_eq!(store.get_setting("theme").unwrap().as_deref(), Some("dark"));
    let monday = vec![
        tally_core::TemplateBlock {
            start_min: 540,
            end_min: 660,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
            position: 0,
        },
        tally_core::TemplateBlock {
            start_min: 660,
            end_min: 720,
            kind: BlockKind::Reactive,
            flexibility: Flexibility::Flexible,
            position: 1,
        },
        tally_core::TemplateBlock {
            start_min: 780,
            end_min: 900,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
            position: 2,
        },
        tally_core::TemplateBlock {
            start_min: 900,
            end_min: 1020,
            kind: BlockKind::Admin,
            flexibility: Flexibility::Flexible,
            position: 3,
        },
    ];
    let tuesday = vec![
        tally_core::TemplateBlock {
            start_min: 600,
            end_min: 660,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
            position: 0,
        },
        tally_core::TemplateBlock {
            start_min: 660,
            end_min: 720,
            kind: BlockKind::Admin,
            flexibility: Flexibility::Flexible,
            position: 1,
        },
    ];
    assert_eq!(store.template_for(Weekday::Monday).unwrap(), monday);
    assert_eq!(store.template_for(Weekday::Tuesday).unwrap(), tuesday);
    assert_eq!(store.template_for(Weekday::Wednesday).unwrap(), Vec::new());
    assert_eq!(store.template_for(Weekday::Thursday).unwrap(), Vec::new());
    assert_eq!(store.template_for(Weekday::Friday).unwrap(), Vec::new());
    assert_eq!(store.template_for(Weekday::Saturday).unwrap(), Vec::new());
    assert_eq!(store.template_for(Weekday::Sunday).unwrap(), Vec::new());
    assert_eq!(store.undo_entries(50).unwrap(), Vec::new());
    drop(store);

    // The migrated vault accepts a journal entry and applies its operations
    // through the same methods the controller uses.
    let mut store = TaskStore::open(&path, &[4u8; 32]).unwrap();
    let inbox = store
        .get(&"01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap())
        .unwrap()
        .unwrap();
    let mut dropped = inbox.clone();
    dropped.state = State::Dropped;
    dropped.dropped_at = Some("2026-12-02T06:00:00Z".parse().unwrap());
    dropped.updated_at = "2026-12-02T06:00:00Z".parse().unwrap();
    store.update(&dropped).unwrap();
    let entry = UndoEntry {
        id: UndoId::new(),
        seq: 0,
        at: ts(9),
        label: "drop task".into(),
        undo_ops: vec![UndoOp::RestoreTask(Box::new(inbox.clone()))],
        redo_ops: vec![UndoOp::RestoreTask(Box::new(dropped.clone()))],
        undone: false,
    };
    let stored = store.push_undo(&entry).unwrap();
    assert_eq!(stored.seq, 1);
    store
        .apply_ops_and_mark(stored.id, true, &stored.undo_ops)
        .unwrap();
    assert_eq!(store.get(&inbox.id).unwrap(), Some(inbox));
    let mut undone_entry = stored.clone();
    undone_entry.undone = true;
    assert_eq!(store.undo_entries(10).unwrap(), vec![undone_entry.clone()]);
    drop(store);

    // Reopening must not migrate again, rewrite rows, or disturb the journal.
    let reopened = TaskStore::open(&path, &[4u8; 32]).unwrap();
    assert_eq!(reopened.schema_version().unwrap(), 9);
    assert_eq!(reopened.all().unwrap(), expected_tasks);
    assert_eq!(reopened.events().unwrap(), expected_events);
    assert_eq!(
        reopened.all_blocks().unwrap(),
        vec![expected_block_one, expected_block_two]
    );
    assert_eq!(reopened.held_items().unwrap(), expected_held);
    assert_eq!(
        reopened.all_projects().unwrap(),
        vec![expected_old, expected_work]
    );
    assert_eq!(
        reopened.all_sections().unwrap(),
        vec![expected_now, expected_later]
    );
    assert_eq!(
        reopened.all_persons().unwrap(),
        vec![expected_priya, expected_elodie]
    );
    assert_eq!(reopened.template_for(Weekday::Monday).unwrap(), monday);
    assert_eq!(reopened.template_for(Weekday::Tuesday).unwrap(), tuesday);
    for weekday in [
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ] {
        assert_eq!(reopened.template_for(weekday).unwrap(), Vec::new());
    }
    assert_eq!(
        reopened.get_setting(settings_key()).unwrap().as_deref(),
        Some("5")
    );
    assert_eq!(reopened.undo_entries(10).unwrap(), vec![undone_entry]);
    drop(reopened);

    // A second reopen is still a no-op migration.
    let reopened = TaskStore::open(&path, &[4u8; 32]).unwrap();
    assert_eq!(reopened.schema_version().unwrap(), 9);
    assert_eq!(reopened.all().unwrap(), expected_tasks);
    assert_eq!(reopened.events().unwrap(), expected_events);
    assert_eq!(reopened.all_blocks().unwrap().len(), 2);
    assert_eq!(reopened.held_items().unwrap(), expected_held);
    assert_eq!(reopened.template_for(Weekday::Monday).unwrap(), monday);
    assert_eq!(reopened.template_for(Weekday::Friday).unwrap(), Vec::new());
}

#[test]
fn a_real_store_defer_then_undo_restores_the_held_row_and_removes_tomorrows_blocks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let today = date(2026, 11, 26);
    let tomorrow = date(2026, 11, 27);
    let mut clock = FixedClock::at(today);
    clock.advance(ts_within(today, 18, 0), today);

    let full = Block::new(
        today,
        540,
        660,
        BlockKind::Deep,
        Flexibility::Committed,
        ts_within(today, 8, 0),
    )
    .unwrap();
    let mut blocker = Task::new("blocker", ts_within(today, 7, 0)).unwrap();
    blocker.state = State::Active;
    blocker.activated_at = Some(ts_within(today, 7, 0));
    blocker.priority = Priority::P2;
    blocker.kind = Kind::Deep;
    blocker.estimate_min = Some(120);
    blocker.plan(Some(full.id), Some(0), ts_within(today, 8, 0));
    let mut incoming = Task::new("incoming", ts_within(today, 17, 0)).unwrap();
    incoming.state = State::Active;
    incoming.activated_at = Some(ts_within(today, 17, 0));
    incoming.priority = Priority::P2;
    incoming.kind = Kind::Deep;
    incoming.estimate_min = Some(120);
    let held = HeldItem {
        id: HeldId::new(),
        task_id: incoming.id,
        arrived_at: ts_within(today, 17, 0),
        expires_at: ts_within(today, 23, 0),
        proposed_action: ProposedAction::Defer,
        created_at: ts_within(today, 17, 0),
    };

    let store = {
        let mut store = TaskStore::open(&path, &[7u8; 32]).unwrap();
        store.insert_block(&full).unwrap();
        store.insert(&blocker).unwrap();
        store.insert(&incoming).unwrap();
        store.insert_held(&held).unwrap();
        store
    };
    let templates = vec![
        (Weekday::Thursday, default_template(Weekday::Thursday)),
        (Weekday::Friday, default_template(Weekday::Friday)),
    ];
    let mut controller = Controller::new(
        ControllerSeed {
            tasks: vec![blocker.clone(), incoming.clone()],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: vec![full.clone()],
            held: vec![held.clone()],
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
            undo_entries: Vec::new(),
            templates,
        },
        store,
        Box::new(clock),
    );

    assert_eq!(
        controller
            .dispatch(Command::ResolveHeld {
                id: held.id,
                action: HeldResolution::Defer,
            })
            .unwrap(),
        Change::HeldResolved {
            id: held.id,
            notice: None,
        }
    );
    assert_eq!(controller.blocks(tomorrow).len(), 4);
    let morning = controller
        .blocks(tomorrow)
        .into_iter()
        .find(|block| (block.start_min, block.end_min) == (540, 660))
        .unwrap()
        .id;
    assert_eq!(controller.get(incoming.id).unwrap().block_id, Some(morning));
    assert_eq!(controller.held(), [] as [&HeldItem; 0]);
    assert!(controller.can_undo());

    // Inspect the real store after the defer, then rebuild a controller from
    // the persisted rows and journal so undo runs the same path as a restart.
    let store = controller.into_sink();
    let after_defer = store.events().unwrap();
    assert_eq!(after_defer.len(), 5);
    assert_eq!(
        after_defer
            .iter()
            .filter(|event| event.kind == EventKind::BlockCreated)
            .count(),
        4
    );
    assert_eq!(
        after_defer
            .iter()
            .filter(|event| event.kind == EventKind::HeldResolved)
            .count(),
        1
    );
    let persisted_blocker = store.get(&blocker.id).unwrap().unwrap();
    assert_eq!(persisted_blocker.block_id, Some(full.id));
    assert_eq!(persisted_blocker.planned_order, Some(0));
    let tasks = store.all().unwrap();
    let blocks = store.all_blocks().unwrap();
    let held_rows = store.held_items().unwrap();
    let entries = store.undo_entries(50).unwrap();
    assert_eq!(held_rows, [] as [HeldItem; 0]);
    assert_eq!(entries.len(), 1);
    let mut restarted_clock = FixedClock::at(today);
    restarted_clock.advance(ts_within(today, 18, 0), today);
    let mut controller = Controller::new(
        ControllerSeed {
            tasks,
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks,
            held: held_rows,
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
            undo_entries: entries,
            templates: vec![
                (Weekday::Thursday, default_template(Weekday::Thursday)),
                (Weekday::Friday, default_template(Weekday::Friday)),
            ],
        },
        store,
        Box::new(restarted_clock),
    );

    let outcome = controller.undo().unwrap();
    assert_eq!(outcome.label, "resolve held item");
    assert!(outcome.undone);
    assert_eq!(controller.blocks(tomorrow), [] as [&Block; 0]);
    assert_eq!(controller.blocks(today).len(), 1);
    assert_eq!(controller.get(incoming.id).unwrap().block_id, None);
    assert_eq!(controller.get(incoming.id).unwrap().planned_order, None);
    assert_eq!(controller.get(blocker.id).unwrap().block_id, Some(full.id));
    assert_eq!(controller.get(blocker.id).unwrap().planned_order, Some(0));
    assert_eq!(controller.held().len(), 1);
    assert_eq!(controller.held()[0].id, held.id);

    let store = controller.into_sink();
    let after_undo = store.events().unwrap();
    assert_eq!(after_undo.len(), 6);
    assert_eq!(
        after_undo
            .iter()
            .filter(|event| event.kind == EventKind::BlockCreated)
            .count(),
        4
    );
    assert_eq!(
        after_undo
            .iter()
            .filter(|event| event.kind == EventKind::HeldResolved)
            .count(),
        1
    );
    assert_eq!(
        after_undo
            .iter()
            .filter(|event| event.kind == EventKind::Undone)
            .count(),
        1
    );
    assert_eq!(store.all_blocks().unwrap(), vec![full.clone()]);
    assert_eq!(store.held_items().unwrap(), vec![held.clone()]);
    let incoming_after_undo = store.get(&incoming.id).unwrap().unwrap();
    assert_eq!(incoming_after_undo.block_id, None);
    assert_eq!(incoming_after_undo.planned_order, None);
    let blocker_after_undo = store.get(&blocker.id).unwrap().unwrap();
    assert_eq!(blocker_after_undo.block_id, Some(full.id));
    assert_eq!(blocker_after_undo.planned_order, Some(0));
    let journal = store.undo_entries(10).unwrap();
    assert_eq!(journal.len(), 1);
    assert_eq!(journal[0].label, "resolve held item");
    assert!(journal[0].undone);
    drop(store);

    let reopened = TaskStore::open(&path, &[7u8; 32]).unwrap();
    assert_eq!(reopened.events().unwrap(), after_undo);
    assert_eq!(reopened.all_blocks().unwrap(), vec![full.clone()]);
    assert_eq!(reopened.held_items().unwrap(), vec![held]);
    let incoming_after_reopen = reopened.get(&incoming.id).unwrap().unwrap();
    assert_eq!(incoming_after_reopen.block_id, None);
    assert_eq!(incoming_after_reopen.planned_order, None);
    let blocker_after_reopen = reopened.get(&blocker.id).unwrap().unwrap();
    assert_eq!(blocker_after_reopen.block_id, Some(full.id));
    assert_eq!(blocker_after_reopen.planned_order, Some(0));
    assert!(reopened.undo_entries(10).unwrap()[0].undone);
}

/// Builds a controller over a real store whose blocks are created in `order`.
///
/// Creation order fixes the ids, so a test can make a later-in-the-day block
/// sort before an earlier one in an operation batch.
fn controller_with_created_blocks(
    path: &std::path::Path,
    day: LocalDate,
    order: &[(u16, u16, BlockKind, Flexibility)],
) -> Controller<TaskStore> {
    let store = TaskStore::open(path, &[3u8; 32]).unwrap();
    let mut controller = Controller::new(
        ControllerSeed {
            tasks: Vec::new(),
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
            undo_entries: Vec::new(),
            templates: Vec::new(),
        },
        store,
        Box::new(FixedClock {
            now: ts_within(day, 6, 0),
            date: day,
        }),
    );
    for (start_min, end_min, kind, flexibility) in order {
        controller
            .dispatch(Command::CreateBlock {
                date: day,
                start_min: *start_min,
                end_min: *end_min,
                kind: *kind,
                flexibility: *flexibility,
                project: None,
                section: None,
            })
            .unwrap();
    }
    controller
}

fn blocks_on(controller: &Controller<TaskStore>, day: LocalDate) -> Vec<Block> {
    controller.blocks(day).into_iter().cloned().collect()
}

/// Completes a planned task on a template day, then undo/redo round-trips the
/// day's re-flowed flexible blocks through a real store.
fn completion_reflow_round_trip(
    path: &std::path::Path,
    day: LocalDate,
    order: &[(u16, u16, BlockKind, Flexibility)],
) {
    let mut controller = controller_with_created_blocks(path, day, order);
    let Change::Captured(id) = controller
        .dispatch(Command::Capture("planned /deep !p2".into()))
        .unwrap()
    else {
        panic!("expected a capture");
    };
    controller.dispatch(Command::Accept(id)).unwrap();
    controller
        .dispatch(Command::AcceptPlan { date: day })
        .unwrap();
    assert!(
        controller.get(id).unwrap().block_id.is_some(),
        "the task is planned before it is completed"
    );

    let original = blocks_on(&controller, day);
    controller.dispatch(Command::Complete(id)).unwrap();
    let reflowed = blocks_on(&controller, day);
    assert_ne!(
        reflowed, original,
        "completing the task reflows the flexible blocks"
    );

    assert_eq!(controller.undo().unwrap().label, "complete task");
    assert_eq!(
        blocks_on(&controller, day),
        original,
        "undo restores the original block times"
    );
    assert_eq!(controller.get(id).unwrap().state, State::Active);
    assert!(controller.get(id).unwrap().completed_at.is_none());

    assert_eq!(controller.redo().unwrap().label, "complete task");
    assert_eq!(
        blocks_on(&controller, day),
        reflowed,
        "redo reapplies the reflowed times in one batch"
    );
    assert_eq!(controller.get(id).unwrap().state, State::Done);

    let store = controller.into_sink();
    assert_eq!(store.all_blocks().unwrap(), reflowed);
}

#[test]
fn a_real_store_completion_reflow_undo_and_redo_round_trip() {
    let day = date(2026, 11, 25); // Wednesday
    let dir = tempfile::tempdir().unwrap();
    // The default Wednesday template creation order.
    let order = [
        (540, 660, BlockKind::Deep, Flexibility::Committed),
        (660, 720, BlockKind::Reactive, Flexibility::Flexible),
        (780, 900, BlockKind::Deep, Flexibility::Committed),
        (900, 1020, BlockKind::Admin, Flexibility::Flexible),
    ];

    completion_reflow_round_trip(&dir.path().join("tally.db"), day, &order);
}

#[test]
fn a_real_store_redo_restores_reflowed_blocks_created_in_reverse_id_order() {
    let day = date(2026, 11, 25); // Wednesday
    let dir = tempfile::tempdir().unwrap();
    // The 900-1020 block is created before the 660-720 block, so its id sorts
    // first. Redo then moves it onto 660-780 while 660-720 is still occupied.
    let order = [
        (540, 660, BlockKind::Deep, Flexibility::Committed),
        (900, 1020, BlockKind::Admin, Flexibility::Flexible),
        (780, 900, BlockKind::Deep, Flexibility::Committed),
        (660, 720, BlockKind::Reactive, Flexibility::Flexible),
    ];

    completion_reflow_round_trip(&dir.path().join("tally.db"), day, &order);
}

#[test]
fn a_real_store_defer_with_reflow_is_one_entry_that_undoes_the_whole_day() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let day = date(2026, 11, 25); // Wednesday
    let clock = FixedClock {
        now: ts_within(day, 9, 30),
        date: day,
    };
    let mut incoming = Task::new("incoming", ts_within(day, 9, 0)).unwrap();
    incoming.state = State::Active;
    incoming.activated_at = Some(ts_within(day, 9, 0));
    incoming.priority = Priority::P1;
    incoming.kind = Kind::Deep;
    incoming.estimate_min = Some(30);
    let item = HeldItem {
        id: HeldId::new(),
        task_id: incoming.id,
        arrived_at: ts_within(day, 9, 0),
        expires_at: ts_within(day, 23, 0),
        proposed_action: ProposedAction::Defer,
        created_at: ts_within(day, 9, 0),
    };
    let store = {
        let mut store = TaskStore::open(&path, &[3u8; 32]).unwrap();
        store.insert(&incoming).unwrap();
        store.insert_held(&item).unwrap();
        store
    };
    let mut controller = Controller::new(
        ControllerSeed {
            tasks: vec![incoming.clone()],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: vec![item.clone()],
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
            undo_entries: Vec::new(),
            templates: vec![(Weekday::Wednesday, default_template(Weekday::Wednesday))],
        },
        store,
        Box::new(clock),
    );
    // This is the automatic startup/Day-open path: it must not journal.
    assert_eq!(controller.materialise_day(day).unwrap().len(), 4);
    let before = blocks_on(&controller, day);

    controller
        .dispatch(Command::ResolveHeld {
            id: item.id,
            action: HeldResolution::Defer,
        })
        .unwrap();
    assert_ne!(blocks_on(&controller, day), before, "defer reflows the day");
    assert!(controller.get(incoming.id).unwrap().block_id.is_some());

    controller.undo().unwrap();

    assert_eq!(blocks_on(&controller, day), before);
    assert_eq!(controller.get(incoming.id).unwrap().block_id, None);
    assert_eq!(controller.held().len(), 1);
    assert_eq!(controller.held()[0].id, item.id);

    let store = controller.into_sink();
    let journal = store.undo_entries(10).unwrap();
    assert_eq!(journal.len(), 1, "one user action, one journal entry");
    assert_eq!(journal[0].label, "resolve held item");
    assert!(journal[0].undone);
    assert_eq!(store.all_blocks().unwrap(), before);
    assert_eq!(store.held_items().unwrap(), vec![item]);
}

#[test]
fn an_automatic_template_materialisation_keeps_redo_across_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let day1 = date(2026, 11, 25); // Wednesday
    let day2 = date(2026, 11, 26); // Thursday
    let key = [3u8; 32];
    let templates = vec![
        (Weekday::Wednesday, default_template(Weekday::Wednesday)),
        (Weekday::Thursday, default_template(Weekday::Thursday)),
    ];
    let task = Task::new("edited later", ts(1)).unwrap();
    let store = {
        let mut store = TaskStore::open(&path, &key).unwrap();
        store.insert(&task).unwrap();
        store
    };
    let mut controller = Controller::new(
        ControllerSeed {
            tasks: vec![task.clone()],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
            undo_entries: Vec::new(),
            templates: templates.clone(),
        },
        store,
        Box::new(FixedClock::at(day1)),
    );
    controller
        .dispatch(Command::SetPriority {
            id: task.id,
            priority: Priority::P2,
        })
        .unwrap();
    controller.undo().unwrap();
    assert!(controller.can_redo());

    // Restart on the next day: roll over, then let the automatic startup path
    // materialise the new weekday.
    let store = controller.into_sink();
    let entries = store.undo_entries(50).unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].undone);
    let mut restarted = Controller::new(
        ControllerSeed {
            tasks: store.all().unwrap(),
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: store.all_blocks().unwrap(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
            undo_entries: entries,
            templates,
        },
        store,
        Box::new(FixedClock {
            now: ts_within(day2, 9, 0),
            date: day2,
        }),
    );
    restarted.rollover(day2).unwrap();
    assert_eq!(restarted.materialise_day(day2).unwrap().len(), 4);
    assert!(
        restarted.can_redo(),
        "redo survives automatic materialisation"
    );

    assert_eq!(restarted.redo().unwrap().label, "set priority");
    assert_eq!(restarted.get(task.id).unwrap().priority, Priority::P2);

    let store = restarted.into_sink();
    let journal = store.undo_entries(10).unwrap();
    assert_eq!(journal.len(), 1, "materialisation writes no journal entry");
    assert!(!journal[0].undone);
}

#[test]
fn undo_journal_persists_ops_and_flags_across_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let key = [9u8; 32];
    let mut store = TaskStore::open(&path, &key).unwrap();
    let task = Task::new("journaled", ts(1)).unwrap();
    store.insert(&task).unwrap();
    let entry = UndoEntry {
        id: UndoId::new(),
        seq: 0,
        at: ts(2),
        label: "capture task".into(),
        undo_ops: vec![UndoOp::DeleteTask(task.id)],
        redo_ops: vec![UndoOp::RestoreTask(Box::new(task.clone()))],
        undone: false,
    };
    let stored = store.push_undo(&entry).unwrap();
    assert_eq!(stored.seq, 1);
    store
        .apply_ops_and_mark(stored.id, true, &stored.undo_ops)
        .unwrap();
    assert_eq!(store.get(&task.id).unwrap(), None);
    drop(store);

    let reopened = TaskStore::open(&path, &key).unwrap();
    let mut expected = stored;
    expected.undone = true;
    let entries = reopened.undo_entries(10).unwrap();
    assert_eq!(entries, vec![expected]);
    assert_eq!(reopened.get(&task.id).unwrap(), None);

    reopened.apply_ops(&entries[0].redo_ops).unwrap();
    assert_eq!(reopened.get(&task.id).unwrap(), Some(task));
}

/// A read-only store must open the same encrypted file and refuse every write,
/// even while the app's lock would otherwise be held.
#[test]
fn read_only_store_refuses_writes_and_takes_no_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let key = [17u8; 32];

    let mut writer = TaskStore::open(&path, &key).unwrap();
    let task = Task::new("read-only fixture", ts(1)).unwrap();
    writer.insert(&task).unwrap();
    // Keep the writer (and therefore the vault lock) alive: the reader must
    // coexist with a running Tally rather than fail as `AlreadyRunning`.
    let reader = TaskStore::open_readonly(&path, &key).unwrap();
    assert_eq!(reader.get(&task.id).unwrap(), Some(task));

    let mut reader = reader;
    let refused = reader
        .insert(&Task::new("must not persist", ts(2)).unwrap())
        .unwrap_err();
    assert!(
        matches!(refused, SinkError::Backend(_)),
        "a write through a read-only store must fail: {refused:?}"
    );
    assert_eq!(reader.all().unwrap().len(), 1);

    drop(reader);
    drop(writer);
}

#[test]
fn read_only_open_reports_a_wrong_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    TaskStore::open(&path, &[18u8; 32]).unwrap();

    assert!(matches!(
        TaskStore::open_readonly(&path, &[19u8; 32]),
        Err(StoreError::BadKey)
    ));
}

#[test]
fn read_only_open_distinguishes_a_plaintext_sqlite_file_from_a_wrong_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plain.db");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("CREATE TABLE visible (value TEXT);")
        .unwrap();
    drop(conn);
    assert_eq!(&std::fs::read(&path).unwrap()[..16], b"SQLite format 3\0");

    assert!(matches!(
        TaskStore::open_readonly(&path, &[21u8; 32]),
        Err(StoreError::PlaintextDatabase)
    ));
}

#[test]
fn read_only_open_refuses_a_newer_schema_without_migrating() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let key = [20u8; 32];
    TaskStore::open(&path, &key).unwrap();

    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(&format!("PRAGMA key = \"x'{}'\";", "14".repeat(32)))
        .unwrap();
    conn.pragma_update(None, "user_version", 999).unwrap();
    drop(conn);

    assert!(matches!(
        TaskStore::open_readonly(&path, &key),
        Err(StoreError::SchemaTooNew {
            found: 999,
            supported: 9
        })
    ));
    // The refused open must not have migrated or downgraded the file.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(&format!("PRAGMA key = \"x'{}'\";", "14".repeat(32)))
        .unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 999);
}

#[test]
fn read_only_open_refuses_a_non_vault_file_and_leaves_it_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    std::fs::write(&path, b"").unwrap();

    assert!(matches!(
        TaskStore::open_readonly(&path, &[22u8; 32]),
        Err(StoreError::NotAVault)
    ));
    assert_eq!(
        std::fs::metadata(&path).unwrap().len(),
        0,
        "a refused read-only open must not touch the file"
    );
}

#[test]
fn read_only_open_refuses_an_older_schema_without_migrating() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let key = [23u8; 32];
    TaskStore::open(&path, &key).unwrap();

    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(&format!("PRAGMA key = \"x'{}'\";", "17".repeat(32)))
        .unwrap();
    conn.pragma_update(None, "user_version", 4).unwrap();
    drop(conn);

    assert!(matches!(
        TaskStore::open_readonly(&path, &key),
        Err(StoreError::SchemaTooOld {
            found: 4,
            supported: 9
        })
    ));
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(&format!("PRAGMA key = \"x'{}'\";", "17".repeat(32)))
        .unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 4, "a refused read-only open must not migrate");
}

/// Returns the sibling temp file `backup_to` writes before its rename.
fn backup_temp_path(dest: &std::path::Path) -> std::path::PathBuf {
    let mut name = dest.as_os_str().to_owned();
    name.push(".tmp");
    std::path::PathBuf::from(name)
}

/// Seeds a store with one task and one audit event whose text contains `title`.
fn seeded_backup_source(path: &std::path::Path, key: &[u8; 32]) -> (TaskStore, Task, Event) {
    let mut store = TaskStore::open(path, key).unwrap();
    let task = Task::new("back up this task", ts(1)).unwrap();
    store.insert(&task).unwrap();
    let event = event_of(
        "01ARZ3NDEKTSV4RRFFQ69G5FAV",
        Some(&task.id.to_string()),
        EventKind::Captured,
        "2026-12-01T08:00:00Z",
    );
    store.append(&event).unwrap();
    (store, task, event)
}

#[test]
fn backup_round_trips_tasks_and_events_with_the_same_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let key = [31u8; 32];
    let (store, task, event) = seeded_backup_source(&path, &key);
    let dest = dir.path().join("Backups").join("tally-20261201-080000.db");

    store.backup_to(&dest).unwrap();

    assert!(dest.is_file(), "the backup must exist under its final name");
    let mode = std::fs::metadata(&dest).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "the backup file must be private");
    // The live store is still open: the backup must be a self-contained,
    // independently decryptable copy, not a reference to the running vault.
    let reopened = TaskStore::open(&dest, &key).unwrap();
    assert_eq!(
        reopened.schema_version().unwrap(),
        store.schema_version().unwrap()
    );
    assert_eq!(reopened.all().unwrap(), vec![task]);
    assert_eq!(reopened.events().unwrap(), vec![event]);
}

#[test]
fn backup_holds_no_plaintext_canary_and_leaves_no_temp_file() {
    const CANARY: &str = "PLAINTEXT-CANARY-6QK4-9WZ2-NEVER-IN-CIPHERTEXT";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let key = [32u8; 32];
    let mut store = TaskStore::open(&path, &key).unwrap();
    let mut task = Task::new(CANARY, ts(1)).unwrap();
    task.notes = Some(format!("{CANARY} notes"));
    store.insert(&task).unwrap();
    let dest = dir.path().join("Backups").join("tally-20261201-080000.db");

    store.backup_to(&dest).unwrap();

    let bytes = std::fs::read(&dest).unwrap();
    assert!(
        !bytes
            .windows(CANARY.len())
            .any(|window| window == CANARY.as_bytes()),
        "the encrypted backup must not contain the plaintext canary"
    );
    assert!(
        !backup_temp_path(&dest).exists(),
        "a successful backup must leave no .tmp sibling"
    );
}

#[test]
fn read_only_store_refuses_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let key = [33u8; 32];
    let writer = TaskStore::open(&path, &key).unwrap();
    let reader = TaskStore::open_readonly(&path, &key).unwrap();
    let dest = dir.path().join("Backups").join("tally.db");

    assert!(matches!(
        reader.backup_to(&dest),
        Err(StoreError::NoBackupSource)
    ));
    assert!(!dest.exists(), "a refused backup must write nothing");
    drop(reader);
    drop(writer);
}

#[test]
fn backup_refuses_the_live_database_sidecars_and_the_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let key = [34u8; 32];
    let (store, task, _event) = seeded_backup_source(&path, &key);
    let before = std::fs::read(&path).unwrap();

    let nested = dir.path().join("nested");
    std::fs::create_dir(&nested).unwrap();
    let alias = dir.path().join("alias.db");
    std::os::unix::fs::symlink(&path, &alias).unwrap();
    let dotted = nested.join("..").join("tally.db");

    for target in [path.clone(), dotted, alias] {
        assert!(
            matches!(
                store.backup_to(&target),
                Err(StoreError::BackupTargetIsLive)
            ),
            "{target:?} must be refused"
        );
        assert!(!backup_temp_path(&target).exists());
    }

    for suffix in ["-wal", "-shm", ".lock"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        let target = std::path::PathBuf::from(name);
        assert!(
            target.exists(),
            "{target:?} must exist while the store is open"
        );
        assert!(
            matches!(
                store.backup_to(&target),
                Err(StoreError::BackupTargetIsLive)
            ),
            "{target:?} must be refused"
        );
    }

    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "a refused backup must not touch the live database"
    );
    // The store still works after the refusals.
    assert_eq!(store.get(&task.id).unwrap(), Some(task));
}

#[test]
fn a_failed_backup_copy_leaves_no_final_or_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let key = [35u8; 32];
    let (store, _task, _event) = seeded_backup_source(&path, &key);
    let locked = dir.path().join("locked");
    std::fs::create_dir(&locked).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500)).unwrap();
    let dest = locked.join("tally-20261201-080000.db");

    let refused = store.backup_to(&dest);

    // Restore write permission so the temporary directory can be removed.
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(matches!(refused, Err(StoreError::Io(_))));
    assert!(
        !dest.exists(),
        "a failed copy must never leave a partial final file"
    );
    assert!(
        !backup_temp_path(&dest).exists(),
        "a failed copy must remove its .tmp file"
    );
}

#[test]
fn moved_projects_keep_their_place_and_folder_across_reopen_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let mut controller = controller_with_created_blocks(&path, date(2026, 11, 25), &[]);
    let mut ids = Vec::new();
    for name in ["Alpha", "Beta", "Gamma"] {
        let Change::ProjectCreated(id) = controller
            .dispatch(Command::CreateProject { name: name.into() })
            .unwrap()
        else {
            panic!("expected a project");
        };
        ids.push(id);
    }
    let Change::FolderCreated(work) = controller
        .dispatch(Command::CreateFolder {
            name: "Work".into(),
        })
        .unwrap()
    else {
        panic!("expected a folder");
    };
    controller
        .dispatch(Command::MoveProject {
            id: ids[2],
            folder: None,
            before: Some(ids[0]),
        })
        .unwrap();
    controller
        .dispatch(Command::MoveProject {
            id: ids[1],
            folder: Some(work),
            before: None,
        })
        .unwrap();
    controller.undo().unwrap();
    controller.redo().unwrap();
    drop(controller);

    let store = TaskStore::open(&path, &[3u8; 32]).unwrap();
    let meta = store.project_meta().unwrap();
    let mut unfiled: Vec<_> = ids
        .iter()
        .filter(|id| meta[id].folder.is_none())
        .map(|id| (meta[id].position, *id))
        .collect();
    unfiled.sort();
    assert_eq!(
        unfiled.iter().map(|(_, id)| *id).collect::<Vec<_>>(),
        [ids[2], ids[0]]
    );
    assert_eq!(meta[&ids[1]].folder, Some(work));
}

#[test]
fn a_saved_day_template_is_durable_and_its_undo_too() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let block = |start: u16, end: u16| tally_core::TemplateBlock {
        start_min: start,
        end_min: end,
        kind: BlockKind::Deep,
        flexibility: Flexibility::Committed,
        position: 0,
    };
    {
        // This fixture's controller starts with no templates in memory, so
        // the undo below restores "no template" for Monday.
        let mut controller = controller_with_created_blocks(&path, date(2026, 11, 25), &[]);
        controller
            .dispatch(Command::SetTemplate {
                weekdays: vec![jiff::civil::Weekday::Tuesday],
                blocks: vec![block(480, 540)],
            })
            .unwrap();
        controller
            .dispatch(Command::SetTemplate {
                weekdays: vec![jiff::civil::Weekday::Monday],
                blocks: vec![block(600, 720), block(420, 480)],
            })
            .unwrap();
        controller.undo().unwrap();
    }
    let store = TaskStore::open(&path, &[3u8; 32]).unwrap();
    let tuesday: Vec<(u16, u16)> = store
        .template_for(jiff::civil::Weekday::Tuesday)
        .unwrap()
        .iter()
        .map(|b| (b.start_min, b.end_min))
        .collect();
    assert_eq!(tuesday, [(480, 540)]);
    let monday: Vec<(u16, u16)> = store
        .template_for(jiff::civil::Weekday::Monday)
        .unwrap()
        .iter()
        .map(|b| (b.start_min, b.end_min))
        .collect();
    assert_eq!(
        monday,
        Vec::<(u16, u16)>::new(),
        "the undo rewrote Monday as it was before"
    );
}

#[test]
fn an_inserted_section_and_its_moved_siblings_are_durable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let mut controller = controller_with_created_blocks(&path, date(2026, 11, 25), &[]);
    let Change::ProjectCreated(project) = controller
        .dispatch(Command::CreateProject {
            name: "Website".into(),
        })
        .unwrap()
    else {
        panic!("expected a project");
    };
    let mut first = None;
    for name in ["Now", "Later"] {
        let Change::SectionCreated(id) = controller
            .dispatch(Command::CreateSection {
                project,
                name: name.into(),
            })
            .unwrap()
        else {
            panic!("expected a section");
        };
        first.get_or_insert(id);
    }
    controller
        .dispatch(Command::InsertSection {
            project,
            name: "Soon".into(),
            after: first,
        })
        .unwrap();
    drop(controller);

    let store = TaskStore::open(&path, &[3u8; 32]).unwrap();
    let mut sections = store.all_sections().unwrap();
    sections.sort_by_key(|section| section.position);
    let names: Vec<(&str, u32)> = sections
        .iter()
        .map(|section| (section.name.as_str(), section.position))
        .collect();
    assert_eq!(names, [("Now", 0), ("Soon", 1), ("Later", 2)]);
}

#[test]
fn a_real_store_section_and_person_deletes_undo_and_redo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let day = date(2026, 11, 25);
    let mut controller = controller_with_created_blocks(&path, day, &[]);
    let Change::ProjectCreated(project) = controller
        .dispatch(Command::CreateProject {
            name: "Website".into(),
        })
        .unwrap()
    else {
        panic!("expected a project");
    };
    let Change::SectionCreated(section) = controller
        .dispatch(Command::CreateSection {
            project,
            name: "Ops".into(),
        })
        .unwrap()
    else {
        panic!("expected a section");
    };
    let Change::PersonCreated(person) = controller
        .dispatch(Command::CreatePerson {
            name: "Priya".into(),
            handle: None,
        })
        .unwrap()
    else {
        panic!("expected a person");
    };
    let Change::Captured(task) = controller
        .dispatch(Command::Capture("patch servers".into()))
        .unwrap()
    else {
        panic!("expected a capture");
    };
    controller
        .dispatch(Command::AssignProject {
            id: task,
            project: Some(project),
        })
        .unwrap();
    controller
        .dispatch(Command::AssignSection {
            id: task,
            section: Some(section),
        })
        .unwrap();

    controller
        .dispatch(Command::DeleteSection(section))
        .unwrap();
    controller.dispatch(Command::DeletePerson(person)).unwrap();
    controller
        .dispatch(Command::RenameSection {
            id: section,
            name: "Nope".into(),
        })
        .unwrap_err();
    drop(controller);

    // Both deletes are durable: reopen and read the rows back.
    let store = TaskStore::open(&path, &[3u8; 32]).unwrap();
    assert_eq!(store.all_sections().unwrap(), vec![]);
    assert_eq!(store.all_persons().unwrap(), vec![]);
    assert_eq!(store.get(&task).unwrap().unwrap().section_id, None);
    drop(store);

    let store = TaskStore::open(&path, &[3u8; 32]).unwrap();
    let mut restarted = Controller::new(
        ControllerSeed {
            tasks: store.all().unwrap(),
            projects: store.all_projects().unwrap(),
            sections: store.all_sections().unwrap(),
            persons: store.all_persons().unwrap(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
            undo_entries: store.undo_entries(50).unwrap(),
            templates: Vec::new(),
        },
        store,
        Box::new(FixedClock {
            now: ts_within(day, 6, 0),
            date: day,
        }),
    );
    assert_eq!(restarted.undo().unwrap().label, "delete person");
    assert_eq!(restarted.undo().unwrap().label, "delete section");
    assert_eq!(restarted.persons().len(), 1);
    assert_eq!(restarted.sections().len(), 1);
    assert_eq!(restarted.get(task).unwrap().section_id, Some(section));
    restarted.redo().unwrap();
    restarted.redo().unwrap();
    assert_eq!(restarted.sections(), [] as [&Section; 0]);
    assert_eq!(restarted.persons(), [] as [&Person; 0]);
    assert_eq!(restarted.get(task).unwrap().section_id, None);
}

#[test]
fn calendar_prefs_survive_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let day = date(2026, 5, 20);
    let prefs = tally_core::CalendarPrefs {
        enabled: vec![tally_core::CalendarRef {
            id: "a".into(),
            account: "G".into(),
            title: "Work".into(),
        }],
        known: Vec::new(),
        show_all_day: true,
        show_declined: false,
    };

    let store = TaskStore::open(&path, &[5u8; 32]).unwrap();
    let mut controller = Controller::new(
        ControllerSeed {
            tasks: Vec::new(),
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
            undo_entries: Vec::new(),
            templates: Vec::new(),
        },
        store,
        Box::new(FixedClock {
            now: ts_within(day, 6, 0),
            date: day,
        }),
    );
    controller
        .dispatch(Command::SetCalendarPrefs(prefs.clone()))
        .unwrap();
    drop(controller);

    let reopened = TaskStore::open(&path, &[5u8; 32]).unwrap();
    let stored = reopened
        .get_setting(tally_core::CALENDAR_PREFS_KEY)
        .unwrap();
    assert_eq!(tally_core::CalendarPrefs::parse(stored.as_deref()), prefs);
}

/// Historical version-5 additions, copied from the shipped v5 DDL.
const V5_ADDITIONS: &str = "
ALTER TABLE tasks ADD COLUMN assignee_id TEXT REFERENCES persons(id);
ALTER TABLE tasks ADD COLUMN delegated_at TEXT;
ALTER TABLE tasks ADD COLUMN chase_on TEXT;
CREATE INDEX tasks_chase ON tasks(chase_on);
UPDATE tasks SET state = 'active', assignee_id = NULL, delegated_at = NULL, chase_on = NULL
  WHERE state = 'waiting' AND assignee_id IS NULL;
";

/// Historical version-6 additions, copied from the shipped v6 DDL.
const V6_ADDITIONS: &str = "
CREATE TABLE folders (
  id TEXT PRIMARY KEY, name TEXT NOT NULL, name_folded TEXT NOT NULL,
  icon TEXT, position INTEGER NOT NULL, created_at TEXT NOT NULL
);
CREATE UNIQUE INDEX folders_name_unique ON folders(name_folded);
ALTER TABLE projects ADD COLUMN folder_id TEXT REFERENCES folders(id);
ALTER TABLE projects ADD COLUMN icon TEXT;
ALTER TABLE sections ADD COLUMN icon TEXT;
CREATE INDEX projects_folder_id ON projects(folder_id);
";

/// Historical version-7 additions, copied from the shipped v7 DDL.
const V7_ADDITIONS: &str = "
ALTER TABLE projects ADD COLUMN position INTEGER NOT NULL DEFAULT 0;
UPDATE projects SET position = (
  SELECT COUNT(*) FROM projects AS other
  WHERE other.name_folded < projects.name_folded
     OR (other.name_folded = projects.name_folded AND other.id < projects.id)
);
";

/// Builds a v7 vault, the last shape before recurring tasks, from the shipped
/// DDL: a filed project, a person, a block, and four tasks covering the
/// planned, delegated, done and inbox shapes a v7 binary wrote.
fn create_v7_fixture(path: &std::path::Path) {
    let conn = create_v0_database(path);
    for ddl in [
        V2_ADDITIONS,
        V3_ADDITIONS,
        V4_ADDITIONS,
        V5_ADDITIONS,
        V6_ADDITIONS,
        V7_ADDITIONS,
    ] {
        conn.execute_batch(ddl).unwrap();
    }
    conn.execute_batch(
        "INSERT INTO folders (id, name, name_folded, icon, position, created_at) \
         VALUES ('01ARZ3NDEKTSV4RRFFQ69G5FD0', 'Home', 'home', NULL, 0, '2026-01-01T00:00:00Z');
         INSERT INTO projects (id, name, name_folded, color, archived_at, created_at, folder_id, \
         icon, position) VALUES ('01ARZ3NDEKTSV4RRFFQ69G5FD1', 'Garden', 'garden', '#336699', \
         NULL, '2026-01-01T00:00:00Z', '01ARZ3NDEKTSV4RRFFQ69G5FD0', 'tabler:plant', 0);
         INSERT INTO persons (id, name, name_folded, handle, notes, created_at, updated_at) \
         VALUES ('01ARZ3NDEKTSV4RRFFQ69G5FD2', 'Priya', 'priya', NULL, NULL, \
         '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
         INSERT INTO blocks (id, date, start_min, end_min, kind, project_id, section_id, \
         flexibility, note, created_at) VALUES ('01ARZ3NDEKTSV4RRFFQ69G5FD3', '2026-12-07', 900, \
         1020, 2, NULL, NULL, 1, NULL, '2026-12-01T00:00:00Z');
         INSERT INTO tasks (id, title, notes, state, priority, kind, due_on, deadline_on, \
         estimate_min, snooze_until, started_at, completed_at, dropped_at, created_at, updated_at, \
         project_id, section_id, activated_at, block_id, planned_order, assignee_id, \
         delegated_at, chase_on) VALUES \
         ('01ARZ3NDEKTSV4RRFFQ69G5FE0', 'Water the plants', 'the ferns 🌿', 'active', 2, 2, \
          '2026-12-07', '2026-12-09', 15, NULL, NULL, NULL, NULL, '2026-12-01T06:00:00Z', \
          '2026-12-01T06:00:00Z', '01ARZ3NDEKTSV4RRFFQ69G5FD1', NULL, '2026-12-01T06:00:00Z', \
          '01ARZ3NDEKTSV4RRFFQ69G5FD3', 0, NULL, NULL, NULL), \
         ('01ARZ3NDEKTSV4RRFFQ69G5FE1', 'Quote from Priya', NULL, 'waiting', 3, 1, NULL, NULL, \
          NULL, NULL, NULL, NULL, NULL, '2026-12-01T06:01:00Z', '2026-12-01T06:02:00Z', NULL, \
          NULL, '2026-12-01T06:01:00Z', NULL, NULL, '01ARZ3NDEKTSV4RRFFQ69G5FD2', \
          '2026-12-01T06:02:00Z', '2026-12-04'), \
         ('01ARZ3NDEKTSV4RRFFQ69G5FE2', 'Done thing', NULL, 'done', 4, 0, NULL, NULL, NULL, \
          NULL, '2026-12-01T07:00:00Z', '2026-12-01T08:00:00Z', NULL, '2026-12-01T06:03:00Z', \
          '2026-12-01T08:00:00Z', NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL), \
         ('01ARZ3NDEKTSV4RRFFQ69G5FE3', 'Sort me', NULL, 'inbox', 4, 2, NULL, NULL, NULL, \
          '2026-12-10T09:00:00Z', NULL, NULL, NULL, '2026-12-01T06:04:00Z', \
          '2026-12-01T06:04:00Z', NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL);
         PRAGMA user_version = 7;",
    )
    .unwrap();
}

/// The tasks [`create_v7_fixture`] wrote, as the current binary reads them:
/// every v7 field intact and every recurrence field empty.
fn v7_fixture_tasks() -> Vec<Task> {
    let blank = |id: &str, title: &str, created: &str| Task {
        id: id.parse().unwrap(),
        title: title.into(),
        notes: None,
        state: State::Inbox,
        priority: Priority::P4,
        kind: Kind::Admin,
        project_id: None,
        section_id: None,
        block_id: None,
        planned_order: None,
        due_on: None,
        deadline_on: None,
        estimate_min: None,
        snooze_until: None,
        started_at: None,
        activated_at: None,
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
        created_at: created.parse().unwrap(),
        updated_at: created.parse().unwrap(),
    };
    vec![
        Task {
            notes: Some("the ferns 🌿".into()),
            state: State::Active,
            priority: Priority::P2,
            project_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FD1".parse().unwrap()),
            block_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FD3".parse().unwrap()),
            planned_order: Some(0),
            due_on: Some(date(2026, 12, 7)),
            deadline_on: Some(date(2026, 12, 9)),
            estimate_min: Some(15),
            activated_at: Some("2026-12-01T06:00:00Z".parse().unwrap()),
            ..blank(
                "01ARZ3NDEKTSV4RRFFQ69G5FE0",
                "Water the plants",
                "2026-12-01T06:00:00Z",
            )
        },
        Task {
            state: State::Waiting,
            priority: Priority::P3,
            kind: Kind::Reactive,
            activated_at: Some("2026-12-01T06:01:00Z".parse().unwrap()),
            assignee_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FD2".parse().unwrap()),
            delegated_at: Some("2026-12-01T06:02:00Z".parse().unwrap()),
            chase_on: Some(date(2026, 12, 4)),
            updated_at: "2026-12-01T06:02:00Z".parse().unwrap(),
            ..blank(
                "01ARZ3NDEKTSV4RRFFQ69G5FE1",
                "Quote from Priya",
                "2026-12-01T06:01:00Z",
            )
        },
        Task {
            state: State::Done,
            kind: Kind::Deep,
            started_at: Some("2026-12-01T07:00:00Z".parse().unwrap()),
            completed_at: Some("2026-12-01T08:00:00Z".parse().unwrap()),
            updated_at: "2026-12-01T08:00:00Z".parse().unwrap(),
            ..blank(
                "01ARZ3NDEKTSV4RRFFQ69G5FE2",
                "Done thing",
                "2026-12-01T06:03:00Z",
            )
        },
        Task {
            snooze_until: Some("2026-12-10T09:00:00Z".parse().unwrap()),
            ..blank(
                "01ARZ3NDEKTSV4RRFFQ69G5FE3",
                "Sort me",
                "2026-12-01T06:04:00Z",
            )
        },
    ]
}

/// Sorts by id, so comparisons do not lean on the store's row order.
fn by_id(mut tasks: Vec<Task>) -> Vec<Task> {
    tasks.sort_by_key(|task| task.id);
    tasks
}

#[test]
fn schema_seven_vault_upgrades_to_eight_and_keeps_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let key = [4u8; 32];
    create_v7_fixture(&path);

    // Reopen with the current binary, through the app's vault path.
    let mut store = VaultLock::acquire(&path).unwrap().open(&key).unwrap();
    assert_eq!(store.schema_version().unwrap(), 9);
    let expected = v7_fixture_tasks();
    assert_eq!(by_id(store.all().unwrap()), by_id(expected.clone()));
    assert_eq!(store.all_projects().unwrap().len(), 1);
    assert_eq!(store.all_persons().unwrap().len(), 1);
    assert_eq!(store.all_folders().unwrap().len(), 1);
    assert_eq!(store.all_blocks().unwrap().len(), 1);

    // A recurring task of each rule shape, written after the upgrade.
    let anchor = date(2026, 12, 8);
    let rules = [
        Recurrence::EveryDays(3),
        tally_core::parse_rule("every 2 weeks on mon thu", anchor).unwrap(),
        Recurrence::Monthly { day: 31 },
    ];
    let mut written = Vec::new();
    for (n, rule) in rules.into_iter().enumerate() {
        let mut task = Task::new(&format!("Repeats {n}"), ts(1_000)).unwrap();
        task.state = State::Active;
        task.kind = Kind::Admin;
        task.due_on = Some(anchor);
        task.recurrence = Some(rule);
        task.recur_anchor = Some(anchor);
        task.series_id = Some(task.id);
        task.pref_block = Some(PreferredBlock {
            start_min: 900,
            kind: BlockKind::Admin,
        });
        task.pref_block_offered_on = Some(anchor);
        store.insert(&task).unwrap();
        written.push(task);
    }
    // A later copy names the first one as its series.
    let mut copy = Task::new("Repeats 0", ts(2_000)).unwrap();
    copy.state = State::Active;
    copy.due_on = Some(date(2026, 12, 11));
    copy.recurrence = Some(Recurrence::EveryDays(3));
    copy.recur_anchor = Some(anchor);
    copy.series_id = Some(written[0].id);
    store.insert(&copy).unwrap();
    written.push(copy);
    let (lock, closed) = store.close();
    closed.unwrap();
    drop(lock);

    // The upgrade left every new column NULL on the old rows.
    {
        let conn = open(&path, &key).unwrap();
        for task in &expected {
            let nulls: i64 = conn
                .query_row(
                    "SELECT (recur_rule IS NULL) + (recur_anchor IS NULL) + (series_id IS NULL) \
                     + (pref_block_start_min IS NULL) + (pref_block_kind IS NULL) \
                     + (pref_block_offered_on IS NULL) FROM tasks WHERE id = ?1",
                    [task.id.to_string()],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(nulls, 6, "{} has a recurrence column set", task.title);
        }
    }

    // Close and reopen: the old rows and the recurring ones round-trip.
    let reopened = TaskStore::open(&path, &key).unwrap();
    assert_eq!(reopened.schema_version().unwrap(), 9);
    let mut all = expected;
    all.extend(written);
    assert_eq!(by_id(reopened.all().unwrap()), by_id(all));
}

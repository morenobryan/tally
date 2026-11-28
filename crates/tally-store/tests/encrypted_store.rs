//! The encrypted store's public surface, exercised against real files.
//!
//! These are integration tests, so they cannot use the crate's `cfg(test)`
//! lint relaxations; allow the test-only conveniences here instead.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use tally_core::{Event, EventKind, SinkError, Task, TaskId, TaskSink, Timestamp};
use tally_store::{
    KeyError, KeyProvider, StaticKeyProvider, StoreError, TaskStore, VaultLock, open, resolve_key,
};

fn ts(millis: i64) -> Timestamp {
    Timestamp::from_millisecond(millis).unwrap()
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
    let path = dir.path().join("tally.db");
    // A deterministic error other than NotFound when following this path.
    std::os::unix::fs::symlink(&path, &path).unwrap();
    let lock = VaultLock::acquire(&path).unwrap();
    assert!(matches!(
        lock.resolve_key(&UntouchableProvider),
        Err(StoreError::Io(_))
    ));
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
fn database_file_contains_no_plaintext_title() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let conn = open(&path, &[1u8; 32]).unwrap();
    conn.execute(
        "INSERT INTO tasks (id,title,state,priority,kind,created_at,updated_at) \
         VALUES ('01','CANARY-123','inbox',4,2,'t','t')",
        [],
    )
    .unwrap();
    drop(conn);
    for file in [path.clone(), path.with_extension("db-wal")] {
        if let Ok(bytes) = std::fs::read(&file) {
            assert!(!bytes.windows(10).any(|w| w == b"CANARY-123"));
        }
    }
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
fn fresh_database_gets_schema_version_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let conn = open(&path, &[4u8; 32]).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 1);
    let tables: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' \
             AND name IN ('tasks', 'events')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(tables, 2);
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
    assert_eq!(version, 1);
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
            supported: 1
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

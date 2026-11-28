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

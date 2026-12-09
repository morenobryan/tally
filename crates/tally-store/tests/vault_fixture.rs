//! A committed encrypted vault must keep opening after build changes.
//!
//! `fixtures/vault-openssl.db` was written by the store API with a fixed raw key
//! when `SQLCipher` was still built on vendored `OpenSSL`. Opening it here
//! proves a later crypto backend (`CommonCrypto` on macOS) reads existing user
//! vaults: same cipher, same KDF, same page HMAC. Never regenerate the fixture
//! to make this test pass; a failure means real vaults would no longer open.
//!
//! Regenerate it only deliberately, from a known-good build:
//!
//! ```text
//! cargo test -p tally-store --test vault_fixture -- --ignored write_fixture
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use tally_core::{Project, Task, Timestamp};
use tally_store::{StoreError, TaskStore, open};

/// The fixture's raw `SQLCipher` key. Test data only; never a user key.
const KEY: [u8; 32] = [0x5A; 32];
const TASK_TITLE: &str = "fixture task: survives a crypto backend swap";
const PROJECT_NAME: &str = "Fixture project";
const SETTING_KEY: &str = "fixture.marker";
const SETTING_VALUE: &str = "written with vendored OpenSSL";

fn fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vault-openssl.db")
}

fn ts(millis: i64) -> Timestamp {
    Timestamp::from_millisecond(millis).unwrap()
}

/// Copies the fixture into a temp dir: opening runs migrations, and the
/// committed file must never change.
fn fixture_copy() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    std::fs::copy(fixture_path(), &path).expect("fixture vault is committed");
    (dir, path)
}

#[test]
#[ignore = "writes the committed fixture; run only to regenerate it deliberately"]
fn write_fixture() {
    let path = fixture_path();
    let _ = std::fs::remove_file(&path);
    let mut store = TaskStore::open(&path, &KEY).unwrap();
    store
        .insert_project(&Project::new(PROJECT_NAME, ts(1)).unwrap())
        .unwrap();
    store
        .insert(&Task::new(TASK_TITLE, ts(2)).unwrap())
        .unwrap();
    store.set_setting(SETTING_KEY, SETTING_VALUE).unwrap();
    let (lock, closed) = store.close();
    closed.unwrap();
    drop(lock);
    let _ = std::fs::remove_file(path.with_extension("db.lock"));
    assert!(
        !path.with_extension("db-wal").exists(),
        "close must checkpoint the WAL into the fixture file"
    );
}

#[test]
fn the_fixture_is_encrypted() {
    let bytes = std::fs::read(fixture_path()).unwrap();
    assert!(!bytes.starts_with(b"SQLite format 3"));
    assert!(
        !bytes
            .windows(TASK_TITLE.len())
            .any(|w| w == TASK_TITLE.as_bytes())
    );
}

#[test]
fn the_fixture_vault_opens_with_its_key() {
    let (_dir, path) = fixture_copy();
    let store = TaskStore::open(&path, &KEY).unwrap();
    let titles: Vec<String> = store.all().unwrap().into_iter().map(|t| t.title).collect();
    assert_eq!(titles, [TASK_TITLE]);
    let projects: Vec<String> = store
        .all_projects()
        .unwrap()
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(projects, [PROJECT_NAME]);
    assert_eq!(
        store.get_setting(SETTING_KEY).unwrap().as_deref(),
        Some(SETTING_VALUE)
    );
}

#[test]
fn the_fixture_vault_rejects_another_key() {
    let (_dir, path) = fixture_copy();
    assert!(matches!(open(&path, &[0xA5; 32]), Err(StoreError::BadKey)));
}

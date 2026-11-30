# Tally v0 — Fast List Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship a local, encrypted, keyboard-first to-do app: capture from anywhere, list, complete, snooze, search — with the store, domain, and test scaffolding the later slices build on.

**Architecture:** `tally-core` holds pure domain logic (tasks, capture grammar, calendar math, in-memory index, command controller) with no IO and an injected clock. `tally-store` persists to SQLCipher behind ports defined in core. `tally-platform` owns macOS keychain and global-hotkey code. `tally-app` is a thin GPUI shell over a testable view model.

**Tech Stack:** Rust 2024, GPUI (pinned revision), rusqlite + bundled SQLCipher, jiff, serde, ulid, proptest, insta, cargo-nextest, cargo-deny.

**Spec:** `docs/superpowers/specs/2026-11-25-tally-design.md` (read it first; this plan implements the v0 slice only).

## Global Constraints

- Rust edition 2024, workspace resolver 2; toolchain pinned in `rust-toolchain.toml`.
- macOS only for v1. No Linux code paths.
- Encryption: SQLCipher via `rusqlite` feature `bundled-sqlcipher-vendored-openssl`. 32-byte random key, keychain service `dev.tally`, account `db-key`. Plaintext never touches disk.
- Lints (workspace, `deny`): `unsafe_code = "forbid"`, `missing_debug_implementations`, `unreachable_pub`, `rust_2018_idioms`; clippy `all`, `pedantic`, `nursery`, `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `todo`, `unimplemented`. Tests may allow the last five via crate-root `cfg_attr(test, ...)`.
- 200 ms cold start (revised from 100 ms on 2026-11-30; see the spec's constraint
  note and measured breakdown); interactions paint within one frame (16 ms);
  capture overlay < 50 ms; capture commit < 10 ms.
- No network calls, no async runtime. Threads and channels only.
- Title: 1–500 Unicode grapheme clusters, trimmed. Empty/whitespace-only is rejected.
- IDs: ULID, monotonic within a session.
- Dates: local calendar date from the machine timezone; working days are Monday–Friday; no holiday calendar.
- Defaults: priority `P4`, kind `Admin`, estimates deep 90 / reactive 15 / admin 30 minutes.
- Capture tokens: `!p1`–`!p4`, `/deep|/reactive|/admin`, `~<date>`, `^<date>`; dates are `today`, `tomorrow`, `mon`–`sun`, or `YYYY-MM-DD`.
- Global hotkey default: `Option+Space`.
- Durable before return (fsync): capture, complete, drop, snooze. Everything else may be debounced 250 ms.
- Every crate sets `[lints] workspace = true`.

## Review Focus

- **DST and midnight.** On a 23- or 25-hour day, or with the app open across midnight, "today" and due dates must still be correct — no off-by-one-day, no panic.
- **Unicode and IME.** Japanese, emoji, and combining marks in a title must round-trip unbroken and be length-checked in graphemes, not bytes; an in-progress IME composition must never be committed.
- **Malformed capture input.** `!p9`, a bare `@`, `~notaday`, `^`, and huge strings must leave the text intact and the app working — never panic, never drop words.
- **Missing or wrong key.** A restored backup, a new machine, or a keychain item that vanished must produce an actionable error, never a silent new empty database and never a plaintext fallback.
- **Crash or full disk mid-write.** A dropped connection or failed write must roll back cleanly; the database must reopen and the event log must remain consistent.

---

### Task 1: Workspace, lints, and the check script

**Files:**
- Create: `Cargo.toml`, `rust-toolchain.toml`, `rustfmt.toml`, `clippy.toml`, `deny.toml`, `scripts/check.sh`
- Create: `crates/tally-core/{Cargo.toml,src/lib.rs}`, `crates/tally-store/{Cargo.toml,src/lib.rs}`, `crates/tally-platform/{Cargo.toml,src/lib.rs}`, `crates/tally-app/{Cargo.toml,src/main.rs}`
- Create: `.gitignore`

**Interfaces:**
- Consumes: nothing.
- Produces: the workspace skeleton every later task edits; `scripts/check.sh` as the single verification entry point.

- [ ] **Step 1: Install the tooling and generate the workspace**

```bash
cargo install cargo-nextest cargo-deny --locked
cargo new --lib crates/tally-core
cargo new --lib crates/tally-store
cargo new --lib crates/tally-platform
cargo new --bin crates/tally-app
```

Replace the root `Cargo.toml` with members `crates/*`, `resolver = "2"`, `[workspace.package] edition = "2024"`, and the lint table from Global Constraints. Each crate adds `[lints] workspace = true` and inherits `edition.workspace = true`.

- [ ] **Step 2: Add the check script**

`scripts/check.sh`:

```bash
#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo nextest run --workspace
cargo deny check
```

- [ ] **Step 3: Run the gate**

Run: `chmod +x scripts/check.sh && ./scripts/check.sh`
Expected: exits 0 on the empty workspace.

- [ ] **Step 4: Commit**

```bash
git add -A
git commit -m "chore: scaffold workspace with strict lints"
```

---

### Task 2: Domain types and the task state machine

**Files:**
- Create: `crates/tally-core/src/{lib.rs,ids.rs,error.rs,task.rs,time.rs}`
- Modify: `crates/tally-core/Cargo.toml` (deps: `serde`, `ulid`, `thiserror`, `unicode-segmentation`, `jiff`; dev: `proptest`, `insta`)

**Interfaces:**
- Consumes: nothing.
- Produces: `pub type Timestamp = jiff::Timestamp; pub type LocalDate = jiff::civil::Date;` in `tally-core::time`; `TaskId`, `State`, `Priority`, `Kind`, `Task`, `DomainError`; `Task::new(&str, Timestamp) -> Result<Task, DomainError>`, `Task::complete(Timestamp)`, `Task::drop_task(Timestamp)`, `Task::snooze(now: Timestamp, until: Timestamp)`, `Task::is_terminal() -> bool`, `Kind::default_estimate_min() -> u16` (deep 90, reactive 15, admin 30).

- [ ] **Step 1: Write the failing tests**

```rust
// crates/tally-core/src/task.rs (tests module)
#[test]
fn new_task_defaults_to_inbox_p4_admin() {
    let t = Task::new("reply to priya", ts(1000)).unwrap();
    assert_eq!(t.state, State::Inbox);
    assert_eq!(t.priority, Priority::P4);
    assert_eq!(t.kind, Kind::Admin);
    assert_eq!(t.title, "reply to priya");
}

#[test]
fn title_is_trimmed_and_limited_to_500_graphemes() {
    assert!(Task::new("   ", ts(1)).is_err());
    let ok = "👨‍👩‍👧‍👦".repeat(500);
    assert!(Task::new(&ok, ts(1)).is_ok());
    let too_long = "👨‍👩‍👧‍👦".repeat(501);
    assert!(matches!(Task::new(&too_long, ts(1)), Err(DomainError::TitleTooLong { .. })));
}

#[test]
fn complete_sets_timestamp_and_is_terminal() {
    let mut t = Task::new("x", ts(10)).unwrap();
    t.complete(ts(20)).unwrap();
    assert_eq!(t.state, State::Done);
    assert_eq!(t.completed_at, Some(ts(20)));
    assert!(t.complete(ts(30)).is_err());
}

#[test]
fn snooze_does_not_change_state() {
    let mut t = Task::new("x", ts(10)).unwrap();
    t.snooze(ts(10), ts(99)).unwrap();
    assert_eq!(t.state, State::Inbox);
    assert_eq!(t.snooze_until, Some(ts(99)));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core task::tests`
Expected: FAIL — `Task` not found.

- [ ] **Step 3: Implement the types**

`Task` fields exactly as the spec's v0 subset: `id`, `title`, `notes`, `state`, `priority`, `kind`, `due_on`, `deadline_on`, `estimate_min`, `snooze_until`, `started_at`, `completed_at`, `dropped_at`, `created_at`, `updated_at`. Derive `Debug, Clone, PartialEq, Eq, Serialize, Deserialize`. `Priority` maps `P1..P4` to 1..4 and `Kind` maps `Deep`/`Reactive`/`Admin` to 0/1/2 for storage. Length check uses `title.graphemes(true).count()`.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-core task::tests`
Expected: PASS (4 tests).

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core
git commit -m "feat(core): task domain types and state machine"
```

---

### Task 3: Clock, local dates, and working days

**Files:**
- Create: `crates/tally-core/src/{time.rs,calendar.rs}`
- Modify: `crates/tally-core/src/lib.rs`, `crates/tally-core/Cargo.toml` (add `jiff`)

**Interfaces:**
- Consumes: nothing.
- Produces: `pub type Timestamp = jiff::Timestamp; pub type LocalDate = jiff::civil::Date;`
  `pub trait Clock: Send + Sync { fn now_utc(&self) -> Timestamp; fn today(&self) -> LocalDate; }`
  `pub struct SystemClock;` (implements `Clock` via `jiff::Zoned::now()`)
  `pub struct FixedClock { pub now: Timestamp, pub date: LocalDate }` with `pub fn at(date: LocalDate) -> Self` (09:00 UTC on that date) and `pub fn advance(&mut self, to: Timestamp, date: LocalDate)`; `#[cfg(any(test, feature = "test-clock"))]`
  `pub fn is_working_day(d: LocalDate) -> bool; pub fn add_working_days(from: LocalDate, n: u32) -> LocalDate; pub fn parse_weekday(s: &str) -> Option<jiff::civil::Weekday>;`

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn working_days_skip_weekends() {
    let fri = date(2026, 11, 27);           // Friday
    assert_eq!(add_working_days(fri, 1), date(2026, 11, 30));
    assert_eq!(add_working_days(fri, 2), date(2026, 12, 1));
    assert!(!is_working_day(date(2026, 11, 28)));
}

#[test]
fn dst_days_are_still_single_civil_days() {
    // US spring forward 2026-03-08 and fall back 2026-11-01
    let spring = date(2026, 3, 7);
    assert_eq!(add_working_days(spring, 1), date(2026, 3, 9));
    let fall = date(2026, 10, 30);
    assert_eq!(add_working_days(fall, 1), date(2026, 11, 2));
}

#[test]
fn today_is_recomputed_across_midnight_and_never_cached() {
    let mut clock = FixedClock { now: ts_within(date(2026, 11, 25), 23, 59), date: date(2026, 11, 25) };
    assert_eq!(clock.today(), date(2026, 11, 25));
    clock.advance(ts_within(date(2026, 11, 26), 0, 1), date(2026, 11, 26));
    assert_eq!(clock.today(), date(2026, 11, 26));
}

#[test]
fn system_clock_today_is_local_civil_date() {
    let c = SystemClock;
    let today = c.today();
    assert_eq!(today, c.now_utc().to_zoned(jiff::tz::TimeZone::system()).date());
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core calendar`
Expected: FAIL — `add_working_days` not found.

- [ ] **Step 3: Implement using jiff civil dates**

Loop `n` times adding one day and skipping `Saturday`/`Sunday`. No `OffsetDateTime` arithmetic anywhere in date logic.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-core`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core
git commit -m "feat(core): clock and working-day calendar"
```

---

### Task 4: Capture grammar

**Files:**
- Create: `crates/tally-core/src/capture.rs`
- Modify: `crates/tally-core/src/lib.rs`

**Interfaces:**
- Consumes: `Priority`, `Kind`, `LocalDate`, `parse_weekday`, `add_working_days`.
- Produces:
  `pub struct CaptureDraft { pub title: String, pub priority: Priority, pub kind: Kind, pub due_on: Option<LocalDate>, pub deadline_on: Option<LocalDate> }`
  `pub struct CaptureParse { pub draft: CaptureDraft, pub rejected: Vec<String> }`
  `pub fn parse_capture(input: &str, today: LocalDate) -> Result<CaptureParse, DomainError>` — `Err(DomainError::EmptyTitle)` when the remaining title is blank.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn parses_priority_kind_and_date() {
    let p = parse_capture("reply to priya !p1 /deep ~fri", date(2026, 11, 25)).unwrap();
    assert_eq!(p.draft.title, "reply to priya");
    assert_eq!(p.draft.priority, Priority::P1);
    assert_eq!(p.draft.kind, Kind::Deep);
    assert_eq!(p.draft.due_on, Some(date(2026, 11, 27)));
}

#[test]
fn unknown_tokens_stay_in_the_title() {
    let p = parse_capture("fix !p9 the ~notaday build", date(2026, 11, 25)).unwrap();
    assert_eq!(p.draft.title, "fix !p9 the ~notaday build");
    assert_eq!(p.rejected, vec!["!p9".to_string(), "~notaday".to_string()]);
}

#[test]
fn blank_capture_is_rejected() {
    assert!(matches!(parse_capture(" !p1  ", date(2026, 11, 25)), Err(DomainError::EmptyTitle)));
}

proptest! {
    #[test]
    fn never_loses_words(words in prop::collection::vec("[a-z]{1,8}", 1..12)) {
        let input = words.join(" ");
        let p = parse_capture(&input, date(2026, 11, 25)).unwrap();
        prop_assert_eq!(p.draft.title.split_whitespace().collect::<Vec<_>>(), words);
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core capture`
Expected: FAIL — `parse_capture` not found.

- [ ] **Step 3: Implement the parser**

Split on ASCII whitespace; a token is recognized only when it starts with one of the four sigils and parses completely. Unrecognized sigil-tokens go to `rejected` and are re-appended to the title in their original position. Last date token wins. Resolve `today`/`tomorrow` relative to the injected `today`.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-core capture`
Expected: PASS, including the property test.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core
git commit -m "feat(core): capture token grammar"
```

---

### Task 5: Encrypted store, migrations, and the key

**Files:**
- Create: `crates/tally-store/src/{lib.rs,db.rs,migrations.rs,key.rs,error.rs}`
- Create: `crates/tally-platform/src/keychain.rs`
- Modify: `crates/tally-store/Cargo.toml` (deps: `rusqlite` with `bundled-sqlcipher-vendored-openssl`, `serde_json`, `thiserror`; dev: `tempfile`)
- Modify: `crates/tally-platform/Cargo.toml` (deps: `security-framework`)

**Interfaces:**
- Consumes: `Timestamp` aliases are not needed here; store rows are strings.
- Produces:
  `pub fn open(path: &Path, key: &[u8; 32]) -> Result<Connection, StoreError>` — applies `PRAGMA key = "x'<hex>'"`, sets WAL and `foreign_keys=ON`, verifies `PRAGMA cipher_version`, then `ensure_schema`.
  `pub fn ensure_schema(conn: &Connection) -> Result<(), StoreError>` applying numbered migrations via `PRAGMA user_version`; `StoreError::SchemaTooNew { found: i64, supported: i64 }`.
  `pub trait KeyProvider { fn load(&self) -> Result<Option<[u8; 32]>, KeyError>; fn store(&self, key: &[u8; 32]) -> Result<(), KeyError>; }`
  `pub struct StaticKeyProvider { /* Option<[u8;32]> */ }` with `pub fn some(key: [u8; 32]) -> Self` and `pub fn none() -> Self` (tests and recovery flows).
  `pub struct MacKeychain { pub service: String, pub account: String }` implementing `KeyProvider`.
  `pub fn resolve_key(provider: &dyn KeyProvider, db_exists: bool) -> Result<[u8; 32], StoreError>` — generates and stores only when the DB does not exist; returns `StoreError::KeyMissing` when the DB exists but no key does; returns `StoreError::DanglingKey` when a key exists but the DB does not.

- [ ] **Step 1: Write the failing tests**

```rust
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
    let mut conn = open(&path, &[1u8; 32]).unwrap();
    conn.execute("INSERT INTO tasks (id,title,state,priority,kind,created_at,updated_at) VALUES ('01','CANARY-123','inbox',4,2,'t','t')", []).unwrap();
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
    assert!(matches!(resolve_key(&empty, path.exists()), Err(StoreError::KeyMissing)));
}

#[test]
fn unwritable_location_is_a_clean_error() {
    let dir = tempfile::tempdir().unwrap();
    let readonly = dir.path().join("locked");
    std::fs::create_dir(&readonly).unwrap();
    let mut perms = std::fs::metadata(&readonly).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&readonly, perms).unwrap();
    let result = open(&readonly.join("tally.db"), &[1u8; 32]);
    assert!(matches!(result, Err(StoreError::Io(_))));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-store`
Expected: FAIL — `open` not found.

- [ ] **Step 3: Implement open, migrations, key resolution, and keychain**

Schema v1 exactly:

```sql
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
```

Migrations are `&[&str]` indexed by version; `ensure_schema` runs each in a transaction and bumps `user_version`. `MacKeychain` uses a generic password item; absence maps to `Ok(None)`.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-store && cargo test -p tally-platform`
Expected: PASS (3 tests in store).

- [ ] **Step 5: Commit**

```bash
git add crates/tally-store crates/tally-platform
git commit -m "feat(store): encrypted database, migrations, keychain key"
```

---

### Task 6: Task repository and event log

**Files:**
- Create: `crates/tally-store/src/{task_repo.rs,event_repo.rs}`
- Modify: `crates/tally-store/src/lib.rs`
- Create: `crates/tally-core/src/ports.rs`
- Modify: `crates/tally-core/src/lib.rs`

**Interfaces:**
- Consumes: `Task`, `TaskId`, `TaskSink`.
- Produces:
  `pub struct TaskStore { /* Connection */ }` with `pub fn open(path: &Path, key: &[u8; 32]) -> Result<Self, StoreError>`, `pub fn get(&self, id: &TaskId) -> Result<Option<Task>, StoreError>`, `pub fn all(&self) -> Result<Vec<Task>, StoreError>`, `pub fn events(&self) -> Result<Vec<Event>, StoreError>`.
  `pub enum SinkError { Backend(String) }` (owned by core, so core never depends on rusqlite).
  `pub trait TaskSink { fn commit_insert(&mut self, task: &Task, event: &Event) -> Result<(), SinkError>; fn commit_update(&mut self, task: &Task, event: &Event) -> Result<(), SinkError>; }` in `tally-core::ports` (ruling R24: the row and its event commit in one transaction); `TaskStore` implements it by wrapping both writes in one SQL transaction and mapping `StoreError` to `SinkError::Backend(e.to_string())`.
  `pub struct Event { pub id: Ulid, pub task_id: Option<TaskId>, pub kind: EventKind, pub at: Timestamp, pub reason: Option<String>, pub before: Option<serde_json::Value>, pub after: Option<serde_json::Value> }`
  `pub enum EventKind { Captured, Completed, Dropped, Snoozed }`

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn round_trips_every_task_field() {
    let mut store = TaskStore::open(&path, &[5u8; 32]).unwrap();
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
fn failed_write_leaves_no_partial_row() {
    let mut store = TaskStore::open(&path, &[5u8; 32]).unwrap();
    let t = Task::new("x", ts(1)).unwrap();
    store.insert(&t).unwrap();
    assert!(store.insert(&t).is_err()); // duplicate primary key
    assert_eq!(store.all().unwrap().len(), 1);
}

proptest! {
    #[test]
    fn store_round_trip_is_lossless(title in "\\PC{1,80}") {
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("t.db"), &[5u8; 32]).unwrap();
        let mut t = Task::new(&title, ts(1)).unwrap();
        t.notes = Some(title.clone());
        store.insert(&t).unwrap();
        prop_assert_eq!(store.get(&t.id).unwrap().unwrap().title, t.title);
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-store task_repo`
Expected: FAIL — `TaskStore` not found.

- [ ] **Step 3: Implement the repository and event writer**

Serialize dates as `YYYY-MM-DD` and timestamps as RFC 3339; read back with explicit errors on malformed values (`StoreError::Corrupt { column }`). Timestamps and `now` come from the caller, never from SQLite. Inserts and updates write in a single transaction; no `unwrap`/`expect` outside tests.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-store`
Expected: PASS, including the property test.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-store crates/tally-core
git commit -m "feat(store): task repo and event log"
```

---

### Task 7: In-memory index, filters, and search

**Files:**
- Create: `crates/tally-core/src/{index.rs,query.rs,search.rs}`
- Modify: `crates/tally-core/src/lib.rs`

**Interfaces:**
- Consumes: `Task`, `State`, `Priority`, `Timestamp`.
- Produces:
  `pub struct Query { pub states: Vec<State>, pub text: Option<String>, pub include_snoozed: bool, pub now: Timestamp }`
  `pub struct TaskIndex { /* tasks + by_id map */ }` with `pub fn new(tasks: impl IntoIterator<Item = Task>) -> Self`, `pub fn upsert(&mut self, task: Task)`, `pub fn remove(&mut self, id: TaskId)`, `pub fn query(&self, q: &Query) -> Vec<&Task>`, `pub fn search(&self, term: &str, now: Timestamp) -> Vec<&Task>`.
  Ordering (total, stable): `state_rank` (`Inbox`, `Active`, `Waiting`, `Done`, `Dropped`), then `priority` ascending (P1 first), then `due_on` ascending with `None` last, then `created_at`, then `id`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn snoozed_tasks_are_hidden_until_their_time() {
    let mut t = Task::new("later", ts(10)).unwrap();
    t.snooze(ts(10), ts(100)).unwrap();
    let idx = TaskIndex::new([t.clone()]);
    assert!(idx.query(&q_at(ts(99))).is_empty());
    assert_eq!(idx.query(&q_at(ts(100))).len(), 1);
}

#[test]
fn search_is_case_insensitive_and_matches_notes() {
    let mut t = Task::new("Reply to Priya", ts(10)).unwrap();
    t.notes = Some("about the MIGRATION plan".into());
    let idx = TaskIndex::new([t]);
    assert_eq!(idx.search("priya", ts(20)).len(), 1);
    assert_eq!(idx.search("migration", ts(20)).len(), 1);
}

proptest! {
    #[test]
    fn ordering_is_total(priorities in prop::collection::vec(0u8..4, 1..50)) {
        let tasks = priorities.iter().map(|p| task_with_priority(*p));
        let idx = TaskIndex::new(tasks);
        let out = idx.query(&q_at(ts(10)));
        for w in out.windows(2) {
            let (a, b) = (w[0], w[1]);
            prop_assert!(sort_key(a) <= sort_key(b));
        }
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core index`
Expected: FAIL — `TaskIndex` not found.

- [ ] **Step 3: Implement index and query**

Keep `HashMap<TaskId, Task>` plus a `Vec<Task>` replaced on query (personal scale: ≤50k). Snooze visibility: hidden when `snooze_until > now`; the task reappears automatically once `now` passes. Text matching lowercases both sides; no FTS. Test helpers `date`, `ts`, `q_at`, `sort_key`, and `task_with_priority` live in `tally-core/src/test_support.rs` under `#[cfg(test)]`.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-core`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core
git commit -m "feat(core): in-memory index, filters, and search"
```

---

### Task 8: Command controller

**Files:**
- Create: `crates/tally-core/src/controller.rs`
- Modify: `crates/tally-core/src/lib.rs`

**Interfaces:**
- Consumes: `Clock`, `TaskSink`, `TaskIndex`, `parse_capture`, `Task`.
- Produces:
  `pub enum Command { Capture(String), Complete(TaskId), Drop(TaskId), Snooze { id: TaskId, until: Timestamp } }`
  `pub enum Change { Captured(TaskId), Completed(TaskId), Dropped(TaskId), Snoozed(TaskId) }`
  `pub struct Controller<S: TaskSink> { /* index, sink, clock */ }` with `pub fn new(tasks: Vec<Task>, sink: S, clock: Box<dyn Clock>) -> Self`, `pub fn dispatch(&mut self, cmd: Command) -> Result<Change, DomainError>`, `pub fn tasks(&self, q: &Query) -> Vec<&Task>`, `pub fn get(&self, id: TaskId) -> Option<Task>`.
  Test-only accessors `#[cfg(test)] fn sink(&self) -> &S`, `#[cfg(test)] fn sink_mut(&mut self) -> &mut S`.
  Durability rule: `dispatch` calls `commit_insert`/`commit_update` before returning; a sink error maps to `DomainError::Persistence(SinkError)` and leaves the index untouched.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn capture_parses_persists_and_indexes() {
    let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
    let change = c.dispatch(Command::Capture("fix bug !p2 ~tomorrow".into())).unwrap();
    let Change::Captured(id) = change else { panic!("wrong change") };
    let t = c.get(id).unwrap();
    assert_eq!(t.priority, Priority::P2);
    assert_eq!(t.due_on, Some(date(2026, 11, 26)));
    assert_eq!(c.sink().events().len(), 1);
}

#[test]
fn completion_persists_before_returning() {
    let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
    let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else { unreachable!() };
    c.dispatch(Command::Complete(id)).unwrap();
    assert_eq!(c.sink().stored(id).unwrap().state, State::Done);
}

#[test]
fn persistence_failure_surfaces_and_does_not_mutate_the_index() {
    let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
    c.sink_mut().fail_next_insert();
    let err = c.dispatch(Command::Capture("x".into()));
    assert!(matches!(err, Err(DomainError::Persistence(_))));
    assert!(c.tasks(&q_at(ts(1))).is_empty());
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core controller`
Expected: FAIL — `Controller` not found.

- [ ] **Step 3: Implement the controller**

Apply to a cloned task, persist, then commit to the index only on success; append exactly one event per successful command. `FixedClock` lives in the crate's test-support module, along with `MemSink` (records writes, can fail the next insert), `controller_with`, `q_at`, and `date`.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-core`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core
git commit -m "feat(core): command controller"
```

---

### Task 9: GPUI shell — list, search, complete, snooze

**Files:**
- Create: `crates/tally-app/src/{main.rs,app.rs,view_model.rs,ui/mod.rs,ui/task_list.rs,ui/theme.rs}`
- Modify: `crates/tally-app/Cargo.toml` (deps: `gpui = "0.2.2"` from crates.io with `default-features = false`, `tally-core`, `tally-store`, `tally-platform`, `jiff`)

**Interfaces:**
- Consumes: `Controller`, `Query`, `TaskId`, `TaskStore`, `resolve_key`, `MacKeychain`.
- Produces:
  `pub struct TaskListViewModel { pub query: String, pub selected: Option<TaskId>, pub rows: Vec<TaskId> }` with pure methods `pub fn handle_key<S: TaskSink>(&mut self, key: ViewKey, controller: &mut Controller<S>) -> Option<ViewAction>` where `enum ViewKey { Up, Down, Enter, CmdK, Escape }` and `enum ViewAction { Complete(TaskId), FocusSearch, ClearSearch }`.
  `fn main()` opens the store at `~/Library/Application Support/Tally/tally.db`, resolves the key, builds the controller, and opens one window.

- [ ] **Step 1: Write the failing view-model tests**

```rust
#[test]
fn enter_completes_the_selected_row_and_advances() {
    let mut vm = vm_with_two_tasks();
    vm.selected = vm.rows.first().copied();
    let action = vm.handle_key(ViewKey::Enter, &mut controller());
    assert!(matches!(action, Some(ViewAction::Complete(_))));
}

#[test]
fn selection_stops_at_the_ends() {
    let mut vm = vm_with_two_tasks();
    vm.selected = vm.rows.first().copied();
    vm.handle_key(ViewKey::Up, &mut controller());
    assert_eq!(vm.selected, vm.rows.first().copied());
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-app`
Expected: FAIL — `TaskListViewModel` not found.

- [ ] **Step 3: Implement the view model, then the GPUI view**

Pin GPUI in `[workspace.dependencies]` (ruling R10: published crate, not a git revision):

```toml
gpui = { version = "0.2.2", default-features = false }
```

If macOS linking needs the default features, re-enable only the ones required and record why. Remove `allow-git` from `deny.toml` once the git source is gone.

The view renders `vm.rows` in a virtualized list, paints the selected row, and binds `j`/`k`/`↑`/`↓`, `Enter`, `⌘K`, `Esc`. No business logic in the view: every action goes through `handle_key` and `Controller::dispatch`. Store writes happen synchronously on the UI thread (measured at 1–2 ms). `vm_with_two_tasks` and `controller()` are `#[cfg(test)]` helpers in `view_model.rs`.

- [ ] **Step 4: Run to verify pass and launch**

Run: `cargo test -p tally-app && cargo run -p tally-app`
Expected: tests PASS; a window opens, capture works, `Enter` completes the selected task.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-app
git commit -m "feat(app): GPUI task list with search and completion"
```

---

### Task 10: Capture overlay and global hotkey

**Files:**
- Create: `crates/tally-app/src/ui/capture_overlay.rs`
- Create: `crates/tally-platform/src/hotkey.rs`
- Modify: `crates/tally-app/src/{main.rs,app.rs}`
- Modify: `crates/tally-platform/Cargo.toml` (add `global-hotkey`; `objc2-application-services` for `AXIsProcessTrustedWithOptions`, or a small `extern "C"` binding if that crate lacks it)

**Interfaces:**
- Consumes: `Controller`, `Command::Capture`.
- Produces:
  `pub struct HotkeySpec { pub modifiers: Modifiers, pub key: KeyCode }` with `pub fn parse(s: &str) -> Result<HotkeySpec, HotkeyError>` (`"alt+space"` default) and `pub fn register(spec: HotkeySpec, on_press: impl Fn() + Send + 'static) -> Result<HotkeyHandle, HotkeyError>`.
  `pub fn is_accessibility_trusted() -> bool` and `pub fn open_accessibility_settings()` in `tally-platform`.
  `pub struct CaptureState { pub text: String, pub composing: bool }` with `pub fn commit(&mut self) -> Option<String>` returning `None` while `composing` is true.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn hotkey_spec_parses_default() {
    let spec = HotkeySpec::parse("alt+space").unwrap();
    assert_eq!(spec, HotkeySpec { modifiers: Modifiers::ALT, key: KeyCode::Space });
    assert!(HotkeySpec::parse("alt+nonsense").is_err());
}

#[test]
fn ime_composition_blocks_commit() {
    let mut s = CaptureState { text: "にほ".into(), composing: true };
    assert_eq!(s.commit(), None);
    s.composing = false;
    assert_eq!(s.commit(), Some("にほ".into()));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-platform hotkey && cargo test -p tally-app capture`
Expected: FAIL — types not found.

- [ ] **Step 3: Implement hotkey registration and the overlay**

`global-hotkey` registers `Option+Space` at startup; the handler opens the overlay window, focuses the field, and on `Enter` dispatches `Command::Capture`, closes, and returns focus to the previous app. Check `is_accessibility_trusted()` on first run and show a panel with a button that calls `open_accessibility_settings()`; the app remains usable without the hotkey. Track IME composition from GPUI's input events and never commit mid-composition.

- [ ] **Step 4: Run to verify pass and manually check**

Run: `cargo test -p tally-app -p tally-platform && cargo run -p tally-app`
Expected: tests PASS. From another app, `⌥Space` opens the overlay over it; typing Japanese shows composition, `Enter` commits after composition ends; the task appears in the list.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-app crates/tally-platform
git commit -m "feat(app): global capture overlay and hotkey"
```

---

### Task 11: Startup budget, crash checks, and the v0 QA pass

**Files:**
- Create: `crates/tally-app/src/startup.rs`
- Create: `crates/tally-core/benches/index_build.rs`
- Create: `docs/qa/v0-checklist.md`
- Create: `README.md`
- Modify: `crates/tally-app/src/main.rs`, `crates/tally-store/src/task_repo.rs` (add crash test)

**Interfaces:**
- Consumes: everything above.
- Produces:
  `pub struct StartupTrace { pub key_ms: u128, pub open_ms: u128, pub index_ms: u128, pub first_frame_ms: u128 }` and `pub fn record(&self)` logging one line when `TALLY_TRACE=1`.
  A criterion bench `index_build` building a 50k-task `TaskIndex`.

- [ ] **Step 1: Write the failing tests**

```rust
// tally-store: crash simulation
#[test]
fn dropped_connection_mid_transaction_rolls_back() {
    let mut store = TaskStore::open(&path, &[6u8; 32]).unwrap();
    store.begin_fault_injection(); // test-only helper that panics after the first statement
    let t = Task::new("partial", ts(1)).unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| store.insert(&t)));
    assert!(result.is_err());
    drop(store);
    let reopened = TaskStore::open(&path, &[6u8; 32]).unwrap();
    assert!(reopened.all().unwrap().is_empty());
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-store dropped_connection`
Expected: FAIL — helper not found.

- [ ] **Step 3: Implement tracing, the bench, and the QA checklist**

Instrument `main` with `Instant` around key resolution, DB open, index build, and first frame; assert nothing in the startup path performs network or async work. Bench data is generated with `Task::new` inside the bench, not committed. The QA checklist covers: cold start < 200 ms (trace line; revised from 100 ms on 2026-11-30), capture from three other apps, Japanese IME, emoji title, wrong-key recovery message, DST clock change via `TZ`, completed tasks persist across restart, snooze reappears.

- [ ] **Step 4: Run the full gate**

Run: `./scripts/check.sh && cargo bench -p tally-core index_build`
Expected: `check.sh` exits 0; bench reports index build for 50k tasks under 60 ms on the target machine.

- [ ] **Step 5: Commit**

```bash
git add -A
git commit -m "feat: startup budget, crash tests, and v0 QA checklist"
```

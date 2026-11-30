# Tally v1 — Triage Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn Tally from a fast list into a working triage tool: projects, sections, people, a Linear-style triage queue, and a WIP cap that makes overcommitment visible.

**Architecture:** Extend the v0 layers in place. `tally-core` gains project/section/person types, a capture resolver, WIP policy, and new controller commands. `tally-store` gains schema v2, entity repositories, settings, and transactional writes for entities. `tally-app` gains a sidebar, project/section grouping, a WIP meter, and a triage screen. No new crates.

**Tech Stack:** unchanged from v0 — Rust 2024, GPUI 0.2.2, SQLCipher, jiff, ulid, proptest, nextest.

**Spec:** `docs/superpowers/specs/2026-11-25-tally-design.md` (v1 slice).

## Global Constraints

- macOS only. No network, no async runtime. SQLCipher at rest; key in the login Keychain.
- Lints stay at `deny`: `unsafe_code = "forbid"`; clippy `all`, `pedantic`, `nursery`, `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `todo`, `unimplemented`.
- 200 ms launch-to-interactive; 16 ms interactions; overlay < 50 ms; capture commit < 10 ms.
- Durable before return: capture, complete, drop, snooze, start, triage accept, assign, create project/section/person, settings change.
- Names: 1–100 Unicode grapheme clusters, trimmed. Project names and person names are unique case-insensitively; section names are unique within a project.
- IDs: ULID. Dates: local civil dates. Defaults: P4, Admin, estimates 90/15/30.
- WIP cap: integer 1–32, default 8, stored in `settings` under `wip_cap`.
- Projects are archived, never deleted. Archived projects cannot receive tasks; their existing tasks stay visible under All.
- Section assignment requires the section to belong to the task’s project.
- Schema version 2. Migration from version 1 must preserve every task and event.

## Decisions this plan makes

These are not in the spec because the spec stops at intent; each is a ruling the implementer may not change without asking.

1. **Triage accept** moves `inbox → active` and keeps every field as-is. Priority is not required; P4 is legal. Accepting does not start the task.
2. **Starting is explicit** (`Space` in the list). Only `Active` tasks with `started_at` set count against the cap. Reaching the cap refuses `Start` with `DomainError::WipLimit` and mutates nothing.
3. **Capture resolution** uses a `NameResolver` passed to the parser: `@name` and `#name` resolve against existing, non-archived projects/sections. Unknown or ambiguous names stay in the title and are reported in `rejected` — Tally never auto-creates from capture.
4. **Section resolution:** `#name` resolves within the `@project` when one resolved, otherwise across all projects only if unique.
5. **People are records**, not accounts: name, optional handle and notes. v1 gets create/list/rename; they are not attached to tasks until v3.
6. **Archive, not delete.** `Project::archive` sets `archived_at`; there is no delete command in v1.
7. **WIP cap is global** (not per-day). Per-day overrides are deferred to v2; the cap is editable in the header and persisted.
8. **Triage order** is oldest first (`created_at`, then `id`) so the backlog drains rather than growing at the top.

## Review Focus

- **Migration on a real v0 vault.** Opening a version-1 database must reach version 2 with every task, event, and timestamp intact, and be idempotent.
- **Name resolution collisions.** `@priya` with zero, one, and two matching projects must never attach to the wrong project or silently drop words.
- **Section/project invariant.** Assigning a section from another project must fail at the controller *and* be rejected when a malformed row is read back from the store.
- **WIP enforcement.** Starting at the cap must fail before any write; completing or dropping must lower the count immediately.
- **Archived projects.** Capture, assignment, and section creation must refuse an archived project, while its existing tasks remain visible and filterable.

---

### Task 1: Project, section, and person types

**Files:**
- Create: `crates/tally-core/src/entities.rs`
- Modify: `crates/tally-core/src/lib.rs`, `crates/tally-core/src/error.rs`
- Test: unit tests in `entities.rs`

**Interfaces:**
- Consumes: `Timestamp`, `Ulid`, `DomainError`.
- Produces:
  `pub struct ProjectId(pub Ulid)`, `pub struct SectionId(pub Ulid)`, `pub struct PersonId(pub Ulid)` (derive `Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize`), each with `pub fn new() -> Self` generating a ULID and `pub fn as_str(&self) -> &str`-style access consistent with `TaskId`.
  `pub struct Project { pub id: ProjectId, pub name: String, pub color: Option<String>, pub archived_at: Option<Timestamp>, pub created_at: Timestamp }` with `pub fn new(name: &str, now: Timestamp) -> Result<Self, DomainError>`, `pub fn rename(&mut self, name: &str) -> Result<(), DomainError>`, `pub fn archive(&mut self, now: Timestamp)`, `pub fn is_archived(&self) -> bool`.
  `pub struct Section { pub id: SectionId, pub project_id: ProjectId, pub name: String, pub position: u32 }` with `pub fn new(project_id: ProjectId, name: &str, position: u32) -> Result<Self, DomainError>`, `pub fn rename(&mut self, name: &str) -> Result<(), DomainError>`.
  `pub struct Person { pub id: PersonId, pub name: String, pub handle: Option<String>, pub notes: Option<String>, pub created_at: Timestamp, pub updated_at: Timestamp }` with `pub fn new(name: &str, handle: Option<String>, now: Timestamp) -> Result<Self, DomainError>`, `pub fn rename(&mut self, name: &str, now: Timestamp) -> Result<(), DomainError>`.
  `pub fn validate_name(name: &str) -> Result<String, DomainError>` — trims, rejects empty and `> 100` graphemes (reuse `MAX_TITLE_GRAPHEMES` style constant `MAX_NAME_GRAPHEMES = 100`).
  New `DomainError` variants: `EmptyName`, `NameTooLong { graphemes, max }`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn project_name_is_trimmed_and_bounded() {
    assert_eq!(Project::new("  Work  ", ts(1)).unwrap().name, "Work");
    assert!(matches!(Project::new("   ", ts(1)), Err(DomainError::EmptyName)));
    assert!(Project::new(&"é".repeat(101), ts(1)).is_err());
    assert!(Project::new(&"é".repeat(100), ts(1)).is_ok());
}

#[test]
fn archive_is_one_way_and_visible() {
    let mut p = Project::new("Work", ts(1)).unwrap();
    assert!(!p.is_archived());
    p.archive(ts(2));
    assert!(p.is_archived());
    assert_eq!(p.archived_at, Some(ts(2)));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core entities`
Expected: FAIL — `Project` not found.

- [ ] **Step 3: Implement the types**

Reuse the v0 grapheme-counting helper rather than duplicating it. `archive` on an already archived project keeps the first timestamp.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-core entities`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core
git commit -m "feat(core): project, section, and person entities"
```

---

### Task 2: WIP policy and settings values

**Files:**
- Create: `crates/tally-core/src/wip.rs`
- Modify: `crates/tally-core/src/lib.rs`, `crates/tally-core/src/error.rs`
- Test: unit tests in `wip.rs`

**Interfaces:**
- Consumes: `Task`, `State`.
- Produces:
  `pub const WIP_CAP_DEFAULT: u8 = 8;`
  `pub struct WipCap(u8)` with `pub fn new(value: u8) -> Result<Self, DomainError>` (range 1..=32), `pub fn get(self) -> u8`.
  `pub fn started_count<'a>(tasks: impl IntoIterator<Item = &'a Task>) -> u32` — counts `state == State::Active && started_at.is_some()`.
  `pub fn can_start<'a>(tasks: impl IntoIterator<Item = &'a Task>, cap: WipCap) -> Result<(), DomainError>` returning `DomainError::WipLimit { cap: u8, started: u32 }` when at or over the cap.
  `pub fn settings_key() -> &'static str` returning `"wip_cap"`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn cap_bounds() {
    assert!(WipCap::new(0).is_err());
    assert!(WipCap::new(32).is_ok());
    assert!(WipCap::new(33).is_err());
    assert_eq!(WipCap::default().get(), WIP_CAP_DEFAULT);
}

#[test]
fn only_started_active_tasks_count() {
    let mut active = Task::new("a", ts(1)).unwrap();
    active.state = State::Active;
    active.started_at = Some(ts(2));
    let mut waiting = Task::new("b", ts(1)).unwrap();
    waiting.state = State::Waiting;
    waiting.started_at = Some(ts(2));
    let mut unstarted = Task::new("c", ts(1)).unwrap();
    unstarted.state = State::Active;
    assert_eq!(started_count([&active, &waiting, &unstarted]), 1);
}

#[test]
fn start_at_cap_is_refused() {
    let started: Vec<Task> = (0..8).map(|_| started_task()).collect();
    let refs: Vec<&Task> = started.iter().collect();
    assert!(matches!(can_start(refs.iter().copied(), WipCap::new(8).unwrap()), Err(DomainError::WipLimit { .. })));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core wip`
Expected: FAIL.

- [ ] **Step 3: Implement `wip.rs`**

`WipCap` implements `Default` from the constant. Keep the count a single pass; no allocation.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-core`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core
git commit -m "feat(core): WIP cap policy"
```

---

### Task 3: Schema v2, entity repositories, and settings

**Files:**
- Create: `crates/tally-store/src/{project_repo.rs,person_repo.rs,settings_repo.rs}`
- Modify: `crates/tally-store/src/{migrations.rs,lib.rs,task_repo.rs}`
- Test: `crates/tally-store/tests/encrypted_store.rs`, unit tests in the new files

**Interfaces:**
- Consumes: `Project`, `Section`, `Person`, `ProjectId`, `SectionId`, `PersonId`, `Timestamp`.
- Produces on `TaskStore`:
  `pub fn insert_project(&self, p: &Project) -> Result<(), StoreError>`
  `pub fn update_project(&self, p: &Project) -> Result<(), StoreError>`
  `pub fn all_projects(&self) -> Result<Vec<Project>, StoreError>` (ordered by name, case-insensitive)
  `pub fn insert_section(&self, s: &Section) -> Result<(), StoreError>`
  `pub fn update_section(&self, s: &Section) -> Result<(), StoreError>`
  `pub fn all_sections(&self) -> Result<Vec<Section>, StoreError>` (ordered by project, position)
  `pub fn insert_person(&self, p: &Person) -> Result<(), StoreError>`
  `pub fn update_person(&self, p: &Person) -> Result<(), StoreError>`
  `pub fn all_persons(&self) -> Result<Vec<Person>, StoreError>` (ordered by name)
  `pub fn get_setting(&self, key: &str) -> Result<Option<String>, StoreError>`
  `pub fn set_setting(&self, key: &str, value: &str) -> Result<(), StoreError>`
  `StoreError::DuplicateName { entity: &'static str }` for unique-name violations.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn v1_database_migrates_to_v2_without_losing_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    create_v1_fixture(&path); // helper applies v1 DDL + one task + one event
    let store = TaskStore::open(&path, &[4u8; 32]).unwrap();
    assert_eq!(store.all().unwrap().len(), 1);
    assert_eq!(store.events().unwrap().len(), 1);
    assert_eq!(store.schema_version().unwrap(), 2);
    drop(store);
    assert_eq!(TaskStore::open(&path, &[4u8; 32]).unwrap().schema_version().unwrap(), 2);
}

#[test]
fn duplicate_project_names_are_case_insensitive() {
    let store = open_temp();
    store.insert_project(&Project::new("Work", ts(1)).unwrap()).unwrap();
    assert!(matches!(store.insert_project(&Project::new("work", ts(2)).unwrap()), Err(StoreError::DuplicateName { .. })));
}

#[test]
fn sections_round_trip_in_project_order() {
    // two projects, three sections, assert grouping and position order
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-store`
Expected: FAIL — schema_version not found.

- [ ] **Step 3: Implement migration 2 and repositories**

Append to `MIGRATIONS`:

```sql
CREATE TABLE projects (id TEXT PRIMARY KEY, name TEXT NOT NULL, color TEXT,
  archived_at TEXT, created_at TEXT NOT NULL);
CREATE UNIQUE INDEX projects_name_unique ON projects(lower(name));
CREATE TABLE sections (id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id),
  name TEXT NOT NULL, position INTEGER NOT NULL);
CREATE UNIQUE INDEX sections_name_unique ON sections(project_id, lower(name));
CREATE TABLE persons (id TEXT PRIMARY KEY, name TEXT NOT NULL, handle TEXT, notes TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE UNIQUE INDEX persons_name_unique ON persons(lower(name));
ALTER TABLE tasks ADD COLUMN project_id TEXT REFERENCES projects(id);
ALTER TABLE tasks ADD COLUMN section_id TEXT REFERENCES sections(id);
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
```

Add `schema_version()` reading `PRAGMA user_version`. Encode timestamps as RFC 3339 and null options as `NULL`, matching v0. The migration runs inside a transaction with the version bump.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-store`
Expected: PASS, including the v1→v2 fixture test.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-store
git commit -m "feat(store): schema v2 with projects, sections, persons, settings"
```

---

### Task 4: Task project/section columns and invariant enforcement

**Files:**
- Modify: `crates/tally-core/src/task.rs`, `crates/tally-store/src/task_repo.rs`
- Test: unit tests in both

**Interfaces:**
- Consumes: `ProjectId`, `SectionId`.
- Produces: `Task.project_id: Option<ProjectId>`, `Task.section_id: Option<SectionId>`; `Task::assign_project(&mut self, project: Option<ProjectId>, now: Timestamp) -> Result<(), DomainError>`; `Task::assign_section(&mut self, section: Option<SectionId>, project: Option<ProjectId>, now: Timestamp) -> Result<(), DomainError>` where a section requires a project and clears when the project changes.
  Store reads validate that a task’s `section_id` belongs to its `project_id`; a violation is `StoreError::Corrupt { column: "section_id" }`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn changing_project_clears_section() {
    let mut t = Task::new("x", ts(1)).unwrap();
    let p1 = ProjectId::new();
    let p2 = ProjectId::new();
    let s = SectionId::new();
    t.assign_project(Some(p1), ts(2)).unwrap();
    t.assign_section(Some(s), Some(p1)).unwrap();
    t.assign_project(Some(p2), ts(3)).unwrap();
    assert_eq!(t.project_id, Some(p2));
    assert_eq!(t.section_id, None);
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core task`, then `cargo test -p tally-store task_repo`
Expected: FAIL.

- [ ] **Step 3: Implement and wire the columns**

Update insert/update/select column lists and the property test. Do not add validation that requires a store lookup in core; the controller owns cross-entity checks.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-core -p tally-store`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core crates/tally-store
git commit -m "feat: task project and section assignment"
```

---

### Task 5: Capture tokens `@project` and `#section`

**Files:**
- Modify: `crates/tally-core/src/capture.rs`, `crates/tally-core/src/lib.rs`
- Test: unit tests in `capture.rs`

**Interfaces:**
- Consumes: `ProjectId`, `SectionId`, `DomainError`.
- Produces:
  `pub enum Resolved<T> { Unique(T), NotFound, Ambiguous }`
  `pub trait NameResolver { fn project(&self, name: &str) -> Resolved<ProjectId>; fn section(&self, name: &str, project: Option<ProjectId>) -> Resolved<SectionId>; }`
  `pub fn parse_capture(input: &str, today: LocalDate, resolver: &dyn NameResolver) -> Result<CaptureParse, DomainError>`
  `CaptureDraft` gains `pub project_id: Option<ProjectId>` and `pub section_id: Option<SectionId>`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn resolves_project_and_section() {
    let r = FakeResolver::with("Work", "Ops");
    let p = parse_capture("plan q1 @work #ops", date(2026, 12, 1), &r).unwrap();
    assert_eq!(p.draft.project_id, Some(r.project_id));
    assert_eq!(p.draft.section_id, Some(r.section_id));
    assert_eq!(p.draft.title, "plan q1");
}

#[test]
fn unknown_names_stay_in_the_title() {
    let r = FakeResolver::empty();
    let p = parse_capture("mail @ghost about #nope", date(2026, 12, 1), &r).unwrap();
    assert_eq!(p.draft.title, "mail @ghost about #nope");
    assert_eq!(p.rejected, vec!["@ghost".to_string(), "#nope".to_string()]);
}

#[test]
fn ambiguous_section_across_projects_is_rejected() {
    // two projects each with section "Ops" and no @token
    // assert section_id is None and "#ops" is rejected
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core capture`
Expected: FAIL.

- [ ] **Step 3: Implement resolution**

Resolve `@` first, then `#` with the resolved project. Archived projects are treated as `NotFound` for capture. A resolved section without a project sets the task’s project from `section.project_id` (the controller supplies it; the draft stores both). Keep the existing whole-token rule and rejection ordering. Add `FakeResolver` to `test_support.rs` with configurable projects/sections and an ambiguity case.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-core`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core
git commit -m "feat(core): resolve @project and #section in capture"
```

---

### Task 6: Controller commands for triage, start, assignment, and entities

**Files:**
- Modify: `crates/tally-core/src/controller.rs`, `crates/tally-core/src/ports.rs`, `crates/tally-core/src/error.rs`
- Modify: `crates/tally-store/src/task_repo.rs` (implement the new port methods)
- Test: unit tests in `controller.rs`

**Interfaces:**
- Consumes: everything above.
- Produces:
  `Command::{Accept(TaskId), Start(TaskId), AssignProject { id: TaskId, project: Option<ProjectId> }, AssignSection { id: TaskId, section: Option<SectionId> }, SetPriority { id: TaskId, priority: Priority }, SetDueToday(TaskId), CreateProject { name: String }, ArchiveProject(ProjectId), CreateSection { project: ProjectId, name: String }, CreatePerson { name: String, handle: Option<String> }, SetWipCap(u8)}`
  `TaskSink` gains `commit_project`, `commit_section`, `commit_person`, `set_setting`, each taking the entity (or key/value) plus its `Event` where applicable, committed in one transaction.
  `Controller::{projects(&self) -> Vec<&Project>, sections(&self) -> Vec<&Section>, wip(&self) -> (u32, WipCap), set_resolver_source(...)}`
  `Controller` owns the entity lists and the cap, seeded by `Controller::new(tasks, projects, sections, persons, cap, sink, clock)`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn accept_moves_inbox_to_active_without_starting() {
    let mut c = controller_with_one_inbox_task();
    let id = c.tasks(&q_at(ts(1)))[0].id;
    c.dispatch(Command::Accept(id)).unwrap();
    let t = c.get(id).unwrap();
    assert_eq!(t.state, State::Active);
    assert_eq!(t.started_at, None);
}

#[test]
fn start_at_cap_writes_nothing() {
    let mut c = controller_with_started(8);
    c.dispatch(Command::SetWipCap(8)).unwrap();
    let id = c.add_inbox_task("next");
    let before = c.get(id).unwrap();
    assert!(matches!(c.dispatch(Command::Start(id)), Err(DomainError::WipLimit { .. })));
    assert_eq!(c.get(id).unwrap(), before);
    assert_eq!(c.sink().events().len(), /* unchanged count */);
}

#[test]
fn section_from_another_project_is_rejected() {
    // create two projects, a section in each, assign the wrong section
    assert!(matches!(c.dispatch(Command::AssignSection { id, section: Some(other) }), Err(DomainError::SectionProjectMismatch)));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core controller`
Expected: FAIL.

- [ ] **Step 3: Implement**

Every command applies to a clone, commits through the sink, then updates the index or entity list. New errors: `WipLimit { cap, started }`, `SectionProjectMismatch`, `ArchivedProject`, `DuplicateName { entity }`. `Accept` rejects non-inbox tasks with `InvalidTransition`. `CreateProject`/`CreateSection`/`CreatePerson` validate names and uniqueness against the in-memory lists before writing; `ArchiveProject` sets `archived_at` and leaves tasks attached. The capture command must consume the new `CaptureDraft.project_id`/`section_id` fields from Task 5.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-core -p tally-store`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core crates/tally-store
git commit -m "feat(core): triage, start, assignment, and entity commands"
```

---

### Task 7: Index filters, inbox queue, and WIP count

**Files:**
- Modify: `crates/tally-core/src/{index.rs,query.rs}`
- Test: unit tests in `index.rs`

**Interfaces:**
- Consumes: `ProjectId`, `SectionId`, `started_count`, `WipCap`.
- Produces:
  `Query` gains `pub project: Option<ProjectId>`, `pub section: Option<SectionId>`.
  `TaskIndex::{inbox_queue(&self) -> Vec<&Task>, wip_count(&self) -> u32, project_counts(&self) -> Vec<(ProjectId, u32)>}`.
  `inbox_queue` ordered by `created_at`, then `id`; filters by `state == Inbox`, respects future snoozes.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn inbox_queue_is_oldest_first() {
    let older = Task::new("old", ts(10)).unwrap();
    let newer = Task::new("new", ts(20)).unwrap();
    let idx = TaskIndex::new([newer.clone(), older.clone()]);
    let q = idx.inbox_queue();
    assert_eq!(q[0].id, older.id);
    assert_eq!(q[1].id, newer.id);
}

#[test]
fn project_filter_excludes_other_projects() {
    // two projects, one task each, query one project
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core index`
Expected: FAIL.

- [ ] **Step 3: Implement**

Keep ordering total; extend `sort_key` helpers in test support. `project_counts` counts non-terminal tasks per project.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-core`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core
git commit -m "feat(core): inbox queue, project filters, WIP count"
```

---

### Task 8: Sidebar, project view, WIP meter, and start

**Files:**
- Modify: `crates/tally-app/src/{app.rs,view_model.rs}`, `crates/tally-app/src/ui/task_list.rs`
- Create: `crates/tally-app/src/ui/sidebar.rs`
- Test: view-model tests in `view_model.rs`

**Interfaces:**
- Consumes: `Controller` entity accessors, `Query`, `Command::Start`.
- Produces:
  `ViewKey::Start`; `ViewAction::{Start(TaskId), FilterProject(Option<ProjectId>)}`.
  `TaskListViewModel` gains `pub project_filter: Option<ProjectId>`, `pub inbox_count: u32`, `pub wip: (u32, u8)`.
  Sidebar rows: Inbox, Today, All, then projects in name order with counts; archived projects are omitted.

- [ ] **Step 1: Write the failing view-model tests**

```rust
#[test]
fn space_starts_the_selected_task() {
    let mut vm = vm_with_one_active_task();
    vm.selected = vm.rows.first().copied();
    assert!(matches!(vm.handle_key(ViewKey::Start, &mut controller()), Some(ViewAction::Start(_))));
}

#[test]
fn wip_meter_reflects_cap_and_count() {
    let mut vm = vm_with_started(3, 8);
    vm.refresh(&mut controller(), ts(1));
    assert_eq!(vm.wip, (3, 8));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-app`
Expected: FAIL.

- [ ] **Step 3: Implement**

The sidebar drives `project_filter`; the header shows `started / cap` with `-`/`+` adjusting via `Command::SetWipCap`. `Start` dispatches and refreshes; a WIP refusal surfaces the existing notice area. Startup must now load projects, sections, persons, and the stored cap before constructing the controller (mechanical updates to `app.rs` and the v0 controller tests). Keep render O(visible): reuse the cached display rows.

- [ ] **Step 4: Run to verify pass and launch**

Run: `cargo test -p tally-app && cargo run -p tally-app`
Expected: tests pass; a project appears, filtering works, the meter shows the cap, Space starts a task, the cap refuses a ninth.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-app
git commit -m "feat(app): sidebar, project filtering, WIP meter, start"
```

---

### Task 9: Triage screen

**Files:**
- Create: `crates/tally-app/src/ui/triage.rs`
- Modify: `crates/tally-app/src/{app.rs,view_model.rs}`
- Test: `TriageViewModel` tests in `view_model.rs`

**Interfaces:**
- Consumes: `TaskIndex::inbox_queue`, `Command::{Accept, SetPriority, AssignProject, AssignSection, SetDueToday, Snooze, Drop}`.
- Produces:
  `pub struct TriageViewModel { pub current: Option<TaskId>, pub remaining: u32, pub picker: Option<Picker> }`
  `pub enum TriageKey { Accept, Drop, Snooze, DueToday, Priority(Priority), Project, Section, Escape }`
  `pub fn handle(&mut self, key: TriageKey, controller: &mut Controller<TaskStore>) -> Option<TriageAction>`
  `pub enum Picker { Project { query: String, selected: usize }, Section { query: String, selected: usize } }`

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn accept_advances_to_the_next_inbox_task() {
    let mut tri = TriageViewModel::with_two_tasks();
    let first = tri.current.unwrap();
    tri.handle(TriageKey::Accept, &mut controller());
    assert_ne!(tri.current, Some(first));
    assert_eq!(tri.remaining, 1);
}

#[test]
fn drop_advances_without_accepting() {
    // drop first, assert state Dropped and current advanced
}

#[test]
fn picker_filters_projects_case_insensitively() {
    // open picker, type "wo", assert one match and Enter assigns it
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-app triage`
Expected: FAIL.

- [ ] **Step 3: Implement**

`Tab` toggles triage from the list. One task per screen, oldest first. `1`–`4` set priority, `p`/`s` open pickers, `t` due today, `n` snoozes to tomorrow 09:00, `x` drops, `Enter` accepts. Pickers are keyboard-driven with a query buffer; `Esc` closes the picker without changing the task.

- [ ] **Step 4: Run to verify pass and launch**

Run: `cargo test -p tally-app && cargo run -p tally-app`
Expected: triage drains the inbox; each key changes exactly one field; the queue advances after accept/drop.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-app
git commit -m "feat(app): keyboard triage screen"
```

---

### Task 10: Project, section, and person management UI

**Files:**
- Create: `crates/tally-app/src/ui/management.rs`
- Modify: `crates/tally-app/src/{app.rs,view_model.rs}`
- Test: view-model tests in `view_model.rs`

**Interfaces:**
- Consumes: `Command::{CreateProject, CreateSection, CreatePerson}`, controller lists.
- Produces:
  `pub enum ManagementMode { Closed, Projects, People }`
  `ManagementViewModel::{open, close, submit, handle_key}` that dispatches create commands and surfaces duplicate/name errors inline.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn creating_a_project_adds_it_to_the_sidebar_and_selects_it() {
    let mut m = ManagementViewModel::projects();
    m.input = "Work".into();
    m.submit(&mut controller()).unwrap();
    assert!(controller().projects().iter().any(|p| p.name == "Work"));
}

#[test]
fn duplicate_project_name_shows_an_error_and_keeps_input() {
    // create twice, assert error text set and input preserved
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-app management`
Expected: FAIL.

- [ ] **Step 3: Implement**

A single modal with two tabs. Project creation happens in the sidebar's `+`; section creation appears inside a project view. People get a simple list and add field. Projects can be archived from the project header with confirmation. Renaming is out of scope for v1 (archive and recreate).

- [ ] **Step 4: Run to verify pass and launch**

Run: `cargo test -p tally-app && cargo run -p tally-app`
Expected: create/rename/archive work; names are validated; archived projects disappear from the sidebar but their tasks remain under All.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-app
git commit -m "feat(app): project, section, and people management"
```

---

### Task 11: Migration and QA pass

**Files:**
- Modify: `docs/qa/v0-checklist.md` (rename to `docs/qa/v1-checklist.md` with a v1 section), `README.md`
- Create: `docs/qa/v1-checklist.md`
- Test: `crates/tally-store/tests/encrypted_store.rs` (v0 fixture from a real-shaped vault)

**Interfaces:**
- Consumes: everything above.
- Produces: a v1 QA checklist and README updates covering projects, triage, WIP, capture tokens, and the migration.

- [ ] **Step 1: Write the failing migration test**

```rust
#[test]
fn v1_fixture_with_events_and_snoozes_survives_migration() {
    // build a version-1 DB with 3 tasks (varied states), 5 events, notes/unicode,
    // open it, assert every field and event byte-identical, then reopen.
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-store v1_fixture`
Expected: FAIL if the migration loses anything.

- [ ] **Step 3: Implement docs and fix any migration gaps**

README: projects, sections, triage keys, `@`/`#` capture, WIP cap, archive semantics, schema v2. Checklist: migration with a copy of a v0 vault, capture with unknown/ambiguous names, WIP at cap, archived project behavior, triage full pass, project filter counts.

- [ ] **Step 4: Run the full gate**

Run: `./scripts/check.sh`
Expected: 0 failures.

- [ ] **Step 5: Commit**

```bash
git add -A
git commit -m "docs: v1 triage QA checklist and README"
```

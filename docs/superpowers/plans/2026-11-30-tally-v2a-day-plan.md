# Tally v2a — Day Planning Core Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give Tally a day: time blocks with a default template, a deterministic planner that proposes what to do in each block with explanations, a held lane that shows the cost of an interruption before the plan changes, and re-flow for flexible blocks.

**Architecture:** `tally-core` gains block/template/held types, a pure planner, and new commands. `tally-store` gains schema v3 and repositories for blocks, templates, and held items. `tally-app` gains a Day view (`⌘2`) with a timeline, per-block proposals, and the held-lane panel. Calendar week view, focus/big-picture, and undo are v2b.

**Tech Stack:** unchanged — Rust 2024, GPUI 0.2.2, SQLCipher, jiff, ulid, proptest, nextest.

**Spec:** `docs/superpowers/specs/2026-11-25-tally-design.md` (v2 slice: blocks, planner, held lane, re-flow; calendar/undo deferred to v2b).

## Global Constraints

- macOS only; no network; SQLCipher; key in the login Keychain.
- Lints at `deny`: `unsafe_code = "forbid"`; clippy `all`, `pedantic`, `nursery`, `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `todo`, `unimplemented`.
- 200 ms launch-to-interactive; 16 ms interactions; capture overlay < 50 ms; capture commit < 10 ms.
- Durable before return: plan accept, block move, held resolve, capture/complete/drop/snooze/start/triage/assign, entity creation, settings.
- Times are minutes from local midnight, `0..1440`; a block must satisfy `start < end` and must not overlap another block on the same date.
- Planner is deterministic given tasks, blocks, cap, and clock; same inputs produce byte-identical proposals.
- Committed blocks never move automatically; flexible blocks may.
- Held lane holds at most 5 items; the oldest must be resolved before a sixth is accepted.
- Schema version 3. Migration from version 2 preserves every row.

## Decisions this plan makes

1. **Default template only.** The four-block weekday template is seeded on first use if none exists: deep 09:00–11:00 committed, reactive 11:00–12:00 flexible, deep 13:00–15:00 committed, admin 15:00–17:00 flexible. Template editing UI is deferred; the rows exist and are readable.
2. **Day view is a separate mode** (`⌘2`), not a replacement for the Today due-date filter. `⌘1` list, `⌘2` day, `Tab` triage.
3. **Planner proposes; the manager accepts.** Accepting writes `tasks.block_id`/`planned_order`; nothing is scheduled until accepted. "Accept all" accepts the whole proposal for the date.
4. **Kind fit is strict:** deep tasks only in deep blocks, reactive only in reactive, admin in admin or a flexible block. A flexible block accepts any kind.
5. **Held entry rule:** with a day plan present, a task enters the held lane when it is urgent — `deadline <= today + 1` day or priority `P1` — and is not already planned. `Command::Hold` adds explicitly. Held items expire at the end of the current block (or end of day if no block is current) and auto-defer.
6. **Swap displaces the cheapest tasks first** in the target block until enough minutes are free; the preview names each displaced task and where it would next fit. Displaced tasks keep no block.
7. **Defer targets the next compatible free slot today, else tomorrow's first compatible template block;** if neither exists, the task is left unplanned with a notice.
8. **Re-flow moves flexible blocks only** to another open slot on the same day and refills them; it runs on explicit request, after a held defer, and after completing a planned task. Every re-flow logs before/after.
9. **Undo is v2b.** v2a logs the events undo will need but does not expose `⌘Z` for them.

## Review Focus

- **Overlap and capacity.** Two blocks may never overlap; a proposal may never exceed a block's minutes. Both must hold after edits, re-flow, and reload from the store.
- **Kind leakage.** A deep task must never be proposed into a reactive block, including via swap or re-flow.
- **Held-lane flood and eviction.** The sixth held item is refused, not silently dropped; expiry resolves the oldest rather than deleting it.
- **Determinism.** Reordering the task list, or reopening the app, must not change the proposal for identical data and clock.
- **Migration.** A v2 vault opens at v3 with blocks/templates/held empty and every task/event preserved; reopen is idempotent.

---

### Task 1: Day domain types

**Files:**
- Create: `crates/tally-core/src/day.rs`
- Modify: `crates/tally-core/src/lib.rs`, `crates/tally-core/src/error.rs`
- Test: unit tests in `day.rs`

**Interfaces:**
- Consumes: `Timestamp`, `LocalDate`, `ProjectId`, `SectionId`, `TaskId`, `DomainError`.
- Produces:
  `pub struct BlockId(pub Ulid)` with `new()`.
  `pub enum BlockKind { Deep, Reactive, Admin }` (storage 0/1/2).
  `pub enum Flexibility { Committed, Flexible }` (storage 0/1).
  `pub struct Block { pub id: BlockId, pub date: LocalDate, pub start_min: u16, pub end_min: u16, pub kind: BlockKind, pub project_id: Option<ProjectId>, pub section_id: Option<SectionId>, pub flexibility: Flexibility, pub note: Option<String>, pub created_at: Timestamp }` with `pub fn new(date, start_min, end_min, kind, flexibility, now) -> Result<Self, DomainError>`, `pub fn duration_min(&self) -> u16`, `pub fn contains(&self, minute: u16) -> bool`, `pub fn set_times(&mut self, start, end) -> Result<(), DomainError>`.
  `pub fn blocks_overlap(a: &Block, b: &Block) -> bool` (same date and intervals intersect; touching endpoints do not overlap).
  `pub struct TemplateBlock { pub start_min: u16, pub end_min: u16, pub kind: BlockKind, pub flexibility: Flexibility, pub position: u16 }`.
  `pub fn default_template(weekday: jiff::civil::Weekday) -> Vec<TemplateBlock>` returning the four fixed blocks for Mon–Fri and an empty template for Sat/Sun.
  `pub struct HeldId(pub Ulid)` with `new()`; `pub enum ProposedAction { Swap, Defer }` (storage lowercase); `pub struct HeldItem { pub id: HeldId, pub task_id: TaskId, pub arrived_at: Timestamp, pub expires_at: Timestamp, pub proposed_action: ProposedAction, pub created_at: Timestamp }`.
  New errors: `InvalidBlockTime`, `BlocksOverlap`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn block_times_are_validated() {
    assert!(Block::new(date(2026, 12, 1), 540, 660, BlockKind::Deep, Flexibility::Committed, ts(1)).is_ok());
    assert!(matches!(Block::new(date(2026, 12, 1), 660, 660, BlockKind::Deep, Flexibility::Committed, ts(1)), Err(DomainError::InvalidBlockTime)));
    assert!(Block::new(date(2026, 12, 1), 540, 1441, BlockKind::Deep, Flexibility::Committed, ts(1)).is_err());
}

#[test]
fn touching_blocks_do_not_overlap_but_intersecting_ones_do() {
    let a = Block::new(date(2026, 12, 1), 540, 600, BlockKind::Deep, Flexibility::Committed, ts(1)).unwrap();
    let b = Block::new(date(2026, 12, 1), 600, 660, BlockKind::Deep, Flexibility::Committed, ts(1)).unwrap();
    let c = Block::new(date(2026, 12, 1), 590, 650, BlockKind::Deep, Flexibility::Committed, ts(1)).unwrap();
    assert!(!blocks_overlap(&a, &b));
    assert!(blocks_overlap(&a, &c));
}

#[test]
fn weekday_template_matches_the_ruling() {
    let t = default_template(jiff::civil::Weekday::Monday);
    assert_eq!(t.len(), 4);
    assert_eq!((t[0].start_min, t[0].end_min), (540, 660));
    assert_eq!(t[0].flexibility, Flexibility::Committed);
    assert!(default_template(jiff::civil::Weekday::Saturday).is_empty());
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core day`
Expected: FAIL — `Block` not found.

- [ ] **Step 3: Implement**

`set_times` validates the same way as `new` and re-checks nothing else; overlap is the planner/UI's job when arranging. Derive `Debug, Clone, PartialEq, Eq` on all types; serde on enums and structs for events.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-core`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core
git commit -m "feat(core): day blocks and default template"
```

---

### Task 2: Planner scoring and explanations

**Files:**
- Create: `crates/tally-core/src/planner.rs`
- Modify: `crates/tally-core/src/lib.rs`, `crates/tally-core/src/time.rs` (add `day_bounds(date) -> (Timestamp, Timestamp)` if useful)
- Test: unit and property tests in `planner.rs`

**Interfaces:**
- Consumes: `Task`, `Block`, `WipCap`, `LocalDate`, `started_count`.
- Produces:
  `pub struct ScoredTask<'a> { pub task: &'a Task, pub score: i64, pub reasons: Vec<&'static str> }`
  `pub fn score_task(task: &Task, today: LocalDate, block: Option<&Block>, project_blocked_days: &HashMap<ProjectId, u32>, now: Timestamp) -> ScoredTask<'_>` — contributions exactly: P1 1000 / P2 300 / P3 150 / P4 0; overdue deadline +900; deadline ≤24h +500; ≤72h +200; ≤7d +60; due today +200; due ≤2d +80; due past +120; project focus +150 when `block` targets the task's project; project starvation +40/day without a block today (capped +200); task starvation +5/day in `active` (capped +100); snooze penalty −80 if snoozed in the last 24h, −20 if ever.
  `pub fn explain(scored: &ScoredTask<'_>) -> String` joining the top three reasons with ` · `.
  `pub fn sort_key(scored: &ScoredTask<'_>) -> (i64, Option<LocalDate>, Timestamp, TaskId)` (score desc, due asc with None last, created_at asc, id asc).
  Property: sorting by `sort_key` is total; score is independent of input order.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn priority_and_deadline_contributions_are_exact() {
    let t = p1_task_due_tomorrow();
    let scored = score_task(&t, date(2026, 12, 1), None, &HashMap::new(), ts(1));
    assert_eq!(scored.score, 1000 + 900);
    assert!(scored.reasons.iter().any(|r| r.contains("P1")));
    assert!(scored.reasons.iter().any(|r| r.starts_with("deadline")));
}

#[test]
fn project_focus_only_applies_to_the_target_project() {
    // same task, block targeting its project vs another project -> +150 difference
}

proptest! {
    #[test]
    fn score_is_order_independent(a in task_strategy(), b in task_strategy()) {
        // scoring each task alone must not depend on the other
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core planner`
Expected: FAIL.

- [ ] **Step 3: Implement the score table**

Keep all weights in one `const` table with a comment per term. `reasons` uses static strings except deadline text; for the deadline reason use a `String` instead of `&'static str` if needed — prefer `Vec<String>` to avoid lifetime complexity.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-core`
Expected: PASS, including the property test.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core
git commit -m "feat(core): deterministic planner scoring"
```

---

### Task 3: Proposal building with capacity and kind fit

**Files:**
- Modify: `crates/tally-core/src/planner.rs`
- Test: unit and property tests in `planner.rs`

**Interfaces:**
- Consumes: `ScoredTask`, `Block`, `BlockKind`, `Flexibility`, `WipCap`.
- Produces:
  `pub struct ProposalItem { pub task_id: TaskId, pub minutes: u16, pub explanation: String }`
  `pub struct BlockProposal { pub block_id: BlockId, pub items: Vec<ProposalItem>, pub used_min: u16, pub capacity_min: u16, pub oversized: Vec<(TaskId, u16)> }`
  `pub struct DayProposal { pub date: LocalDate, pub blocks: Vec<BlockProposal>, pub unplanned: Vec<ProposalItem> }`
  `pub fn propose(tasks: &[&Task], blocks: &[Block], today: LocalDate, now: Timestamp, project_blocked_days: &HashMap<ProjectId, u32>) -> DayProposal`
  `pub fn task_fits(task: &Task, block: &Block) -> bool` — kind fit only (`Deep→Deep`, `Reactive→Reactive`, `Admin→Admin|Flexible`, any kind into `Flexible`).
  `pub fn next_fit(tasks: &[&Task], blocks: &[Block], task: &Task) -> Option<(BlockId, u16)>` — earliest block on the same date with enough remaining minutes and a compatible kind, assuming current block contents from `task.block_id`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn capacity_is_never_exceeded() {
    let block = block_at(540, 600, BlockKind::Deep); // 60 min
    let tasks = vec![deep_task(90), deep_task(45), deep_task(15)];
    let p = propose(&refs(&tasks), &[block], date(2026, 12, 1), ts(1), &HashMap::new());
    assert!(p.blocks[0].used_min <= 60);
    assert_eq!(p.blocks[0].oversized.len(), 1); // the 90-minute task
}

#[test]
fn deep_tasks_are_not_offered_to_reactive_blocks() {
    let reactive = block_at(660, 720, BlockKind::Reactive);
    let tasks = vec![deep_task(30)];
    let p = propose(&refs(&tasks), &[reactive], date(2026, 12, 1), ts(1), &HashMap::new());
    assert!(p.blocks[0].items.is_empty());
}

proptest! {
    #[test]
    fn proposals_respect_capacity_and_kind(tasks in task_vec_strategy(), blocks in block_vec_strategy()) {
        // every item's task kind is compatible with its block, and used <= capacity
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core planner`
Expected: FAIL.

- [ ] **Step 3: Implement greedy fill**

Sort candidate tasks by `sort_key`; for each block in date order, take compatible tasks in order while minutes fit; record oversize-in-remaining items once per block; everything left goes to `unplanned`. Use `task.estimate_min.unwrap_or_else(|| kind.default_estimate_min())`. Do not start new tasks beyond the WIP cap: proposals are about planning, so cap does not limit planning — document that; cap limits `Start` only.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-core`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core
git commit -m "feat(core): capacity-aware day proposals"
```

---

### Task 4: Schema v3 and repositories

**Files:**
- Create: `crates/tally-store/src/{day_repo.rs,held_repo.rs}`
- Modify: `crates/tally-store/src/{migrations.rs,task_repo.rs,lib.rs}`
- Test: `crates/tally-store/tests/encrypted_store.rs`, unit tests in the new files

**Interfaces:**
- Consumes: `Block`, `TemplateBlock`, `HeldItem`, `HeldId`, ids.
- Produces on `TaskStore`:
  `pub fn insert_block(&self, b: &Block) -> Result<(), StoreError>`, `update_block`, `delete_block(&self, id: BlockId)`, `blocks_for_date(&self, date: LocalDate) -> Result<Vec<Block>, StoreError>` (ordered start_min, id), `all_blocks(&self) -> Result<Vec<Block>, StoreError>`.
  `pub fn template_for(&self, weekday: i8) -> Result<Vec<TemplateBlock>, StoreError>`, `seed_default_template_if_empty(&self) -> Result<(), StoreError>`.
  `pub fn insert_held(&self, h: &HeldItem) -> Result<(), StoreError>`, `held_items(&self) -> Result<Vec<HeldItem>, StoreError>`, `delete_held(&self, id: HeldId)`.
  Task changes: `Task.block_id: Option<BlockId>`, `Task.planned_order: Option<u16>`; `Task::plan(&mut self, block: Option<BlockId>, order: Option<u16>, now: Timestamp)` (block None clears order); encoding/decoding for both columns in the repo; `tasks_in_block(&self, id: BlockId) -> Result<Vec<Task>, StoreError>` ordered by `planned_order`, id.
  `StoreError::BlockOverlap` for a same-date overlapping insert/update.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn v2_database_migrates_to_v3_without_losing_rows() {
    // build a v2 fixture (tasks, projects, sections, persons, events, settings)
    // open, assert schema_version == 3, task/event equality, blocks/templates/held empty, reopen idempotent
}

#[test]
fn overlapping_blocks_are_refused_and_leave_no_row() {
    // insert 09:00-10:00, then 09:30-10:30 on the same date -> BlockOverlap, one row
}

#[test]
fn default_template_is_seeded_once() {
    // seed, count, seed again, count unchanged
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-store`
Expected: FAIL.

- [ ] **Step 3: Implement migration 3**

```sql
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
ALTER TABLE tasks ADD COLUMN block_id TEXT REFERENCES blocks(id);
ALTER TABLE tasks ADD COLUMN planned_order INTEGER;
CREATE INDEX tasks_block ON tasks(block_id);
```

Overlap check runs inside the write transaction (`SELECT ... WHERE date = ? AND id <> ?`), returning `BlockOverlap`. Times encode as integers, dates as `YYYY-MM-DD`.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-store`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-store
git commit -m "feat(store): schema v3 blocks, templates, held items"
```

---

### Task 5: Plan commands and events

**Files:**
- Modify: `crates/tally-core/src/{controller.rs,ports.rs,error.rs}`, `crates/tally-store/src/task_repo.rs`
- Test: unit tests in `controller.rs`

**Interfaces:**
- Consumes: `DayProposal`, `Block`, entities.
- Produces:
  `Command::AcceptPlan { date: LocalDate }` — recomputes the proposal and writes `block_id`/`planned_order` for each proposed item in one transaction per task? No: one transaction for the whole plan via a new `TaskSink::commit_plan(&mut self, assignments: &[(TaskId, Option<BlockId>, u16)], events: &[Event])`.
  `Command::AcceptBlock { block: BlockId }`, `Command::UnplanTask(TaskId)`, `Command::CreateBlock { date, start_min, end_min, kind, flexibility, project: Option<ProjectId>, section: Option<SectionId> }`, `Command::MoveBlock { block: BlockId, start_min, end_min }`, `Command::DeleteBlock(BlockId)`.
  `Controller::{blocks(&self, date) -> Vec<&Block>, proposal(&self, date) -> DayProposal}`.
  Event kinds: `PlanAccepted`, `TaskPlanned`, `BlockMoved`, `BlockCreated`, `BlockDeleted` (lowercase `plan_accepted`, …).
  Errors: `BlockNotFound`, `BlockNotEmpty` (delete a block with planned tasks must unplan first or be refused — choose refuse).

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn accept_plan_writes_block_and_order_for_every_item() {
    // two blocks, three fitting tasks; accept; assert each task.block_id, planned_order, one PlanAccepted event
}

#[test]
fn accept_plan_is_atomic_when_one_task_fails() {
    // failing sink on commit_plan -> no task moved, no event, proposal unchanged
}

#[test]
fn deleting_a_block_with_tasks_is_refused() {
    assert!(matches!(c.dispatch(Command::DeleteBlock(b)), Err(DomainError::BlockNotEmpty)));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core controller`
Expected: FAIL.

- [ ] **Step 3: Implement**

`commit_plan` updates many task rows plus one event in a single SQL transaction; `TaskStore` implements it with `write_task`-style updates. Reject a plan that would place two tasks in the same slot out of order; derive `planned_order` from the proposal order. Accepting an empty proposal writes nothing and returns a no-op change.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test --workspace`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core crates/tally-store
git commit -m "feat(core): plan acceptance and block commands"
```

---

### Task 6: Held lane

**Files:**
- Create: `crates/tally-core/src/held.rs`
- Modify: `crates/tally-core/src/{controller.rs,lib.rs,error.rs}`, `crates/tally-store/src/task_repo.rs`
- Test: unit + property tests

**Interfaces:**
- Consumes: `Task`, `Block`, `DayProposal`, `next_fit`, `HeldId`, `HeldItem`, `ProposedAction` (from Task 1).
- Produces:
  `pub const HELD_MAX: usize = 5;`
  `pub struct SwapPreview { pub block_id: BlockId, pub displaced: Vec<(TaskId, u16)>, pub freed_min: u16, pub next_fit: Vec<(TaskId, Option<BlockId>)> }`
  `pub fn should_hold(task: &Task, today: LocalDate) -> bool` — `deadline <= today+1` or `P1`, and not terminal.
  `Controller::{held(&self) -> Vec<&HeldItem>, hold_preview(&self, id: HeldId) -> Option<SwapPreview>, dispatch Hold/ResolveHeld}`.
  `Command::Hold(TaskId)`, `Command::ResolveHeld { id: HeldId, action: HeldResolution }` with `HeldResolution::{Swap, Defer, Dismiss}`.
  `Controller::expire_held(&mut self, now)` resolving expired items to Defer.
  Errors: `HeldFull`, `HeldNotFound`, `NotUrgent`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn sixth_held_item_is_refused() {
    // five holds, sixth -> HeldFull, held len 5
}

#[test]
fn swap_preview_names_the_cheapest_displacements() {
    // block with two planned tasks (30 + 45 min), incoming 60 min -> both displaced, freed 75
}

#[test]
fn expiry_defers_rather_than_deletes() {
    // held item expires; expire_held moves it to the next compatible block (or unplanned), held empty
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core held`
Expected: FAIL.

- [ ] **Step 3: Implement**

Held entry is evaluated in capture/triage/priority paths only when a plan exists for today and the task is not planned. `hold` respects `HELD_MAX`. `expires_at` is the end of the current block if one contains `now`, else end of day. Swap picks lowest-scoring planned tasks in the target block until `freed_min >= estimate`; `next_fit` computes where each displaced task would go. Defer uses `next_fit` for the incoming task; no fit → unplanned with a notice.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test --workspace`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core crates/tally-store
git commit -m "feat(core): held lane with swap preview and expiry"
```

---

### Task 7: Flexible re-flow

**Files:**
- Modify: `crates/tally-core/src/{planner.rs,controller.rs,held.rs}`
- Test: unit + property tests

**Interfaces:**
- Consumes: `Block`, `Flexibility`, `DayProposal`, `blocks_overlap`.
- Produces:
  `pub fn find_slot(blocks: &[Block], duration: u16, date: LocalDate, kind: BlockKind) -> Option<(u16, u16)>` — earliest gap of `duration` minutes that does not overlap any block on the date, within 07:00–21:00.
  `Command::ReflowDay(LocalDate)` — moves every flexible block with a free slot, refills proposals for moved blocks, logs `BlockMoved` per move and `PlanAccepted` if tasks were reassigned.
  `Controller::reflow_and_accept(&mut self, date)` called after a held defer and after completing a planned task.
  Property: re-flow never moves a committed block and never creates an overlap.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn find_slot_skips_occupied_time() {
    // 09:00-10:00 committed, 11:00-12:00 committed, 60-min request -> 07:00-08:00
}

#[test]
fn reflow_moves_only_flexible_blocks() {
    // committed at 09:00, flexible at 11:00 moved to an open slot; committed unchanged
}

proptest! {
    #[test]
    fn reflow_never_overlaps_or_moves_committed(blocks in block_vec_strategy()) {
        // after reflow: no pair overlaps; committed blocks have identical times
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core`
Expected: FAIL.

- [ ] **Step 3: Implement**

Process flexible blocks in start order; for each, find the earliest slot not occupied by any block and not overlapping; update times in the store and log. Re-fill only the moved block's proposals; leave other blocks' items alone. If no slot exists, keep the block where it is and report.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test --workspace`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core crates/tally-store
git commit -m "feat(core): flexible block re-flow"
```

---

### Task 8: Day queries and navigation helpers

**Files:**
- Modify: `crates/tally-core/src/{index.rs,query.rs,controller.rs}`
- Test: unit tests

**Interfaces:**
- Consumes: `Task.block_id`, `Block`.
- Produces:
  `TaskIndex::{tasks_in_block(&self, id: BlockId) -> Vec<&Task>, unscheduled_active(&self) -> Vec<&Task>}`.
  `Query` gains `pub block: Option<BlockId>`.
  `Controller::{tasks_in_block(&self, id) -> Vec<&Task>, unscheduled_active(&self) -> Vec<&Task>}`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn tasks_in_block_follow_planned_order_and_skip_terminal() {
    // two planned, one done -> one row
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-core day`
Expected: FAIL.

- [ ] **Step 3: Implement**

Filter terminal tasks out of block contents. `unscheduled_active` = active tasks with no `block_id`, ordered by the existing task ordering.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-core`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core
git commit -m "feat(core): day queries"
```

---

### Task 9: Day view in GPUI

**Files:**
- Create: `crates/tally-app/src/ui/day.rs`
- Modify: `crates/tally-app/src/{app.rs,view_model.rs}`, `crates/tally-app/src/ui/task_list.rs`
- Test: `DayViewModel` tests

**Interfaces:**
- Consumes: `Controller::proposal`, `blocks`, `tasks_in_block`, `Command::{AcceptPlan, AcceptBlock, CreateBlock, MoveBlock, DeleteBlock}`.
- Produces:
  `pub struct DayViewModel { pub date: LocalDate, pub proposal: DayProposal, pub selected: usize, pub held_count: u32 }`
  `pub enum DayKey { AcceptAll, AcceptBlock, NextBlock, PrevBlock, NewBlock, MoveBlock, DeleteBlock, Escape }`
  `DayViewModel::{refresh, handle}`.
  Sidebar/`⌘2` opens the Day view; `⌘1` returns to the list.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn accept_all_moves_every_proposed_task_into_its_block() {
    // assert block_id for each task after handle(AcceptAll)
}

#[test]
fn day_view_refreshes_after_accept_and_preserves_selection() { }
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-app day`
Expected: FAIL.

- [ ] **Step 3: Implement**

Timeline of blocks on the left, proposal items per block with their explanation strings, footer with the WIP meter. `a` accepts all, `Enter` accepts the selected block, `[`/`]` move blocks, `n` opens a small new-block form (start/end/kind/flexibility), `d` deletes the selected empty block. Reuse the cached-row discipline: build the timeline data on refresh, not per frame.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p tally-app` (do not launch; a vault may be open)
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-app
git commit -m "feat(app): day plan view with accept and block editing"
```

---

### Task 10: Held-lane UI

**Files:**
- Modify: `crates/tally-app/src/ui/day.rs`, `crates/tally-app/src/view_model.rs`, `crates/tally-app/src/app.rs`
- Test: view-model tests

**Interfaces:**
- Consumes: `Controller::{held, hold_preview}`, `Command::{Hold, ResolveHeld}`, `Command::ReflowDay`.
- Produces:
  `pub struct HeldRow { pub id: HeldId, pub task_id: TaskId, pub title: String, pub proposed_action: ProposedAction, pub displaced_min: u16 }`
  `HeldViewModel { items: Vec<HeldRow>, preview: Option<SwapPreview> }` with `resolve(action)` refreshing the day.
  `DayKey::{HoldSelected, ResolveSwap, ResolveDefer, ResolveDismiss, NextHeld}`.
  A held badge with the count; the panel shows task title, proposed action, displaced minutes, and next fit.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn swap_resolution_moves_the_displaced_tasks_out_and_the_new_task_in() { }

#[test]
fn defer_falls_back_to_tomorrow_when_today_has_no_fit() { }
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p tally-app held`
Expected: FAIL.

- [ ] **Step 3: Implement**

The panel is a right-hand column in the Day view. Resolving Swap shows the preview first and requires a second confirming key; Defer and Dismiss are single-key. Resolution triggers `reflow_and_accept` for the date.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test --workspace`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-app
git commit -m "feat(app): held lane panel with preview"
```

---

### Task 11: QA, docs, and gate

**Files:**
- Create: `docs/qa/v2a-checklist.md`
- Modify: `README.md`
- Test: migration fixture additions in `crates/tally-store/tests/encrypted_store.rs`

**Interfaces:**
- Consumes: everything above.

- [ ] **Step 1: Add the v2→v3 migration fixture**

Build a version-2 database with tasks/events/projects/sections/persons/settings, open it, assert schema 3, full equality, empty day tables, a project can be read, and reopen is idempotent.

- [ ] **Step 2: Run to verify it would fail without migration**

Run: `cargo test -p tally-store v2_fixture`
Expected: PASS only with migration 3 present; if the fixture opens at schema 2, the test fails.

- [ ] **Step 3: Write docs**

README: Day view (`⌘2`), default template, accept semantics, held lane and swap preview, re-flow, block editing keys. Checklist: overlap refusal, capacity, kind isolation, accept atomicity, held max/expiry, swap preview, defer fallback, re-flow committed immovable, migration on a copy, and the v1 checks that still apply.

- [ ] **Step 4: Run the full gate**

Run: `./scripts/check.sh`
Expected: 0 failures.

- [ ] **Step 5: Commit**

```bash
git add -A
git commit -m "docs: v2a day planning QA and README"
```

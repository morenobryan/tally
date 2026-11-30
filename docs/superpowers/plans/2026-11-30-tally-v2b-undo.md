# Tally v2b — Undo and Day Fixes Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Make the day editable without fear: undo/redo for task, plan, block, and held changes; per-task unplan; and defer into tomorrow's template.

**Architecture:** A persistent undo journal in SQLite stores typed inverse operations. The controller records one entry after each successful mutating command. Undo/redo apply an operation batch in one store transaction and refresh memory. No new crates.

**Tech Stack:** unchanged.

**Spec:** `docs/superpowers/specs/2026-11-25-tally-design.md` (undo; held/defer refinements).

## Global Constraints

- macOS only; SQLCipher; no network; lints at `deny` (no suppressions); 200 ms startup / 16 ms interactions.
- Durable before return: every undoable command and every undo/redo.
- Undo covers task state/priority/date/assignment, triage accept, capture, plan accept, block create/move/delete, per-task unplan, held resolve, and WIP cap. Not: project/section/person creation (documented).
- Journal keeps the most recent 50 entries across restarts; undo moves an entry to the redo side; a new command clears redo.
- Schema version 4; migration from v3 preserves all rows.
- Undo must restore exactly the previous row values, not approximate them.

## Decisions

1. **Typed inverse operations, not command replay.** `UndoOp` variants: `RestoreTask(Task)`, `DeleteTask(TaskId)`, `RestoreBlock(Block)`, `DeleteBlock(BlockId)`, `RestoreHeld(HeldItem)`, `DeleteHeld(HeldId)`, `RestoreSetting { key, value }`. One entry holds an ordered `Vec<UndoOp>` applied in one transaction.
2. **Capture is undoable** by hard-deleting the created task and appending an `Undone` event; the original `Captured` event stays for audit. A captured task can carry a held row created by the same command, so undo deletes it too (`DeleteTask` covers both) and redo restores both with `RestoreTask` + `RestoreHeld`.
3. **Undo/redo do not create normal command events**; they append one `Undone`/`Redone` event with the entry label and id.
4. **Redo stack is the same journal** with an `undone` flag; redo re-applies the stored forward ops (also typed).
5. **Failure is atomic**: if any op fails, nothing changes and the entry stays.
6. **Per-task unplan:** Day block selection gains a task cursor; `u` dispatches `UnplanTask` for the highlighted task.
7. **Next-day defer:** when no block fits today, materialise tomorrow's template (if any) and defer there; if tomorrow is empty, leave unplanned with a notice. Generation uses the stored template and normal block commands.
8. **WIP cap undo:** `SetWipCap` restores the prior value and re-persists it.

## Review Focus

- **Exact restoration.** Every undo returns the row to byte-identical prior values (including timestamps), proven by comparing full struct equality.
- **Journal consistency.** Undo/redo/flags survive restart; a new command clears redo; the cap keeps the newest 50.
- **Atomicity.** A failing op batch leaves rows, memory, and journal untouched.
- **Multi-row plan undo.** Accepting a plan that moved five tasks undoes all five in one action.
- **Defer across midnight.** Tomorrow's blocks appear once, the task lands in a compatible block, and rollover does not immediately clear it.

---

### Task 1: Undo journal schema and store

**Files:** `crates/tally-store/src/{migrations.rs,undo_repo.rs,lib.rs,task_repo.rs}`; tests in `undo_repo.rs` and `encrypted_store.rs`.

**Interfaces:**
- `pub struct UndoId(pub Ulid)`, `pub struct UndoEntry { id: UndoId, seq: i64, at: Timestamp, label: String, undo_ops: Vec<UndoOp>, redo_ops: Vec<UndoOp>, undone: bool }`.
- `pub enum UndoOp { RestoreTask(Task), DeleteTask(TaskId), RestoreBlock(Block), DeleteBlock(BlockId), RestoreHeld(HeldItem), DeleteHeld(HeldId), RestoreSetting { key: String, value: Option<String> } }` in `tally-core`.
- `TaskStore::{push_undo(&UndoEntry), undo_entries(limit) -> Vec<UndoEntry>, mark_undone(UndoId, bool), apply_ops(&[UndoOp]) -> Result<(), StoreError>}`; `apply_ops` is one transaction.
- Migration 4: `undo_log(id TEXT PRIMARY KEY, seq INTEGER NOT NULL, at TEXT NOT NULL, label TEXT NOT NULL, undo_json TEXT NOT NULL, redo_json TEXT NOT NULL, undone INTEGER NOT NULL DEFAULT 0)` plus `CREATE INDEX undo_seq ON undo_log(seq DESC)`; cap enforced by `push_undo` deleting rows beyond 50.

Steps: failing tests for round-trip ops, exact restore, cap/redo clearing, failure atomicity; implement; `cargo test -p tally-store`; commit.

---

### Task 2: Journal recording in the controller

**Files:** `crates/tally-core/src/{controller.rs,ports.rs}`, tests in `controller.rs`.

**Interfaces:**
- `ControllerSeed` gains `undo_entries: Vec<UndoEntry>`.
- `TaskSink` gains `commit_undo(&mut self, entry: &UndoEntry, event: &Event)`.
- `Controller` exposes `undo() -> Result<UndoOutcome, DomainError>`, `redo()`, `can_undo()`, `can_redo()`.
- Every mutating `dispatch` arm builds `undo_ops`/`redo_ops` from the before/after values and calls `record_undo(label, undo_ops, redo_ops)` after success; a new command truncates the redo side and clears undone entries.
- Undo/redo: find the newest applicable entry, `apply_ops` (undo or redo), flip `undone`, rebuild memory (`tasks`, entities, blocks, held, cap) from the store, append `Undone`/`Redone`.

Steps: tests for single-task undo (complete → restore exact fields), multi-command stack, redo, redo cleared by new command, restart persistence (seed from store), atomic failure; implement; commit.

---

### Task 3: Undo coverage for plan, block, held, and settings

**Files:** `crates/tally-core/src/controller.rs`, tests.

Add inverses:
- AcceptPlan/AcceptBlock: restore each task's prior block/order (`RestoreTask` snapshots).
- UnplanTask: restore prior assignment.
- CreateBlock: `DeleteBlock`; DeleteBlock: `RestoreBlock`; MoveBlock: `RestoreBlock`; kind/flex changes: `RestoreBlock`.
- Held: arrival → `DeleteHeld`; resolution → `RestoreHeld` + `RestoreTask` for displaced/incoming.
- SetWipCap: `RestoreSetting { key: "wip_cap", value }`.
- Capture: `DeleteTask` (+ task's block/held rows are absent by construction).

Tests: accept-plan-of-three undoes in one action; delete-block undo recreates it with the same id/times and its tasks' assignments; held swap undo restores both tasks and the held row; cap undo. Then commit.

---

### Task 4: Undo UI and per-task unplan

**Files:** `crates/tally-app/src/{app.rs,view_model.rs}`, `crates/tally-app/src/ui/{day.rs,task_list.rs}`; tests.

- `⌘Z` undo, `⇧⌘Z` redo (menu entries with standard names); confirmation notice with the entry label ("undid: complete task").
- Day view gains a task cursor within the selected block (`j/k` move tasks when the block is focused; document the key split). `u` dispatches `UnplanTask` for the highlighted task; the footer shows it.
- `Command::UnplanTask` currently writes a `TaskPlanned` event; recording it for undo comes from Task 3.
- Tests: undo key routing, task cursor clamp, `u` unplans the highlighted task and refreshes.

---

### Task 5: Next-day defer and materialisation

**Files:** `crates/tally-core/src/{controller.rs,held.rs}`, `crates/tally-app/src/app.rs`; tests.

- `Controller` stores the seven weekday templates (`ControllerSeed.templates`) so it can materialise a date itself.
- On Defer with no fit today: materialise tomorrow's template blocks (normal commands, one event each) then place the task via `next_fit(tomorrow)`; if the template is empty, leave unplanned with a notice. Rollover must not clear a plan made for tomorrow when the date actually arrives.
- App startup passes templates; tests: defer at 18:00 with a full today and a deep task lands in tomorrow 09:00; weekend defer leaves unplanned; no duplicate blocks when called twice.

---

### Task 6: Migration and QA

**Files:** `docs/qa/v2b-checklist.md`, `README.md`, `crates/tally-store/tests/encrypted_store.rs`.

- v3→v4 fixture: full v3 data, empty journal, post-migration undo push/apply, reopen idempotent.
- README: undo/redo scope, journal cap, per-task unplan, next-day defer, what is not undoable.
- Checklist: undo each command class, multi-row plan undo, restart persistence, redo clearing, failed undo atomicity, per-task unplan, tomorrow defer, rollover interaction.
- Run `./scripts/check.sh`; commit.

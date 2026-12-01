# Tally v3 — Delegation and Chase Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans.

**Goal:** Delegate tasks to people records, track waiting work, and chase it — without anyone else signing up.

**Architecture:** `Task` gains assignee/delegated/chase fields and a Waiting state flow. Schema v5 adds the columns. `Controller` adds Delegate/Resume/PushChase commands and a derived chase lane. The app adds a Waiting view, chase actions, row metadata, and a person picker in triage. Undo comes free from the existing journal diff.

**Spec:** `docs/superpowers/specs/2026-11-25-tally-design.md` (delegation, waiting-on, chase).

## Global Constraints

- macOS only; SQLCipher; no network; lints at deny with no suppressions; 200 ms startup / 16 ms interactions.
- Schema version 5; migration from v4 preserves every row.
- A waiting task never counts against the WIP cap.
- Chase dates are local civil dates; the default is **+2 working days** (Mon–Fri).
- People are records, never accounts; nothing is sent to them.

## Decisions

1. **Delegate** moves Inbox/Active → Waiting with an assignee, `delegated_at`, and `chase_on` (default +2 working days). `started_at` is preserved but Waiting never counts as WIP.
2. **Resume** moves Waiting → Active, clears assignee/delegated/chase, and keeps the person only in the audit event.
3. **Push chase** requires Waiting; sets a new `chase_on` (default +2 working days from today).
4. **Chase is derived.** There are no chase tasks. A waiting task with `chase_on <= today` appears in the Waiting view as due; there is no separate task-to-task link.
5. **Completed/dropped tasks clear** assignee, delegated, and chase fields.
6. **Capture token `/to:name`** resolves an existing person by Unicode-lowercase name and delegates on capture with the default chase; unknown or ambiguous names stay in the title.
7. **Waiting view** is a sidebar row with a due count; actions apply to the selected waiting task (`r` resume, `p` push chase, `Enter` nothing/complete? — no complete there).
8. **Undo** covers delegate, resume, and push-chase through the existing snapshot diff; no new journal shape.

## Review Focus

- **State integrity:** waiting requires an assignee; resume clears it; terminal states clear delegation; WIP excludes waiting.
- **Dates:** default chase skips weekends; a chase date before today is rejected; month-end/year-end math.
- **Capture:** `/to:` resolves case-insensitively, never invents a person, keeps text on failure.
- **Chase lane:** due ordering (oldest chase first), no duplicates, count matches rows.
- **Migration:** v4→v5 preserves tasks/events/entities and starts with no assignees; reopen idempotent.

---

### Task 1: Core delegation fields and rules

**Files:** `crates/tally-core/src/{task.rs,error.rs,entities.rs}`, tests.

- `Task.assignee_id: Option<PersonId>`, `delegated_at: Option<Timestamp>`, `chase_on: Option<LocalDate>` with `#[serde(default)]`.
- `delegate(&mut self, person: PersonId, chase_on: LocalDate, now: Timestamp) -> Result<(), DomainError>`: Inbox/Active only; Waiting already → error; chase_on >= today; state Waiting; set fields.
- `resume(&mut self, now)` ↔ `unwait`: Waiting only; Active; clear delegation; set `activated_at` if absent.
- `push_chase(&mut self, to: LocalDate)`: Waiting only; to >= today.
- `is_chase_due(&self, today) -> bool`.
- `complete`/`drop_task` clear the three fields.
- `default_chase_date(today) = add_working_days(today, 2)`.
- New errors: `AlreadyWaiting`, `NotWaiting`, `ChaseInPast`.
- Tests: transitions, clearing, weekend default (Fri→Tue), terminal cleanup, serde compatibility.

---

### Task 2: Schema v5, repository, and capture `/to:`

**Files:** `crates/tally-store/src/{migrations.rs,task_repo.rs}`, `crates/tally-core/src/capture.rs`, `crates/tally-app/src/{app.rs,view_model.rs}`, tests.

- Migration 5 adds `assignee_id TEXT REFERENCES persons(id)`, `delegated_at TEXT`, `chase_on TEXT`; v4→v5 fixture preserves rows and starts unassigned.
- Task encode/decode for the three columns; malformed ids/dates → `Corrupt`.
- `NameResolver` gains `person(&self, name) -> Resolved<PersonId>`; parser recognizes `/to:name`, sets `CaptureDraft.assignee_id`; unknown/ambiguous stays in the title and `rejected`.
- Controller resolver implementation: Unicode-lowercase person names.
- Capture path: after creating the task, if `assignee_id` is set, delegate with `default_chase_date(today)`.
- App loads persons already; no UI change needed for this task.
- Tests: round-trip, migration, `/to:` success/failure/ambiguity, capture creates Waiting.

---

### Task 3: Commands, triage delegation, and WIP interaction

**Files:** `crates/tally-core/src/{controller.rs,ports.rs}`, `crates/tally-store/src/task_repo.rs`, tests.

- `Command::Delegate { id, person, chase_on: Option<LocalDate> }`, `Command::ResumeWaiting(TaskId)`, `Command::PushChase { id, chase_on: Option<LocalDate> }`.
- Delegate validates the person exists; default chase when absent.
- Undo: snapshot diff covers all three; add tests.
- WIP: starting a waiting task is refused; delegation from Active keeps `started_at` but excludes it from WIP; resuming restores counting.
- Triage: `d` opens a person picker (type filter, arrows, Enter, Esc) and delegates with the default chase after a confirmation line; no person → prompt to create one in People.
- Tests: commands, WIP counts, undo, triage picker, no-person prompt.

---

### Task 4: Waiting view, chase actions, metadata, and docs

**Files:** `crates/tally-app/src/{view_model.rs,app.rs}`, `crates/tally-app/src/ui/{task_list.rs,waiting.rs}`, `README.md`, `docs/qa/v3-checklist.md`.

- Sidebar row **Waiting** with a due count; `ViewFilter::Waiting`.
- Waiting screen: grouped by person, chase-due first then oldest chase, row shows title, person, days waiting, chase date (overdue highlighted). Keys: `j/k` select, `r` resume, `p` push chase (+2 working days), `Enter` opens nothing (or focus? keep simple), `Esc` list.
- List row metadata appends `→ Name` and `chase today/overdue` when waiting.
- Triage person picker reuse from Task 3.
- README: delegation flow, `/to:`, chase lane, resume/push keys, no notifications to people, WIP exclusion.
- Checklist: delegate from triage and capture, resume/push, weekend default, due ordering, undo, WIP, migration, and v2c checks that still apply.
- Run `./scripts/check.sh`.

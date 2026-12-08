# Recurring Tasks Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A task can carry a calendar-anchored recurrence rule and a preferred block. Completing or dropping a copy creates the next copy in the same undo step. Copies stay hidden until their due date and are planned into their preferred block when that day's blocks exist.

**Architecture:** The rule is a small value type in `tally-core` (`recurrence.rs`) stored on `Task` and persisted in new nullable `tasks` columns (schema 8). The controller creates the next copy inside `Complete`/`Drop`. Because `dispatch` diffs the whole task set (`journal_ops`), the new row is part of the same journal entry for free. Visibility, auto-planning, labels and the Details/MCP surfaces build on that one type.

**Tech Stack:** Rust (jiff dates, rusqlite/SQLCipher, UniFFI), SwiftUI/AppKit, `./scripts/check.sh`.

**Spec:** `docs/superpowers/specs/2026-12-08-recurring-tasks-design.md`

## Global Constraints

- Rules, date math, labels and every string live in Rust; Swift only draws.
- Every new user-visible string has an entry in `PT_BR` (`crates/tally-viewmodel/src/i18n.rs`), kept sorted by English key in byte order; `catalog_matches_the_source` must pass.
- Input parsing is English only, matching the existing date parser (`parse_date_input` has no pt-BR words); labels are localized.
- One journal entry per user command, including the next-copy write.
- 16 ms interaction budget: visibility is computed from in-memory task fields, never a query per frame.
- Schema 7 → 8; nullable columns only; older binaries refuse the newer schema (existing `db.rs` behaviour).
- Rule bounds: every N days with N in 1–365; every N weeks with N in 1–52; monthly day 1–31, clamped to the month's last day.
- Next due date = first grid date strictly after `max(copy.due_on, today)`.
- Accessibility rules (contrast, 11 pt floor, no colour-only meaning) and their tests stay green.
- `./scripts/check.sh` passes at the end of every task that touches Swift, and `cargo nextest run --workspace` after every Rust task.
- Testing strategy (user requirement): unit tests per task; property tests (`proptest`, already a dev-dependency of tally-core and tally-store) for rule math and round trips; end-to-end integration tests through the shell, the encrypted store and the MCP protocol (Task 13); and mutation testing with `cargo-mutants` that proves both the new code is tested and existing behaviour is still pinned (Task 14). Existing tests are never weakened or deleted to make a change pass.

## Review Focus

1. **A P1 or near-deadline copy created upcoming must not be auto-held.** `maybe_auto_hold` must skip upcoming copies; the copy is held, if at all, only once it is due (Task 4 test `next_copy_with_p1_is_not_held_while_upcoming`).
2. **Markdown italics in capture.** `*bold*` or `*italic*` text must stay in the title; only a `*` run that parses as a rule is consumed (Task 7 test `star_markdown_is_not_a_rule`).
3. **Month-end and year-boundary grid math.** The 31st in February (including leap years), and every-2-weeks across 31 Dec (Task 1 tests).
4. **Undo after an automatic plan.** Undoing a completion removes the next copy even when that copy was auto-planned by the same command, and redo restores it with the same id (Task 6 test `undo_of_completion_removes_an_auto_planned_next_copy`).
5. **Completing a started or waiting copy.** WIP drops by one, and the next copy is active, unstarted and not delegated (Task 4 test `completing_a_started_waiting_copy_yields_a_plain_active_copy`).

---

### Task 1: Recurrence rule type and grid math

**Files:**
- Create: `crates/tally-core/src/recurrence.rs`
- Modify: `crates/tally-core/src/lib.rs` (add `mod recurrence; pub use recurrence::*;`)

**Interfaces:**
- Produces:
  - `pub enum Recurrence { EveryDays(u16), EveryWeeks { interval: u8, days: WeekdaySet }, Monthly { day: u8 } }` (derive `Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize`)
  - `pub struct WeekdaySet(u8)` — a bitset with Monday as bit 0; `fn contains(Weekday) -> bool`, `fn iter() -> impl Iterator<Item = Weekday>` (Monday first), `fn from_days(&[Weekday]) -> Self`, `fn is_empty()`
  - `pub fn parse_rule(input: &str, default_date: LocalDate) -> Option<Recurrence>`
  - `impl Recurrence { pub fn to_canonical(&self) -> String; pub fn from_canonical(s: &str) -> Option<Self>; pub fn snap(&self, from: LocalDate) -> LocalDate; pub fn first_on_or_after(&self, anchor: LocalDate, from: LocalDate) -> LocalDate; pub fn next_after(&self, anchor: LocalDate, after: LocalDate) -> LocalDate }`

**Semantics:**
- `snap(from)` is the first date ≥ `from` that matches the rule's shape, ignoring the interval. Days: `from`. Weeks: the next listed weekday. Monthly: the next clamped day. It becomes the anchor when a rule is set.
- `first_on_or_after(anchor, from)` returns the first grid date ≥ `max(from, anchor)`:
  - days: `anchor + k·N`;
  - weeks: the listed weekdays in weeks where `(week_start(d) − week_start(anchor)) / 7` is a multiple of `interval`, never before the anchor;
  - monthly: day `min(day, days_in_month)` of each month.
- `next_after(anchor, x) = first_on_or_after(anchor, x + 1 day)`.
- Canonical form: `d:3`, `w:2:mon,thu`, `m:15`. The leading letter leaves room for a later completion-anchored mode.
- Grammar for `parse_rule` (case-insensitive, whitespace-tolerant):
  - `every day` | `daily` → `EveryDays(1)`; `every N day(s)` → `EveryDays(N)`
  - `every week` | `weekly` → weeks(1, {default_date's weekday})
  - `every <wd>[ <wd>…]` (3-letter or full names, commas allowed) → weeks(1, set)
  - `every N weeks [on <wd>…]` → weeks(N, set or {default_date's weekday})
  - `monthly` | `every month` → monthly(default_date's day); `monthly on [the] <D>[st|nd|rd|th]` | `every month on [the] <D>…` → monthly(D)
  - Anything else, out-of-range numbers, or an empty weekday set → `None`.

- [ ] **Step 1: Write failing tests** in `recurrence.rs` `#[cfg(test)]`, using `test_support::date`:
  - `parses_the_documented_examples`: `every 3 days` → `EveryDays(3)`; `every mon thu` → weeks(1,{Mon,Thu}); `every 2 weeks on fri` → weeks(2,{Fri}); `monthly on the 1st` → `Monthly{day:1}`; `every blue moon`, `every 0 days`, `every 366 days`, `every 53 weeks`, `monthly on the 32nd` → `None`.
  - `canonical_round_trips`: for each example, `from_canonical(to_canonical(r)) == Some(r)`; `to_canonical(weeks(2,{Mon,Thu})) == "w:2:mon,thu"`.
  - `every_three_days_grid`: anchor 2026-12-07; `next_after(anchor, 2026-12-07) == 2026-12-10`; `next_after(anchor, 2026-12-11) == 2026-12-13`.
  - `late_completion_skips_to_first_future_date`: anchor Mon 2026-12-07, every 3 days, due 12-07, today 12-12 → `next_after(anchor, max(due,today)) == 2026-12-13`.
  - `every_two_weeks_crosses_the_year`: anchor Fri 2026-12-25, weeks(2,{Fri}) → `next_after(anchor, 2026-12-25) == 2027-01-08`.
  - `monthly_31st_clamps`: anchor 2027-01-31, `Monthly{31}` → next after 01-31 is 2027-02-28; anchor 2028-01-31 → 2028-02-29; next after 2027-02-28 is 2027-03-31.
  - `snap_moves_to_the_next_listed_weekday`: weeks(1,{Mon}).snap(Wed 2026-12-09) == Mon 2026-12-14; weeks(2,{Mon}) anchored there → next_after(anchor, 2026-12-14) == 2026-12-28.
  - Property tests (`proptest`), over rules with random N/weekday sets/day, anchors in 2000–2100, and `after` within ±800 days of the anchor:
    - `prop_next_after_is_strictly_later_and_on_grid`: `next_after(a, x) > x`, `next_after(a, x) >= a`, and `first_on_or_after(a, next_after(a, x)) == next_after(a, x)`.
    - `prop_no_grid_date_is_skipped`: no `d` in `(x, next_after(a,x))` satisfies `first_on_or_after(a, d) == d`.
    - `prop_canonical_round_trip`: `from_canonical(to_canonical(r)) == Some(r)`.
    - `prop_snap_is_idempotent`: `snap(snap(d)) == snap(d)` and `snap(d) >= d`.
- [ ] **Step 2:** `cargo nextest run -p tally-core recurrence` → FAIL (module missing).
- [ ] **Step 3:** Implement the types and functions above. Reuse `calendar::parse_weekday` for 3-letter names and `time::week_start`.
- [ ] **Step 4:** `cargo nextest run -p tally-core recurrence` → PASS; `cargo clippy -p tally-core --all-targets -- -D warnings` clean.
- [ ] **Step 5:** Commit `feat(core): recurrence rule and calendar grid`.

### Task 2: Task fields and schema 8

**Files:**
- Modify: `crates/tally-core/src/task.rs` (fields, `Task::new` defaults, `Debug`)
- Modify: `crates/tally-store/src/migrations.rs` (append version 8)
- Modify: `crates/tally-store/src/task_repo.rs` (`TASK_COLUMNS` at ~line 35, `upsert_task` ~1229, update SQL ~1293, raw row struct ~1373 and decoding)
- Test: `crates/tally-store/src/task_repo.rs` tests, `crates/tally-store/src/migrations.rs` tests

**Interfaces:**
- Produces on `Task` (all `#[serde(default)]`, all `None` in `Task::new`):
  - `pub recurrence: Option<Recurrence>`
  - `pub recur_anchor: Option<LocalDate>`
  - `pub series_id: Option<TaskId>` (the first copy's id; reuse `TaskId`)
  - `pub pref_block: Option<PreferredBlock>`
  - `pub pref_block_offered_on: Option<LocalDate>`
- `pub struct PreferredBlock { pub start_min: u16, pub kind: BlockKind }` (in `recurrence.rs`; derives like `Recurrence`)
- Columns: `recur_rule TEXT` (canonical), `recur_anchor TEXT`, `series_id TEXT`, `pref_block_start_min INTEGER`, `pref_block_kind TEXT` (the existing `BlockKind` storage spelling), `pref_block_offered_on TEXT`.

- [ ] **Step 1: Failing tests:**
  - `task_repo` `recurring_task_round_trips`: insert a task with every new field set, then reload it: equal.
  - `migrations` `version_eight_adds_nullable_recurrence_columns`: migrate a v7 fixture, check `user_version == 8` and that existing tasks load with all new fields `None`.
  - `task_repo` property test `prop_recurring_task_round_trips` (proptest over the new fields, including `None`s).
  - `task.rs` `old_json_decodes_without_recurrence`: a serialized task JSON without the keys decodes, because undo-log rows are JSON.
- [ ] **Step 2:** Run `cargo nextest run -p tally-store -p tally-core` and expect FAIL.
- [ ] **Step 3:** Add the fields, the migration (`ALTER TABLE tasks ADD COLUMN …` ×6), and the repo read/write. A `recur_rule` that fails `from_canonical` is a `corrupt("recur_rule")` error, like `chase_on`.
- [ ] **Step 4:** Run the same command and expect PASS. Fix every `Task { .. }` literal the compiler flags, using `..` or `None`.
- [ ] **Step 5:** Commit `feat(store): schema 8 recurrence columns`.

### Task 3: Setting and guarding a rule

**Files:**
- Modify: `crates/tally-core/src/controller.rs` (`Command` enum and `undo_label`, `dispatch_inner`, `set_due_on` ~3390, `edit_task` ~3459, `capture` ~3098 for later use)
- Modify: `crates/tally-core/src/error.rs`

**Interfaces:**
- Produces:
  - `Command::SetRecurrence { id: TaskId, rule: Option<Recurrence>, block: Option<PreferredBlock> }` with undo label `"edit task"`
  - `DomainError::RecurringNeedsDue` (Display: `A repeating task needs a due date. Clear Repeat first.`)
  - `DomainError::PreferredBlockWrongKind`: a Committed template pair whose kind differs from the task's kind.
  - `fn apply_rule(task: &mut Task, rule: Option<Recurrence>, block: Option<PreferredBlock>, today: LocalDate)`: a private helper used by `SetRecurrence` and capture.

**Behaviour (from spec):**
- Setting a rule that differs from the stored one: `anchor = rule.snap(task.due_on.unwrap_or(today))`, `due_on = anchor`, `series_id.get_or_insert(task.id)`.
- If the rule equals the stored one, only the block changes. Anchor and due stay.
- `None` rule clears `recurrence`, `recur_anchor` and `pref_block`; `series_id` stays for history.
- `block` is validated against the stored templates: a Committed pair must match `task.kind`, else return `PreferredBlockWrongKind`. Setting a block without a rule is ignored, and the stored block is `None`.
- `SetDueOn{due_on: None}` and `EditTask{due_on: None}` on a task with `recurrence.is_some()` return `RecurringNeedsDue`. A due date that moves stays as given: no snapping, and the anchor doesn't change.
- The state is untouched. An inbox task stays in the inbox.

- [ ] **Step 1: Failing controller tests:**
  - `set_recurrence_snaps_due_and_sets_anchor`: a task due Wed 2026-12-09 with `every mon` gets due and anchor Mon 2026-12-14, and `series_id == Some(task.id)`.
  - `set_recurrence_on_undated_task_starts_today`: today 2026-12-08, every 3 days gives due 12-08.
  - `same_rule_with_new_due_does_not_snap`: set `every mon`, then `SetDueOn` Wed 12-16 and `SetRecurrence` with the same rule. Due stays 12-16 and the anchor is unchanged.
  - `clearing_due_on_a_recurring_task_is_refused`: `SetDueOn{None}` gives `Err(RecurringNeedsDue)`, and the task is unchanged.
  - `clearing_rule_then_due_in_one_group_succeeds`: `dispatch_group([SetRecurrence{rule:None,..}, SetDueOn{None}])` is Ok and leaves one journal entry (`can_undo`, a single undo restores both).
  - `committed_block_of_other_kind_is_refused`: an Admin task with `09:00 Deep` (Committed in the default template) gives `Err(PreferredBlockWrongKind)`.
- [ ] **Step 2:** Run `cargo nextest run -p tally-core controller::tests::set_recurrence` and expect FAIL.
- [ ] **Step 3:** Implement the command, the guard in `set_due_on` and `edit_task` (`edit_task`'s no-op comparison is unchanged), the errors, and `localized_error` mapping placeholders (English text, filled in Task 8).
- [ ] **Step 4:** Run the tests and expect PASS.
- [ ] **Step 5:** Commit `feat(core): set and guard a recurrence rule`.

### Task 4: Next copy on complete and drop

**Files:**
- Modify: `crates/tally-core/src/controller.rs` (`Command::Complete` / `Command::Drop` arms ~1121, the new private `fn spawn_next_copy`, and the `Change` enum ~674)

**Interfaces:**
- Consumes: `Recurrence::next_after` (Task 1), the Task fields (Task 2).
- Produces: `Change::Recurred { id: TaskId, next: TaskId, next_due: LocalDate, skipped: bool, dropped: bool }`, returned in place of `Completed`/`Dropped` when the finished task had a rule. Nothing outside `tally-core` matches `Change::Completed` today, so check with `rg "Change::(Completed|Dropped)"`.

**Behaviour:**
- After the existing transition succeeds, if the finished task has `recurrence`, build the next `Task`:
  - `Task::new(title, now)`, then copy notes, priority, kind, project, section, estimate, recurrence, recur_anchor, series_id and pref_block.
  - `state = Active` with `activated_at = now`.
  - `due_on = next_after(anchor, max(due, today))`.
  - `deadline_on = next_due + (old_deadline − old_due)` when both exist.
  - Everything else is the `Task::new` default.
- `skipped = next_due != next_after(anchor, old_due)`.
- Persist with `sink.commit_insert` and `EventKind::Captured` (it counts as `created` in reports, per the spec), after the finished copy's commit. If the insert fails, the completion stands and the error is returned. Don't insert first: that could leave two open copies.
- Call `maybe_auto_hold` on the next copy only when it is not upcoming (Task 5's `Task::is_upcoming`). Until Task 5 lands, use `next_due <= today`.
- Re-flow (the existing `reflow_day` after Complete) still runs.

- [ ] **Step 1: Failing tests:**
  - `completing_a_recurring_task_creates_the_next_copy`: every 3 days, due 12-08, completed 12-08. The result is `Recurred{next_due: 12-11, skipped: false, dropped: false}`, and the new task is active, unstarted, due 12-11, with the same series_id and title.
  - `late_completion_skips_and_flags`: anchor and due 12-01, every 3 days, today 12-08. `next_due == 12-10` and `skipped` is true.
  - `dropping_a_recurring_task_also_continues`: `Drop` gives `Recurred{dropped: true}`.
  - `undo_removes_next_copy_and_restores_the_finished_one`: complete, then `undo()`. The next copy is gone (`get(next).is_none()`) and the original is open again, exactly as before. `redo()` brings back the next copy with the same id.
  - `deadline_offset_is_kept`: due 12-08, deadline 12-10, every 7 days gives the next deadline 12-17.
  - `completing_a_started_waiting_copy_yields_a_plain_active_copy`: started or delegated copy. WIP drops by 1, and the next copy has `started_at == None` and `assignee_id == None`.
  - `next_copy_with_p1_is_not_held_while_upcoming`: a P1 recurring copy completed. `held()` is empty.
- [ ] **Step 2:** Run `cargo nextest run -p tally-core controller::tests::` with those names and expect FAIL.
- [ ] **Step 3:** Implement `spawn_next_copy(&mut self, finished: &Task, now: Timestamp) -> Result<Option<(TaskId, LocalDate, bool)>, DomainError>` and wire it into both arms.
- [ ] **Step 4:** Run the tests and expect PASS. Then run the full `cargo nextest run -p tally-core` to catch regressions.
- [ ] **Step 5:** Commit `feat(core): completing a recurring task creates the next copy`.

### Task 5: Upcoming copies stay out of sight

**Files:**
- Modify: `crates/tally-core/src/task.rs`: add `pub fn is_upcoming(&self, today: LocalDate) -> bool` (`state == Active && recurrence.is_some() && due_on > Some(today)`).
- Modify: `crates/tally-core/src/query.rs`: add `pub today: Option<LocalDate>` to `Query`, `None` in `Query::new`.
- Modify: `crates/tally-core/src/index.rs`: `query` (~line 99), `unscheduled_active` (~141), search (~158), `snooze_visible` (~227). Visible means `snooze_visible && !(today.is_some_and(|d| task.is_upcoming(d)))` unless `include_snoozed`. `unscheduled_active` and search gain a `today: LocalDate` parameter.
- Modify: `crates/tally-core/src/controller.rs`: `tasks`, `tasks_with_next_wake`, `unscheduled_active`, `planning_candidates` and search fill `today` from `self.today()`. `journal_snapshot` and `rollover` keep `include_snoozed: true` or no `today`, so they still see everything.
- Modify: `crates/tally-viewmodel/src/view_model.rs`: `is_snoozed` (~5592) and the snoozed count and list count upcoming copies as well. `snoozed_label` returns `tf("next on {}", [long relative date])`, plus `" · {} {}"` with the preferred block's time and kind label when set.
- Modify: `crates/tally-mcp/src/tools.rs` `matches` (~1035): hide upcoming copies unless `include_snoozed`, using the tool's local today.

- [ ] **Step 1: Failing tests:**
  - index `upcoming_copies_are_hidden_until_due`: with today 12-08, an active recurring task due 12-11 is hidden from `query`, `unscheduled_active` and search, and shown with `include_snoozed`.
  - index `inbox_recurring_task_is_not_upcoming`: an inbox recurring task due 12-11 shows in `inbox_queue` and in `query`.
  - controller `upcoming_copy_is_not_a_planning_candidate`: `proposal(today)` excludes it, and `proposal(12-11)` includes it once the clock is 12-11.
  - view_model `snoozed_count_includes_upcoming_copies`: the header count includes it, and the row label is `"next on Fri 11 Dec"`, matching whatever `long_date` produces.
  - mcp `list_tasks_hides_upcoming_unless_include_snoozed`.
- [ ] **Step 2:** Run `cargo nextest run -p tally-core -p tally-viewmodel -p tally-mcp` and expect FAIL.
- [ ] **Step 3:** Implement. Switch Task 4's interim `next_due <= today` to `!next.is_upcoming(today)`.
- [ ] **Step 4:** Run the same command and expect PASS.
- [ ] **Step 5:** Commit `feat: upcoming recurring copies stay out of sight until due`.

### Task 6: Automatic planning into the preferred block

**Files:**
- Modify: `crates/tally-core/src/controller.rs`: new `pub fn plan_recurring(&mut self, date: LocalDate) -> Result<Vec<TaskId>, DomainError>`. Hook it into `materialise_template_with` (~2893) after blocks are created and only when some were created (case 1), into `spawn_next_copy` when the next due date already has blocks (case 2), and expose it for case 3.
- Modify: `crates/tally-shell/src/shell.rs`: call `controller.plan_recurring(today)` after `materialise_day` at startup (~296) and in the date-change branch (~937). Log errors with `eprintln!` as the neighbouring calls do.

**Behaviour:**
- `plan_recurring(date)` does nothing for a past date. Its candidates are open, non-waiting, non-held copies with `pref_block` set, `block_id == None`, `pref_block_offered_on != Some(date)` and `due_on <= date`. The `<=` picks up overdue copies on today, which is case 3.
- For each candidate:
  - set `pref_block_offered_on = date`;
  - find a block on `date` with `start_min == pref.start_min && kind == pref.kind`;
  - if one exists, `task_fits` passes, and the used minutes plus the task's minutes are ≤ `duration_min()`, plan the task with the same field changes `plan_into` makes (`plan(Some(block), Some(next_order))`, event `TaskPlanned`);
  - otherwise persist only the marker (event `TaskEdited`).
- Outside a dispatch these writes aren't journaled, so calling the writer directly is enough. Never call `dispatch` here. Inside `Complete` (case 2) they are part of that command's entry.

- [ ] **Step 1: Failing tests:**
  - `materialising_a_day_plans_a_due_copy_into_its_block`: a copy due 12-11 with pref 15:00 Admin. `materialise_day(12-11)` gives `block_id` = the 15:00 block and `pref_block_offered_on == 12-11`.
  - `full_block_leaves_copy_unplanned_but_marked`.
  - `unplanned_by_hand_is_not_replanned_same_day`: plan, then `UnplanTask`, then `plan_recurring(today)` again. It stays unplanned.
  - `overdue_copy_is_offered_todays_block`: due 12-07, today 12-08, blocks exist. `plan_recurring(12-08)` plans it.
  - `undo_of_completion_removes_an_auto_planned_next_copy`: the next copy's date already has blocks, so it is auto-planned during `Complete`. `undo()` removes it and frees the block minutes. `redo()` restores the same id, planned.
  - `past_date_plans_nothing`.
- [ ] **Step 2:** Run the tests and expect FAIL.
- [ ] **Step 3:** Implement the method and the three hooks.
- [ ] **Step 4:** Run `cargo nextest run -p tally-core -p tally-shell` and expect PASS.
- [ ] **Step 5:** Commit `feat(core): plan recurring copies into their preferred block`.

### Task 7: Capture `*` token

**Files:**
- Modify: `crates/tally-core/src/capture.rs`: add `pub recurrence: Option<Recurrence>` to `CaptureDraft`, plus a `Some('*')` arm in the token loop (~200–245). Add `'*'` to the sigil set (~391) so a longest run stops at it.
- Modify: `crates/tally-core/src/controller.rs` `capture` (~3098): after dates, call `apply_rule(&mut task, draft.recurrence, None, today)`.

**Behaviour:** A `*` token followed by plain words: try the longest run first, the way `longest_name` does for `@project`. The first run (longest first) whose joined text `parse_rule`s (with `default_date = due_on or today`) wins and is consumed. If none parses, the tokens stay in the title word for word and are reported in `rejected`, like other sigils. The last rule token wins. A token that both starts and ends with `*` (markdown emphasis such as `*bold*` or `**x**`) is never a rule.

- [ ] **Step 1: Failing tests** in `capture.rs`:
  - `star_rule_is_parsed_and_removed`: `Water the plants *every 3 days @home ~thu` gives the title `Water the plants`, `EveryDays(3)`, and due Thu.
  - `star_rule_longest_run_stops_at_next_sigil`: `Review *every mon thu !p2` gives weeks(1,{Mon,Thu}) and P2.
  - `unparseable_star_stays_in_title`: `Plan *every blue moon` keeps the title `Plan *every blue moon` and rejects `*every`.
  - `star_markdown_is_not_a_rule`: `*urgent* call mom` and `**every day**` stay in the title unchanged.
  - controller `captured_rule_sets_anchor_and_stays_in_inbox`: the task's state is Inbox and the anchor is snapped.
- [ ] **Step 2:** Run `cargo nextest run -p tally-core capture` and expect FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run the tests and expect PASS.
- [ ] **Step 5:** Commit `feat(capture): *every … repeat token`.

### Task 8: View model: labels, rows, notices, Day reason

**Files:**
- Modify: `crates/tally-viewmodel/src/i18n.rs`: `pub fn rule_label(lang: Lang, rule: &Recurrence) -> String`, `pub fn pref_block_label(lang: Lang, pref: &PreferredBlock) -> String` (`"15:00 Admin"`), and the `PT_BR` entries.
- Modify: `crates/tally-viewmodel/src/i18n/errors.rs`: localize `RecurringNeedsDue` and `PreferredBlockWrongKind`.
- Modify: `crates/tally-viewmodel/src/view_model.rs`:
  - `TaskListRow` gains `pub repeat_label: String` (empty when there is no rule).
  - `DayItemRow` gains `pub repeat_label: String`, filled in `item_from_proposal` and in the planned rows.
  - Not-planned explanation: for a candidate with `pref_block` whose due date is on or before the shown date and which isn't planned, put the reason first: `"its {} block is full today"` when a matching block exists, otherwise `"no {} block today"`. Join it with ` · ` to the planner explanation, as `Suggested for` is joined at ~5354.
  - `complete_selected` and `drop_selected` (~1285, ~1313): on `Change::Recurred`, set the list notice to `tf("Completed “{}” · next on {}", [title, date])`, or `"Dropped “{}” · next on {}"`. Append `t(" (skipped dates already passed)")` when `skipped`. Use the same notice field the drag-to-project notice uses in `crates/tally-shell/src/screens/list.rs`, and wire it through Shell the way that notice is wired.

**Copy (English → pt-BR):**

| English | pt-BR |
| --- | --- |
| `every day` | `todo dia` |
| `every {} days` | `a cada {} dias` |
| `every {}` (weekday list) | `toda {}` |
| `every {} weeks on {}` | `a cada {} semanas: {}` |
| `monthly on the {}` | `todo mês no dia {}` |
| `next on {}` | `próxima em {}` |
| `Completed “{}” · next on {}` | `Concluída “{}” · próxima em {}` |
| `Dropped “{}” · next on {}` | `Descartada “{}” · próxima em {}` |
| ` (skipped dates already passed)` | ` (datas já passadas foram puladas)` |
| `its {} block is full today` | `o bloco {} está cheio hoje` |
| `no {} block today` | `sem bloco {} hoje` |
| `A repeating task needs a due date. Clear Repeat first.` | `Uma tarefa recorrente precisa de data. Limpe Repetir primeiro.` |
| `That block is committed to another kind of work.` | `Esse bloco é reservado para outro tipo de trabalho.` |
| `Repeat` | `Repetir` |
| `Block` | `Bloco` |
| `No block` | `Sem bloco` |
| `Not a repeat rule. Try “every 3 days”, “every mon thu”, “monthly on the 1st”.` | `Regra inválida. Tente “every 3 days”, “every mon thu”, “monthly on the 1st”.` |

English ordinals: 1st, 2nd, 3rd, Nth. The weekday list uses `weekday_short`, joined with spaces in English and with ` e ` before the last item in pt-BR.

- [ ] **Step 1: Failing tests:**
  - `rule_labels_en_and_pt`: all three shapes in both languages.
  - `list_row_shows_repeat_label`.
  - `completing_recurring_row_sets_next_on_notice`, plus the skipped variant.
  - `day_not_planned_reason_for_full_preferred_block`.
  - `catalog_matches_the_source` keeps passing.
- [ ] **Step 2:** Run `cargo nextest run -p tally-viewmodel -p tally-shell` and expect FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run the same command and expect PASS.
- [ ] **Step 5:** Commit `feat(viewmodel): repeat labels, next-on notice, block reason`.

### Task 9: Details: Repeat and Block fields (Rust)

**Files:**
- Modify: `crates/tally-viewmodel/src/details.rs`:
  - `DetailsDraft` gains `pub repeat: String`, `pub original_repeat: Option<Recurrence>` and `pub repeat_block: Option<PreferredBlock>`.
  - `command()` becomes `commands(&self, today) -> Result<Vec<Command>, String>`. The order is `[SetRecurrence(None), EditTask]` when the rule is being cleared, `[EditTask, SetRecurrence]` when it is set or changed, and `[EditTask]` alone when the rule and block are unchanged.
  - `is_unchanged` compares the repeat text against `rule_label` of the original and the block.
  - Add `pub fn repeat_preview(input: &str, due: Option<LocalDate>, today: LocalDate) -> Result<Option<String>, String>`. It returns `Ok(None)` for empty input, `Ok(Some("Every 3 days · next Thu 10 Dec, then Sun 13, Wed 16"))` for a valid rule (the capitalized `rule_label`, then the first three grid dates from the would-be anchor), and `Err(invalid-rule copy)` otherwise.
  - Add `pub fn block_choices(templates: &[(Weekday, Vec<TemplateBlock>)], kind: Kind) -> Vec<PreferredBlock>`. It returns the distinct `(start_min, kind)` pairs sorted by start: every Flexible pair, plus Committed pairs whose kind matches the task's.
- Modify: `crates/tally-ffi/src/screens/details.rs`:
  - `DetailsTaskRecord` gains `repeat: String`, `repeat_block_start: Option<u16>` and `repeat_block_kind: Option<String>`.
  - `DetailsDraftRecord` gains the same three fields.
  - `details_save` dispatches the group with `dispatch_group`.
  - New exported functions `details_repeat_preview(input: String, due: Option<String>, today: String) -> DetailsRepeatPreview` (a record `{ ok: bool, text: String }`) and `details_block_choices(task_id: String) -> Vec<DetailsBlockChoice>` (a record `{ start_min: u16, kind: String, label: String, flexible: bool }`).
- Test: `crates/tally-ffi/src/screens/details_tests.rs` and `details.rs` tests.

- [ ] **Step 1: Failing tests:**
  - `draft_with_new_rule_emits_edit_then_set_recurrence`.
  - `clearing_repeat_and_due_emits_set_recurrence_first` (dispatch it and check that it saves).
  - `unchanged_repeat_is_unchanged`.
  - `repeat_preview_lists_three_next_dates`.
  - `invalid_repeat_is_refused_inline`.
  - `block_choices_hide_committed_other_kind`: for an Admin task with the default template, the result is `[11:00 Reactive, 15:00 Admin]`.
  - In FFI: `details_save_with_repeat_is_one_undo`.
- [ ] **Step 2:** Run `cargo nextest run -p tally-viewmodel -p tally-ffi details` and expect FAIL.
- [ ] **Step 3:** Implement. Update every caller of `DetailsDraft::command` that `rg "\.command\(" crates/tally-ffi crates/tally-shell` finds.
- [ ] **Step 4:** Run the tests and expect PASS.
- [ ] **Step 5:** Commit `feat(details): repeat rule and preferred block in the draft`.

### Task 10: Swift: rows, Day items, Details fields

**Files:**
- Modify: `crates/tally-ffi/src/screens/list.rs`: `ListRow` gains `repeat_label: String`. `crates/tally-ffi/src/screens/day.rs`: its day item record gains `repeat_label`.
- Modify: `apps/macos/TallyUI/Sources/TallyUI/Screens/List/TaskRowCell.swift`: when `repeatLabel` is non-empty, draw Tabler `repeat` at 12 pt in the muted ink, followed by the label, on the second line after the block and project parts.
- Modify: the Day item views under `apps/macos/TallyUI/Sources/TallyUI/Screens/Day/` that draw `DayItemRow`: the same icon before the title.
- Modify: `apps/macos/TallyUI/Sources/TallyUI/Screens/Details/DetailsEditor.swift`, `DetailsControls.swift`, `DetailsBackend.swift`, `MockDetailsBackend.swift`, `DetailsKeyMonitor.swift`:
  - a **Repeat** text field after Deadline, with the preview line under it, red when `ok == false`;
  - a **Block** picker that is visible only when Repeat parses, filterable with ↑/↓/↵ like the Project picker, with **No block** first;
  - the Tab cycle becomes Title, Notes, Due, Deadline, Repeat.
- Modify: the gallery fixtures (`ListGallery.swift`, `DetailsGallery.swift`) so TallyGallery shows a repeating row and the Details modal with Repeat set.
- Test: `apps/macos/TallyUI/Tests/TallyUITests/`: add `DetailsRepeatFieldTests.swift` (the Tab order includes Repeat, an invalid preview shows the error tone, the Block picker is hidden until Repeat parses) and extend `ListScreenModelTests` with the repeat label passing through.

- [ ] **Step 1:** Write the failing Swift tests above.
- [ ] **Step 2:** Run `scripts/build-ffi.sh && swift test --package-path apps/macos/TallyUI` and expect FAIL.
- [ ] **Step 3:** Implement the FFI fields and the Swift views.
- [ ] **Step 4:** Run `./scripts/check.sh` and expect `==> check passed`. The contrast and type-scale tests must still pass.
- [ ] **Step 5:** Commit `feat(macos): repeat icon, Details Repeat and Block fields`.

### Task 11: MCP

**Files:**
- Modify: `crates/tally-mcp/src/writes.rs`:
  - `create_task` accepts optional `repeat` (string) and `repeat_block` (`{start: "HH:MM", kind}`). It dispatches `Capture` and then `SetRecurrence` as one `dispatch_group`.
  - `update_task` accepts `repeat` (string or `null`) and `repeat_block`, using the same ordering rule as Details (Task 9).
  - `complete_task` and `drop_task` return `{"id", "next_id", "next_due_on"}` when the result is `Change::Recurred`.
  - Parsing failures return `ToolError("repeat: not a repeat rule")`.
- Modify: `crates/tally-mcp/src/tools.rs`: `task_summary` and `task_full` gain `"recurrence": { "rule": canonical, "label": English label, "anchor", "series_id", "block": {start, kind} | null } | null`. Add `repeat` and `repeat_block` to the input schemas for `create_task` and `update_task` (~1556).
- Test: in-crate tests next to the existing write tests.

- [ ] **Step 1: Failing tests:**
  - `create_task_with_repeat_sets_rule`.
  - `update_task_null_repeat_and_due_clears_both`.
  - `complete_task_returns_next_id`.
  - `get_task_includes_recurrence`.
  - `tools_list_schemas_include_repeat` (extend `protocol.rs:245`).
- [ ] **Step 2:** Run `cargo nextest run -p tally-mcp` and expect FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `cargo nextest run -p tally-mcp` and expect PASS.
- [ ] **Step 5:** Commit `feat(mcp): repeat on create/update, next id on complete`.

### Task 12: Documentation and release gate

**Files:**
- Modify: `README.md`:
  - remove the non-goal line `Recurring tasks, automatic re-creation, or a recurrence rule.`;
  - add `### Recurring tasks` under *Using Tally*, describing the rule shapes, late completion, upcoming copies in `⇧⌘S`, the preferred block, and undo;
  - add `*every …` to the capture token table, and Repeat and Block to the Details field table;
  - document `repeat`, `repeat_block` and `next_id` in the MCP section;
  - in *Upgrading older vaults*, record that schema 8 adds the recurrence columns, and fix the stale schema numbers, including the MCP troubleshooting rows (~607–608) that say 5.
- Modify: `docs/release-notes.md`: add an entry.

- [ ] **Step 1:** Make the edits.
- [ ] **Step 2:** Run `./scripts/check.sh` and expect `==> check passed`.
- [ ] **Step 3:** Commit `docs: recurring tasks`.

### Task 13: End-to-end integration tests

**Files:**
- Test: `crates/tally-shell/src/shell/tests.rs` (or a sibling `recurring_tests.rs` registered the same way), driving `Shell` with the existing fixed-clock and vault test helpers.
- Test: `crates/tally-store/tests/encrypted_store.rs`.
- Test: `crates/tally-mcp/src/protocol.rs` tests, plus an `insta` JSON snapshot of `get_task` for a recurring task (redact ids and timestamps the way existing mcp snapshots do).

**Interfaces:**
- Consumes everything from Tasks 1–11. Adds no production code. If a scenario fails, the fix goes in the owning module with a unit test that pins it, and the report names the bug.

- [ ] **Step 1: Write the scenarios:**
  - shell `recurring_chore_full_loop`:
    1. Capture `Water the plants *every 3 days ~today`, accept it in triage, and set the preferred block to 15:00 Admin through the Details save path.
    2. Complete it. The list notice contains `next on`, and the next copy is absent from the Today/All rows but present when Show Snoozed is on.
    3. Advance the clock to the copy's due date and run the date-change tick. The copy is visible on Today and planned in the 15:00 block.
    4. Undo the completion from step 2 (a fresh scenario at that point). There's no stray copy, and redo restores it.
  - shell `overdue_copy_is_offered_today_once`: an overdue copy with a preferred block. Startup plans it. Unplan it, relaunch the same day, and it stays unplanned.
  - store `schema_seven_vault_upgrades_to_eight_and_keeps_tasks`: build a real encrypted v7 vault file (use the migration helpers to stop at 7), reopen it with the current binary, and check that every task survives, the new columns are `NULL`, and a recurring task written afterwards round-trips through close and reopen.
  - mcp `json_rpc_create_complete_get_recurring_task`: over the JSON-RPC protocol entry point, `create_task {text, repeat}` → `complete_task` returns `next_id` → `get_task next_id` matches the snapshot.
- [ ] **Step 2:** Run `cargo nextest run --workspace` and expect PASS. If anything fails, fix it in the owning module with a pinning unit test, then rerun.
- [ ] **Step 3:** Commit `test: recurring tasks end to end`.

### Task 14: Mutation testing

**Files:**
- Create: `.cargo/mutants.toml`, only if exclusions are needed. Each exclusion must carry a comment saying why the mutant is equivalent.
- Modify: test modules where surviving mutants show missing assertions.
- Create: `docs/superpowers/plans/2026-12-08-recurring-tasks-mutants.md`, the results record.

**Method:**
- **Existing behaviour baseline.** In a temporary `git worktree` of `main` (remove it afterwards), run `cargo mutants --no-shuffle -j 4` restricted with `--file` and `--re` to the pre-existing functions this branch changed. Name them with `git diff main...HEAD --stat` plus the hunks: at least `Task::complete`, `Task::drop_task`, `Controller::{dispatch_inner, set_due_on, edit_task, capture, materialise_template_with, planning_candidates, rollover}`, `TaskIndex::{query, unscheduled_active, inbox_queue}`, `parse_capture_in`, `meta_line`, `TaskListRow::from_task`, `DetailsDraft::{command(s), is_unchanged}`, the mcp `apply_write`, `update_command` and `ListQuery::matches`. Record caught, missed and timeout counts per function.
- **Same functions on the branch.** Run the same command on this branch. The pass condition is that no mutant caught on `main` is missed on the branch. A newly missed mutant means the change weakened a pin on existing behaviour, so add or restore the test.
- **New code.** Run `cargo mutants --in-diff <(git diff main...HEAD)` across the workspace. The pass condition is zero missed mutants in new code. Each survivor is either killed by a new, meaningful assertion, or recorded in the results file as equivalent, with a one-line argument and an exclusion in `.cargo/mutants.toml`. Timeouts get investigated the same way.
- Swift isn't covered by cargo-mutants. The Swift layer only draws, and its logic comes from Rust, which these runs cover.

- [ ] **Step 1:** Run the baseline on `main` and save the per-function table to the results file.
- [ ] **Step 2:** Run the same functions on the branch and compare. Fix any regression with a test, then rerun until there are none.
- [ ] **Step 3:** Run the in-diff pass. Kill or justify every survivor, then rerun until zero are missed.
- [ ] **Step 4:** Run `./scripts/check.sh` and expect `==> check passed`.
- [ ] **Step 5:** Commit `test: mutation testing for recurring tasks`, including the results file.


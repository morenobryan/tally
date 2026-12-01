# Tally v2c — Calendar, Focus, and Big Picture Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans. Steps use checkbox syntax.

**Goal:** Complete the day experience: a calendar week view, navigation to any date, a focus view for one project with its next priorities, and a big-picture view of every project and the week's load.

**Architecture:** `DayViewModel` becomes date-parametric; `CalendarViewModel`, `FocusViewModel`, and `OverviewViewModel` are pure view models over existing controller queries. GPUI adds three screens (`⌘3` calendar, `⌘4` focus, `⌘5` overview). No schema change, no new core domain concepts.

**Spec:** `docs/superpowers/specs/2026-11-25-tally-design.md` (calendar, focus/big picture).

## Global Constraints

- macOS only; lints at deny (no suppressions); 200 ms startup / 16 ms interactions.
- Week starts Monday; dates are local civil dates.
- No schema or migration changes; use existing blocks/proposals/queries.
- Rendering stays cache-first: build rows on refresh, never scan the controller per frame.
- Manual drag-to-move is out of scope; blocks are moved in the Day view or by re-flow. Document.

## Decisions

1. **Day is date-parametric.** `DayViewModel::date` can be any date; opening a date materialises its template once (empty-day rule) and proposals are computed for that date. Accepting a future plan is allowed; rollover/expiry still act on today only.
2. **Calendar is read-only.** A 7-day week grid with block spans and open-task counts; `h/l` or `←/→` change week, `j/k` select a day, `Enter` opens Day for that date, `t` jumps to today. No drag in v2c.
3. **Focus uses the current project filter.** If no project is selected, show a prompt to choose one. It shows the current/next block for that project today, the next three priorities from the proposal, and section grouping.
4. **Big picture is read-only:** every non-archived project with open/overdue/waiting counts, the WIP meter, and a week summary of committed vs flexible minutes.
5. **New keys:** `⌘3` calendar, `⌘4` focus, `⌘5` overview; `⌘1` list, `⌘2` day, `Tab` triage remain.

## Review Focus

- **Date correctness:** opening another date materialises only that date's template, never duplicating; accepting a future plan does not alter today's rollover or expiry.
- **Week boundaries:** Monday-first week, correct dates across month/year and DST, no off-by-one.
- **Focus accuracy:** priorities respect project filter, kind fit, and the current block; no tasks from other projects.
- **Counts:** overview numbers match the filtered lists (open/overdue/waiting) and the WIP meter.
- **Performance:** each screen builds data on refresh; no controller scans or task clones per frame.

---

### Task 1: Date-parametric Day and calendar model

**Files:** `crates/tally-app/src/{view_model.rs,app.rs}`; tests in `view_model.rs`.

**Interfaces:**
- `DayViewModel::open(date, &mut Controller<S>)` sets the date, materialises the template (journal-suppressed), and refreshes; `date` is public.
- `CalendarViewModel { week_start: LocalDate, days: Vec<CalendarDay> }`, `CalendarDay { date, block_count, open_count, is_today }`; `refresh(&Controller)`, `move_week(delta)`, `move_day(delta)`, `selected_date`.
- `AppMode::{List, Day, Calendar, Focus, Overview, Triage}` and `⌘3/⌘4/⌘5` bindings.
- Week helper `week_start(date) -> LocalDate` (Monday) and `week_days(start) -> [LocalDate; 7]` in core time, with tests across month/year/DST.

**Steps:** failing tests for Monday-first weeks and month/year boundaries; day open on another date materialises once and does not change today's blocks; calendar counts match; implement; commit.

---

### Task 2: Calendar screen

**Files:** `crates/tally-app/src/ui/calendar.rs`, `app.rs`, `task_list.rs`; tests in `view_model.rs`.

- Week grid: seven columns with date labels, today highlight, blocks as compact bars (start–end, kind color), open-task count.
- Keys: `h`/`l` or arrows change week; `j`/`k` select day; `Enter` opens Day at that date; `t` returns to today's week; `Esc` returns to List.
- Cache rows on refresh; render from the cached model only.
- Tests: week navigation across a year boundary, Enter opens the selected date, today jump.

---

### Task 3: Focus view

**Files:** `crates/tally-app/src/ui/focus.rs`, `view_model.rs`, `app.rs`.

- `FocusViewModel { project: Option<ProjectId>, current_block: Option<BlockRow>, next: Vec<ProposalItem>, sections: Vec<(SectionId, Vec<TaskId>)> }` built from `proposal(today)` filtered to the project and `tasks_in_block`.
- Screen: project name, current/next block window, next three priorities with explanations, section grouping of planned tasks, WIP meter.
- Keys: `p` opens the project picker; `Enter` opens Day at the current block; `Esc` returns to List. No project → prompt.
- Tests: filter isolation, three priorities with reasons, section grouping, no-project prompt.

---

### Task 4: Big-picture overview

**Files:** `crates/tally-app/src/ui/overview.rs`, `view_model.rs`, `app.rs`.

- `OverviewViewModel { rows: Vec<ProjectRow>, wip: (u32,u8), week: WeekSummary }` where `ProjectRow { project, open, overdue, waiting }`, `WeekSummary { committed_min, flexible_min, block_count }`.
- Screen: table of projects (archived hidden) sorted by name, WIP meter, week totals, and the count of unscheduled active tasks.
- Keys: `Enter` opens the project's Day view (or Focus); `Esc` returns to List.
- Tests: counts match controller queries; archived hidden; week totals equal the sum of blocks.

---

### Task 5: QA and docs

**Files:** `docs/qa/v2c-checklist.md`, `README.md`.

- README: new screens and keys, week-first Monday, read-only calendar (no drag), future-date planning, focus semantics.
- Checklist: week boundaries, other-date materialisation once, future plan acceptance, focus isolation, overview counts, performance sanity, and the v2b checks that still apply.
- Run `./scripts/check.sh`; commit.

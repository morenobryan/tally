# Recurring tasks — design

Date: 2026-12-08
Status: approved 2026-12-08 (UI mockups reviewed)

## Intent

Chores and upkeep that come back on a fixed rhythm ("every 3 days", "every
Monday and Thursday", "the 1st of every month") should reappear in Tally on
their own, on schedule, and — optionally — land in a chosen time block of the
day they fall on, so the day plan says both *what* and *when*.

Today this is an explicit non-goal (`README.md`, *Scope and release status*:
"Recurring tasks, automatic re-creation, or a recurrence rule"). This design
reverses that line.

Tally has one user, its developer. The product principles in `PRODUCT.md`
bind this work: finish over start, the keyboard is the interface, every change
is one undo, Rust core owns rules and strings, English and pt-BR.

## Decisions made with the user

- **A missed occurrence still matters.** It stays open and overdue, like any
  other overdue task, until it is completed or dropped.
- **Only one copy of a series is ever open.** Skipping a 3-day chore for a week
  leaves one overdue task, not three.
- **The schedule is anchored to the calendar, not to completion.** A chore due
  Monday on an every-3-days rule has its next copy due Thursday, whenever
  Monday's copy gets done.
- **A preferred block is named by its start time and kind** (e.g. "the 15:00
  Admin block"), because blocks are per-date rows with no identity across days.
- **Approach A** (below): the rule lives on the task; completing it creates the
  next copy.

## Goals

1. Put a recurrence rule on a task from capture, the Details modal, and MCP.
2. Completing or dropping a copy creates the next copy as part of the same
   command — one journal entry, one `⌘Z`.
3. A copy is out of sight until its due date, then shows on Today like any due
   task.
4. A copy with a preferred block is planned into the matching block on its due
   date when that block can take it.
5. Every finished copy remains a normal completed (or dropped) task, so the
   day report, completion history, and diagnostics keep working unchanged.

## Non-goals

- Several open copies of one series, or "catch-up" copies for missed dates.
- Recurrence anchored to completion ("3 days after I last did it"). Could be
  added later as a second anchor mode; the rule format should leave room.
- Rules beyond the three shapes below (no "last Friday of the month", no
  yearly, no RRULE import/export, no end date or occurrence count).
- A separate screen for managing series.
- Any notification. Tally still sends nothing outside itself.
- Recurring blocks beyond what day templates already do.

## Anti-goals (would make this a failure even if it works)

- Today filling up with chores that never close, or copies piling up.
- Completing a chore and getting an overdue copy back straight away.
- A recurring task that cannot be undone in one step, or whose undo leaves a
  stray copy behind.
- Chores sinking to the bottom of the planner because of a mechanism side
  effect (e.g. the elapsed-snooze penalty).

## Approaches considered

**A. Rule on the task; completion creates the next copy. — chosen.**
New nullable fields on the task; complete/drop write the finished copy and
create the next one in the same command. History stays made of ordinary
completed tasks. Cost: each copy has its own id, so anything that follows
"this chore" over time uses a series id.

**B. Separate series entity that generates tasks** (like day templates
generate blocks). One clear home for the rule and room for a management
screen, but a second thing to create, edit and undo, and the chore is edited
in two places. Rejected as more surface for one user's chores.

**C. One task that never closes; completing moves its date.** Least code, but
breaks what "complete" means for completion history, the day report, WIP and
MCP `complete_task`. Rejected.

## Behaviour

### Rule shapes

| Shape | Examples (capture / Details text) | Grid |
| --- | --- | --- |
| Every N days | `every day`, `every 3 days` | anchor + k·N days |
| Every N weeks on weekdays | `every mon`, `every mon thu`, `every 2 weeks on fri` | listed weekdays, in weeks k·N from the anchor's Monday-starting week |
| Monthly on a day | `monthly on the 1st`, `every month on 15` | that day of each month; a day past the month's end clamps to its last day (31 → 30 Apr, 28/29 Feb) |

N is 1–365 for days, 1–52 for weeks. The **anchor** is a date stored with the
rule; the grid is computed from it and never drifts. pt-BR equivalents
(`a cada 3 dias`, `toda seg qui`, `todo mês no dia 1`, …) parse in the same
way, following how the quick-date parser already handles pt-BR (builder: match
its approach).

### Setting a rule

- On a task with a due date, the due date becomes the anchor. If the due date
  is not on the grid (e.g. `every mon` on a task due Wednesday), the due date
  moves to the first grid date on or after it.
- On an undated task, the due date is set to the first grid date on or after
  today, and that becomes the anchor.
- Editing the rule on the open copy replaces the rule for that copy and all
  later ones; the anchor resets as above using the copy's current due date.
- Clearing the rule stops the series. The open copy stays as an ordinary task.
- Changing the due date of a recurring copy moves that copy only; the anchor
  (and so the grid for later copies) is unchanged. *(Call:)* the anchor resets
  only when the **parsed rule** differs from the stored one. A Details save or
  MCP `update_task` that resends the same rule text with a new due date is a
  due-date change, not a rule edit, and never snaps the date back to the grid.
- *(Call:)* **A recurring copy must keep a due date.** Clearing the due date
  (Details empty Due, quick-date **No date**, `SetDueOn(None)`, MCP
  `update_task` `due: null`) while a rule is set is refused with a notice:
  "A repeating task needs a due date. Clear Repeat first." (en + pt-BR). Clearing
  both in one Details save or one `update_task` call is allowed and stops the
  series.
- *(Call:)* **State of the first copy.** Setting a rule does not change the
  task's state. A task still in **Inbox** is never treated as upcoming: it shows
  in Inbox and Triage as usual until triaged, even when its due date is in the
  future. Only **active** copies are hidden as upcoming. Every copy created by
  completion is active.

### When a copy is completed or dropped

The next due date is **the first grid date strictly after
max(the copy's due date, today)**.

- Done on time or early → the next date on the grid after this copy.
- Done late → skip to the first grid date after today; you never get an
  overdue copy back right after finishing one.

The next copy is created in the same command and the same journal entry. It
copies: title, notes, priority, kind, project, section, estimate, recurrence
rule and anchor, series id, preferred block. If the finished copy had a
deadline, the next copy keeps the same day offset from its due date.
It does **not** copy: state (the copy is **active**, not inbox — it was
triaged once), started, delegation, snooze, block assignment, held status.

`x` (drop) behaves the same way: it drops this copy and creates the next.
Stopping the series is "clear the rule", in Details or via MCP.

Undo of the complete/drop removes the next copy and restores the finished one
exactly (state, timestamps, block, order). Redo re-applies both. The next copy
keeps the same id across undo/redo so MCP callers and selection stay stable
(builder: follow how undo already restores created rows within a command).

### Being out of sight until due

A copy whose due date is after today is **upcoming**: hidden from Inbox, Today,
All, project lists, Focus, Triage, and planner candidates — the same places a
future snooze is hidden. It must not use `snooze_until`: an elapsed snooze is
penalised by the planner (`planner.rs`, `snooze_recent` −80 for 24 h), which
would push every chore down on the day it falls due. Upcoming is derived from
`recurrence present && due_on > today`, not stored.

*(Call:)* upcoming applies only to tasks in the **active** state (see *State of
the first copy*); waiting copies are not hidden.

Upcoming copies are listed alongside future snoozes: the header's "· N
snoozed" count and the `⇧⌘S` list include them, each labelled with its date
(e.g. "Repeats · next Thu 10 Dec"). The open list already refreshes at local
midnight, which is when an upcoming copy becomes due.

### Preferred block

Stored as a start minute plus a block kind. Optional.

A copy is planned into its preferred block when:

1. **The copy's due date's blocks are created** (template materialisation for
   that date, including the midnight and launch paths), or
2. **The copy is created and its due date already has blocks**, or
3. **Today's blocks exist and an overdue copy is unplanned** — on startup and
   on the local-date change, after the existing rollover unplans yesterday's
   plan. A missed chore is offered today's preferred block again.

*(Call:)* **Each copy is auto-planned at most once per date.** A nullable
`pref_block_offered_on` (local date) on the task records the last date an
automatic plan was attempted, whether or not it fitted. Cases 1–3 skip a copy
whose marker equals the target date, so unplanning a chore by hand (`u`, a drag)
and relaunching the same day does not plan it back. Automatic planning is not
journaled; an undo that restores an earlier row may remove an automatic plan,
and that is accepted. Automatic planning does not run again after undo or redo.

Matching: a block on that date with the same kind and the same start minute.
Because Flexible blocks can be re-flowed, case 2 and 3 may find the block moved;
then no block matches. Planning goes through the same fit checks as `b`
(minutes, Committed kind); if the block is missing or cannot take the task, the
copy stays unplanned and appears in **Not planned**, where the planner can
still propose it. No notice is shown for a missed preferred block.

Auto-planning a copy is part of the command that triggered it (materialise,
complete, rollover) and adds no extra undo step of its own. Past dates are
never planned.

### Where it shows

- **List, Day, Focus, Waiting rows:** a repeat icon (tabler `repeat`) on the
  second line followed by the rule's short label (`every 3 days`). Icon plus
  text, never colour alone.
- **Details modal:** a **Repeat** field after Deadline, typed like a date:
  the line under it shows what it understood and the next date ("Every 3 days ·
  next Thu 10 Dec"). Empty clears the rule. Invalid text is refused inline like
  a bad date. A **Block** field next to it: a picker of the distinct
  start-time + kind pairs in the saved weekday templates (e.g. "09:00 Deep",
  "15:00 Admin"), plus **No block**. *(Call:)* the picker lists only pairs the task's current
kind can use: every Flexible pair, plus Committed pairs of the task's own kind.
MCP `repeat_block` refuses a Committed pair of another kind with the same
message the `b` picker uses. If the task's kind later changes so the stored pair
no longer fits, the preference is kept and simply does not match (same as a
missing block). Tab order: Title, Notes, Due, Deadline,
  Repeat.
- **Completion notice:** completing or dropping a copy shows the usual notice
  with the next date appended: "Completed “Water the plants” · next on Sun 13
  Dec". When late completion skipped grid dates, it adds "(skipped dates
  already passed)". The notice is the existing undoable notice; `⌘Z` still
  applies.
- **Not planned reason:** on the Day screen, a recurring copy whose preferred
  block was missing or could not take it shows a reason line in **Not planned**
  ("its 15:00 Admin block is full today" / "… has no 15:00 Admin block
  today"), in the same style as the planner's existing reasons.
- **Snoozed list (`⇧⌘S`):** upcoming copies show "next on <date>" and, when
  set, the preferred block ("· 15:00 Admin").
- **Block field visibility:** the Block field in Details appears only once
  Repeat is set.
- **Capture:** a `*` token, longest-run like `@project`: `*every 3 days`,
  `*every mon thu`, `*monthly on the 1st`. Unparseable text stays in the title
  word for word, as other tokens do. Capture cannot set a preferred block.
- **Quick-date picker / triage:** unchanged in this version.

### MCP

- `create_task` and `update_task` accept `repeat` (rule text, or `null` to
  clear) and `repeat_block` (`{ "start": "15:00", "kind": "admin" }` or
  `null`). Parsing and refusal match Details.
- `get_task` and `list_tasks` return `recurrence` (`{ rule, label, anchor,
  series_id, block }`, or absent).
- `complete_task` and `drop_task` return the next copy's id when one was
  created.
- `list_tasks` hides upcoming copies unless `include_snoozed: true`, matching
  snoozes.
- Report tools are unchanged; a new copy counts as one `created` in
  `completion_history` (it is a real task created that day).

### Storage

Schema 7 → 8 (the vault is at 7: 6 added folders, 7 project order). Nullable
columns on `tasks`, no table rewrite: `recur_rule` (text, the canonical
serialized rule), `recur_anchor` (local date), `series_id` (ULID),
`pref_block_start_min` (integer), `pref_block_kind` (text),
`pref_block_offered_on` (local date). The canonical rule format is the builder's call, but it must
round-trip exactly and leave room for a later completion-anchored mode.
Creating the next copy writes the usual task-created event plus the finished
copy's completed/dropped event. Follow the existing migration pattern
(transaction, version recorded after success, older binaries refuse). Update
the *Upgrading older vaults* section of the README.

### README and docs

- Remove the non-goal line; add a *Recurring tasks* section under *Using
  Tally* describing the above.
- Fix the stale schema numbers in the README (the version history and the MCP
  troubleshooting rows that still say 5).
- Update the capture token table, Details field table, MCP tools section, and
  the schema-version history.

## Constraints

- Rules, date math, labels and every string live in Rust (`tally-core` /
  `tally-viewmodel`), crossing UniFFI; Swift only draws.
- Every new string in English and pt-BR.
- 16 ms interaction budget: upcoming/hidden is computed from fields already in
  the in-memory index, not per-frame queries.
- One journal entry per user command, including the hidden second write.
- Accessibility rules (contrast, 11 pt floor, no colour-only meaning) and their
  tests keep passing.
- `./scripts/check.sh` stays green.

## Left to the builder

- Canonical rule serialization and the parser's exact grammar beyond the
  examples above (accept at least those).
- Where in the controller the next-copy creation and auto-plan hooks live.
- How redo reuses the next copy's id.
- Test layout; expect unit tests for grid math (month clamping, week
  intervals, late completion skip), controller tests for complete/drop/undo/
  redo, auto-plan at materialisation and rollover, and the migration.

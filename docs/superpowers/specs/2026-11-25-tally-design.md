# Tally — Design

Date: 2026-11-25
Status: Draft for approval

## Intent

Tally is a personal to-do application for one person: an engineering manager who
starts every morning with thirty things on the list. It replaces Todoist (global
capture, priorities, sections, calendar) and Linear (fast keyboard triage) with
one local, encrypted desktop app that answers a single question at any moment:
*what should I do next, and what am I dropping to do it?*

The app is general-purpose underneath — tasks, projects, sections, dates — but is
shaped by how a manager works: delegating to people who never sign up, chasing
follow-ups, protecting deep work from reactive noise, and refusing to let the
list grow past what can actually be done.

## Why now

The current split is the problem. Todoist holds the list; Linear holds the triage
flow; Slack holds the promises other people made. Nothing knows that holding a
deep-work block on Project A costs a reply to a director, and nothing stops the
manager from accepting a ninth concurrent task. Tally is the single source of
truth because it is the only place the day is planned, the only place work is
delegated, and the only place the cost of an interruption is visible.

## Goals

- Capture a task from anywhere in under a second, without leaving the current app.
- Triage fast, one item at a time, keyboard only, in the Linear style.
- Propose a day that respects priority, deadlines, project focus, work type, and a
  hard WIP cap — and explain every suggestion.
- Keep committed deep work stable. Let flexible blocks re-flow.
- Show the cost of accepting an interruption before the plan changes.
- Track delegated work and remind *the manager* to chase it.
- Recurring work — 1:1s, standups, weekly reviews — without hand-recreating tasks.
- Answer diagnostic questions about the week: where the time went, what got
  dropped, what is aging, how often reactive work displaced deep work.
- Local only. Encrypted at rest. No accounts, no sync, no network.
- Nothing above 200 ms: cold start to interactive, and every interaction.

## Non-goals

- Teams, shared projects, org charts, comments, activity feeds.
- Cloud sync, mobile, web, and network I/O at runtime. The MCP server speaks
  stdio to a local client; it never opens an outbound connection.
- Email/Slack integration. People are records, not integrations.
- Natural-language AI parsing of captures. A small, testable token grammar only.
- Notifications to delegates. All reminders fire on the manager's machine.
- Time tracking, invoicing, habit streaks, gamification.

## Anti-goals

- Becoming a second inbox: the held lane must not accumulate indefinitely.
- A plan that silently changes. If a committed block moves, the manager moved it.
- Tag soup. Labels and contexts are deliberately absent in v1.
- Hidden scoring. A suggestion the manager cannot argue with is a suggestion they
  will learn to ignore.
- An AI with the keys. The MCP surface is read-only in v1, never writes, and
  withholds free-text notes unless a query explicitly asks for them.
- Feature parity with Todoist. We are keeping four things from it, not all of it.

## Constraints

- Rust, GPUI, macOS only for v1. Linux is a later port, if ever.
- Local single-user SQLite via SQLCipher. Key in the macOS keychain.
- 200 ms ceiling for cold start and for any command's visible effect. (Revised
  from 100 ms on 2026-11-30: measurement showed GPUI 0.2.2 spends ~55 ms in
  framework initialization before Tally's code runs and ~134 ms to first render
  on the target Mac, so 100 ms is not reachable without forking the UI framework.
  The 200 ms target keeps the requirement meaningful and measurable. See the v0
  QA record and ledger for the measurements.)
- Strict lints, heavy tests, property-based tests. See Quality Bar.
- No async runtime. Threads and channels.
- A local MCP server (stdio) that lets an AI client read tasks and diagnostics.
- Personal data volume: assume ≤ 50k tasks, ≤ 500 projects, years of history.

## Approaches considered

**UI framework.** GPUI (chosen by the user) over Tauri/web or egui. GPUI gives
native-speed rendering and Zed-grade text performance; the cost is a pre-1.0,
fast-churning API and weak test/accessibility tooling. Mitigation: pin a
revision, keep the shell thin, isolate all GPUI types in one crate.

**Architecture.** Chosen: headless domain core + store + thin GPUI shell, rather
than one crate. This is the only way to get the requested test depth, since GPUI
has no usable UI test harness.

**Encryption.** Chosen: at-rest only, SQLCipher with the key in the keychain,
plaintext in memory. Rejected: application-level field encryption (defeats search
and the planner for no real gain on a single-user machine) and no encryption at
all (the user asked for it, and it is cheap).

**Interruption handling.** Considered (A) freeze the plan, (B) auto re-flow,
(C) held lane with cost preview. Chosen: **C**, with flexible blocks borrowing
B's automation. Committed blocks never move without the manager; flexible blocks
may be rearranged freely.

**Planner.** Chosen: deterministic, explainable scoring rules. Rejected: learned
ranking (untestable, unexplainable, needs data we do not have) and manual-only
planning (that is what Todoist already is).

**Priority model.** Chosen: Todoist's P1–P4 doubles as the urgent/important
quadrant. P1 = urgent + important, P2 = important, P3 = urgent (usual delegate
candidate), P4 = neither. One field, two meanings, no extra taxonomy.

## Domain model

All timestamps UTC. All dates are local calendar dates in the machine's current
timezone, resolved at the moment of use (never stored as a zone id): "today" is
recomputed at local midnight, after sleep/wake, and on timezone change, which
means a traveller's day boundaries follow their laptop. DST is handled as civil
dates via the `time` crate, so 23- and 25-hour days are ordinary dates with one
unusual length. Working days are Monday–Friday; no holiday calendar in v1.

All IDs are ULIDs, monotonic within a session.

### Task

| field | notes |
|---|---|
| id | ULID, monotonic within a session |
| title | required, trimmed, ≤ 500 chars |
| notes | plain text, optional |
| state | `inbox`, `active`, `waiting`, `done`, `dropped` |
| priority | P1–P4 (quadrant, see above); P4 is the default |
| kind | `deep`, `reactive`, `admin`; default `admin` |
| project_id | optional (inbox tasks have none) |
| section_id | optional; must belong to the same project |
| due_on | soft intention date, optional |
| deadline_on | hard date, optional; drives urgency scoring |
| estimate_min | optional; planner default by kind (deep 90, reactive 15, admin 30) |
| snooze_until | instant; hidden from active views until then, then reappears |
| assignee_id | optional person; only valid in `waiting` |
| delegated_at | set when entering `waiting` |
| chase_on | date the manager wants a reminder to follow up |
| started_at | set on first explicit start; marks WIP |
| block_id | optional; the day block this task is planned into |
| planned_order | position within `block_id`; null when unplanned |
| completed_at / dropped_at | terminal timestamps |
| created_at / updated_at | audit |

**State machine.**

- `inbox → active` (triage, start), `inbox → waiting` (delegate), `inbox → dropped`
- `active → waiting` (delegate mid-flight), `active → done`, `active → dropped`
- `waiting → active` (chase resolved, work resumes), `waiting → done`, `waiting → dropped`
- `done` is terminal; reopening creates a new `active` state on the same task and
  records a `reopened` event (allowed, but logged).

**What the states mean.** `inbox` is *unprocessed*, not backlog: a task in the
inbox has not been given a priority, project, or date by the manager. Triage moves
it to `active`, which means "committed to doing, possibly not started" — the
backlog and the in-progress list share a state, and `started_at` separates them.
Only a task that has been started counts against the WIP cap. Accepting a plan
slot does *not* start a task; starting is a separate, explicit action, so the WIP
meter measures real concurrent work rather than good intentions.

**Midnight.** Blocks and held items are date-scoped and do not carry over. Tasks
do: unfinished `active` tasks remain active and appear in the next day's plan as
carryover, with the days-in-backlog term in the planner rising accordingly.
`block_id` is cleared on rollover, and any `waiting` task keeps its `chase_on`.

**Invariants.**

1. `state == waiting` ⇔ `assignee_id.is_some()`.
2. `section.project_id == task.project_id` when both are set.
3. `deadline_on >= due_on` when both are set, or the deadline wins and the due
   date is cleared (no silent contradictions).
4. `block_id` is null whenever state is `done` or `dropped`; completing or
   dropping a task frees its planned slot.
5. Snooze never changes state; it only affects visibility.
6. A task is planned into at most one block per day, and that block's date equals
   the planner's current local date.

### Person

`id`, `name` (required, unique case-insensitively using Unicode
`to_lowercase`, not full case folding), optional `handle` (free text —
`@priya` in Slack, an email, anything), `notes`. Person names may contain
spaces. No account, no invitation, no notification. A person exists so tasks
can say who owes what.

### Project and Section

Project: `id`, `name`, `color`, `archived_at`. Section: `id`, `project_id`,
`name`, `position`. Sections are ordering buckets inside a project (Todoist
semantics), not a second level of projects. Project and section names are
capture tokens, so they may not contain internal whitespace and are compared
using Unicode `to_lowercase` (not full case folding).

### Day plan

A `DayPlan` exists per local date once the manager plans it.

- `Block`: `id`, `date`, `start_min`, `end_min` (minutes from local midnight),
  `kind` (`deep` | `reactive` | `admin`), optional `project_id`/`section_id`
  (focus target), `flexibility` (`committed` | `flexible`), `note`.
- Blocks may overlap in the data model only transiently; the editor prevents
  overlap. A deep block with a project shows that project's next priorities.
- **Capacity.** A block's capacity is `end_min - start_min`. The planner fills it
  greedily in score order with tasks whose `estimate_min` fits the remaining
  minutes, and stops when nothing fits. A partially filled block is normal; an
  oversize task is never split, and is flagged "needs 90 min, block has 45" so it
  can be given its own block. Kind compatibility is `deep → deep`,
  `reactive → reactive`, `admin → admin`; a block marked `flexible` accepts any
  kind, since flexibility is a scheduling property, not a work type.
- **Re-flow.** A `flexible` block may be moved to a different open slot in the
  same day and refilled with a fresh proposal, automatically, at three moments:
  a held item is resolved as `defer`, a task in it is completed, or the manager
  explicitly re-flows it. `committed` blocks never move on their own; only an
  explicit swap changes them. Every automatic re-flow appends a `PlanEvent` with
  the before and after, and is undoable.
- `HeldItem`: `id`, `task_id`, `arrived_at`, `expires_at`, `proposed_action`
  (`swap` | `defer` | `delegate`), `displaced` (computed preview: block id and
  minutes that would move). Max 5 held items; the oldest must be resolved or
  auto-expire to `defer` at `expires_at` (end of the current block).
  - **Swap** removes the lowest-scoring tasks in the target block, cheapest
    first, until enough minutes are free; the manager confirms the set before it
    applies. Displaced tasks return to `active` with no block, and the preview
    names the next block where each would fit.
  - **Defer** moves the arriving task to the first compatible free slot, today or
    tomorrow morning. If no `DayPlan` exists for today, held items sit in a
    "now" list that expires at end of day and auto-defers to tomorrow's first
    block of a compatible kind. Between blocks or after hours, the target is the
    next day's first compatible block, not a block that has already passed.
- `PlanEvent`: append-only log of changes (block moved, task swapped, plan
  accepted, held item resolved, task created/completed/dropped/snoozed/delegated)
  with a timestamp, a reason string, and `before`/`after` snapshots as JSON. Kept
  for the life of the database — it is the diagnostic history; undo looks back at
  the most recent 50.

### Reminders

- **Chase reminders are derived, not stored tasks.** A waiting task with
  `chase_on <= today` *is* a chase entry; there is no separate task and no
  task-to-task link. The chase lane is a query, which keeps the schema small and
  makes deduplication automatic. Resolving a chase entry means either "still
  waiting" (set `chase_on = today + 2 working days`, log an event) or "resolved"
  (move the task to `active` to resume it, or to `done` if the delegate finished
  it).
- Snooze wake-ups: task reappears at `snooze_until`.
- Reminders are in-app only (badge + a Today entry). OS notifications are a
  later optional layer; no network, no background daemon.

### Recurrence

Recurrence is a template, not a state. A task may carry a `recurrence` rule and a
`series_id`; completing an instance creates the *next* instance as a new task
with the same `series_id`, copying title, notes, project, section, priority, kind,
estimate, and recurrence rule. `done` stays terminal, history stays accurate, and
the planner only ever sees real tasks.

Rule shape (stored as JSON, validated on write):

- `daily { every }`
- `weekly { every, weekdays }` — weekdays is a 7-bit set, so "every other Tuesday
  and Thursday" is one rule.
- `monthly { every, day }` — day clamps to month length (31 → 30/28).
- `working_days { every }` — for standups; Monday–Friday only.

The next occurrence is computed from the completed instance's `due_on` (or the
completion date when none is set), advanced to the first date strictly after it
that matches the rule, in the machine's local calendar. **Catch-up:** if Tally was
closed across occurrences, exactly one instance is generated — the next upcoming
one — and the skipped count is recorded on it and surfaced in the UI ("3
occurrences skipped"). Nobody needs twenty backlogged standups. Editing a rule
applies to future instances only.

Invariant: a series has at most one non-terminal instance at a time.

## Core experiences

### 1. Capture anywhere

Global hotkey (default `⌥Space`) opens a borderless capture overlay over the
current app. One text field. `Enter` files it to the inbox as P4/admin. Inline
tokens, parsed by a small deterministic grammar: `!p1`–`!p4`, `@project`,
`#section`, `~today|tomorrow|fri|2026-12-01`, `^deadline`, `/deep`, `/reactive`,
`/admin`, `/to:priya`. Unrecognized text stays in the title. `Esc` cancels.
Target: overlay visible and focused in < 50 ms; capture commit < 10 ms.

### 2. Triage (Linear style)

One item at a time, keyboard only: `1`–`4` set priority, `p` project picker,
`s` section, `d` delegate (person picker), `t` today, `n` snooze menu, `x` drop,
`Enter` accept and advance. Every keystroke is instant; the queue is local.
This is the main path from "thirty things" to "a plan".

### 3. Plan the day

Opening Today shows: the day's blocks on a timeline, a proposed list of tasks per
block ranked by the planner, and a WIP meter (`active` count vs. cap). Nothing is
committed until the manager accepts. Accept all, accept one, or drag to edit.
Blocks default from a per-weekday template (e.g. 09:00–11:00 deep, 11:00–12:00
reactive, 13:00–15:00 deep, 15:00–17:00 admin), editable.

### 4. Held lane

When a task arrives that the planner considers urgent — captured with a deadline
inside 24h, marked P1, or explicitly pushed into "now" — it enters the held lane
instead of touching the plan. The badge shows the count. Each item offers swap
(with the displaced minutes previewed), defer (to the next block gap or a chosen
time), or delegate. Resolving writes a `PlanEvent`. Flexible blocks may re-flow
automatically; committed blocks only on explicit swap.

### 5. Focus and big picture

Focus: one project (or section), next priorities at a glance, the block you are
currently in highlighted, a filter for kind. Big picture: all projects with
counts (overdue, due today, waiting), the WIP meter, and the week's blocks.
`⌘1`–`⌘5` switch views; `⌘K` opens the command palette.

### 6. Delegation and follow-up

Delegating moves a task to `waiting`, attaches a person, and asks for a chase date
(default: +2 working days). Waiting tasks appear grouped by person, with days
waiting and chase-due state. Chasing is a derived lane, not a second task: an
entry appears when `chase_on` is due, and resolving it either pushes the chase
out two more working days ("still waiting") or brings the task back to `active`
to finish it yourself. Nothing is ever sent to the delegate.

### 7. Undo

`⌘Z` reverses the last mutation, multi-step, and `⇧⌘Z` redoes it. Undo covers
plan changes, task state, priority and date edits, delegation, and chase pushes —
everything that writes a `PlanEvent`, which is all of them. The last 50 events
survive a restart, so an accidental swap on Friday afternoon is still recoverable
on Monday. Destructive project and person deletions are not undoable; they get a
confirmation dialog instead. Undo is persisted before it returns, so undoing is
as durable as the edit it cancels.

## Planner

Deterministic, pure, clock-injected. Input: `active` tasks (the inbox is
unprocessed and is never proposed), the day's blocks, the WIP cap, the current
time. Output: for each block, a list that fits its capacity (greedy in score
order, see Capacity above), with a reason string per item; plus a global next-up
ranking for work with no block.

Score (weights live in one table, tested):

- Priority: P1 1000, P2 300, P3 150, P4 0.
- Deadline pressure: overdue +900, ≤24h +500, ≤72h +200, ≤7d +60.
- Due date: today +200, ≤2d +80, past +120.
- Project focus: +150 if the task's project matches the block's target.
- Project starvation: +40 per day a project has had no block, capped at +200.
- Task starvation: +5 per day in `active`, capped at +100.
- Snooze penalty: −80 if snoozed in the last 24h, −20 if ever.
- Kind fit: a task is only offered to a block whose kind matches (deep→deep,
  reactive→reactive, admin→admin); a `flexible` block accepts any kind. No
  cross-kind suggestions otherwise.
- Delegation: `waiting` tasks never appear as work; they appear in the chase
  lane when `chase_on <= today`.

Ordering is total and stable: `(score desc, due_on asc, created_at asc, id asc)`.
Explanations are composed from the contributions that fired (top three, in
weight order), e.g. "P1 · deadline in 6h · no block for Project A today".

WIP: `active` tasks with `started_at` set count against the cap (default 8,
per-day override). The planner will not propose starting a new task when the cap
is full; it offers swaps instead.

Property tests: idempotence for the same inputs and clock; determinism across
randomized insertion order; total order with no ties; no cross-kind suggestions;
block capacity never exceeded by a proposal; inbox tasks never proposed; overdue
tasks always appear in some proposal; waiting tasks never proposed as work;
explanations never empty; cap never exceeded by "accept all".

## Architecture

Workspace crates:

- `tally-core` — domain types, state machine, planner, capture grammar, date
  logic. No IO, no GPUI, no clock calls; `Clock` trait injected.
- `tally-store` — SQLCipher persistence, migrations, repositories, key handling
  interface, event log. Talks only in core types.
- `tally-platform` — keychain access, global hotkey registration, launch-at-login.
  macOS-specific code lives here behind traits.
- `tally-app` — GPUI views, view models, input handling, command palette. Thin:
  no business rules, no direct SQL.
- `tally-mcp` — the stdio MCP server. A shim: it speaks JSON-RPC on stdin/stdout
  and forwards read-only requests to the running app over a Unix socket. It holds
  no key and opens no database.

Data flow: UI sends `Command` to an app controller; controller applies it through
core, persists via a single store thread (write-behind with a short debounce),
and emits `Change` events back to the UI. Reads come from an in-memory index
built at startup and kept current by the same change stream. No `async`; a store
thread, a reminder timer thread, and channels.

**Durability.** Not every command gets the same promise. Capture, complete,
drop, delegate, and plan-accept are *durable before return*: the store thread
fsyncs that single write synchronously, which costs roughly 1–2 ms in WAL mode
and stays inside the 10 ms capture budget. Everything else — reordering, note
edits, block drags, re-flow — is debounced at 250 ms, so a crash can lose at
most the last quarter second of layout changes. Undo is likewise persisted
before it returns. The crash-simulation tests assert exactly these two classes,
not a blanket guarantee.

Startup budget (200 ms launch-to-interactive, revised from 100 ms on
2026-11-30): measured warm on the target Mac, framework initialization before
Tally's launch callback costs ~55 ms (37 ms keyboard-layout lookup, 18 ms
`NSApplication.sharedApplication`), list window setup ~70 ms, and Tally's own
store/index work ~1–10 ms. Precompiled shaders remove a one-time ~350–510 ms
first-launch shader-cache fill and are the release default. Remaining headroom is
mostly GPUI/AppKit; Tally keeps its own phases inside the budget and re-measures
rather than adding startup work.

Interaction budget: every command mutates in-memory state synchronously and
repaints within one frame (16 ms); persistence is asynchronous and never blocks
input. Search runs against the in-memory index; substring + token scoring, no FTS.

Encryption: 256-bit random key generated on first run, stored as a generic
password in the login keychain (service `dev.tally`, account `db-key`), applied
with `PRAGMA key` before any other statement; `PRAGMA cipher_version` is checked
at startup and a mismatch is a hard, actionable error. WAL mode on. No plaintext
journals, no temp files. Export writes plaintext only after an explicit
confirmation dialog. A documented recovery path: the key can be shown and
re-entered.

Dependencies: `gpui` (pinned revision), `rusqlite` with bundled SQLCipher,
`serde`/`serde_json` for the event log, `ulid`, `time` or `chrono`, `proptest` and
`insta` as dev-dependencies. Anything else needs a reason in the PR.

## MCP server and diagnostics

Tally exposes a read-only Model Context Protocol server so an AI client (Claude
Desktop, an editor, anything MCP-capable) can look at the week and tell the
manager what they cannot see from inside it.

**Transport and trust.** `tally-mcp` is a stdio JSON-RPC shim launched by the
client. It does not touch the database. It connects to the running app at
`~/Library/Application Support/Tally/tally.sock` (owner-only, `0600`), and the app
remains the sole holder of the key. If the app is not running, the shim asks
macOS to launch it and waits up to two seconds; failing that it returns an
actionable error rather than silently reading nothing. Rejected alternative: let
the MCP binary open the encrypted database with the keychain key — every rebuild
changes the binary's signature and re-prompts for keychain access, and it puts the
key in a second process for no benefit.

**Read-only, deliberately.** v1 has no write tools. An AI that can mark things
done is an AI that can quietly make the data lie. Write tools, if ever, come later
behind an explicit flag with a confirmation step.

**Tools** (all paginated, ≤ 500 rows, all require a date range where it makes
sense):

- `list_tasks { state?, project?, person?, kind?, priority?, from?, to?, limit?, offset? }`
- `get_task { id, include_notes? }` — notes are omitted unless explicitly asked.
- `search_tasks { query, limit? }`
- `day_report { from, to }` — planned vs. completed minutes by kind and project,
  held items accepted/deferred/delegated, tasks dropped and snoozed, WIP peak,
  carryover count.
- `waiting_report {}` — waiting-on aging by person, chase-due and overdue.
- `project_health {}` — overdue counts, days since a project had a block, stale
  active tasks.
- `completion_history { from, to }` — created, completed, dropped, reopened.
- `diagnostics { from, to }` — the aggregate an analysis actually needs: deep vs.
  reactive share, estimate vs. actual (started→completed), plan survival (blocks
  that survived vs. re-flowed), interruption rate, follow-up latency, and the
  projects that absorbed the most displacement.

Every response carries `generated_at` and the query's filters, so a report can be
reproduced. Each call appends a row to `mcp_queries` (timestamp, tool, filters,
row count) so the manager can audit what was read. Results are plain JSON with
stable field names; the shape is part of the contract and gets snapshot tests.

**Privacy, stated plainly.** "Local" now means local to this machine, and the MCP
client is a separate program that may forward what it reads to a model provider.
Tally cannot control that. So the default surface is metadata; free-text notes
require `include_notes: true`, and the first time a client connects, the app shows
what it is allowed to see. The event log plus the timestamps above are what make
honest diagnostics possible — which is why they are in v0 and v1, not bolted on
later.

## Quality bar

Lints (workspace level, deny):

- `unsafe_code = "forbid"`, `missing_debug_implementations`,
  `unreachable_pub`, `rust_2018_idioms`.
- clippy `all`, `pedantic`, `nursery` at deny; `unwrap_used`, `expect_used`,
  `indexing_slicing`, `panic`, `todo`, `unimplemented` denied outside tests
  (`#![cfg_attr(test, allow(...))]` at crate roots).
- `rustfmt.toml` strict, stable options only.
- `cargo-deny` (licenses, advisories, duplicates), `cargo-audit`, `cargo-machete`.
- CI-equivalent local task: fmt check, clippy `-D warnings`, nextest, deny.

Tests:

- Unit: domain transitions, date math, capture grammar, scoring contributions.
- Property (`proptest`): every invariant above; state-machine round trips; planner
  properties; capture grammar never loses non-token text; store round-trips are
  lossless; encrypted DB never contains a plaintext title (byte scan).
- Model-based: a reference in-memory implementation of the store contract compared
  against SQLCipher over random command sequences.
- Integration: temp database per test, migrations from empty and from each prior
  schema, crash-simulation by dropping the connection mid-write, and an assertion
  per command class that it is delivered at the durability level promised above.
- Snapshot (`insta`): serialized view models and planner explanations.
- Coverage: `llvm-cov`, with a soft gate of 90% line coverage on `tally-core` and
  `tally-store`. UI is excluded and tested manually against a checklist.
- No test reaches for the network, the real clock, or the real keychain.

## v5 backup decision (2026-12-01)

This supersedes the earlier encryption paragraph's statements that export writes
plaintext after a confirmation dialog and that the key can be shown and
re-entered.

v5 backups are atomic, encrypted byte copies of the SQLCipher vault. Tally
checkpoints the WAL, requires `PRAGMA integrity_check` to return `ok`, copies to
a private temp file, fsyncs, and renames into place under Application Support.
There is **no plaintext export**, no key display, and no in-app key re-entry.
The login Keychain item (`dev.tally` / `db-key`) is the only key; a backup
copied without that item is unrecoverable. Restore is manual: quit Tally and any
MCP client, confirm no `tally-mcp` process remains, remove `tally.db-wal` and
`tally.db-shm`, replace `tally.db` with the backup, and relaunch. See
[Backing up and restoring](../../../README.md#backing-up-and-restoring).

## Slices

- **v0 — Fast list.** Workspace, store + encryption + migrations, event log,
  capture overlay, task list, complete/snooze, search, tests. Useful on day one.
- **v1 — Triage.** Projects, sections, priorities as quadrants, Linear-style triage
  queue, WIP meter, person records, recurrence.
- **v2 — The day.** Blocks, templates, planner + explanations, held lane, calendar
  view, focus/big-picture views, undo.
- **v3 — Delegation.** Waiting-on, chase dates and the derived chase lane,
  reminders.
- **v4 — Diagnostics.** `tally-mcp`, the read-only tool surface, the diagnostic
  aggregates, and a reports view in the app that shows the same numbers.
- **v5 — Polish.** Command palette breadth, keybinding config, export/backup,
  launch at login, optional OS notifications.

Each slice ships usable and keeps the previous slices green. The design doc is the
contract; the plan (written next) sequences the work.

## Risks

- **GPUI churn.** Pre-1.0 API; pin a commit, budget upgrade time, keep GPUI types
  out of core. Text input, IME, and accessibility are the weak spots; a Chinese or
  Japanese input method would be the first thing to break.
- **Global hotkey permissions.** macOS requires Accessibility/Input Monitoring
  consent; first-run UX must explain the prompt and degrade gracefully.
- **SQLCipher build.** Bundled compilation is slow and adds binary size; amortized
  by caching the build.
- **Testing ceiling.** The UI cannot be covered the way core can. Accepted, and
  mitigated by keeping the shell thin; this is also why the crate split exists.
- **Recurrence interactions.** Series touch undo, catch-up, and the one-open-
  instance invariant. The property tests must own the series, not just the rule
  math.
- **MCP privacy.** The client can forward whatever it reads to a model provider.
  Defaults withhold notes, but this is a genuine widening of "local" and the
  first-connection dialog has to say so.
- **Two-process IPC.** Socket lifecycle, app-not-running, and shim/app version
  skew are all new failure modes; the shim must fail loudly, not silently.
- **Scope.** Tally is now six slices, not one. The slices exist to keep each step
  shippable; if time pressure appears, v4 and v5 can wait.

## Open questions

None blocking. Resolved in conversation: macOS only for v1; recurrence is in v1;
the MCP surface is read-only with notes withheld by default; day templates are
time-of-day only; dates follow the laptop's timezone; undo is in v2; the chase
lane is derived rather than stored as tasks.

# Tally release notes

Tally is a local, encrypted, keyboard-first to-do app for macOS. This document
describes the v5 release: one-action encrypted vault backups, restore
documentation, and the final release QA.

## Status

**v5 release candidate, now on SwiftUI.** Last recorded local run:
`./scripts/check.sh` on 2026-12-05, after the SwiftUI rewrite — exit 0;
**1,063 Rust tests passed (2 skipped) and 272 Swift tests passed (0 skipped)**,
with clippy and rustfmt clean. Not independently reproduced. The v5 manual checklist has not been run for this
build; it is the pending acceptance pass in
[`docs/qa/v5-checklist.md`](qa/v5-checklist.md). The external <200 ms
launch-to-interactive measurement also remains unrun (see
[Startup target](#startup-target)).

## Features by slice

- **SwiftUI rewrite (2026-12-04).** The interface is now a native SwiftUI app
  (`apps/macos/App` and `apps/macos/TallyUI`) over the same Rust core; the GPUI
  interface (`crates/tally-app`) is removed. App orchestration moved into
  `crates/tally-shell` and reaches Swift through a UniFFI bridge
  (`crates/tally-ffi`), so behaviour is still defined once, in Rust. Every
  screen was rebuilt against a parity checklist taken from the GPUI code
  (`docs/superpowers/parity/`). Text fields, menus, and the window are native
  controls; AppKit is used only for the large task list (`NSTableView`), the
  non-activating capture panel, the Carbon hotkey, and key monitoring around
  input methods. Vault, schema, Keychain item (`dev.tally` / `db-key`), and
  bundle ids (`dev.tally`, `dev.tally.dev`) are unchanged, so an existing vault
  opens as before. Requires macOS 14 or later. The cost is launch time: the
  SwiftUI spike measured about 370 ms to interactive against 134–136 ms to first
  render for GPUI (see [Startup target](#startup-target)). Development runs use
  a throwaway vault (`TALLY_DEV_VAULT_DIR`), and debug builds refuse to start
  without one. The startup phase line is now always written to stderr, and
  `scripts/package.sh` builds the SwiftUI bundle.
- **v0 — Fast list.** Global `⌥Space` capture, an encrypted local vault, a
  keyboard-driven task list, snooze, and search.
- **v1 — Triage and organisation.** Capture tokens, one-task-at-a-time triage,
  projects, sections, people, the WIP cap, archive instead of delete, and status
  badges.
- **v2a — Day plan.** Weekday block templates, deterministic proposals,
  accept-or-refuse planning, re-flow, and the urgent held lane.
- **v2b — Undo and day fixes.** Undo/redo over the command journal, per-task
  unplan, next-day defer, rollover, and the schema v3 → v4 migration.
- **v2c — Views.** Read-only week calendar, single-project Focus, and the
  all-projects Overview.
- **v3 — Delegation and chase.** Delegate from list, triage, or capture; a
  grouped Waiting screen; derived chase dates; resume/push; schema v5.
- **v4 — Diagnostics.** A local, read-only MCP server with eight tools, a
  metadata-only audit log, and a read-only vault open.
- **v6 — Folders, icons, and interface polish.** One optional grouping level
  above projects (Folder), a bundled Tabler icon set with a searchable picker,
  icons on folders/projects/sections, section headings in the project list, a
  real inline composer with caret, selection, and IME, hover/pressed states
  throughout, the wordmark beside the traffic lights, and a `?` keyboard sheet.
  Schema v6.
- **v7 — Task details.** Right-click a task and choose **Open details…** for a
  560 px modal that edits title, multiline notes, due date, deadline, project,
  section, priority, and (for inbox/active tasks) delegation. Save is one
  undoable `EditTask`; an unchanged save writes nothing; dates accept `today`,
  `tomorrow`, a weekday, or `YYYY-MM-DD`. Editing to P1 or a near deadline can
  enter the held lane. No schema change. See the
  [QA checklist](qa/v7-checklist.md).
- **v8 — Markdown titles and notes.** Task titles render inline markdown
  (bold, italic, strikethrough, inline code) on every screen: list, triage (which
  keeps its serif title), Day, Focus, Waiting, and the context menu. Links in
  titles show as plain labels. In the details modal, Title and Notes show
  rendered when unfocused and raw when focused (**Tab** or a click swaps them).
  Notes render headings, lists, task lists, quotes, code blocks, tables, and
  rules; very deep nesting (past about 30 levels) flattens. Only
  `http`, `https`, and `mailto` links in notes are clickable; clicking one opens
  the browser and leaves the modal rendered. Stored text is unchanged, and
  capture treats `~~` as strikethrough, not a due date. No schema change. See
  the [QA checklist](qa/v8-checklist.md).
- **v9 — Drag to file.** Drag a task row onto a sidebar project or **Inbox** to
  file it. Rows drag from the list, Day (planned, unplanned, held rows and held
  previews), Focus, and Waiting; only Project and Inbox rows accept a drop. A
  drop on Inbox removes the project but does not send the task back to triage.
  Changing the project clears the section, and one undo restores both. A
  refusal, such as an archived project, appears in the notice. No schema change.
  See the [QA checklist](qa/v9-checklist.md).
- **v10 — Brazilian Portuguese.** The interface, menus, notices, domain errors,
  and app-formatted dates follow the first preferred macOS language at launch:
  Portuguese selects pt-BR; other languages use English. Relaunch after changing
  languages. Capture syntax and date input words remain English; user data is
  unchanged. No schema change. The [QA checklist](qa/v10-checklist.md) is a
  pending manual pass.
- **v11 — Newsreader and Instrument Sans.** Titles and the wordmark use
  Newsreader; body text, labels, and controls use Instrument Sans. Both faces
  are bundled under the SIL Open Font License. The app icon follows macOS
  Light, Dark, Tinted, and Clear appearances on macOS 26 or later, with a
  static fallback on older systems. No schema change.
- **Recurring tasks.** A task can repeat every N days, every N weeks on chosen
  weekdays, or monthly on a day (clamped to short months). Set it with
  `*every …` in capture or Repeat in Details; completing or dropping creates the
  next copy in the same undo step, skipping dates already passed. Upcoming
  copies are hidden like snoozes and listed in `⇧⌘S`. An optional preferred
  block plans each copy automatically. MCP gains `repeat`, `repeat_block`,
  `recurrence`, and `next_id`. Schema v8 adds nullable recurrence columns on
  tasks.
- **v5.1 — Paper & Ink.** One visual system across every screen: warm paper,
  ink serif titles, hairline structure, and a single sage accent, with a
  separately designed dark scheme; a blended title bar where the traffic lights
  sit on the sidebar; a custom icon family with a distinct dev build; and
  `scripts/package.sh` for installing `Tally.app`. See
  [`docs/design/board.html`](design/board.html) and the
  [spec](superpowers/specs/2026-12-01-tally-visual-redesign.md).
- **v5 — Backups and polish.** **Tally → Back Up Vault** (**⇧⌘B**, Cmd+Shift+B)
  writes an atomic, encrypted, timestamped copy while the vault is open; restore
  and key-loss behavior are documented; a v5 QA checklist and these notes close
  the release. No schema change.

## Startup target

The release target is **<200 ms from external launch to a visible task list that
has visibly responded to input**, revised from 100 ms on 2026-11-30.

**Evidence status: not met, and not externally measured for this build.** The
SwiftUI spike measured launch-to-interactive at about 370 ms (p50) with 200 to
5,000 tasks and about 640 ms with 50,000 (Mac14,2), where a bare AppKit window
takes about 256 ms by the same method
([spike results](superpowers/handover/2026-12-04-swiftui-spike-results.md)).
The user chose native controls over that gap on 2026-12-04. The earlier GPUI
build reached its first task-list render at 134–136 ms (an in-process proxy);
the v0 checklist records an owner acceptance by direct observation on
2026-11-30 for that build. The filmed external protocol remains unrun.

## Known limitations

- **Markdown is display-only.** Task-list checkboxes in notes are read-only,
  code is not syntax-highlighted, and notes render only in the details modal.
- **Bare URLs in notes are not clickable.** Only `<https://…>` and
  `[text](url)` links are.
- **Backup is local and manual.** One timestamped file per action, no schedule,
  retention, rotation, or in-app restore; the backup never includes the
  Keychain key, and Tally has no key export. A concurrent reader or writer can
  make the truncating checkpoint busy, in which case Tally refuses the backup
  and you retry once it has finished.
- **The <200 ms launch target is not met by the SwiftUI app.** See
  [Startup target](#startup-target).
- **No skip.** Triage and day decisions are immediate and durable. Undo and redo
  exist, but the held lane is not an undo stack.
- **The calendar is read-only.** There is no drag-and-drop or week planner;
  blocks are changed in the Day view or by re-flow.
- **Past dates cannot be planned or edited.** They show only existing blocks.
- **Block editing is limited to kind, flexibility, and delete.** There is no
  start/end form, project/section assignment, note, or drag scheduling.
- **Held work is automatic.** Ordinary tasks enter the lane only through urgent
  capture, triage accept, or a priority change.
- **Focus has no per-kind filter**, and the management panel creates and
  archives but does not edit projects, sections, or people.
- **Chase uses the default +2 working days** in the UI, and `/to:` is a single
  token; multi-word person names must be delegated from triage.
- **Snooze has one target:** tomorrow at 09:00 local.
- **The MCP surface is read-only and metadata-first.** Notes require
  `include_notes: true`; ranges are capped at 366 dates and waiting/project
  collections at 500 rows.
- **Out of scope:** cloud sync, mobile/web clients, accounts/teams, any
  notification to a delegate, recurrence, and planner undo of entity creation
  or archive.

## How to run and test

Build the app bundle (the Rust bridge, then the Swift app), or run a
development build on a throwaway vault:

```sh
scripts/package.sh --dev                  # build/Tally Dev.app
scripts/build-ffi.sh
TALLY_DEV_VAULT_DIR=$(mktemp -d) TALLY_DEV_SEED=500 swift run --package-path apps/macos/App Tally
```

A release binary opens the real vault unless `TALLY_DEV_VAULT_DIR` is set; a
debug build refuses to start without it.

Build the separate read-only MCP binary:

```sh
cargo build --locked --release -p tally-mcp
./target/release/tally-mcp
```

Run the single verification gate before release:

```sh
./scripts/check.sh
```

It runs, in order, `cargo fmt --all --check`,
`cargo clippy --locked --workspace --all-targets -- -D warnings`,
`cargo nextest run --locked --workspace --no-tests=fail`,
`cargo deny --locked check`, `scripts/build-ffi.sh`, `swift build` and
`swift test` in `apps/macos/TallyUI`, and `swift build` in `apps/macos/App`.
The workspace includes `tally-mcp`; its transport, tool, report, audit, and
snapshot tests run in the same gate.

Useful focused commands:

```sh
cargo nextest run --locked --workspace
cargo nextest run --locked --workspace -E 'test(/backup|back_up|unresolvable_destination/)'
cargo bench -p tally-core index_build
TALLY_GALLERY=list swift run --package-path apps/macos/TallyUI TallyGallery
```

`index_build` is a measurement, not a correctness gate. Every launch prints one
startup-phase line (`tally: startup: vault … · view model …`) to stderr; it is
diagnostic, not launch acceptance. The gallery runs one screen on its mock
backend, without Rust. The full manual pass is
[`docs/qa/v5-checklist.md`](qa/v5-checklist.md), with the earlier checklists as
records.

## Keymap

`⌘1`–`⌘6` switch between the list, Day, Calendar, Focus, Overview, and Waiting
screens from anywhere in the app. `Esc` returns to the list unless a picker,
preview, or the held lane is open.

### Global, undo, and backup

| Action | Keys |
| --- | --- |
| Capture from any app | `⌥Space` |
| Capture from Tally | `⌘⇧N` |
| Show the task list | `⌘1` |
| Show the Day plan | `⌘2` |
| Show the week Calendar | `⌘3` |
| Show Focus | `⌘4` |
| Show the Overview | `⌘5` |
| Show the Waiting screen | `⌘6` |
| Undo | `⌘Z` |
| Redo | `⇧⌘Z` |
| Back up the vault | `⇧⌘B` (Cmd+Shift+B) |

### List

| Action | Keys |
| --- | --- |
| Move the selection | `j` / `↓`, `k` / `↑` |
| Complete the selected task | `Enter` |
| Start the selected task | `Space` |
| Snooze until tomorrow 09:00 | `s` |
| Drop the selected task | `x` |
| Delegate to a person | `d` |
| Open triage | `Tab` |
| Focus search | `⌘K` |
| Clear search and return focus | `Esc` |

### Day

| Action | Keys |
| --- | --- |
| Accept the whole day's proposal | `a` |
| Accept the selected block's proposal | `Enter` |
| Select the previous/next block | `[` / `]`, `↑` / `↓` |
| Move the task cursor | `j` / `k` |
| Unplan the highlighted task | `u` |
| Cycle block kind (Deep → Reactive → Admin) | `t` |
| Toggle Committed/Flexible | `c` |
| Add a 60-minute Admin/Flexible block | `n` |
| Delete the selected empty block | `d` |
| Open or close the held lane | `h` |
| Cancel, close, or return to the list | `Esc` |

### Held lane (while open on the Day screen)

| Action | Keys |
| --- | --- |
| Move the held selection | `j` / `↓`, `k` / `↑` |
| Preview the swap; press again to confirm | `s` |
| Defer to the next fitting block | `f` |
| Dismiss without changing the plan | `x` |
| Close the held lane | `h` |
| Cancel the preview, close the lane, or leave | `Esc` |

### Triage

| Action | Keys |
| --- | --- |
| Open triage from the list / leave triage | `Tab` |
| Accept into active work | `Enter` |
| Set priority P1–P4 | `1` … `4` |
| Set the due date to today | `t` |
| Open the project picker | `p` |
| Open the section picker | `s` |
| Delegate to a person | `d` |
| Snooze until tomorrow 09:00 | `n` |
| Drop the task | `x` |
| Move the picker highlight | `↑` / `↓` |
| Filter the open picker | typing, `Backspace` |
| Close a picker or leave triage | `Esc` |

### Waiting

| Action | Keys |
| --- | --- |
| Move the selection | `j` / `↓`, `k` / `↑` |
| Resume as active work | `r` |
| Push the chase two working days | `p` |
| Return to the list | `Esc` |

### Calendar

| Action | Keys |
| --- | --- |
| Previous/next week | `h` / `←`, `l` / `→` |
| Select the previous/next day | `j` / `↓`, `k` / `↑` |
| Open the selected date in the Day view | `Enter` |
| Return to today's week and select today | `t` |
| Return to the list | `Esc` |

### Focus

| Action | Keys |
| --- | --- |
| Open the project picker | `p` |
| Open today's Day view, or confirm the picker | `Enter` |
| Move the picker highlight | `↑` / `↓` |
| Filter the project picker | typing, `Backspace` |
| Close the picker or return to the list | `Esc` |

### Overview

| Action | Keys |
| --- | --- |
| Select a project row | `j` / `↓`, `k` / `↑` |
| Open Focus for the selected project | `Enter` |
| Return to the list | `Esc` |

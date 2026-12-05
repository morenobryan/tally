# Whole-app critique pass: design

Date: 2026-12-05. Branch `feat/app-critique`, off `main` ea6c003.

Source: the Impeccable critique of the whole app, which scored 23/40 with 86 findings: 0 P0, 4 P1, 42 P2 and 40 P3. The findings table, with IDs, locations and the suggested fix for each, is in `docs/superpowers/critique/2026-12-05-whole-app.md`. This document decides *how* to act on them. Every finding ID below refers to that table.

## Intent

The start screen was fixed this morning, and the list now has its own visual grammar:
- a relative due label;
- a ring tinted by priority, half-filled when started and dashed when snoozed;
- "N of cap in progress";
- no caps date eyebrow.

The rest of the app still speaks the older dialect. It also has a few ways to lose work quietly, and keys that mean different things on different screens.

This pass does four things:
- makes every screen speak the list's dialect;
- removes the silent ways to lose work;
- makes the keyboard behave the same everywhere;
- folds the two read-only screens (Calendar, Overview) into the screens where you act.

Done means a re-run of the critique finds none of the 86, and the score clears 32/40 (Good).

The user chose:
- data safety first;
- every finding in scope;
- folding Calendar and Overview: approach A, a week strip on Day and project health in the sidebar.

## Goals

### 1. Data safety and feedback (`harden`)

- **Details saves on close.** Esc, a backdrop click and ⌘↵ all commit the draft through the existing save path. The command they create is undoable, so one ⌘Z restores the previous state.
  - An unchanged draft closes without writing anything.
  - The Save and Cancel buttons go. The footer hint reads "esc done · ⌘Z undo".
  - The backdrop scrim becomes ink (`PaperInk.text`) at 40% and covers the title strip too (T1, T18).
- **Archive is undoable.** The undo journal gains project entries so ⌘Z restores an archived project: `ArchiveProject` records the project's before and after rows.
  - Archive and folder delete share one confirmation component. It has a danger-styled confirm button and focus on Cancel, so a bare ↵ cancels.
  - It shows a consequence line with the open-task count ("Home has 12 open tasks. They stay in All."). The scare copy "You cannot unarchive it" is removed (M1, M2).
- **A neutral notice.** One shared notice component appears for about 3 s. It is a `panel` fill with `text` ink, it never shifts the layout, and it names the action and ⌘Z: "Accepted 5 · ⌘Z", "Snoozed · ⌘Z", "Added to Inbox", "Created Work".
  - It is used for:
    - Day accept-all;
    - every Triage decision;
    - Capture success, which shows inside the panel for about 600 ms before it closes;
    - Management create, which also flashes the new row.
  - The danger style is kept for errors (PL8, T7, L9, M13, PL9).
- **Readable errors.** Error text shown to the user is a sentence with a next step. Notices wrap to two lines.
  - Startup error: Quit Tally (primary) and Try Again buttons, the recovery line in `text` at 15 pt, and `cardTitle` with `gutter` (L10, L15).
  - Capture and Triage refusals use plain wording (L20, T6).
  - Management errors sit in a reserved slot (M14).

### 2. Fold Calendar and Overview (`shape`, approach A)

- **Week strip on Day.** A strip of seven day cells sits between the Day title row and the blocks.
  - Each cell shows the weekday (short, sentence case), the day number, a thin committed-time bar and the open count.
  - Today is marked with a "Today" label or an accent underline. The selected day uses the selection fill. The two never share a cue (PL2).
  - The week's totals sit at the strip's trailing end, in hours: "5 h committed · 2.5 h flexible · 7 unscheduled tasks" (PL15).
  - ←/→ move the selected day and ↵ opens it. Clicking a cell opens it too. ⌥←/⌥→ page by week.
  - The strip uses data the Calendar backend already provides (`CalendarDayModel`) and `DayBackend.open(date:)`.
- **Project health in the sidebar.** Each project row adds an overdue count in `danger` (shown only when above 0) next to its open count. The waiting count goes in the row's accessibility label and tooltip, not as a third number.
  - A sidebar header toggle switches projects between manual order and **Needs attention**, which sorts by overdue count descending, then waiting, then name. The choice is per session and starts on manual.
- **Screens and shortcuts.** The Calendar and Overview screens, their backends and their FFI surfaces are removed. The view-model and core queries are kept where Day or the sidebar now use them.
  - Shortcuts: ⌘1 List, ⌘2 Day, ⌘3 Focus, ⌘4 Waiting. Triage stays on Tab.
  - The sidebar gets a Focus row, so every screen has an entry, and each fixed row shows its ⌘ digit right-aligned in muted 10 pt (L1).
  - This settles PL16, PL17, PL18 and PL25–PL27, because those screens no longer exist. PL6 and PL7 are settled by the strip's design.

### 3. One dialect (`polish`)

Three shared pieces live in `Shared/` (Swift) and in the view model (labels):
- **Screen header.** Serif title, then quiet side text (a date or a folder), then right-aligned meta, then the WIP status view from the list. It has no caps eyebrow.
  - Day, Focus, Triage and Waiting use it. Calendar's custom header is deleted with Calendar (PL3, PL4, T5).
- **Relative date labels.** A single Rust formatter family produces every date shown on a row or card:
  - due: "due Mon";
  - chase: "chase tomorrow", "chase 2 days overdue";
  - waited: "10 days".

  Absolute dates appear only in editable date fields and tooltips. "deadline" becomes "due" everywhere, and a hard deadline is marked with a small glyph (T3, PL12, T9).
- **Task row parts.** The list's ring (priority colour, started half-fill, snoozed dash) and accent bar are factored out and reused by:
  - Day items, which keep the explanation line, show planned vs proposed by ring and text weight, and drop the per-row "proposed/planned" label (PL10, PL11);
  - Focus rows, with a muted "No section" label (PL22);
  - the Triage card meta, at 13 pt (T15);
  - Waiting rows, which gain the delegating project in muted text (T13).

### 4. Keyboard grammar and footers (`distill`)

- `s` snoozes in Triage, and section moves to `g` (T2).
- `?` opens the shortcut sheet from every screen, showing the current screen's keys first (L13, PL20).
- The WIP cap gets `+` (raise) and `−` (lower) on List and Day, and both appear in the sheet (L3).
- Management tabs: ⌃Tab and ⌃⇧Tab (M10).
- Footers show at most 6 hints, chosen for the current selection, and always end with "? keys".
  - Duplicate exits go: Day keeps `esc list` and Triage keeps `esc list`.
  - On a snoozed row the list footer says "s wake".
  - Destructive hints (`d delete`, `x drop`) are coloured `danger` (PL5, T8, T23, L7).

### 5. Contrast (`audit`)

Every text/background and indicator/background pair the app draws meets AA: 4.5:1 for text, 3:1 for indicators.
- Muted and danger text on `selected` (PL1, T21).
- The accent bar on `selected` (L5).
- The Day cursor inside a selected block, using the same token direction in both appearances (PL1).
- The P4 colour (T22).
- Note links (T20).

Priority gains a second cue beyond colour: P1 rings are drawn at 2 pt instead of 1.5 pt (L6).

### 6. Structure (`layout`)

- **Management:**
  - Tab strip plus title becomes a segmented control, and Sections becomes a sub-state of Projects (M3).
  - The folder control is labelled ("Life ▾") and "+ Section" is spelled out (M4).
  - People rows are editable (rename, delete with confirmation), with "N waiting" (M5).
  - The project colour dot shows on rows (M9).
  - Row actions use one style with 24 pt targets, and the move arrows show on hover or selection (M11).
  - Sections rows match folder rows (M17).
- **Sidebar:**
  - A fixed 14 pt glyph slot keeps labels aligned (L4).
  - One heading sits above the project tree, with "Ungrouped" for projects in no folder (L14).
- **Focus:**
  - The "Now / next" block becomes the header of the priorities card, and tasks aren't listed twice (PL21).
- **Triage picker:**
  - An overlay with a filter field, so the card doesn't move.
  - While it's open, the footer shows picker keys.
  - The chase date gets its own row (T11).
- **Icon picker:**
  - It opens on the current icon, with a "Suggested" row.
  - The search field is a real text field.
  - "No icon" becomes the first cell.
  - It shows a filtered count (M6–M8).

### 7. Copy (`clarify`)

- `↵ accept` becomes `↵ keep` (T4).
- Waiting's hints become `j / k move`, `r take back`, `p chase in 2 days`, `↵ details` (T10).
- Due vs Deadline in Details gets a tooltip. Fields are grouped as When, Where and Who; the breadcrumb shows project and section only, and the status becomes a tag (T17).
- Folder vocabulary is "Move to folder" and "No folder". "Add section…" is used everywhere, and verbs that open a surface end in "…" (M16).
- Colours get names (L12).

All new strings come in en and pt-BR.

### 8. Type (`typeset`)

- A four-step UI scale (title 25, body 13, meta 12, caption 11) with an 11 pt floor for anything actionable or meaningful. The sidebar "N due" becomes 11 pt medium (L8, M18).
- Note headings are capped at 16 pt (T16).
- Serif display sizes are unchanged.

### 9. Empty states (`onboard`)

- **Triage empty:** "Inbox empty" shows once, the footer is `↵ go to Today · esc list` (T8).
- **Waiting empty:** a centred line that teaches: "Delegate from Triage with d, or from a task's Person field" (T26).
- **Focus with no project:** shows the project picker itself as the empty state (PL19).
- **Management:**
  - Empty lists get copy that teaches.
  - The "no icon" placeholder is a dashed square instead of "◇" (M12).
  - The Sections tab has an empty state.

### 10. Remaining polish (`polish`)

- **List and sidebar:**
  - Archive leaves the project header and stays in the context menu (L11).
  - A separator between the count and the WIP status (L16).
  - A space press at the cap shows a notice (L17).
  - The overlay scroller is visible on long lists (L18).
- **Capture:** a syntax placeholder, and the radius on a token (L21).
- **Details:**
  - Title selection uses the accent (T19).
  - The idle title wraps to 2 lines (T24).
  - Checkboxes in notes use the ring (T20).
- **Day:**
  - A "now" marker on the current block, past blocks dimmed, and the current block selected on open (PL14).
  - Not planned and Held become a visible tab pair with a place action on rows (PL28).
- **Management:**
  - The folder menu gains "New project in folder…" (M15).
  - Inline rename stays a non-goal.
- **Gallery coverage:** frames that render the real capture panel, the Details error state, and the Management error and chooser states, so the next critique can see them. This covers T12 and L19 and closes the evidence gaps.

## Non-goals

- Inline rename in the sidebar (it was a non-goal of the folder-menu work and stays one).
- Folder colours.
- Changing the serif display faces, the Paper & Ink palette's character, or the overall layout of List.
- New features beyond what a finding asks for: no new views, no sync, no settings screen.
- A real time-grid calendar. The week strip replaces the calendar, it does not reimplement it.

## Anti-goals

- **A regression of the list.** The list is the reference. Any change to it must keep this morning's behaviour (rings, labels, sort order, Show Snoozed) and the 16 ms budget.
- **Lost work.** No path may discard user edits without either saving them or asking. Saving on close must never write a half-typed invalid value. A draft that fails validation stays open and shows the error inline.
- **Shortcut churn beyond the screen renumber.** Every other existing key keeps its meaning, except Triage `s`/`n`/`g`, which the goals change on purpose.
- **Colour-only meaning anywhere new.** Today mark, overdue counts, destructive hints and priority each need a second cue: text, weight or shape.

## Constraints

- Rust core first. Labels, sorting, counts and the week totals are computed in `tally-viewmodel`/`tally-core`, cross the UniFFI bridge, and Swift draws them.
- The 16 ms interaction budget. The week strip and the sidebar health counts come from queries the screen already runs, or from one added query per refresh, never per frame.
- en + pt-BR for every string, as the catalog test enforces.
- `scripts/check.sh` green. Commits are made by the user, GPG-signed with a YubiKey, so implementers never commit.
- Each task must leave the app building and usable. Removing Calendar and Overview happens in the same task that ships the strip and the sidebar health, never before.

## Approaches considered (the fold)

- **A. Week strip on Day + project health in the sidebar. Picked.** Removes both read-only screens and puts the week where you plan, and project trouble where you navigate. Six screens become four. It costs some muscle memory: ⌘3/⌘4 move, and ⌘5/⌘6 go away.
- **B. One "Week" screen combining the grid and the project table.** Six screens become five. Rejected: it keeps a screen you can only look at, which is the problem the critique raised.
- **Fix in place.** Make Calendar and Overview clickable, add durations, sort by overdue. Rejected by the user in favour of folding.

## Decided by the user

- Fix order: data safety first.
- Scope: all 86 findings.
- The fold: approach A.

- People and Sections: rename and safe delete, both undoable. This decides M5 and M17. It needs new core commands with journal entries:
  - **People:** rename and delete. Deleting a person who still has waiting tasks is refused, and the confirmation names how many tasks to reassign first.
  - **Sections:** rename, move up/down and delete. Deleting a section moves its tasks to "No section".

## Calls made by the lead (the user saw these and didn't object)

- ⌘Z undoes archive, via project entries in the undo journal.
- Details saves on close, and Save/Cancel go.
- Triage: `s` snooze, `g` section.
- WIP cap: `+` / `−`.
- Management tabs: ⌃Tab.

## Calls made after the builder check (lead)

- **Week strip keys.** The strip never takes focus. ←/→ load the previous or next day straight away, so there are two states to draw: today and the day shown.
  - ↵ keeps its current Day meaning (accept block). A click on a cell opens that day.
  - ⌥←/⌥→ jump a week. This replaces "↵ opens it" in goal 2.
- **Week totals** are for the week the strip shows. "Unscheduled" is the existing global count, labelled "7 unscheduled" with no week wording.
- **Invalid Details draft.** The first Esc on an invalid draft shows the inline error and stays open. A second Esc discards the draft and shows the notice "Changes discarded", which counts as asking.
  - One Details save produces one undo entry. Today `UndoEntry` already groups operations. If a save dispatches several commands (the delegate path), the plan groups them into one entry.
- **Planned vs proposed on Day.** The ring keeps exactly its List meanings: priority tint, started half-fill, snoozed dash. Proposed items show the title in `muted`, planned in `text`. Day items gain priority and started fields across the FFI.
- **Needs attention** sorts projects within each folder, and folders keep their order. Drag-reordering is off in that mode.
- **Sidebar digits.**
  - ⌘1 keeps its current behaviour, opening the list. Its digit shows on the Today row, the default list filter.
  - The order of rows is Today, Inbox, All, then Day ⌘2, Focus ⌘3 and Waiting ⌘4. The Waiting row opens the Waiting screen.
- **L2 is in scope.** The snoozed count is always computed, and the list meta shows "· 3 snoozed" when it's above 0. Clicking it toggles Show Snoozed, the same as ⇧⌘S.
- **PL28 place action** reuses the held preview's next-fit placement (the first block the task fits), with no new key. The row shows "drag to a block" and the existing accept path.
- **Triage `n`** becomes unbound. The empty state's "↵ go to Today" opens the List's Today filter.
- **Older builds.** A newer journal row (project restore) is skipped by older builds with a warning. That's acceptable: only that undo step is lost in the old build.

## Left to the builder

- The exact visual form of the week strip's committed-time bar and Today mark, within the anti-goal (Today ≠ selection, and not colour-only).
- Exact notice placement per screen, as long as it never shifts layout.
- Colour names for the project palette.
- Which existing tokens to adjust to meet contrast, preferring the smallest change that passes in both appearances.
- Task order after goal 1. The plan may group goals by shared files rather than by number.

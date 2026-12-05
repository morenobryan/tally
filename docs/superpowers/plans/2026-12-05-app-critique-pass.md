# Whole-App Critique Pass Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fix all 86 findings from the whole-app critique. Fold Calendar and Overview into a Day week strip and sidebar project health, and make every screen use the List's visual and keyboard grammar.

**Architecture:** Rust core first. Commands, the undo journal, labels, sorting, counts and week totals live in `tally-core`/`tally-viewmodel`, cross the UniFFI bridge (`tally-ffi`, `scripts/build-ffi.sh`), and SwiftUI/AppKit in `apps/macos/TallyUI` draws them. Shared Swift pieces go in `TallyUI/Sources/TallyUI/Shared/`.

**Tech Stack:** Rust (nextest, clippy -D warnings), UniFFI, Swift 6 / SwiftUI / AppKit (XCTest), TallyGallery mock app.

**Spec:** `docs/superpowers/specs/2026-12-05-app-critique-pass-design.md`. The findings table, with ID, location and suggested fix for each finding, is in `docs/superpowers/critique/2026-12-05-whole-app.md`. Each task names its finding IDs. Read those rows: they hold the file:line pointers.

## Global Constraints

- Paths: Swift is under `apps/macos/TallyUI/Sources/TallyUI/` (`S/` below) and its tests under `apps/macos/TallyUI/Tests/TallyUITests/`. The app adapters are under `apps/macos/App/Sources/Tally/`.
- Gate for every task: `scripts/check.sh` from the worktree root must print `==> check passed`.
- Never commit. Commits are GPG-signed by the user with a YubiKey. Leave changes uncommitted.
- Every user-visible string goes through the catalog in en and pt-BR. The catalog test enforces it.
- 16 ms interaction budget: no per-frame queries, and at most one added query per refresh.
- The List is the reference. Its rings, relative due labels, sort order (started, overdue, …, snoozed last), Show Snoozed and its behaviour must not regress.
- No colour-only meaning. Every new state cue also uses text, weight or shape.
- Contrast: text at least 4.5:1, indicators at least 3:1 against the surface they sit on, in light and dark.
- Type floor: 11 pt for anything actionable or meaningful. UI scale: title 25 / body 13 / meta 12 / caption 11. Serif display sizes stay as they are.
- Keys: only the bindings the spec changes may change. Those are the screen renumber (⌘1 List, ⌘2 Day, ⌘3 Focus, ⌘4 Waiting), Triage `s`/`g`/`n`, WIP `+`/`−`, ⌃Tab in Management, and `?` on every screen.
- Undo: every new mutating command records exactly one journal entry, following the existing `UndoOp::RestoreFolder`/`DeleteFolder` pattern in `crates/tally-core/src/undo.rs`.

## Review Focus

1. **Details save on close with a half-typed date.** The draft must stay open with an inline error on the first Esc, discard with a "Changes discarded" notice on the second Esc, and never write an invalid value. Task 2 pins this.
2. **⌘Z right after a delegate save from Details.** One ⌘Z must restore the whole previous task, not part of it. Task 2 pins this.
3. **Deleting a person who has waiting tasks.** It must be refused with the count. Deleting a section must move its tasks to No section, and ⌘Z must restore both the section and the tasks' section. Task 5 pins this.
4. **Week strip at a week boundary.** On Sunday → Monday, ←/→ and ⌥←/⌥→ must cross weeks correctly, and Today must never share the selection cue. Task 8 pins this.
5. **Old shortcuts after the renumber.** ⌘5 and ⌘6 must do nothing; they must not crash or open a removed screen. ⌘3 must open Focus and ⌘4 Waiting. Task 9 pins this.

---

### Task 1: Neutral notice + action feedback (goal 1)

Findings: PL8, PL9, T7, L9, M13 (feedback part).

**Files:**
- Create: `S/Shared/Notice.swift`. `NoticeView(style: .info | .error, text:)` plus an `.info` auto-dismiss of about 3 s. It is overlay-positioned so it never shifts layout.
- Modify: `S/Screens/Day/DayScreen.swift:159-171` (notice banner), `S/Screens/Triage/TriageScreen.swift:63-78, 215-226`, `S/Screens/Capture/CaptureView.swift`, `S/Screens/Capture/CaptureController.swift:290`, `S/Screens/Management/ManagementModal.swift:137-155`.
- Rust labels: `crates/tally-viewmodel/src/i18n.rs` with "Accepted {n} · ⌘Z", "Snoozed · ⌘Z", "Dropped · ⌘Z", "Kept · ⌘Z", "Delegated · ⌘Z", "Added to Inbox", "Created {name}", in en and pt-BR. Undo and redo feedback uses `.info`.
- Test: `NoticeTests.swift` (new), plus additions to `TriageTests`, `DayTests` and `ManagementTests`.

**Interfaces:**
- Produces: `NoticeStyle { case info, error }` and `NoticeView`. Later tasks use these for every transient message.

- [ ] **Step 1: Write the failing tests:**
  - `test_dayAcceptAll_postsInfoNotice`: after `a`, the notice text is "Accepted N · ⌘Z" and the style is `.info`.
  - `test_triageSnooze_postsInfoNotice`
  - `test_undoFeedback_isInfoNotError`
  - `test_managementCreate_flashesRowAndPostsNotice`
  - `test_infoNotice_autoDismisses`: uses the injectable clock.
- [ ] **Step 2:** Run `swift test --package-path apps/macos/TallyUI --filter Notice` and confirm it fails.
- [ ] **Step 3:** Implement `NoticeView` and replace every success or undo message site with `.info`. Errors keep `.error`, which uses the danger style.
  - Capture shows "Added to Inbox" inside the panel for about 600 ms, then closes.
  - Management keeps focus in the field after create and highlights the new row for about 600 ms.
  - Management's Create button is disabled while the field is empty.
- [ ] **Step 4:** Run `scripts/check.sh` and confirm it passes.

### Task 2: Details saves on close (goal 1)

Findings: T1, T18.

**Files:**
- Modify: `S/Screens/Details/DetailsOverlay.swift:39-42` (backdrop tap, scrim), `S/Screens/Details/DetailsEditor.swift:484-504` (`save()`, `close()`), the Details footer hint (`DetailsOverlay.swift:519-524`), and the Save/Cancel buttons (remove them).
- Rust: `crates/tally-viewmodel/src/details.rs` (save path). If a save dispatches several commands (the delegate path, `person_commands`), group them into one `UndoEntry` in `crates/tally-core` (`controller.rs` dispatch/journal) so one ⌘Z restores all of it.
- Test: `crates/tally-viewmodel` details tests, `DetailsEditorTests.swift`.

**Interfaces:**
- Produces: `DetailsEditor.dismiss()`. It saves when the draft is dirty and valid, closes when it is clean, and on an invalid draft shows the error on the first call and discards with a notice on the second.

- [ ] **Step 1: Write the failing tests:**
  - `test_dismiss_cleanDraft_writesNothing`
  - `test_dismiss_dirtyValid_saves`
  - `test_dismiss_invalid_firstShowsError_secondDiscards`: the second call posts the "Changes discarded" info notice.
  - Rust `details_save_with_delegate_is_one_undo_entry`: after the save, `undo()` restores the task row exactly.
- [ ] **Step 2:** Run the tests and confirm they fail.
- [ ] **Step 3:** Implement the dismiss behaviour:
  - Esc, the backdrop and ⌘↵ all call `dismiss()`.
  - Remove Save and Cancel.
  - The footer reads "esc done · ⌘Z undo".
  - The scrim is `PaperInk.text.opacity(0.4)` and covers the title strip. Apply the same change to Management's scrim (`ManagementStyle.overlay`, part of M12).
- [ ] **Step 4:** `scripts/check.sh`.

### Task 3: Undoable archive + one destructive confirm (goal 1)

Findings: M1, M2.

**Files:**
- Core: `crates/tally-core/src/undo.rs` (add `UndoOp::RestoreProject(Box<Project>)`), `controller.rs:3054` (`archive_project` records before/after), and the doc comment at `controller.rs:807` (archive is now undoable). Store: the journal row codec in `crates/tally-store`. Older builds skip the unknown op with a warning, which is acceptable per the spec.
- Swift: create `S/Shared/DestructiveConfirm.swift`. It takes a title, a consequence line and a confirm label, uses a danger-styled confirm, and puts default focus on Cancel. Use it in `S/Screens/Management/IconPickerView.swift:184-206` (archive) and `ManagementModal.swift:205-219` (folder delete).
- Rust labels: "{name} has {n} open tasks. They stay in All." (en and pt-BR). Remove "You cannot unarchive it".
- Test: core `archive_project_is_undoable`, store round-trip for `RestoreProject`, `ManagementTests`.

**Interfaces:**
- Produces: `DestructiveConfirm`. Task 5 reuses it for person and section delete.

- [ ] **Step 1: Write the failing tests:**
  - `archive_project_is_undoable`: archive, then undo, gives `!is_archived()` with its tasks still attached.
  - `restore_project_round_trips_through_store`
  - `test_archiveConfirm_enterCancels`
  - `test_archiveConfirm_showsOpenCount`
- [ ] **Step 2:** Run the tests and confirm they fail.
- [ ] **Step 3:** Implement. The archive's open-task count comes from the management view model.
- [ ] **Step 4:** `scripts/check.sh`.

### Task 4: Readable errors (goal 1)

Findings: L10, L15, L20, T6, M14, L9b.

**Files:**
- `S/Screens/Shell/StartupErrorView.swift:17-35`: Quit Tally (primary) and Try Again. The app adapter wires Try Again to re-run the startup open. Use `TallyType.cardTitle` and `PaperInk.gutter`, with the recovery line at 15 pt in `text`.
- `crates/tally-viewmodel/src/i18n/errors.rs` and the capture backend (`S/Screens/Capture/CaptureBackend.swift:60-75`): sentence-case wording with a next step, for example "Too long: 612 characters, limit 500. Shorten it and press return." Never use "graphemes".
- `S/Screens/Triage/TriageScreen.swift:215-226`: a non-shifting `NoticeView(.error)` that clears on the next successful key.
- `ManagementModal.swift:150-155`: a reserved error slot under the field, with the field border in danger.
- The capture notice wraps to 2 lines.
- Test: errors catalog tests and `StartupErrorTests` (new): `test_startupError_offersQuitAndRetry`, `test_tooLong_message_isPlain`.

- [ ] **Step 1:** Write the failing tests above.
- [ ] **Step 2:** Run the tests and confirm they fail.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `scripts/check.sh`.

### Task 5: People and Sections: rename + safe delete (goal 6, user decision)

Findings: M5, M11, M17.

**Files:**
- Core `controller.rs`: new commands, each recording one journal entry via new `UndoOp::RestorePerson`/`DeletePerson`/`RestoreSection`/`DeleteSection` variants, as for folders.
  - `RenamePerson { id, name }`
  - `DeletePerson(PersonId)`, which refuses with `DomainError::PersonHasWaiting(count)` when waiting tasks reference the person
  - `RenameSection { id, name }`
  - `MoveSection { id, up: bool }`
  - `DeleteSection(SectionId)`, which moves its tasks to no section in the same transition
- Store: persistence for the new ops. `tally-ffi/src/screens/management.rs`: actions and the people waiting counts.
- Swift `ManagementModal.swift:283-334`:
  - People rows: hover row, click-to-rename, delete through `DestructiveConfirm` ("Reassign {n} waiting tasks first" when refused), and "N waiting" trailing in meta type.
  - Section rows: folder-style rename, ↑↓ and delete.
  - All row actions use one icon-action style with 24 pt targets. The arrows show on hover or selection only.
- Labels in en and pt-BR. "delete person", "rename section" and similar go into JOURNAL_LABELS.
- Test: core tests below, FFI `management_tests.rs`, `ManagementTests`.

**Interfaces:**
- Consumes: `DestructiveConfirm` (Task 3).

- [ ] **Step 1: Write the failing tests:**
  - `delete_person_with_waiting_is_refused_with_count`
  - `delete_person_without_waiting_is_undoable`
  - `delete_section_moves_tasks_to_no_section_and_undo_restores_both`
  - `rename_section_is_undoable`
  - `move_section_reorders_and_undoes`
  - `rename_person_is_undoable`
  - Swift `test_peopleRow_showsWaitingCount`
- [ ] **Step 2:** Run the tests and confirm they fail.
- [ ] **Step 3:** Implement core, store, FFI, then Swift.
- [ ] **Step 4:** `scripts/check.sh`.

### Task 6: One relative date vocabulary (goal 3)

Findings: T3, PL12, T9, PL6 (strip labels later reuse it).

**Files:**
- Rust: extend the existing relative due formatter in `crates/tally-viewmodel/src/view_model.rs` (the one behind the List's `due_label`) into a small family:
  - `due_label(date, today)` (exists)
  - `chase_label(date, today)`: "chase today", "chase tomorrow", "chase Fri", "chase 2 days overdue"
  - `waited_label(days)`: "10 days"

  Use them in the Triage, Waiting and Day snapshots in place of absolute `dd.mm.yy`. "deadline" becomes "due" across i18n. Hard deadlines carry a `hard_deadline: bool` field that Swift marks with a small glyph.
- FFI: `triage.rs`, `waiting.rs` and `day.rs` gain or replace the label fields.
- Swift: `S/Screens/Triage/TriageScreen.swift:274-280`, `S/Screens/Waiting/WaitingScreen.swift:155,200,224,253-255`, `S/Screens/Day/DayScreen.swift:131`. Waiting's header reads "6 delegated · 3 to chase", and the per-person "N waiting" count is dropped. Details date fields keep absolute dates and gain a relative tooltip.
- Test: Rust formatter tests in en and pt-BR, plus `TriageTests` and `WaitingTests` label assertions.

**Interfaces:**
- Produces: `chase_label` and `waited_label` (pub in tally-viewmodel). Task 8 reuses the weekday helpers.

- [ ] **Step 1: Write the failing tests:**
  - `chase_label_relative_en`: today → "chase today", +1 → "chase tomorrow", −2 → "chase 2 days overdue".
  - `chase_label_pt_br`: "cobrar hoje" and so on.
  - `waiting_rows_have_no_absolute_dates`
  - `day_reason_uses_due_not_deadline`
- [ ] **Step 2:** Run the tests and confirm they fail.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `scripts/check.sh`.

### Task 7: Shared header + task row parts (goal 3)

Findings: PL3, PL4, T5, PL10, PL11, PL22, T13, T15.

**Files:**
- Create: `S/Shared/ScreenHeader.swift`, built from `S/Screens/List/ListChrome.swift:14-44, 109-132`. It has a title, side text, right meta and the WIP status view with its accessibility actions, and no eyebrow.
- Create: `S/Shared/TaskRing.swift`, factored out of `S/Screens/List/TaskRowCell.swift:244-282`. It draws the ring layer and accent bar for SwiftUI and CALayer use. The List must render identically, and existing List tests must stay green.
- Use the header in Day (`DayScreen.swift:130,146`), Focus (`FocusScreen.swift:17-21`), Triage (`TriageScreen.swift:186`) and Waiting (`WaitingScreen.swift:147`). Remove the caps eyebrows.
- Use the ring in:
  - Day items: the proposed title is `muted`, the planned title is `text`, the per-row proposed/planned label is removed, and the stripe means kind only;
  - Focus rows: "No section" is a muted label;
  - the Triage meta: 13 pt;
  - Waiting rows: plus the muted project name.
- FFI and view model: Day item, Focus row and Waiting row snapshots gain `priority: u8` and `started: bool` (and Waiting gains `project_name`).
- Test: `ScreenHeaderTests`, Day and Focus view-model tests for the new fields, and `ListScreenModelTests` unchanged and green.

**Interfaces:**
- Produces: `ScreenHeader(title:side:meta:wip:)` and `TaskRing(priority:started:snoozed:selected:)`. Tasks 8, 10 and 12 use these.

- [ ] **Step 1: Write the failing tests:**
  - `day_items_carry_priority_and_started`
  - `focus_rows_carry_priority_and_started`
  - `test_screenHeader_hasNoEyebrow_andShowsWip`
- [ ] **Step 2:** Run the tests and confirm they fail.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `scripts/check.sh`. Then screenshot Day, Focus, Triage and Waiting via TallyGallery (`TALLY_GALLERY=<screen> TALLY_GALLERY_APPEARANCE=light|dark`) and attach the paths in the report.

### Task 8: Week strip on Day (goal 2, part 1)

Findings: PL2, PL6, PL7, PL15, PL17, PL18 (the strip replaces Calendar).

**Files:**
- View model: the Day snapshot gains a `week: WeekStrip` with these fields:
  - `days: [StripDay { date, weekday_label, day_label, committed_min, capacity_min, open_count, is_today, is_shown }]`
  - `totals_label` ("5 h committed · 2.5 h flexible · 7 unscheduled", using hours)

  It is computed from the existing calendar query (`tally-ffi/src/screens/calendar.rs` logic moves or is shared into the Day path) once per refresh.
- Keys: `DayKey::PrevDay`/`NextDay` (←/→), which load the adjacent day at once through `open(date:)`, and `PrevWeek`/`NextWeek` (⌥←/⌥→). ↵ keeps accept block. A cell click opens that day.
- Swift: create `S/Screens/Day/WeekStrip.swift` and insert it between the header and the blocks.
  - Today gets a "Today" caption under the date. The shown day gets the selection fill. They never share one cue.
  - The committed bar is a thin fill whose width is the ratio of committed to capacity.
- Test: Rust strip tests below, and `DayTests` key routing.

**Interfaces:**
- Consumes: `ScreenHeader` (Task 7), and the date helpers (Task 6).

- [ ] **Step 1: Write the failing tests:**
  - `week_strip_marks_today_and_shown_separately`
  - `next_day_crosses_week_boundary`: Sun → Mon shows the new week.
  - `next_week_keeps_weekday`
  - `totals_label_uses_hours`: 300 min → "5 h".
  - `strip_is_one_query_per_refresh`: assert the call count on the fake store.
- [ ] **Step 2:** Run the tests and confirm they fail.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `scripts/check.sh`, plus light and dark screenshots of Day.

### Task 9: Sidebar health, Focus row, remove Calendar and Overview (goal 2, part 2)

Findings: L1, L4, L14, PL16, PL25, PL26, PL27.

**Files:**
- View model and shell (`crates/tally-viewmodel` shell sidebar, `tally-ffi/src/screens/shell.rs`):
  - Project rows gain `overdue: u32` and `waiting: u32`.
  - A `sidebar_sort: Manual | NeedsAttention` session toggle. NeedsAttention sorts within each folder by overdue desc, then waiting desc, then name, and folders keep their order. Drag-reorder is disabled in that mode.
  - Fixed rows: Today ⌘1, Inbox, All, Day ⌘2, Focus ⌘3, Waiting ⌘4. The Waiting row opens the Waiting screen.
- Remove the screens: `S/Screens/Calendar/`, `S/Screens/Overview/`, the `.calendar`/`.overview` modes, `tally-ffi/src/screens/{calendar,overview}{,_tests}.rs`, the gallery entries and the app adapters. Keep any core or view-model query that Day now uses.
- Renumber in `S/Screens/Shell/ShellCommands.swift:48-54`: List ⌘1, Day ⌘2, Focus ⌘3, Waiting ⌘4. Triage has no key, and ⌘5/⌘6 are unbound.
- Swift `S/Screens/Shell/SidebarView.swift`:
  - A fixed 14 pt glyph slot on every project row.
  - One heading above the tree, with "Ungrouped" for projects in no folder.
  - Each fixed row shows its digit right-aligned in muted 10 pt.
  - Overdue shows in danger only when above 0, and waiting goes in the tooltip and accessibility label.
  - A sort toggle in the heading.
- Test: shell view-model tests below, plus `ShellTests` for the digits and the absence of the removed modes.

- [ ] **Step 1: Write the failing tests:**
  - `needs_attention_sorts_within_folders`
  - `project_rows_carry_overdue_and_waiting`
  - `test_shortcuts_renumbered`: ⌘3 → `.focus`, ⌘4 → `.waiting`, and ⌘5 → no mode.
  - `test_sidebar_fixedRows_order_and_digits`
- [ ] **Step 2:** Run the tests and confirm they fail.
- [ ] **Step 3:** Implement, then delete the screens.
- [ ] **Step 4:** `scripts/check.sh`, plus light and dark screenshots of the shell.

### Task 10: Keyboard grammar, footers, snoozed count (goal 4)

Findings: T2, L13, PL20, L3, M10, PL5, T8 (footer), T23, L7, L2.

**Files:**
- Triage keys (`S/Screens/Triage/TriageBackend.swift:168-178`, plus Rust triage key mapping if it lives there): `s` → snooze, `g` → section, and `n` unbound.
- `S/Screens/Shell/ShellView.swift:177`: `?` opens the sheet in every mode. `S/Screens/Shell/ShortcutSheet.swift` orders the current screen's group first, and the reference gets the new keys.
- WIP `+`/`−` on List and Day go through the existing raise/lower cap path (`ListChrome.swift:111-132`).
- Management ⌃Tab/⌃⇧Tab cycle the tabs (`ManagementModal.swift:109-116`).
- Footers (List `ListChrome.swift:217-242`, Day `DayScreen.swift:459-487`, Triage `TriageScreen.swift:359-360`, Waiting, Focus):
  - At most 6 hints chosen from the selection, ending in "? keys".
  - Duplicate exits go: Day keeps `esc list`, Triage keeps `esc list`.
  - The list footer says "s wake" on a snoozed row.
  - `d delete` and `x drop` are in danger colour plus their verb (not colour-only).
- L2: the List snapshot always carries `snoozed_count`. The meta shows "· N snoozed" when it is above 0, and a click toggles Show Snoozed (the same action as ⇧⌘S).
- Test: the Swift tests below, plus Rust `snoozed_count_computed_when_toggle_off`.

- [ ] **Step 1: Write the failing tests:**
  - `test_triage_s_snoozes_g_section_n_unbound`
  - `test_questionMark_opensSheet_onEveryScreen`
  - `test_plusMinus_changeWipCap`
  - `test_ctrlTab_cyclesManagementTabs`
  - `test_footer_atMostSixHints_endsWithKeys`
  - `test_footer_snoozedRow_saysWake`
  - `snoozed_count_computed_when_toggle_off`
- [ ] **Step 2:** Run the tests and confirm they fail.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `scripts/check.sh`.

### Task 11: Contrast pass (goal 5)

Findings: PL1, T21, L5, T22, T20, L6.

**Files:**
- `S/Theme/PaperInk.swift` (tokens, light and dark), `S/Screens/Day/DayScreen.swift:243-258`, `S/Screens/Waiting/WaitingScreen.swift:238`, Details notes links and the shared `TaskRing` (P1 stroke 2 pt).
- Test: extend the existing palette contrast test (or create `PaperInkContrastTests.swift`) with a table of the pairs below. Each must reach the threshold in both appearances:
  - muted/selected ≥4.5
  - danger/selected ≥4.5
  - accent bar/selected ≥3
  - Day cursor/selected-block ≥3 and the same direction in both appearances
  - P4/background ≥3
  - link/surface ≥4.5

- [ ] **Step 1:** Write the failing contrast-table test.
- [ ] **Step 2:** Run the test and confirm it fails.
- [ ] **Step 3:** Adjust tokens with the smallest change that passes. Update the doc comments with the measured ratios.
- [ ] **Step 4:** `scripts/check.sh`, plus light and dark screenshots of List, Day and Waiting with a selected row.

### Task 12: Structure: Management, icon picker, Triage picker, Focus (goal 6)

Findings: M3, M4, M6, M7, M8, M9, T11, PL21.

**Files:**
- `ManagementModal.swift:57-116, 240-264`:
  - A segmented control (Folders / Projects / People). Sections is a sub-state of Projects.
  - A labelled folder control ("Life ▾") with the whole control clickable.
  - "+ Section" spelled out.
  - A project colour dot in rows.
- `IconPickerView.swift:22-91`:
  - A real `TextField` for search (focus on appear, arrow keys via `onKeyPress`).
  - Opens on the current icon with a "Current" marker.
  - A "Suggested" row (briefcase, home, check, folder, star, calendar).
  - "No icon" is the first cell, the count is "12 of 68", and chips are at 11 pt.
- `TriageScreen.swift:284-339`:
  - The picker is an overlay with a filter field and placeholder, so the card doesn't move.
  - While it's open, the footer shows `↑↓ · ↵ select · esc cancel`.
  - The chase date gets its own row.
- `S/Screens/Focus/FocusScreen.swift:125-155`: merge "Now / next" into the priorities card header, and stop listing the same task twice.
- Test: `ManagementTests` (segmented, Sections sub-state, folder control), `IconPickerTests` (opens on current; text field editable), `TriageTests` (picker doesn't change card frame; footer swap), and Focus view-model dedupe.

- [ ] **Step 1:** Write the failing tests above.
- [ ] **Step 2:** Run the tests and confirm they fail.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `scripts/check.sh`, plus screenshots of Management (projects, icons) and Triage (picker).

### Task 13: Copy and type scale (goals 7, 8)

Findings: T4, T10, T17, M16, L12, L8, M18, T16, L15.

**Files:**
- i18n (en and pt-BR):
  - `↵ keep` (T4).
  - Waiting hints: `j / k move`, `r take back`, `p chase in 2 days`, `↵ details` (T10).
  - Due vs Deadline gets a tooltip, and Details groups become When / Where / Who. The breadcrumb shows project and section only, and the status becomes a tag (T17, in `DetailsOverlay.swift:389-402, 482-483`).
  - "Move to folder", "No folder" and "Add section…" everywhere, with ellipsis on verbs that open a surface (M16).
  - Named project colours (L12, `ListChrome.swift:262-268`): the builder names the palette, en and pt-BR.
- `S/Theme/` type: define the 4-step UI scale constants. Replace sub-11 pt sizes in Sidebar (`SidebarView.swift:192,284,309`), Management and Capture. The sidebar "N due" becomes 11 pt medium. Note headings are capped at 16 pt (`DetailsNotesView.swift`).
- Test: catalog test (new keys in both locales), and `TypeScaleTests`, which asserts that no `Font.system(size:)` below 11 appears outside the allowed list (the serif display faces). Implement it as a source scan test, or as a check over the type constants.

- [ ] **Step 1:** Write the failing tests above.
- [ ] **Step 2:** Run the tests and confirm they fail.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `scripts/check.sh`.

### Task 14: Empty states, remaining polish, gallery coverage (goals 9, 10)

Findings: T8, T26, PL19, M12, M17 (empty), L11, L16, L17, L18, L21, T19, T24, PL14, PL28, M15, T12, L19.

**Files:**
- Empty states:
  - Triage (`TriageScreen.swift:341-367`): "Inbox empty" shows once, and the footer is `↵ go to Today · esc list`, where ↵ opens the List's Today filter.
  - Waiting (`WaitingScreen.swift:170-176`): a centred line that teaches.
  - Focus with no project (`FocusScreen.swift:42-54`): the project picker inline.
  - Management: teaching copy, and a dashed square for no icon (`ManagementControls.swift:152`).
- List:
  - Archive leaves the project header (`ListChrome.swift:14-44`) and stays in the context menu.
  - A separator between the count and the WIP status.
  - A space press at the cap shows a `NoticeView(.info)` ("At the limit: finish or pause one first").
  - An overlay scroller on long lists.
- Capture: a syntax placeholder, and a radius token (`CaptureView.swift:36-44`, `CapturePanel.swift:66-74`).
- Details:
  - Title selection uses the accent at 25–30%.
  - The idle title wraps to 2 lines.
  - Note checkboxes use `TaskRing`.
- Day:
  - A "Now" tag on the current block, with past blocks dimmed.
  - The current block is selected on open.
  - The Not planned / Held lanes become a visible tab pair, and rows show "drag to a block" and place via the held next-fit path (PL28).
- Folder menu: add "New project in folder…" (`FolderContextMenu.swift`).
- Gallery:
  - Frames that render the real `CaptureView` (idle, text, notice).
  - The Details error state.
  - The Management error and chooser states.
  - The Day week strip in both appearances.
- Test: `test_triageEmpty_footer`, `test_waitingEmpty_teaches`, `test_focusNoProject_showsPicker`, `test_spaceAtCap_postsNotice`, `day_current_block_selected_on_open`, and `test_folderMenu_hasNewProject`.

- [ ] **Step 1:** Write the failing tests above.
- [ ] **Step 2:** Run the tests and confirm they fail.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `scripts/check.sh`, plus a full light and dark screenshot set of every remaining screen. This is the input for the follow-up `/impeccable critique`.

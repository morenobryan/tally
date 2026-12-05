# List quick edits: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Folder right-click menu, a Show Snoozed toggle, priority drawn in the completion ring, 1–4 priority keys, plus two follow-ups for PR #38.

**Architecture:** Rust first. Sorting, labels, the snooze toggle and key handling live in `tally-viewmodel`/`tally-core`, cross the UniFFI bridge in `tally-ffi`, and SwiftUI/AppKit in `apps/macos/TallyUI` draws them. App adapters in `apps/macos/App/Sources/Tally/Adapters` map FFI to TallyUI types.

**Tech Stack:** Rust 1.100 (jiff, uniffi), Swift 6 / SwiftUI + AppKit CALayer cells, macOS 14+.

**Spec:** `docs/superpowers/specs/2026-12-05-list-quick-edits-design.md`

## Global Constraints

- en + pt-BR for every new user-visible string. The Rust catalog test (`crates/tally-viewmodel/src/i18n.rs`) rejects missing or unused keys. Swift strings go through `L(...)` / `LF(...)`.
- The 16 ms interaction budget: snoozed rows come from the same single query (`Query.include_snoozed`), never a per-frame pass.
- Gate per task: `scripts/check.sh` from the worktree root (fmt, clippy `-D warnings`, nextest, deny, `scripts/build-ffi.sh`, TallyUI build + test, App build).
- **Do not commit.** The user signs commits with a YubiKey. Leave changes uncommitted; the "Commit" step means "report ready to commit".
- Visual check for any drawing change: build `TallyGallery` (`swift build --package-path apps/macos/TallyUI --product TallyGallery`), run with `TALLY_GALLERY=list` and `TALLY_GALLERY_APPEARANCE=light|dark`, and capture with `screencapture -o -l<windowID>` (window ID from `/private/tmp/claude-501/-Users-bryan-Developer/9d4412c3-1b4d-4bc6-b768-e7c9613e0377/scratchpad/winid.swift TallyGallery`). Never change system-wide appearance settings.

## Worktrees and order

| Task | Worktree / branch | Depends on |
|---|---|---|
| 0 Follow-ups | `.claude/worktrees/start-screen` / `feat/start-screen-critique` (PR #38) | — |
| 1 Folder menu | `.claude/worktrees/list-quick-edits` / `feat/list-quick-edits` | — (runs in parallel with 0) |
| 2 Priority ring + keys | list-quick-edits | 0 committed by the user and the branch rebased onto it, then 1 |
| 3 Show snoozed | list-quick-edits | 2 |

Paths below are relative to the worktree root.

## Review Focus

1. **Waking a snoozed task that would be refused by the R17/R18 rules.** A started or waiting task can never be snoozed, so wake only ever sees ordinary snoozed tasks. `s` on an awake started task must still show the existing refusal, not wake anything.
2. **The selection follows the task when 1–4 re-sorts it.** After pressing `1` on the 10th row, the same task stays selected at its new position, not whatever row slid into index 10.
3. **Turning Show Snoozed off while a snoozed row is selected.** The selection moves to the nearest visible row; it doesn't vanish or point at a hidden task.
4. **A snooze expiring while the toggle is on.** The row stops being dimmed and loses its "snoozed until" label at the next rebuild (the existing wake tick), with no duplicate row.
5. **Priority keys while typing.** `1`–`4` typed in the search field or the composer insert digits; they never change priority.

---

### Task 0: Follow-ups for PR #38 (overdue sort, Today date)

**Files:**
- Modify: `crates/tally-viewmodel/src/view_model.rs` (the started-first sorts added in PR #38: `tasks.sort_by_key(|task| !is_started(task))` for All/Today, and the project section sort key)
- Modify: `crates/tally-platform/src/locale.rs` (`FULL_FORMATTER`)
- Test: the `#[cfg(test)]` module in `view_model.rs`; the locale tests in `locale.rs` (or its tests file)

**Interfaces:**
- Produces: `fn is_overdue(task: &Task, today: LocalDate) -> bool` in `view_model.rs` (due_on < today; undated → false).

- [ ] **Step 1: Write the failing test** `overdue_rows_follow_started_rows` in `view_model.rs`: given rows [plain P1 undated, overdue P2 (due yesterday), started P3, due-today P1], the All and Today orders are `[started, overdue, …existing order]`. In a project view the same holds within each section.
- [ ] **Step 2: Run** `cargo nextest run -p tally-viewmodel overdue_rows_follow_started_rows`. Expected: FAIL.
- [ ] **Step 3: Implement.** Change the sort keys to `(!is_started(task), !is_overdue(task, today))`, and in project views `(section_position, !is_started, !is_overdue)`. Keep the sorts stable.
- [ ] **Step 4: Write the failing test** for the date label: `format_date_full` output for 2026-12-05 contains neither "2026" nor the year in any form, and contains the weekday. Use the en_US locale explicitly if the test helper allows; otherwise assert only that the year is absent.
- [ ] **Step 5: Implement.** `FULL_FORMATTER` uses `setLocalizedDateFormatFromTemplate("EEEEdMMMM")` instead of `FullStyle`. The order and punctuation still follow the user's region (a German-format region keeps "5."; that is correct, not a bug). Rename it if "full" no longer describes it, and update the doc comment.
- [ ] **Step 6: Run** `scripts/check.sh`. Expected: `==> check passed`. Fix existing tests that pinned the old order or format by changing their expectations.
- [ ] **Step 7: Report ready to commit:** `fix(list): overdue work follows started work; Today date without the year`.

### Task 1: Folder right-click menu

**Files:**
- Modify: `apps/macos/TallyUI/Sources/TallyUI/Screens/Shell/SidebarView.swift` (`withMenu`, ~line 235: today only `.project` rows get a menu)
- Modify: `apps/macos/App/Sources/Tally/Views/AppRootView.swift` (supplies `projectMenu`; add the folder equivalent)
- Modify: `ShellView.swift` / `ShellGallery.swift` (thread a `folderMenu: (String) -> AnyView` the same way `projectMenu` is threaded)
- Test: `apps/macos/TallyUI/Tests/...` wherever the sidebar/shell tests live (follow `ShellTests` patterns)

**Interfaces:**
- Consumes: `ManagementBackend.startRename(folder:)`, `openIconPicker(target: .folder(id))`, `requestFolderDelete(_:)` (Screens/Management/ManagementBackend.swift). Check how the App opens management for projects (`ProjectContextMenu` sends through the list model) and route folders the same way, opening the management overlay at the folders tab.
- Produces: `struct FolderContextMenu: View` with items `L("Rename…")`, `L("Change icon…")`, `Divider()`, `L("Delete…")`.

- [ ] **Step 1: Write the failing test.** Invoking each `FolderContextMenu` action on a mock records `startRename(folder: "f1")`, `openIconPicker(.folder("f1"))` and `requestFolderDelete("f1")` respectively (mock management backend).
- [ ] **Step 2: Run** `swift test --package-path apps/macos/TallyUI --filter Folder`. Expected: FAIL.
- [ ] **Step 3: Implement** `FolderContextMenu` and attach it in `withMenu` for `.folder(id)` rows. Delete goes through the existing confirmation (`requestFolderDelete`), never `deleteFolder` directly. Reuse existing strings; add any new keys to both languages.
- [ ] **Step 4: Run** `scripts/check.sh`. Expected: pass.
- [ ] **Step 5: Manual check** with the gallery (`TALLY_GALLERY=shell`): right-click "Work" shows the three items. Report ready to commit: `feat(sidebar): right-click a folder to rename, change its icon or delete it`.

### Task 2: Priority in the ring, and 1–4 keys

**Files:**
- Modify: `crates/tally-viewmodel/src/view_model.rs` (`ViewKey`, `accepts_repeat`, list key handling)
- Modify: `crates/tally-ffi/src/screens/list.rs` (`ListKey` mirror of `ViewKey`)
- Modify: `apps/macos/TallyUI/Sources/TallyUI/Screens/List/ListModels.swift` (`TaskList.ViewKey`), `ListKeyRouting.swift` (`routeList`), `TaskRowCell.swift` (ring, half-fill, remove the priority mark and its column), `Screens/Shell/ShortcutSheet.swift` (List group)
- Modify: `apps/macos/App/Sources/Tally/Adapters/ListBackendAdapter.swift` (`ListKey(key)` mapping)
- Test: `view_model.rs` tests; `apps/macos/TallyUI/Tests/TallyUITests/ListKeyRoutingTests.swift` (or the existing routing test file)

**Interfaces:**
- Produces: Rust `ViewKey::Priority(Priority)`, where `Priority` is the tally-core priority type (find it next to `Command::SetPriority`). `accepts_repeat` returns false for it. FFI `ListKey::Priority { level: u8 }` (1–4). Swift `TaskList.ViewKey.priority(Int)`.

- [ ] **Step 1: Write the failing Rust test** `digit_keys_set_priority_and_keep_the_selection`: select a P4 task at index 5, press `ViewKey::Priority(P1)`, and assert the task is P1, the selection id is unchanged, and one undo step restores P4.
- [ ] **Step 2: Run it.** Expected: FAIL (variant missing).
- [ ] **Step 3: Implement** the variant. It dispatches `Command::SetPriority { id: selected, priority }` through the same path other list commands use (so undo and errors behave alike), and is a no-op without a selection. Mirror it in the FFI and regenerate with `scripts/build-ffi.sh`.
- [ ] **Step 4: Write the failing Swift routing tests.** `"1"`…`"4"` route to `.view(.priority(n))`. A repeat is swallowed. With `searchFocused` or the composer focused, digits pass through (the routing entry point used while typing must not map them). ⌘1 etc. still pass.
- [ ] **Step 5: Implement** the routing and the adapter mapping. Add `row("1–4", L("priority"))` to the List group in `ShortcutSheet` ("priority" already exists in the catalog).
- [ ] **Step 6: Implement the ring** in `TaskRowCell`. The stroke is `PaperInk.priority(level)` for levels 1–3 and `PaperInk.faint` for 4. The started half-fill uses the same colour (P4 started → `accent`). Hover and completing keep the accent look. Remove the priority mark layer and its column so the title starts closer to the ring, keeping the current gap between ring and title. The accessibility label still includes the priority.
- [ ] **Step 7: Run** `scripts/check.sh`, then the gallery check in light and dark. Expected: rings read P1 red, P2 ochre, P3 blue, P4 neutral. Check each ring colour against `selected` with a contrast script: ≥3:1, or adjust within the palette and report the values.
- [ ] **Step 8: Report ready to commit:** `feat(list): priority shows in the completion ring; 1–4 set it`.

### Task 3: Show Snoozed

**Files:**
- Modify: `crates/tally-core/src/controller.rs` (new `Command::Wake(TaskId)`), the task method beside `Task::snooze` in `task.rs`, the undo plumbing that `Snooze` uses, and `crates/tally-store/src/event_repo.rs` if a new `EventKind` is needed
- Modify: `crates/tally-viewmodel/src/view_model.rs` (toggle state, `include_snoozed` in the list query, sort, row fields, `Snooze` key wakes a snoozed row), `crates/tally-viewmodel/src/i18n.rs`
- Modify: `crates/tally-ffi/src/screens/list.rs` (row fields, snapshot fields, `list_set_show_snoozed(bool)`)
- Modify: `ListModels.swift`, `ListBackend.swift`, `MockListBackend.swift`, `TaskRowCell.swift`, `ListChrome.swift` (header count), `Screens/Shell/ShellCommands.swift` (View menu item), `ListBackendAdapter.swift`
- Test: controller tests, `view_model.rs` tests, `crates/tally-ffi/src/screens/list_tests.rs`, TallyUI list tests

**Interfaces:**
- Consumes: Task 2's ring drawing (dimming applies on top of it).
- Produces:
  - Rust `TaskListRow { snoozed_label: String /* empty when awake */ }` and `TaskListViewModel::set_show_snoozed(bool)` / `show_snoozed() -> bool`; snapshot field `snoozed_count: u32` (counted only while the toggle is on).
  - FFI `ListRow.snoozed_label`, `ListSnapshot.show_snoozed`, `ListSnapshot.snoozed_count`, and the session method `list_set_show_snoozed(on: bool)`.
  - Swift `TaskList.Row.snoozedLabel: String = ""`, `Snapshot.showSnoozed`, `Snapshot.snoozedCount`, and `ListBackend.setShowSnoozed(_:)`.

- [ ] **Step 1: Write the failing core test** `wake_clears_the_snooze_and_undo_restores_it`: snooze a task until tomorrow, dispatch `Command::Wake(id)`, and assert `snooze_until == None` and the task is visible in a default query. Then undo, and assert the snooze is back. `Wake` on a task that isn't snoozed returns an error with a clear `DomainError` (add a variant with en + pt-BR text in `i18n/errors.rs`).
- [ ] **Step 2: Implement** `Command::Wake`, following `Snooze`'s transition, event and undo shape. If the store needs a new event kind string, add it in `event_repo.rs` both ways, and confirm no migration or CHECK constraint blocks it.
- [ ] **Step 3: Write the failing view-model tests:**
  - `show_snoozed_lists_snoozed_rows_last_with_a_label`: with the toggle on, snoozed rows come after all awake rows, `snoozed_label == "snoozed until Mon 09:00"` (relative day via `relative_date`, 24h time), and the awake rows' order is unchanged. With it off, they're absent.
  - `today_shows_a_snoozed_task_only_if_it_would_qualify_awake`.
  - `snooze_key_wakes_a_snoozed_row`: `ViewKey::Snooze` on a snoozed row dispatches `Wake`; on an awake started row it still yields the existing refusal (Review Focus 1).
  - `turning_show_snoozed_off_moves_the_selection_to_a_visible_row` (Review Focus 3).
  - `an_expired_snooze_becomes_a_plain_row_on_rebuild` (Review Focus 4).
- [ ] **Step 4: Implement.** The list query sets `include_snoozed = self.show_snoozed`. Sort by `(is_snoozed, …existing keys)` with a stable sort. Format the label with a new catalog string `snoozed until {} {}` (pt-BR `adiada até {} {}`). Wire the FFI and regenerate.
- [ ] **Step 5: Implement the Swift side:**
  - `ShellCommands` adds a `Toggle(L("Show Snoozed"), …)` in a View-menu `CommandGroup`, shortcut ⇧⌘S, bound to the list model and so showing a checkmark while on.
  - `TaskRowCell` draws rows with a non-empty `snoozedLabel` dimmed. The title uses `PaperInk.muted`, and the ring and marks are at reduced opacity (pick the value that is unmistakable in both appearances). The label shows in the meta position in `muted`, keeping ≥4.5:1.
  - The header count appends `LF("· {} snoozed", n)` while the toggle is on.
  - The accessibility label includes the snoozed label.
- [ ] **Step 6: Run** `scripts/check.sh`, then the gallery in light and dark with the toggle on (add a `TALLY_GALLERY_LIST_SNOOZED=1` switch in `ListBench.swift`, alongside the existing switches). Expected: snoozed rows at the bottom, clearly dimmed, labelled.
- [ ] **Step 7: Report ready to commit:** `feat(list): Show Snoozed (⇧⌘S); s wakes a snoozed task`.

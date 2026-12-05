# Waiting parity checklist

Spec: `crates/tally-app/src/ui/waiting.rs` (rendering),
`crates/tally-viewmodel/src/view_model.rs` (`WaitingViewModel`, `WaitingRow`,
`WaitingPersonCount`, `WaitingKey`, `WaitingAction`, `waiting_key_for`,
`WAITING_FOOTER_HINTS`), key handling in
`crates/tally-app/src/ui/task_list.rs` (`on_waiting_key`,
`named_screen_notice`), mode changes in `crates/tally-app/src/app.rs`
(`show_waiting`, `handle_waiting`, `refresh_waiting`) and their tests.

SwiftUI: `apps/macos/TallyUI/Sources/TallyUI/Screens/Waiting/`.
Legend: `[x]` observed working, `[ ]` not yet, with the reason.
"gallery" = seen in `TALLY_GALLERY=waiting swift run TallyGallery` screenshots
(light and dark), "keys" = driven there with synthetic `CGEvent`s posted to
the gallery process, "test" = `swift test` (`WaitingTests`). Everything was
observed against `MockWaitingBackend`; wave 3 re-verifies against Rust.

## Wave 3: verified on Rust backend

Run as `TALLY_DEV_VAULT_DIR=$(mktemp -d) TALLY_DEV_SEED=300
TALLY_DEV_SCREEN=waiting .build/debug/Tally` (apps/macos/App) with
synthetic `CGEvent`s, screenshots in light and dark; plus
`crates/tally-shell/src/screens/waiting_tests.rs` ("shell test"),
`crates/tally-ffi/src/screens/waiting_tests.rs` ("bridge test") and the
existing Waiting tests in `crates/tally-shell/src/shell/tests.rs`. Every
item below is **verified on Rust backend** unless it says otherwise.

- [x] Header "12 waiting · 1 due"; groups Chloe, Ines, Ben, Ana… ordered by earliest chase; "{} waiting" per person; rows by chase. (run, bridge test)
- [x] Chase text from Rust's `WaitingChase` against today with `numeric_date`: "chase today" (text colour), "chase 05.12.26" (muted); overdue by shell test (a date wake turns today's chase into `Overdue`). (run, shell test)
- [x] "0d waiting" for tasks delegated today. (run)
- [x] Entering selects the first row (Rust `selection_after_refresh`; the mock started with no selection). (run)
- [x] `j` moves down one row; `j j` reaches the third row. (run, bridge test)
- [x] `p` pushes the chase to today + 2 working days (13.12 → 08.12.26 on Friday 04.12) and keeps the selection; the sidebar due badge follows (`handle_waiting` → `refresh_rows`). (run, shell test, bridge test)
- [x] `r` resumes: the row leaves (12 → 11 waiting, Chloe 3 → 2) and the selection moves to the next row. (run, bridge test)
- [x] Escape returns to the list through `handle_waiting` → `show_list`, and the refusal is dropped. (run, existing shell test)
- [x] A refused resume (WIP cap) shows "could not resume the task: …" on Waiting and not on the list. (existing shell test `resume_at_the_wip_cap_shows_on_waiting_and_does_not_leak_to_the_list`; not driven by keys)
- [x] Titles render through the shared `InlineMarkdownText`. (run)
- [x] Rows are draggable with the shared `TaskList.DraggedTask` payload (`UTType.tallyTask`). Compiled and wired; dropping needs the Shell's sidebar targets, not driven.
- [ ] Top padding (`TITLE_STRIP`) and the sidebar: the Shell places the screen; the dev host shows it alone.

## Layout

- [ ] Shown inside the sidebar shell (Shell owns the sidebar and the `TITLE_STRIP`; the gallery pads the top to stand in).
- [x] Header: uppercase label "DELEGATED" over the 38pt medium serif "Waiting" title; right meta "{} waiting · {} due". (gallery)
- [x] Notice banner above the content when the app notice or the Waiting refusal is set. (gallery, `TALLY_GALLERY_WAITING=refusal`) The screen paints it itself, so the Shell must not paint the Waiting refusal a second time.
- [x] Scrolling list with gutter padding. (gallery)
- [x] Person header per group: 25pt medium serif name, right "{} waiting" (10.5pt faint), bottom border, 20pt top / 6pt bottom padding. (gallery)
- [x] Row: 40pt high, 5pt rounded, title (13pt, truncated), "{}d waiting" (11pt muted, 90pt column), chase text (11pt, 190pt column). (gallery) Title is plain text until the List agent's inline-markdown view lands.
- [x] Chase text: "no chase date" (muted), "chase {} · overdue" (danger), "chase today" (text colour), "chase {}" (muted). (gallery)
- [x] Selected row: `selected` background and `selectedText` title. (gallery)
- [ ] Unselected rows show `hover` on mouse-over: implemented (`onHover`), not observed (no mouse was driven).
- [x] Empty state: "No waiting work." (12pt muted). (gallery, `TALLY_GALLERY_WAITING=empty`)
- [x] Footer hints: "j k waiting work", "r resume", "p chase +2wd", "esc list" (11pt faint, top border). (gallery)
- [x] Light and dark appearance use PaperInk. (gallery)

## Data (Rust refresh; mirrored by the mock)

- [x] Rows grouped by person; groups ordered by earliest chase, then name; rows by chase, then title. (test with the Rust fixture, gallery)
- [x] A row without a chase date is kept and counted (sorts last). (test, gallery)
- [x] Days waiting are whole local days since delegation, never negative. (test, gallery)
- [x] `due` is chase today or earlier; per-person totals and due counts are cached. (test)

## Keys

- [x] `j` / Down select the next row, clamped at the last. (keys, test)
- [x] `k` / Up select the previous row, clamped at the first. (keys: k ×3 stopped at the first row; test)
- [x] With no selection, Down selects the first row and Up the last. (mock code, mirrors `move_by`)
- [x] `r` resumes the selected task; it leaves the list and the selection moves to the row that took its place. (keys, test)
- [x] Resuming the last row clears the selection and shows the empty state. (test)
- [x] `p` pushes the chase by two working days; the row moves in the order and stays selected. (keys: 06.12 → 08.12, still selected; test)
- [x] Escape returns to the list and clears the refusal. (test)
- [x] Ctrl/Alt chords are ignored. (test)
- [x] j/k/arrows accept key repeat; r/p/escape ignore repeats. (test)
- [x] The selected row scrolls into view after every key, including a push that moves it (`ScrollViewReader.scrollTo` on every handled key). (keys: `TALLY_GALLERY_WAITING=many`, j ×22 scrolled to the selection)

## Refusals and notices

- [x] A refused resume (WIP cap for started work) keeps the row and shows "could not resume the task: {reason}". (gallery, test)
- [x] A refused push shows "could not push the chase: {reason}". (test)
- [x] Any key clears the previous refusal. (test)
- [x] Leaving Waiting clears the refusal (`clearError`), so the list never inherits it. (test)
- [x] A fresh entry never reuses an earlier refusal (`enter()` clears it). (test)

## Owned elsewhere

- [x] ⌘6 / the sidebar Waiting row open the screen (Shell). Verified end to end (wave 4 QA).
- [ ] Clicking the active Waiting sidebar row leaves Waiting (Shell).
- [ ] Rows are draggable onto the sidebar (`draggable_task`): the rows now carry `TaskList.DraggedTask`; the sidebar drop targets are the Shell's.
- [x] Resume/push refresh the sidebar badge (`Shell::handle_waiting`; the adapter then calls `TallyCore.refresh()`). Verified on Rust backend (shell + bridge tests).
- [ ] Undo of a resume restores the row and the selection (bridge refresh after undo, then `WaitingScreenModel.reload()`).
- [ ] A wake (date change) rebuilds chase state and days waiting (bridge calls `refresh`).

## Wave 4 QA: verified end to end (2026-12-04)

The whole app (`apps/macos/App`, debug build, Rust release library) on seeded dev
vaults, driven in process by `TALLY_DEV_DRIVE` (`Core/DevDriver.swift`: queued
CGEvent keys posted to the app's own pid, in-process clicks, menu items,
screenshots). Report: `docs/superpowers/handover/2026-12-04-swiftui-qa.md`.

- [x] ⌘6 opens it, clearing the app notice; esc returns to the list.
- [x] The Waiting count and rows follow a delegation made in the details modal.
- [x] Fixed: after the management panel (sidebar People / + Folder) closed
  over Waiting, its keys were dead until a click; it now takes the keyboard
  back (`ScreenFocus.reclaim`).
- [ ] Not driven: undo of a resume, a date-change wake, dragging rows.

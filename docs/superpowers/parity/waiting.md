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

## Layout

- [ ] Shown inside the sidebar shell (Shell owns the sidebar and the `TITLE_STRIP`; the gallery pads the top to stand in).
- [x] Header: uppercase label "DELEGATED" over the 38pt bold serif "Waiting" title; right meta "{} waiting · {} due". (gallery)
- [x] Notice banner above the content when the app notice or the Waiting refusal is set. (gallery, `TALLY_GALLERY_WAITING=refusal`) The screen paints it itself, so the Shell must not paint the Waiting refusal a second time.
- [x] Scrolling list with gutter padding. (gallery)
- [x] Person header per group: 25pt bold serif name, right "{} waiting" (10.5pt faint), bottom border, 20pt top / 6pt bottom padding. (gallery)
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

- [ ] ⌘6 / the sidebar Waiting row open the screen (Shell).
- [ ] Clicking the active Waiting sidebar row leaves Waiting (Shell).
- [ ] Rows are draggable onto the sidebar (`draggable_task`); needs the shared drag payload from the List agent.
- [ ] Resume/push refresh the sidebar badge (bridge, inside `handle`).
- [ ] Undo of a resume restores the row and the selection (bridge refresh after undo, then `WaitingScreenModel.reload()`).
- [ ] A wake (date change) rebuilds chase state and days waiting (bridge calls `refresh`).

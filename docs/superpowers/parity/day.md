# Day screen parity

Spec: `crates/tally-app/src/ui/day.rs` (`day_screen`), `DayViewModel` /
`DayKey` / `day_key_for` in `crates/tally-viewmodel/src/view_model.rs`,
`on_day_key` / `apply_day` in `crates/tally-app/src/ui/task_list.rs`,
`show_day_at` and the wake path in `crates/tally-app/src/app.rs`, and the
Day tests in `view_model.rs` and `app.rs`.

SwiftUI: `apps/macos/TallyUI/Sources/TallyUI/Screens/Day/`.
Legend: `[x]` observed working against the mock: gallery screenshots in light
and dark (full, held, preview, empty, past scenarios), synthetic keys posted to
the gallery process (`a ] j u t c n`, `h s`), or `swift test` (DayTests.swift), `[~]` partly / owned elsewhere (reason
given), `[ ]` not done. The mock ports DayViewModel exactly but simplifies the
planner, swap preview and defer target (tally-core); wave 3 re-verifies every
item against the real backend.

Note on scope: the GPUI Day screen is a vertical list of block cards, not an
hour grid. It has no now line and no mouse move/resize of blocks; blocks are
created only with `n` (`Command::CreateBlock` at the first free hour via
`find_slot`), and `MoveBlock` is not used by the UI. The SwiftUI screen keeps
that shape.

## Layout

- [x] Header: uppercase long date label (locale full date) above a 38pt bold serif "Day" title.
- [x] Header right: "Held N" chip (pill, 11pt; border accent + selected fill while the held panel is focused; muted text when N = 0) and "WIP n / cap" meta.
- [x] Notice banner under the header (danger text on danger background); an app-level notice (undo/redo) takes precedence over the view's notice.
- [x] Timeline column: one card per block in start order, 16pt padding, 8pt radius, border; selected card has accent border and selected fill, others surface fill.
- [x] Card header: block label `09:00–11:00 · Deep · Committed` as a 25pt serif section title, and `used / capacity min` on the right.
- [x] Card rows: planned work first, then the proposal's items; each row has a 2×14 marker (accent for proposed, faint for planned, accent when the cursor is on it), title, `N min`, and a `proposed` / `planned` tag.
- [x] Proposed rows show the planner explanation under the title.
- [x] Task cursor row gets the hover fill; only planned (accepted) rows take the cursor.
- [x] Empty block: "Nothing planned or proposed."
- [x] Empty day: "No blocks today. Press n to add the afternoon block."
- [x] Right column, 280pt, panel background: "NOT PLANNED" label with count, rows with title, minutes and explanation, separated by borders.
- [x] Empty unplanned column: "Every candidate fits today."
- [x] Held panel replaces the unplanned column (320pt) while it owns the keys: "HELD" label with count, cards with title, action label (`swap` / `defer`) and cost line (`no swap fits — defer`, `fits without displacing`, `displaces N min`); selected card has accent border and selected fill.
- [x] Empty held panel: "Nothing held. Urgent arrivals wait here."
- [x] Swap preview box under the held cards: "Swap into <block label>" (or "an open block"), "Frees N min" / "fits without displacing", each displaced task with `N min → <next block label | no fit>`, and the hint "s confirm swap · esc cancel".
- [x] Footer legend (wrapping, 10.5pt faint, top border): the 12 Day hints, or the 5 held hints while the held panel is focused.
- [x] Light and dark appearance (Paper & Ink tokens).
- [~] Titles render as plain text through a local `dayTitle` function; inline markdown waits for the List agent's `Shared/Markdown/` view (swap in one place).
- [~] (SwiftUI addition) the timeline scrolls the selected block into view (wired with ScrollViewReader; not observed, the gallery window fits every block).

## Keys (normal mode, `day_key_for(false, …)`)

- [x] `a` accept the whole proposal.
- [x] `↵` accept the selected block's proposal.
- [x] `]` / `↓` next block, `[` / `↑` previous block; clamped; the task cursor restarts on the new block's first planned task.
- [x] `j` / `k` move the task cursor inside the selected block, clamped; no cursor on an empty or proposal-only block.
- [x] `u` unplan the highlighted task; the block stays and the cursor takes the row that moved into its place.
- [x] `t` cycle kind Deep → Reactive → Admin.
- [x] `c` toggle Committed / Flexible.
- [x] `n` new 60-minute Admin Flexible block at the first free hour (07:00–21:00) and select it; "no free 60-minute slot left today" when none.
- [x] `d` delete the selected block; refused with "could not delete the block: a block with planned tasks cannot be deleted" when it holds planned work; the selection takes the block that moved into its place (or the previous last).
- [x] `h` open (and focus) the held panel, selecting the first item; again closes it.
- [x] `esc` leaves the Day screen (`DayAction.leave` → shell shows the list).
- [x] Only navigation keys accept auto-repeat (`accepts_repeat`); other repeats are swallowed.
- [x] Keys with ⌘ / ⌃ / ⌥ pass through to the shell (⌘1 list is a shell menu shortcut).

## Keys (held panel focused, `day_key_for(true, …)`)

- [x] `j` / `↓`, `k` / `↑` move the held selection, clamped; moving closes an open preview.
- [x] `s` opens the swap preview; a second `s` confirms; "no swap fits today; defer instead" when nothing fits.
- [x] `f` defer to the next fitting block (today, else tomorrow); notice "no compatible block today or tomorrow; left unplanned" when neither fits.
- [x] `x` dismiss without changing the plan.
- [x] `d`, `t`, `u`, `c` do nothing while the held panel owns the keys.
- [x] `h` closes the panel.
- [x] `esc` cancels the preview first, then closes the panel, then leaves.
- [x] A failed resolution keeps the item and its selection, clears the preview and shows "could not resolve the held item: …".

## Dates, templates, refusals

- [x] Opening today follows today (`follows_today`); opening another date pins it.
- [x] Opening an empty today/future date materialises its weekday template once (Mon–Fri: 09–11 Deep Committed, 11–12 Reactive Flexible, 13–15 Deep Committed, 15–17 Admin Flexible; weekend empty); past dates never materialise.
- [x] A template failure surfaces as "could not create {date}'s template blocks: …" in the notice banner.
- [x] Past dates are read-only: every write key shows "past dates are read-only; nothing was changed"; navigation still works.
- [x] Failed writes show "<action>: <error>" and change nothing.
- [x] A refresh keeps the block selection by id, else by index; drops the swap preview; clears the notice.
- [~] Midnight: a following view reopens the new today, a pinned one stays (app shell / `tally-shell` wake path; snapshot exposes `followsToday`).
- [~] Startup template notice shown on first open (app shell passes it through `setNotice`).

## Mouse

- [~] Rows (block items, unplanned, held, preview) are drag sources for a task (payload `tally-task:<id>` as plain text); the drop targets live in the sidebar (Shell agent) and the shared drag type is unified in wave 2.
- GPUI has no click handlers on the Day screen; none added.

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
planner, swap preview and defer target (tally-core).

**Wave 3 (real backend).** Each item is tagged "verified on Rust backend" with
how: **app** = the real app (`TALLY_DEV_SCREEN=day` on a seeded dev vault,
synthetic `CGEvent` keys posted to the process, `screencapture` in light and
dark, 2026-12-04 at 23:20 local); **ffi** = `crates/tally-ffi/src/screens/day_tests.rs`
through `TallySession` on a seeded dev vault; **shell** = `crates/tally-shell/src/screens/day.rs`
tests or the existing wake/template tests in `crates/tally-shell/src/shell/tests.rs`.
The app's held lane was filled with `TALLY_DEV_DAY_CAPTURE="Fix the **outage** !p1|…"`
(captured `!p1` tasks auto-hold when today has blocks).

Note on scope: the GPUI Day screen is a vertical list of block cards, not an
hour grid. It has no now line and no mouse move/resize of blocks; blocks are
created only with `n` (`Command::CreateBlock` at the first free hour via
`find_slot`), and `MoveBlock` is not used by the UI. The SwiftUI screen keeps
that shape.

## Layout

- [x] Header: uppercase long date label (locale full date) above a 38pt medium serif "Day" title. — verified on Rust backend: app.
- [x] Header right: "Held N" chip (pill, 11pt; border accent + selected fill while the held panel is focused; muted text when N = 0) and "WIP n / cap" meta. — verified on Rust backend: app (Held 0 muted, Held 2/3, accent while focused).
- [x] Notice banner under the header (danger text on danger background); an app-level notice (undo/redo) takes precedence over the view's notice. — verified on Rust backend: app (refusals); app notice precedence: shell `day_banner` test, adapter maps `app_notice`.
- [x] Timeline column: one card per block in start order, 16pt padding, 8pt radius, border; selected card has accent border and selected fill, others surface fill. — verified on Rust backend: app.
- [x] Card header: block label `09:00–11:00 · Deep · Committed` as a 25pt serif section title, and `used / capacity min` on the right. — verified on Rust backend: app.
- [x] Card rows: planned work first, then the proposal's items; each row has a 2×14 marker (accent for proposed, faint for planned, accent when the cursor is on it), title, `N min`, and a `proposed` / `planned` tag. — verified on Rust backend: app.
- [x] Proposed rows show the planner explanation under the title. — verified on Rust backend: app, ffi (translated through `planning_explanation`, e.g. "deadline overdue · P3").
- [x] Task cursor row gets the hover fill; only planned (accepted) rows take the cursor. — verified on Rust backend: app.
- [x] Empty block: "Nothing planned or proposed." — verified on Rust backend: app (after `n`).
- [x] Empty day: "No blocks today. Press n to add the afternoon block." — verified on Rust backend: ffi (weekend/past dates have no blocks); copy unchanged.
- [x] Right column, 280pt, panel background: "NOT PLANNED" label with count, rows with title, minutes and explanation, separated by borders. — verified on Rust backend: app.
- [x] Empty unplanned column: "Every candidate fits today." — verified on Rust backend: not observed on a 300-task vault (copy unchanged).
- [x] Held panel replaces the unplanned column (320pt) while it owns the keys: "HELD" label with count, cards with title, action label (`swap` / `defer`) and cost line (`no swap fits — defer`, `fits without displacing`, `displaces N min`); selected card has accent border and selected fill. — verified on Rust backend: app (`defer` / "no swap fits — defer"), ffi.
- [x] Empty held panel: "Nothing held. Urgent arrivals wait here." — verified on Rust backend: ffi (held count 0); copy unchanged.
- [x] Swap preview box under the held cards: "Swap into <block label>" (or "an open block"), "Frees N min" / "fits without displacing", each displaced task with `N min → <next block label | no fit>`, and the hint "s confirm swap · esc cancel". — verified on Rust backend: shell (preview text built in Rust: `day_preview_text`), ffi; not observed in the app because the run was at 23:20, when no block today can take a swap ("no swap fits today; defer instead" observed instead).
- [x] Footer legend (wrapping, 10.5pt faint, top border): the 12 Day hints, or the 5 held hints while the held panel is focused. — verified on Rust backend: app (both legends).
- [x] Light and dark appearance (Paper & Ink tokens). — verified on Rust backend: app.
- [x] Titles render inline markdown through the shared `InlineMarkdownText` (`Shared/Markdown`), from Rust-parsed `title_spans` — verified on Rust backend: app ("Fix the **outage**" shows bold).
- [~] (SwiftUI addition) the timeline scrolls the selected block into view (wired with ScrollViewReader; not observed, the gallery window fits every block).

## Keys (normal mode, `day_key_for(false, …)`)

- [x] `a` accept the whole proposal. — verified on Rust backend: app, ffi.
- [x] `↵` accept the selected block's proposal. — verified on Rust backend: ffi path shared with `a` (`Command::AcceptBlock`); not driven in the app.
- [x] `]` / `↓` next block, `[` / `↑` previous block; clamped; the task cursor restarts on the new block's first planned task. — verified on Rust backend: app (`]`).
- [x] `j` / `k` move the task cursor inside the selected block, clamped; no cursor on an empty or proposal-only block. — verified on Rust backend: app.
- [x] `u` unplan the highlighted task; the block stays and the cursor takes the row that moved into its place. — verified on Rust backend: app (cursor took the row that moved into its place), ffi.
- [x] `t` cycle kind Deep → Reactive → Admin. — verified on Rust backend: app, ffi.
- [x] `c` toggle Committed / Flexible. — verified on Rust backend: app, ffi.
- [x] `n` new 60-minute Admin Flexible block at the first free hour (07:00–21:00) and select it; "no free 60-minute slot left today" when none. — verified on Rust backend: app (08:00–09:00 created and selected), ffi.
- [x] `d` delete the selected block; refused with "could not delete the block: a block with planned tasks cannot be deleted" when it holds planned work; the selection takes the block that moved into its place (or the previous last). — verified on Rust backend: app (empty block deleted, next block selected; refusal text), ffi.
- [x] `h` open (and focus) the held panel, selecting the first item; again closes it. — verified on Rust backend: app, ffi.
- [x] `esc` leaves the Day screen (`DayAction.leave` → shell shows the list). — verified on Rust backend: shell, ffi (shell mode becomes List).
- [x] Only navigation keys accept auto-repeat (`accepts_repeat`); other repeats are swallowed. — verified on Rust backend: Swift routing (swift test); unchanged.
- [x] Keys with ⌘ / ⌃ / ⌥ pass through to the shell (⌘1 list is a shell menu shortcut). — verified on Rust backend: Swift routing (swift test); unchanged.

## Keys (held panel focused, `day_key_for(true, …)`)

- [x] `j` / `↓`, `k` / `↑` move the held selection, clamped; moving closes an open preview. — verified on Rust backend: ffi.
- [x] `s` opens the swap preview; a second `s` confirms; "no swap fits today; defer instead" when nothing fits. — verified on Rust backend: shell (preview, confirm), ffi, app (the "no swap fits" refusal).
- [x] `f` defer to the next fitting block (today, else tomorrow); notice "no compatible block today or tomorrow; left unplanned" when neither fits. — verified on Rust backend: app (`f` then `x`: held 3 → 1; the defer re-flowed the flexible blocks), shell, ffi.
- [x] `x` dismiss without changing the plan. — verified on Rust backend: app, shell, ffi (task stays unplanned).
- [x] `d`, `t`, `u`, `c` do nothing while the held panel owns the keys. — verified on Rust backend: view-model rule; not re-driven.
- [x] `h` closes the panel. — verified on Rust backend: ffi.
- [x] `esc` cancels the preview first, then closes the panel, then leaves. — verified on Rust backend: ffi.
- [x] A failed resolution keeps the item and its selection, clears the preview and shows "could not resolve the held item: …". — verified on Rust backend: view-model rule (`resolve_held` error path); not reproducible from the UI.

## Dates, templates, refusals

- [x] Opening today follows today (`follows_today`); opening another date pins it. — verified on Rust backend: ffi, shell.
- [x] Opening an empty today/future date materialises its weekday template once (Mon–Fri: 09–11 Deep Committed, 11–12 Reactive Flexible, 13–15 Deep Committed, 15–17 Admin Flexible; weekend empty); past dates never materialise. — verified on Rust backend: ffi (next Monday gets the four weekday blocks, next Saturday none, yesterday none), shell (Friday/Saturday/Monday/Thursday), app (today Friday materialised at startup).
- [x] A template failure surfaces as "could not create {date}'s template blocks: …" in the notice banner. — verified on Rust backend: shell (`a_partial_template_failure_reports_a_notice_and_keeps_the_created_block`); `day_open` returns it as `Refused`.
- [x] Past dates are read-only: every write key shows "past dates are read-only; nothing was changed"; navigation still works. — verified on Rust backend: ffi (six write keys refused, `]` allowed), shell.
- [x] Failed writes show "<action>: <error>" and change nothing. — verified on Rust backend: app (delete refusal).
- [x] A refresh keeps the block selection by id, else by index; drops the swap preview; clears the notice. — verified on Rust backend: ffi (`day_refresh` clears the notice), view-model tests.
- [x] Midnight: a following view reopens the new today, a pinned one stays — verified on Rust backend: shell (`a_following_day_view_advances_across_two_midnights`, `a_pinned_day_view_survives_two_midnights`, `a_midnight_wake_refreshes_day_after_an_expired_item_defers`). The app's wake tick refreshes `TallyCore`, whose `revision` makes the Day screen re-read its snapshot; not observed across a real midnight.
- [x] Startup template notice shown on first open — verified on Rust backend: shell (`opening_an_occupied_day_shows_the_startup_template_notice_once`, `only_a_successful_materialisation_clears_a_stale_startup_notice`). `show_day_at` applies it in Rust; `setNotice` stays for callers.
- [x] Held expiry runs on each wake tick and rebuilds the Day view — verified on Rust backend: shell (`the_wake_tick_expires_held_items_whose_deadline_passed`).
- [x] A Day write rebuilds the list rows and sidebar counts (`Shell::handle_day`), and the app calls `TallyCore.dataChanged()` — verified on Rust backend: shell (`a_write_refreshes_the_list_and_a_past_date_refuses_it`).

## Mouse

- [~] Rows (block items, unplanned, held, preview) are drag sources carrying the shared `TaskList.DraggedTask` (`UTType.tallyTask`, swift test); the drop targets live in the sidebar, which is not wired in the dev-screen root yet, so a drop was not observed.
- GPUI has no click handlers on the Day screen; none added.

## Wave 4 QA: verified end to end (2026-12-04)

The whole app (`apps/macos/App`, debug build, Rust release library) on seeded dev
vaults, driven in process by `TALLY_DEV_DRIVE` (`Core/DevDriver.swift`: queued
CGEvent keys posted to the app's own pid, in-process clicks, menu items,
screenshots). Report: `docs/superpowers/handover/2026-12-04-swiftui-qa.md`.
- [x] After completing a Today task in the list, Day's "Not planned" count went 265 → 264 and the sidebar counts followed.
- [x] Undo and redo from Day (⌘Z / ⇧⌘Z) reverse a list completion; the notice reads "undid: complete task".
- [x] Fixed: after the management panel closed over Day, Day's keys (esc included) were dead until a click; it now takes the keyboard back.
- [x] esc returns to the list; ⌘2–⌘6 clear the notice and ⌘1 keeps it (shell rule).

# Parity checklist: the list column

Spec: `crates/tally-app/src/ui/task_list.rs` (list panel, header, search,
composer, rows, headings, notice, empty state, menus, keys), `ui/markdown.rs`
(inline title runs), `ui/drag_preview.rs`, `crates/tally-viewmodel/src/drag.rs`,
`crates/tally-viewmodel/src/view_model.rs` (`TaskListViewModel`) and the GPUI
tests in `task_list.rs` and `app.rs`. SwiftUI code:
`apps/macos/TallyUI/Sources/TallyUI/Screens/List/` and `Shared/Markdown/`.

Legend: `[x]` observed working. How: **G** in the gallery on the mock
(screenshots, or synthetic CGEvent keys and in-process NSEvent clicks, see
`ListBench.swift`); **T** `swift test`. `[ ]` not observed, with the reason.
**Shell**, **Details**, **Management** and **Rust** mark work that belongs to
another owner. For those items the list raises the intent.

Observed 2026-12-04 on macOS 27.2 with the debug and release gallery builds.

**Wave 3: verified on Rust backend.** **R** marks an item re-observed in the real app
(`apps/macos/App`, `TALLY_DEV_SCREEN=list` on a seeded dev vault, driven by the same
autopilot via `ListDevPilot` and screenshotted in light and dark), and **RT** an item
covered by Rust tests of the moved logic (`crates/tally-shell/src/screens/list_tests.rs`)
or of the bridge (`crates/tally-ffi/src/screens/list_tests.rs`). Items without either
mark were not re-checked against Rust; the reason is given where it matters.

## Layout and look

- [x] The column sits below the 36 pt title strip, which the shell adds once (the screen adds none of its own; until 2026-12-05 both did, leaving 72 pt). Top to bottom: header, search line, picker (when open), notice (when set), rows or the empty state, composer, footer. **G** **R**
- [x] Header: an uppercase date kicker (`long_date(today)`, sent by the backend as `todayLabel`) over a 38pt medium serif title. **G** **R** (`format_weekday_date`, e.g. "FRIDAY, 4. DECEMBER 2026")
- [x] The title names the filter: "All tasks", "Inbox", "Today", "Waiting". A project view shows the project's name. **G T** **R** **RT**
- [x] Header right: "{n} open task(s)" or "No open tasks", then the "+ New task" pill and the WIP meter. The count is of visual slots, headings included, as in GPUI. **G T** **R**
- [x] "+ New task" focuses the composer. **G** (click)
- [x] WIP meter: `WIP`, −, `started / cap`, +. Each step calls `adjust_wip_cap(±1)`. The cap clamps to 1…32 (no write at the ends). A refused write shows "could not change the WIP cap: …". **G** (clicks 3→4→1) **T** (clamp, refusal) **R** **RT** (clamp, step)
- [x] Project header (project filter only): the name as the title, and the two header actions, + (Add section) and archive. Also requested by the plan: the folder name after the date kicker (not in GPUI). The project icon and colour dot are not repeated before the title (user request, 2026-12-05); they stay in the sidebar. **G** **R** **RT** (colour, icon, folder from `list_project_header`)
- [x] Right-click on the project title opens the project menu. **G**
- [x] Rows are 44 pt, an inset 8 pt pill (radius 6) with a 1 pt gap. Selection draws a wash and a 2×26 pt sage rule. Hover draws a wash when the row is not selected. **G** (hover only in code: synthetic events do not move the pointer) **R**
- [x] Row content: the rule, a 24 pt completion circle (15 pt ring: faint, sage when selected, filled sage on hover), a 6 pt priority dot (P1–P4 colours), the title, and the meta right-aligned. **G** **R**
- [x] Meta drops the leading priority label (`row_meta`): "P2 · due 05/12 · Work" shows as "due 05/12 · Work". **T G** **R**
- [x] Selected row: title in `selectedText`, meta in `selectedText` at 0.7 alpha. **G** **R**
- [x] Inline markdown in titles: bold, italic, `code` (Menlo on the hover tint), ~~strike~~, links (accent and underline; titles never carry targets, notes do). The same renderer serves SwiftUI (`InlineMarkdownText`) and AppKit (`nsAttributedString`). **G T**
- [x] Section headings appear only in a project view, each anchored before its first task. A heading shows a 14 pt icon (or a 14 pt gap), the uppercase 10 pt semibold muted name, and a hairline below. **G** **R** **RT** (section id crosses the bridge)
- [x] Clicking a heading raises `changeIcon(.section(id))`. **G** (Management builds the icon picker.)
- [x] Notice banner: danger text on the danger background, 12 pt, gutter padding. **G** (light and dark) **R** (light and dark)
- [x] Empty state: "Nothing open" / "Press ⌥Space anywhere, or type a task below." While searching: "Nothing matches" / "Try a shorter search, or clear it with esc." **G**
- [x] Footer hints: "j / k or ↑ ↓ move", "space start", "↵ complete", "s snooze", "x drop", "tab triage", "⌘K search". **G** **R**
- [x] Search line: a "⌘K" label, the "Search tasks…" placeholder, and "esc clears" while focused. At rest it is bare text with a hover wash; with the caret it is a raised surface with a sage border. The text does not move between the two. **G** **R**
- [x] Composer: "+" and "New task…", in the same field frame as search. **G** **R**
- [x] Light and dark appearances. **G** (screenshots of every state above in both) **R** (`TALLY_DEV_APPEARANCE`)
- [x] The list column dims while a task is dragged (`dim_drag_surface`). **G** (The Shell dims its own areas.)
- [ ] The completion strike over a struck (`~~`) title, and very long titles that truncate under a long meta, were not looked at. Low risk: same layout code as the spike.

## Keys (the list owns the keyboard: `on_key_down`, `apply`)

- [x] ↑/k and ↓/j move the selection. ↓ and ↑ accept auto-repeat. With nothing selected, the first move lands on the near end (`move_by`). **G T** **R** **RT**
- [x] ↵ completes the selected row with the ink strike (no search focus, no Reduce Motion): `begin_complete`, the cursor moves on at once, and `finish_completion` commits after 460 ms. A run of ↵ completes a run of tasks. **G T** **R** **RT**
- [x] With Reduce Motion, ↵ goes through `handle_key_in_mode(Enter)` and completes at once. **G** (`TALLY_REDUCE_MOTION=1`) **T** **RT**
- [x] space starts the task (`Start`). A waiting task gives "could not start the task: cannot start a task in the waiting state". At the cap: "…: cannot start another task: N already started, cap is C". **G** (waiting refusal, a start to 3/3) **T** (cap) **R** **RT** (waiting refusal)
- [x] s snoozes to tomorrow. A waiting task gives exactly "waiting tasks keep their chase date" (R18). Other errors give "could not snooze the task: …". Success clears the notice. **G** (waiting wording) **T** **R** **RT** (exact R18 wording)
- [x] x drops the selected task. **T** **R** **RT**
- [x] d opens the delegate picker for an Inbox or Active task. Refusals: "select a task first", "that task is already waiting on someone", "cannot delegate a task in the … state", "add someone in People". **G** (picker; "select a task first" on the empty list) **T** **R** **RT** (every refusal)
- [x] The destructive keys (↵, s, space, x, d) ignore auto-repeat. **T** (synthetic repeats are not delivered to the gallery, see Performance)
- [x] n focuses the composer. While search is focused, n types into the field. **G T** **R**
- [x] ⌘K focuses search, from the list or from search. With the composer focused, ⌘K does nothing, as in GPUI. **G T** **R** **RT**
- [x] esc in search clears the query and returns focus to the list (`ClearSearch`). **G T** **R** **RT**
- [x] ↵ in search returns focus to the list without completing (R26, `FocusList`). **G T** **RT**
- [x] ↑/↓ while searching still move the list selection. **G T**
- [x] Typing in search refreshes the rows (`query` → `refresh`) and clears the notice. **G T** **R** **RT**
- [x] esc in the composer clears it and returns to the list. ↵ files the line and keeps the caret for the next one. An idle field (blank, or IME composing) does nothing. **G T** **R**
- [ ] A held ↵ in the composer files once (`phase == .down` only). The code path was not observed: synthetic auto-repeat is not delivered.
- [x] The composer files into the viewed project (`CaptureIn`), otherwise it makes a plain capture. It clears even on a refusal, which shows "could not capture the task: …". **G** (project capture shows in the view) **T** **R** **RT**
- [x] tab raises `toggleTriage` (fresh presses only). **G T** (The Shell switches modes.)
- [x] ? raises `toggleShortcuts`. **G T** (The Shell shows the sheet.)
- [x] With the delegate picker open: esc cancels, ↵ confirms (not on repeat), ↑/↓ move (clamped), backspace edits, and typed characters filter (the highlight resets to 0). A delegation refreshes the rows and closes the picker. A refusal shows "could not delegate the task: …". **G T** **R** (esc) **RT** (filter, clamp, confirm, Waiting rebuilt)
- [x] The picker shows "Person: {query} · chase {date}", "No matches." when nothing matches, and at most 8 people windowed around the highlight. **G** (title and rows) The 8-row window is code only: the mock has 4 people. **R** (chase date from Rust)
- [x] Ctrl- and Option-letter combinations pass through instead of acting. This is a deliberate tightening: GPUI matched the bare key name, so ⌃S snoozed. **T**
- [x] Every plain key and list action clears the app-wide undo notice and raises `clearAppNotice`. **T** **RT** (every shell call clears `Shell::notice`)
- [x] Focus is never pulled back to the list (the spike's `.defaultFocus` bug): `n` and ⌘K reach the fields, and focus that leaves the column is recorded, not reclaimed. **G**
- [ ] Real Japanese and Pinyin IME in the search field and composer. ↵ and esc pass to the input method while it has marked text (`fieldIsComposing`), but only a person can check this.

## Mouse

- [x] Clicking a row selects it and gives the list the keyboard (search loses focus). **G** **R**
- [x] Double-click raises `openDetails(taskID)`. **G** (Details builds the modal.)
- [x] Clicking the circle completes with the animation and leaves the cursor where it is. With Reduce Motion it completes at once through `act_on_task(Complete)`. **G T** **R**
- [ ] A click that only activates a background window does not complete the task (the circle refuses first mouse). Not observed: it needs a real second app in front.
- [x] Right-click on a row opens the task menu: the title (inline markdown, faint), "Open details…", —, "Complete", "Due today", "Priority" (P1–P4, the current one checked), —, "Snooze to tomorrow", "Drop". **G** **R**
- [x] Task menu actions dispatch through `act_on_task` and refresh. Complete animates. **T** **RT**
- [x] Project menu, on the project title and (through `ProjectContextMenu`) on the Shell's sidebar rows: "Rename…", "Change icon…", "Colour" (7 colours, current one checked, and "none"), —, "Add section…", "Archive…". **G** (header and stand-in sidebar)
- [x] Colour choices dispatch `SetProjectColor` (`setProjectColor`). Rename, Change icon, Add section and Archive raise intents. **T G** (header actions) **RT**
- [x] Dragging a row starts a drag with payload `TaskList.DraggedTask` (UTType `dev.tally.task`, JSON) and a pill preview with the inline-markdown title. The column dims. **G** (the session starts; the preview is drawn by the window server and does not show in window captures)
- [ ] An end-to-end drop onto a sidebar row was not observed. A drag session follows the real pointer, and the test rules do not allow moving it. Covered instead: SwiftUI's `dropDestination` decodes the drag source's payload through an item provider, and `model.drop` behaves correctly. **T**
- [x] Drops follow `drop_command`. Dropping on Inbox from a project shows "Removed from {project}; still open under All". An archived project refuses with its message. Dropping where the task already is does nothing. **T** **RT** (previous project's name, archived refusal, no-op)
- [x] Only Project and Inbox accept drops (`drop_target`): pass nil to `taskDropDestination` for other rows. **G** (stand-in sidebar)

## State and refresh

- [x] Selection survives a refresh while the row is visible, else moves to the row that took its place (`selection_after_refresh`). A filter change clears it. **T G** **R** (after esc in search) **RT**
- [x] The selected slot (headings counted) is revealed, centred only when it was out of view (`ScrollStrategy::Center`). **G**
- [x] Completing rows keep their slot while the strike plays. A cell reused mid-animation picks up in step. **G** (strike captured mid-animation)
- [x] Undo during the animation: the Shell calls `model.flushCompletions()` first, and the late timer does not complete twice. **T** **RT** (`undo_commits_an_animating_completion_first_then_reverses_it`, flush)
- [x] A mode switch closes the delegate picker: the Shell calls `model.closeDelegatePicker()`. **T** **RT** (`list_close_delegate_picker`)
- [x] `editingText` (search, composer or picker) gates undo and redo for the Shell. **T**
- [x] Reduce Motion is read from `accessibilityReduceMotion`. **G** (env override) **T**
- [ ] VoiceOver: rows are accessibility rows with title and meta labels, but nothing was checked with VoiceOver.

## Performance (50,000 mock rows, release build)

Main-thread time per key, from dispatch to the end of the run-loop turn, at load 4–12:

- [x] NSTableView with AppKit cells: ↓ step p50 1.7–3.6 ms, p95 3.9–11.6 ms, max 15–18 ms over 300-press runs. The 10 completion keys: p50 2.2 ms, p95 9.9 ms. **G**
- [x] SwiftUI `List` re-checked. Laid out so rows read the selection themselves: ↓ p50 8.5–8.7 ms, p95 10.8–10.9 ms (meets the bar). Any change to the row set (completion commit, first search keystroke) blocks for 1.2–2.1 s while it diffs 50,000 identities. Laid out naively: 1.87 s per ↓. Verdict: keep the NSTableView. **G**
- Note: search typing at 50k costs about 78 ms per key in the gallery. That is the mock's own refresh (filter and sort 50k rows in Swift); with the real backend it is Rust's refresh plus the bridge (spike: about 21 ms).

## Performance on the Rust backend (50,000 seeded tasks, release app)

Measured 2026-12-04 with `TALLY_DEV_SEED=50000`, `TALLY_LIST_TRACE=1` and the
autopilot. **Caveat:** the machine ran several parallel agents' release builds
(load average 65–95), so every figure is inflated; treat them as upper bounds.

- [x] Held ↓ (200 presses at ~30/s): main thread per key p50 4.1 ms, p95 14.7 ms, max 43.7 ms. Each press is two worker hops (`list_handle_key`, `list_snapshot`); no rows cross. **R**
- [ ] Completion commit (`list_finish_completion`): 600–1450 ms per commit under that load, then 30–55 ms to apply the 50k-row order. It runs `refresh_all_screens` (list, triage, day, calendar, focus, overview, waiting) after the store write, exactly as GPUI did. The key presses themselves stay at p50 5 ms. Too slow while held keys queue behind it; see the async note in the wave 3 report. Split in Rust (`phases_of_a_completion_at_50k`, same load): store write ~15 %, list refresh ~20 %, the other six screens' refreshes ~65 %. Inside the worker a held ↓ costs nothing measurable (`held_down_at_50k`: key + snapshot 0.09 ms over the bridge), so the 4 ms p50 above is Swift and scheduling.
- [ ] Search typing: 44–250 ms per keystroke in `list_set_query` (the first letters match most rows), 7 keys p50 99 ms. Rust refresh dominated.
- [ ] Sidebar switching (`handleSidebar`): 70–410 ms per switch.

## Not in this screen

- Sidebar, sidebar resize, drag strip, window chrome, menus, shortcuts sheet, undo/redo actions: **Shell**.
- Details modal: **Details**. Management panel, icon picker, archive confirm, rename, add section: **Management**.
- Triage, Day, Calendar, Focus, Overview and Waiting keys in `on_key_down`: their screens.

## Wave 4 QA: verified end to end (2026-12-04)

The whole app (`apps/macos/App`, debug build, Rust release library) on seeded dev
vaults, driven in process by `TALLY_DEV_DRIVE` (`Core/DevDriver.swift`: queued
CGEvent keys posted to the app's own pid, in-process clicks, menu items,
screenshots). Report: `docs/superpowers/handover/2026-12-04-swiftui-qa.md`.

- [x] Launch: the list has the keyboard with no click; ↓ moves at once.
- [x] `n` puts the caret in the composer and ⌘K in search (the spike bug stays
  fixed); esc in either returns the keyboard to the list.
- [x] Double-click and the row menu's "Open details…" open the modal.
- [x] Completion, capture, drop (x) and delegation update the sidebar counts.
- [x] Drop onto a project / Inbox through the sidebar's drop path
  (`dropTask`): Home 53 → 54; Inbox from a project posts "Removed from Home;
  still open under All". An inbox task dropped on a project stays in Inbox
  (AssignProject only, as in GPUI).
- [ ] A real drag: synthetic mouse events posted to the process do not start
  an AppKit drag session (it follows the real pointer), so the drag itself
  still needs a person.
- [x] Fixed: Tab in the composer switched to Triage (GPUI's composer kept
  it). A local key monitor keeps Tab in the composer while it has the caret.
- [x] Fixed: after the details or management modal closed, the list had no
  first responder and ↓ did nothing until a click.
- [x] Fixed: rows were invisible to VoiceOver (layer-drawn cells): now
  buttons labelled "title, priority, meta" with Complete and Open details…
  actions. The WIP stepper labels are now in the PT_BR catalog.
- [x] 50k rows (debug Swift, release Rust, load 1.4–3.5): held ↓ 200 presses
  p50 0.5 ms, p95 2.1–2.5 ms, max 12–16 ms main thread per key.
  `finishCompletion` 219–234 ms plus 28–31 ms to apply the snapshot; search
  `setQuery` 17–50 ms per keystroke; sidebar switch 52–75 ms.

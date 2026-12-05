# Parity: task details modal

The source is the GPUI code: `crates/tally-app/src/ui/details.rs` (the
`DetailsEditor` and `details_modal`), the details half of
`crates/tally-app/src/ui/task_list.rs` (`open_details`, `close_details`,
`save_details`, `delegate_details`, `on_details_key`,
`on_details_navigation_key`, `dismiss_details_popovers`),
`crates/tally-viewmodel/src/details.rs` (`DetailsDraft`) and
`crates/tally-app/src/ui/markdown.rs` (`notes_view`). The tests are the
editor tests in `details.rs` and the details tests in `app.rs`.

SwiftUI version: `apps/macos/TallyUI/Sources/TallyUI/Screens/Details/`.

Legend: `[x]` seen working in the gallery (screenshots, or synthetic key and
click scripts with `expect:` checks, see `DetailsGalleryScript.swift`); `[t]`
covered by `swift test` (`DetailsEditorTests`, `DetailsMockBackendTests`);
`[ ]` not done, with the reason. "List agent" and "wave 2/3" mark work that
belongs elsewhere.

**Wave 3 (Rust backend).** `[R]` marks an item verified on the Rust backend:
the real app (`apps/macos/App`) over a seeded dev vault
(`TALLY_DEV_VAULT_DIR=$(mktemp -d) TALLY_DEV_SEED=300 TALLY_DEV_DETAILS=first`,
debug builds only), driven by `TALLY_DETAILS_SCRIPT` with synthetic key
events posted to the process and `expect:` checks, screenshots in light and
dark; or by the Rust tests in `crates/tally-shell/src/screens/details_tests.rs`
(`[Rt]`, shell rules) and `crates/tally-ffi/src/screens/details_tests.rs`
(`[Rt]`, the bridge calls the adapter makes). Every bridge call of
`DetailsBackend` now runs on Rust (`DetailsAdapter.swift`).

## Opening and closing

- [x] Double-clicking a list row, or the row menu's "Open details…", opens the
  modal. Verified end to end (wave 4 QA): a double-click on a row and the row
  menu's item both open it over the shell. List and App agents: on `openDetails(id)` the root calls
  `DetailsIntegration.makeOverlay(core:taskID:onClose:)` (nil for a missing
  task, a no-op `[Rt]`) and shows it over the whole window. The dev screen's
  double-click opens it `[R]`.
- [x] Opening clears the app notice `[Rt]` (`Shell::open_details`, called by
  `makeOverlay`). Search and composer focus: List agent.
- [x] Undo and redo are off while the modal is open (`editing_text`). Verified end
  to end (wave 4 QA): ⌘Z with the modal open left the journal alone (the
  title field undid its own typing).
- [x] The modal opens with the title focused and its whole text selected `[R]`
  (typing replaced the title).
- [x] Cancel, esc (with nothing else open) and a click on the dim backdrop close
  without saving (`details_backdrop_closes_but_clicking_inside_does_not`) `[R]`:
  a click inside at (500, 300) kept it open, a click at (20, 150) closed it.
- [x] A click inside the modal does not close it `[R]`.
- [x] Save (button) and ⌘↵ save `[R]`. An unchanged draft closes without saving
  `[t]` `[R]` (⌘↵ on an untouched draft closed, nothing dispatched `[Rt]`).
- [x] After a save or delegate Rust rebuilds the rows and Waiting and drops the
  list notice `[Rt]`; the overlay then calls `core.refresh()` so every screen
  re-reads `[R]` (the renamed row showed in the list behind). Revealing the
  selection: List agent.

## Layout and look

- [x] A dim backdrop (black at 0xAA alpha) over the window, the modal centred.
- [x] Window 900 pt or wider: an 800 pt modal with two columns (document, and a
  270 pt properties column 30 pt lower, 32 pt apart). Narrower: 560 pt, one
  column, 20 pt gap (screenshots at 1040 and 780/800 pt).
- [ ] Under 520 pt: 18 pt side padding instead of 28. Coded, not seen: the
  gallery window's minimum width is 760 pt.
- [x] At most 95% of the window each way; 12 pt corners, border, surface colour, floating shadow.
- [x] The body scrolls on its own and follows the keyboard's field; the footer
  stays put. (GPUI drew its own draggable scrollbar; the native one replaces it.)
- [x] Breadcrumb: `Project / Section · State`, `Project · State`, or
  `Task details · State`; it follows the draft `[t]`.
- [x] Title: 26 pt serif, a sage rule under it only while focused.
- [x] A 1 pt rule between title and notes.
- [x] Notes: 13.5 pt, nine lines high, plain paper; a background wash while focused.
- [x] Groups Dates, Organization, Assignment with uppercase labels and rules between.
- [x] Property rows: 12 pt icon (the shared `TallyIcon`; the Shell agent swaps
  in Tabler) and 11 pt muted label, value beneath at 12.5 pt; clear border so
  the focus ring doesn't shift them.
- [x] Picker rows: value or italic muted placeholder (`No project`, `No section`,
  `Delegate…`), ▾ or ▴ while open; hover wash, selected wash while open, sage
  ring while focused.
- [x] Date rows: editable text (`due…`, `by…`) and a ▾/▴ toggle; selected wash
  while focused or open.
- [x] Priority: four chips, coloured dot and digit; chosen one washed and
  semibold; sage ring on the row while focused.
- [x] Person row for Waiting, Done or Dropped: read-only, assignee or `—`, muted, no arrow.
- [x] Footer: `⌘↵ to save · esc to close`, quiet Cancel, filled Save.
- [x] Inline error banner under the columns until the next edit.
- [x] Light and dark (screenshots).
- [ ] The I-beam cursor over the rendered title and notes: not ported (needs
  `NSCursor` or macOS 15's `pointerStyle`).

## Title and notes rendering

- [x] An unfocused title renders inline markdown (bold, italic, code, strike) in
  the serif face, one truncated line, from the unsaved draft. Empty shows `Task title`.
- [x] Clicking the rendered title edits the raw text, caret at the end.
- [x] Unfocused notes render as blocks: paragraphs, headings 1–3 at 20/18/16.5 pt
  bold, code blocks on the hover tint in Menlo, quotes with a left rule in muted
  text, bullet, numbered and task lists (☐ ☑), tables with a header row, rules.
  Empty shows `Add notes…`.
- [x] Rendered notes scroll inside the nine-line box.
- [x] Clicking rendered notes edits the raw text.
- [x] Clicking a link in rendered notes opens it without entering edit mode
  (the gallery logs "Would open …"); only http, https and mailto open `[t]`.
- [x] Parsing is the backend's (`parseTitle`, `parseNotes`): Rust's
  `parse_title`/`parse_notes` in the real app; the mock has a small parser `[t]`.

## Keyboard (`the_details_modal_is_fully_keyboard_driven`)

- [x] The GPUI test's whole sequence, on the gallery with real key events:
  Tab Tab → Due; ↓ → Enter picks tomorrow; Tab Tab → Project; ↵ opens, esc
  closes the picker and keeps the modal; Tab×3 → Priority; 1, → → gives P3; Tab
  wraps to the title with its text intact `[t]`. `[R]`: the same sequence on
  the Rust backend, 13 of 13 checks (the seeded task had a due date, so ↓ → ↵
  moved it one day from the parsed date rather than from today).
- [x] Tab and ⇧Tab cycle all eight fields and wrap `[t]`; Person is skipped
  unless the task is Inbox or Active `[t]`.
- [x] Tab closes an open calendar. Held Tab and held ↵ do not repeat `[t]`.
- [x] ↵ in the title moves to Notes; ↵ in Due and Deadline alternates; ↵ in
  Notes inserts a newline.
- [x] ↓ in a date field opens the grid on the parsed date, or today.
- [x] With the grid open: ←/→ a day, ↑/↓ a week, Page Up/Down a month, turning the
  month `[t]`; ↵ picks the day and closes; esc closes only the grid.
- [x] Typing in a date field re-centres the grid on the parsed text `[t]`.
- [x] ↵ or Space on Project, Section or Person opens its picker.
- [x] ↓ or ↑ also opens it (like a native pop-up button, and like ↓ on the
  date fields), not on auto-repeat. Typing a character on the closed row opens
  it filtered by that character; until the filter field takes the keyboard the
  editor appends further characters itself (`hasTextResponder`), so fast typing
  is not lost. The open picker highlights the current value. A non-empty filter
  highlights its first match, past `No project`/`No section`, so `ho` ↵ picks
  Home. While a drop-down row is focused the footer reads "space or ↓ to choose
  · type to filter", and "↑↓ move · ↵ select" while its picker is open.
  (Additions on request, 2026-12-05; GPUI opened only on ↵/Space and swallowed
  typing.) `[t]` *verified in the app: Tab×4, `ho`, ↵ → Home; Tab, ↓↓ ↵ →
  Errands*
- [x] Priority: 1–4 choose; ←/↑ towards P1, →/↓ towards P4, stopping at the ends.
- [x] Rows swallow text keys (typing `e` on Priority leaves the title alone).
- [x] ⌘↵ saves from any field.
- [x] esc: the picker if open, else the calendar, else the modal.
- [x] Native editing keys (⌘←, ⌥←, ⌥⇧→, ⌘A) reach the fields: modified arrows
  and ⌘ chords are never taken by the modal `[t]`.
- [x] Focusing a field by click or keyboard puts the caret at the end. Deviation:
  GPUI's Tab restored a field's previous caret (the end, unless moved earlier).

## Pickers

- [x] Project: `No project`, then non-archived projects containing the filter
  (lowercase), sorted by name `[t]` `[Rt]` `[R]` (screenshot of the seeded
  projects). An archived project leaves the picker but keeps its name on the
  row and breadcrumb `[Rt]`.
- [x] Section: `No section`, then the project's sections by position `[t]`.
- [x] Person: people containing the filter, sorted by name; header
  `Person: <filter> · chase <date>` with the default chase date `[t]`.
- [x] Header `Project: <filter>` / `Section: <filter>`; at most eight rows around
  the highlight; `No matches.` when empty.
- [x] An open picker owns the keyboard: ↑/↓ move (clamped), ↵ confirms, esc
  closes and keeps the modal, typing filters and resets the highlight,
  Backspace deletes, Tab does nothing.
- [x] The filter is a real text field holding the first responder, so input
  methods compose in it: with marked text, ↵ goes to the input method and the
  picker stays open. (Better than GPUI's hand-fed filter.)
- [x] ⌘↵ with a picker open only confirms the picker; nothing is saved `[t]`.
- [x] A new project clears the section; `No project` clears both `[t]`.
- [x] `No section` clears only the section `[t]`.
- [x] Section without a project refuses: `pick a project first`.
- [x] Person with no people refuses: `add someone in People`. Now Rust's rule
  (`Shell::open_details_person_picker`, via `DetailsBackend.personPickerRefusal`) `[Rt]`.
- [x] Clicking a picker's row again closes it; another row's picker replaces it.
- [x] Closing a picker leaves the draft untouched `[t]`.
- [x] Clicking a picker row chooses and confirms it.
- [x] Popovers are 250 pt wide, the right half of a pair (Deadline, Section)
  opens leftwards, they draw over the modal unclipped and open upwards when
  there is no room below (height estimated, not measured).

## Calendar

- [x] Month title from the backend, ‹ ›, M T W T F S S, a six-week Monday-first grid `[t]`.
  `[R]` in pt-BR: `dezembro de 2026` from `locale::format_month_year`. The
  weekday initials stay English, as GPUI hard-coded them.
- [x] Outside days faint, selected day washed, keyboard day ringed, hover wash.
- [x] Clicking a day sets the field to the numeric date and closes the grid `[t]`.
- [x] Clicking a date's text opens its grid (also when the field already has
  the focus); its arrow toggles; the other arrow switches `[t]`.
- [x] A picked date is kept exactly while its formatted text still shows `[t]`
  `[Rt]` (a picked 1950-12-18 saved as 1950, not 2050).

## Mouse dismissal (`clicking_elsewhere_in_details_closes_an_open_picker_but_keeps_the_modal`)

- [x] A click in the modal outside a trigger or popover closes an open picker or
  calendar, keeps the modal, and leaves the focused field focused. `[R]`:
  project picker open, a click on the footer hint closed it, the modal stayed
  and Project kept the focus.
- [x] Clicking a trigger toggles it; clicks inside a popover keep it open.
- [x] A priority chip click closes an open picker and sets the priority.

## Save, validation and delegation

- [x] Save builds the draft: trimmed text, dates parsed against today, the
  picked date kept, project, section, priority (mock `[t]`; the real rules are
  `DetailsDraft::command`, `[Rt]` through `Shell::save_details`).
- [x] Refusals stay on the modal: `a task title is required`, the grapheme
  limits `[t]`, `“{}” is not a date`, `the due date is after the deadline`, and
  dispatch errors `[t]` `[Rt]`. `[R]`: a seeded task whose due date fell after
  its deadline refused ⌘↵ with `the due date is after the deadline` (pt-BR:
  `a data é posterior ao prazo`), and `“18/12/26” não é uma data` in pt-BR.
- [x] Save (⌘↵ or the button) is refused while the field is composing.
- [x] Any edit, a field click, opening a picker or setting the priority clears the error.
- [x] Choosing a person delegates and closes: unchanged draft → Delegate only;
  changed → EditTask then Delegate; invalid → the error, no delegation `[t]`.
  Rust: `person_commands` and `Shell::delegate_details` with localized errors,
  rebuilding rows and Waiting `[Rt]`. `[R]`: Tab×6 → Person, ↵ listed the
  seeded people (Ana|Ben|Chloe|Dmitri|Ines), ↵ delegated and closed (dark mode).

## Date parsing, English and pt-BR (Rust backend)

- [x] English words against today: `tomorrow`, `next friday`, `dec 18`;
  `someday` refuses `[Rt]` `[R]` (`tomorrow` saved as today + 1).
- [x] The system short format round-trips (`details_format_date` then
  `details_parse_date`) `[Rt]`.
- [x] pt-BR (`-AppleLanguages "(pt-BR)" -AppleLocale pt_BR`, per-process
  arguments, no system change): fields show `18/12/2026`; typing `18/12/2026`
  re-centres the grid on 18 December and `31/12/2026` saved `[R]`; the strings
  are Portuguese (screenshot). The pt-BR short format has a four-digit year,
  so a typed `18/12/26` is refused, as in GPUI.
- [ ] Found, not fixed (outside this screen, same in GPUI): under a
  `dd.MM.yy` region, `parse_date("06.12.2")` returns 0002-12-04 instead of
  refusing, so deleting one digit of a date and saving files the task in year 2.
  Belongs to `tally_core::parse_date_input` / `tally_platform::locale::parse_date`.

## Not ported, on purpose

- GPUI's hand-drawn modal scrollbar: the native one replaces it.
- GPUI's own text engine (`TextFieldState`, the inert state for rows): native
  `TextField`/`TextEditor` replace it; rows never hold a text field.

## Wave 4 QA: verified end to end (2026-12-04)

The whole app (`apps/macos/App`, debug build, Rust release library) on seeded dev
vaults, driven in process by `TALLY_DEV_DRIVE` (`Core/DevDriver.swift`: queued
CGEvent keys posted to the app's own pid, in-process clicks, menu items,
screenshots). Report: `docs/superpowers/handover/2026-12-04-swiftui-qa.md`.

- [x] ⌘↵ saves and the list row shows the new title at once; ⌘Z then restores
  it ("undid: edit task") and ⇧⌘Z redoes it.
- [x] Delegating from the modal (Tab ×6 to Person, ↵, ↵) moves the task to
  Waiting: All/Inbox drop by one, the sidebar's Waiting count goes 12 → 13,
  and the Waiting filter lists it.
- [x] Fixed: closing the modal left no first responder, so ↓ did nothing
  until a click. The core now gives the list the keyboard back.
- [x] Fixed: opening details now repaints the shell, so the notice Rust
  cleared disappears.
- Seed-data note: some seeded tasks have a due date after their deadline, so
  ⌘↵ on them refuses with "the due date is after the deadline" (correct).

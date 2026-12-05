# Parity: management modal

Spec: `crates/tally-app/src/ui/management.rs` (rendering), `ManagementViewModel`
in `crates/tally-viewmodel/src/view_model.rs` (state and submit rules, plus its
tests), `TaskListView::{on_management_key, on_icon_picker_key, manage_edit,
apply_management, finish_management}` in `crates/tally-app/src/ui/task_list.rs`,
the sidebar entry points in `sidebar.rs`, the project menu colour row in
`task_list.rs`, and the GPUI tests in `app.rs`.

SwiftUI: `apps/macos/TallyUI/Sources/TallyUI/Screens/Management/`.
Gallery: `TALLY_GALLERY=management swift run TallyGallery`
(`TALLY_GALLERY_MANAGEMENT=projects|folders|sections|people|icons|confirm|section|rename`).

Legend: `[x]` observed working (gallery run, screenshot, synthetic keys, or
`swift test`); `[ ]` not yet, with the reason; `[~]` intentionally different, with why.
Items marked *(click)* were seen rendered in screenshots and their backend call
is covered by `swift test`; synthetic mouse events posted to the gallery's pid
did not reach the window, so the click itself was not driven mechanically.

## Verification (2026-12-04)

- `swift build`, `swift test` (22 management tests: the mock against the
  `ManagementViewModel` tests, key routing, click intents).
- Gallery screenshots, light and dark: projects, projects with a duplicate
  error, folder chooser, folders with the delete confirmation, folder rename,
  sections, people, archive confirmation, icon picker with a query and a
  selection on the second grid row.
- Synthetic `CGEvent` keys posted to the gallery: type + ↵ (duplicate refusal,
  then create, which closes and reports `created(project)`), ⌫ in the field,
  esc in the field (closes), esc in Sections (closes), auto-repeat esc ignored,
  ↵ / esc on the archive confirmation, esc cancelling a folder rename then
  closing, rename typing appends after the loaded name, icon picker typing, ⌫,
  arrows and ↵ assigning (snapshot traced with `TALLY_GALLERY_TRACE=1`).

## Wave 3: verified on the Rust backend (2026-12-04)

The app now runs the modal over `ManagementAdapter` (apps/macos/App/Sources/Tally/Adapters/)
on the bridge (`crates/tally-ffi/src/screens/management.rs`), with the real
Tabler catalog (`TablerManagementIconCatalog`). Evidence:

- Rust: `tally-viewmodel` management tests (bug fixes), `tally-shell`
  `screens/management_tests.rs` (lists, id-only renames, `ManagementEdit`
  dispatch and refusals, key side effects, Day/Triage close), `tally-ffi`
  `screens/management_tests.rs` (every export over a seeded dev vault).
- Dev runs: `TALLY_DEV_VAULT_DIR=$(mktemp -d) TALLY_DEV_SEED=300
  TALLY_DEV_MANAGEMENT=<projects|folders|people|sections|section|rename|archive|icons>
  TALLY_DEV_APPEARANCE=<light|dark> swift run Tally`, synthetic `CGEvent` keys
  posted to the process, screenshots light and dark: duplicate refusal
  ("a project with that name already exists"), ↵ create closes and the list
  filters to the new project (0 tasks), archive confirmation "Archive
  Conference-talk?" then ↵ archives, rename loads the name and typing appends,
  Sections groups by project with uppercase headers, ↵ in Sections refuses
  silently and esc closes, folder / section / person creation, icon picker
  with 5525 icons, query "home", →/↓ selection, ↵ assigns and persists.
- Items below marked *verified on Rust backend* were observed in those runs or
  exercised through the bridge tests; *(click)* items still have their click
  only seen rendered, with the backend call covered by the bridge tests.

## Entry points (owned by other screens, API provided here)

- [x] Sidebar `+ Project` opens the Projects tab with a blank input (`openProjects`).
- [x] Sidebar `+ Folder` opens the Folders tab (`openFolders`).
- [x] Sidebar `People` opens the People tab (`openPeople`).
- [x] Project header `+` and the project menu "Add section…" open the Projects tab targeted at that project (`openSection(project:)`); Enter creates a section, not a project.
- [x] Project header archive and the menu "Archive…" open the archive confirmation (`requestArchive(project:)`).
- [x] Project menu "Rename…" opens the Projects tab with the name loaded (`openProjectRename`).
- [x] Project menu "Change icon…" and a section header icon open the icon picker directly (`openIconPicker`); the picker shows even when no tab is open.
- [x] *(click)* Project menu colour row: seven swatches (`#6F8F72 #B4552C #B4832F #42647F #7A5C7E #5F6B78 #A9483A`), the current one ringed in text colour, plus "none"; picking dispatches `SetProjectColor` (`ProjectColourRow` view and `setProjectColor`). The menu itself belongs to the List/Shell screen.
- [x] Entering Day or Triage closes the modal: `Shell::show_*` and `toggle_triage` call `management.close()` (tests `entering_any_other_screen_closes_the_management_panel`, `entering_day_or_triage_closes_the_panel_and_a_pending_rename`). *verified on Rust backend*; the root should also drop the overlay view.

## Frame

- [x] Black overlay at `0x000000AA` over the window; it swallows clicks (clicking it does nothing).
- [x] Card: 520 pt wide (max 95%), max height 95% with scrolling, padding 22, gap 16, radius 12, 1 pt border, `surface` fill, floating shadow.
- [x] Tabs row: Folders, Projects, Sections, People at 11 pt, gap 14; the active tab has text colour and a text-colour underline, the others muted with a border underline; hover brightens inactive tabs.
- [x] Projects tab stays underlined while Sections is active (both underlined).
- [x] *(click)* Clicking a tab opens that tab (`openFolders/openProjects/openSections/openPeople`), clearing input, error and confirmations.
- [x] Light and dark appearance (screenshots).

## Name input (Folders, Projects, People)

- [x] One accent-bordered input on `background`, focused when the panel opens.
- [x] Typing edits the input; editing clears a stale inline error.
- [x] A name loaded for renaming keeps the caret at the end, so typing appends (AppKit field editor tweak; see `caretToEnd`). Wave 3 fix: `caretToEnd` looked only at the key window, so in the app (window not yet key) typing replaced the name; it now searches every window. *verified on Rust backend*
- [x] Placeholders: "New folder name", "New project name" (or "Project name" while renaming a project), "New person name".
- [x] ↵ submits; esc closes (see Keys).
- [x] Modified keys never insert a bare letter: the native field handles ⌘V/⌘A itself; the picker drops ⌘/⌃ chords (`ManagementKeyInput`). Real-keyboard ⌘V not driven.

## Folders tab

- [x] Title "Folders", or "Rename folder" while renaming.
- [x] Empty state: "No folders yet. Type a name above." in faint 12 pt.
- [x] Rows: icon button (24 pt, raised; ◇ when no icon), name (click starts rename and loads the name), ↑, ↓, ✕ actions; hover row background. *(click)*
- [x] *(click)* ↑ moves the folder to position − 1 (saturating at 0); ↓ to position + 1 (clamped by the backend).
- [x] *(click)* ✕ shows the danger confirmation "Delete this folder? Its projects move to unfiled." with Cancel and Delete; Delete dispatches `DeleteFolder`, Cancel clears it.
- [x] Footer hint "↵ create · esc close", or "↵ rename · esc cancel" while renaming; buttons Cancel and Create (Rename while renaming).
- [x] Refusals: create "a folder with that name already exists" (duplicate, case-insensitive), "could not create the folder: a name is required", "could not create the folder: name is {} graphemes; the maximum is {}"; rename "could not rename the folder: …". Input stays.

## Projects tab

- [x] Title "Projects", or "Rename project" while renaming.
- [x] Lists non-archived projects sorted by lowercase name.
- [x] *(click)* Row: icon button, name (click opens rename with the name loaded), folder action (opens the folder chooser), folder name meta ("No folder" when unfiled), + action (opens section creation for that project).
- [x] The row whose folder chooser is open is highlighted (`selected`).
- [x] *(click)* Folder chooser under the list: "FILE UNDER" label, "No folder", then each folder; a choice closes the chooser and dispatches `SetProjectFolder`.
- [x] Opening the folder chooser closes the icon picker and vice versa.
- [x] Refusals: "a project with that name already exists", "could not create the project: project and section names cannot contain spaces", empty and too-long names; rename failures are prefixed "could not rename the project: ".
- [x] Section creation (target set): "a section with that name already exists"; archived project "could not create the section: that project is archived"; input and target stay.
- [x] Created project: the modal closes and the backend reports `.created(.project(id))`; Rust (`Shell::finish_management`) already set the list filter to it. *verified on Rust backend*
- [~] While a section target is set the Projects tab still reads "Projects" / "New project name" (GPUI behaviour, kept).

## Sections tab

- [x] Title "Sections"; one group per non-archived project (sorted), uppercase 10 pt semibold muted header with a "+ Section" action (opens section creation for that project).
- [x] Section rows: icon button and name.
- [x] No input row; ↵ in Sections without a target refuses silently ("choose a project for the section" is returned, not shown), esc closes.

## People tab

- [x] Title "People", input "New person name".
- [x] Rows "Name · handle" (handle omitted when absent), muted 12 pt.
- [x] Refusals: "a person with that name already exists"; empty and too-long names. Spaces are allowed.

## Archive confirmation

- [x] Replaces the panel: 440 pt card, title "Archive {}?" (or "Archive this project?" when unknown), meta "Its tasks stay visible under All. You cannot unarchive it.", buttons Cancel and Archive.
- [x] ↵ archives (reports `.archived(id)`), esc cancels (reports `.cancelled`), clearing the error. Archiving the filtered project returns the list to All in Rust. *verified on Rust backend*
- [~] A refused archive shows its message inside the confirmation ("could not archive the project: …"). GPUI showed it only in the list notice; here the card would otherwise swallow it.

## Icon picker

- [x] Replaces the panel: 620 pt card, title "Choose an icon" (serif 25 medium), meta "{} icons" (catalog size).
- [x] Search box shows "Search icons…" in faint when empty, else the query with a ▌ caret; typing (no ⌘/⌃) appends and resets the selection; ⌫ removes the last character.
- [x] *(click)* "No icon" clears the target's icon and closes the picker.
- [x] *(click)* Category chips: All plus the first 14 categories, translated captions, active chip accent-bordered on `selected`; choosing one filters and resets the selection.
- [x] Grid of 34 pt cells; the selected cell has an accent border and `selected` fill; *(click)* click assigns.
- [x] Arrows move the selection by cell / row, clamped to the results.
- [~] Up/down move by the grid's real column count (16). GPUI passed 8 while drawing 16 per row, so ↑/↓ jumped half a row.
- [x] ↵ assigns the selected icon (selection clamped to the results), records it in recents, closes the picker, and dispatches `SetIcon`.
- [x] esc closes the picker only (back to the panel, or nothing when opened from a menu).
- [x] Empty results: "No icons match."
- [x] Footer "type to filter · arrows move · ↵ assign · esc close" and Close.
- [x] Real Tabler catalog: `TablerManagementIconCatalog` (IconCatalog.swift) wraps `TablerIcons`; the picker shows "5525 icons" and searches it. *verified on Rust backend*
- [~] Recents are tracked (snapshot `recents`) but not drawn, as in GPUI.

## Keys (priority order, from `handle_key`)

- [x] ↵ with an archive confirmation archives; otherwise submits the current tab.
- [x] esc: cancel a folder rename → else close icon picker / folder chooser / folder delete confirmation → else cancel the archive confirmation → else close the modal.
- [x] Held (auto-repeat) ↵/esc are ignored.
- [x] *(click)* Mutations from row actions (`SetIcon`, `SetProjectFolder`, `SetProjectColor`, `MoveFolder`, `DeleteFolder`) show a refusal as the inline error, unprefixed.

## GPUI quirks fixed in Rust (wave 3)

All fixed in `ManagementViewModel` with tests; the mock follows.

- [x] `close()` clears `renaming_project` (`close_drops_a_pending_project_rename`).
- [x] `open_projects()` clears both renames, the folder delete confirmation and both choosers (`opening_projects_drops_pending_renames_and_choosers`); `open_folders()` / `open_sections()` also drop a project rename (`every_tab_switch_drops_a_pending_project_rename`), so ↵ on a fresh tab only creates.
- [x] `set_input` (the native field's edit) clears the error (`set_input_replaces_the_text_and_clears_the_error`).

## Wave 4 QA: verified end to end (2026-12-04)

The whole app (`apps/macos/App`, debug build, Rust release library) on seeded dev
vaults, driven in process by `TALLY_DEV_DRIVE` (`Core/DevDriver.swift`: queued
CGEvent keys posted to the app's own pid, in-process clicks, menu items,
screenshots). Report: `docs/superpowers/handover/2026-12-04-swiftui-qa.md`.

- [x] Sidebar + Folder: typing a name and ↵ creates the folder; it shows in
  the sidebar at once and clicking it collapses / expands it.
- [x] Undo stays off while the panel is open (⌘Z left the journal alone).
- [x] Fixed: closing the panel over the list or any screen now gives that
  screen the keyboard back.
- [ ] **FAILS end to end, not fixed here (Fixes agent's area):** the project
  menu's Rename…, Change icon…, Add section… and Archive… (sidebar and list
  header, and the header's + and archive buttons) all open the plain Projects
  tab. `TallyCore.handle` stores the request in `managementRequest` and opens
  `.projects`, but nothing calls `takeManagementRequest()`, so
  `ManagementIntegration` never gets `.rename/.icon/.section/.archive`. The
  snapshot after each showed no renaming project, no section target, no icon
  picker and no confirmation. The colour submenu works (no panel involved).
- [x] VoiceOver labels added: entity icon buttons ("Choose an icon"), folder
  ↑ / ↓ / ✕ ("Move up", "Move down", "Delete"), icon-row actions, icon cells
  and colour swatches (with selected state).
- [ ] Keyboard reachability: row actions (icon button, folder chooser, ↑ ↓ ✕,
  tabs) are plain buttons reachable by Tab only with Full Keyboard Access on;
  the panel's own keys cover create/rename/archive/close. Same as GPUI.

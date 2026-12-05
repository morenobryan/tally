# Parity: Shell (window, sidebar, menus, shortcuts sheet, startup error, icons)

Source of truth: `crates/tally-app/src/app.rs` (`open_list`, `install_menu`,
`run_startup_error`, `StartupErrorView`, `set_appearance`, `show_*`),
`crates/tally-app/src/ui/task_list.rs` (`render`, `render_named_screen`,
`render_triage`, `drag_strip`, `sidebar_resize_handle`, `resize_sidebar`,
`sidebar_width_for_drag`, `parse_sidebar_width`, `dim_drag_surface`,
`notice_banner`, `named_screen_notice`, `select_sidebar`, `open_day`,
`toggle_triage`, `on_key_down`), `crates/tally-app/src/ui/sidebar.rs`,
`crates/tally-app/src/ui/shortcuts.rs`, `crates/tally-app/src/ui/icons.rs`,
`crates/tally-app/src/ui/theme.rs` (`ThemeMode`), and `SidebarItem` /
`SidebarKind` / `drop_target` in `crates/tally-viewmodel`.

Legend: `[x]` observed working (gallery screenshot, the in-process menu and
key probe, or `swift test`), `[~]` built but not observed (reason given),
`[ ]` not done (reason given).

**Wave 3 (App integration):** re-checked in the real app
(`apps/macos/App`, `.build/debug/Tally`) on a seeded dev vault
(`TALLY_DEV_VAULT_DIR=$(mktemp -d) TALLY_DEV_SEED=300`), driven in process
by `TALLY_DEV_DRIVE` (DEBUG only, `Core/DevDriver.swift`: menu items, key
events delivered to the app's own key window, screenshots of its window).
Items so marked say "verified on Rust backend". Screens other than the shell
were still the other agents' stubs during this pass.

Code: `apps/macos/TallyUI/Sources/TallyUI/Screens/Shell/`,
`Sources/TallyUI/Shared/Icons/`; tests `Tests/TallyUITests/Shell*.swift`.

- Titles: the 38pt screen titles and 25pt card titles are Newsreader Medium (`TallyType.titleWeight`), lighter than GPUI's bold, on request (2026-12-05).

## Window

- [x] Opens 1040×720 centred, minimum 760×560 (`open_list`): the scene uses
      `ShellWindowMetrics.defaultSize` and the chrome `contentMinSize`.
      Verified on Rust backend: window 1040×720 (CGWindowList) on a first run;
      later runs restore the frame SwiftUI saved.
- [x] Title "Tally"; title bar transparent; content paints to the top edge.
- [x] Traffic lights float over the sidebar at (16, 14) (screenshots).
- [~] A 36 pt transparent strip across the whole top edge drags the window
      (`drag_strip`), above every screen including Triage; double-click
      follows the system title-bar preference. Not exercised: it needs real
      mouse drags on the user's machine.
- [x] Reopening (dock click) shows the existing window, or reopens it after
      it was closed; closing the window does not quit (GPUI's
      `show_list_menu_action_reopens_a_closed_list`). Show List also brings it
      back. Verified on Rust backend: closed the window, called the delegate's
      `applicationShouldHandleReopen`, the window came back key and ⌘3 worked.
      A real dock click was not performed.

## Layout per mode

- [x] List, Day, Calendar, Focus, Overview, Waiting: sidebar, 6 pt resize
      handle, then the content column.
- [x] Triage: no sidebar; the content fills the window under the 36 pt strip.
- [x] Content column starts below the 36 pt title strip.
- [x] Calendar, Focus, Overview, Waiting: the app notice shows as a banner at
      the top of the content (gutter 24, vertical 9, danger background, 12 pt
      danger text). List, Day and Triage render their own notice.

## Sidebar resize

- [~] Handle is 6 pt, background colour, border colour on hover,
      column-resize cursor. Hover not exercised (needs a real pointer).
- [~] Dragging changes the width, clamped to [150, min(440, 55 % of window)];
      the sidebar never exceeds 55 % of the window. The clamp is unit tested
      (`SidebarWidth`); the drag gesture did not respond to synthetic
      in-process mouse events, so the gesture itself is unobserved.
- [x] The width persists through the backend (`loadSidebarWidth` /
      `saveSidebarWidth`); invalid stored values fall back to 208,
      out-of-range ones clamp to [150, 440] (tests). Verified on Rust backend:
      `parse_sidebar_width` and the `sidebar-width` file moved to
      `tally-shell/src/screens/app.rs` (beside `appearance`, so the real app
      reads the GPUI file and a dev run its dev folder); bridge tests
      `shell_sidebar_width` / `shell_save_sidebar_width`.

## Sidebar

- [x] Panel background, 1 pt right border, sidebar shadow and highlight;
      scrolls vertically; 12 pt bottom padding.
- [x] Wordmark "Tally" (Newsreader 14 semibold) at top 18, left 88: its capitals centre on the traffic lights (measured; top 14 sat 4 pt high). Text draws without macOS font smoothing (`AppleFontSmoothing` 0, a registered default), as GPUI did; with it every weight read a step heavier.
- [x] Day row first: calendar icon, "Day", hint "⌘2"; active when the Day
      screen shows; click shows Day.
- [x] Fixed rows in order with icons: Inbox, Today, Waiting, All, with counts.
      Verified on Rust backend (screenshots: 23 / 8 / 12 / 300, "1 due").
- [x] Waiting shows "{} due" in danger 10 pt when `due > 0`.
- [x] Counts always show, including 0.
- [x] Hairline after the fixed rows, only when more rows follow.
- [x] Folder rows: a Tabler chevron-right (13 pt, muted; turns down when open, 0.15 s unless Reduce Motion; replaced GPUI's 9 pt ▾ / ▸ text on request, 2026-12-05), optional icon, label 12.5; click toggles
      collapse and hides / shows its projects; count is the folder total.
- [x] PROJECTS heading above unfiled projects; not clickable.
- [x] Project rows indented 14 per depth; label 13.5 regular, like folders (semibold in GPUI; lighter on request, 2026-12-05); icon tinted by
      the project colour; a 6 pt dot only with a colour and no icon.
- [x] Rows 30 pt, inset 8 pt, 5 pt rounded wash; 2×14 accent bar when active.
      Hover and pressed washes are built (ButtonStyle) but not exercised.
- [x] Active row: List mode and matching filter, or Waiting mode and the
      Waiting row (tests and banner screenshot).
- [x] Clicking a filter row switches to List from any screen and applies the
      filter; choosing the current filter changes nothing (mock, tests).
      Verified on Rust backend: from Triage, Today → list, 8 rows; Waiting →
      12 rows (through the list model's `chooseFilter` once the List
      integration registers it, else `shell_choose_sidebar`).
- [x] Actions row "+ Project", "+ Folder", "People" raise
      `openManagement(.projects / .folders / .people)` (tests). The panel is
      the Management agent's. Verified on Rust backend: the root hosts
      `ManagementIntegration.makeOverlay`; undo stands aside while it is open;
      ⌘2 closes it (the panel itself was still a stub).
- [~] Right-click on a project opens the project menu: `ShellView(projectMenu:)`
      attaches a native context menu built by the caller. The real content
      (Rename…, Change icon…, Colour, Add section…) is the Management / List
      agents'; not exercised with a real right-click.

## Dragging a task onto the sidebar

- [x] While a task drags: darker sidebar; wordmark, Day row, headings,
      hairline, actions and non-target rows at 35 %; Project and Inbox rows
      with a panel (or selected) wash and a border; content veiled black 47 %
      (forced-state screenshot, `TALLY_GALLERY_SHELL=drag`).
- [~] Hovering a target: selected wash, accent border. Built with
      `dropDestination(isTargeted:)`; no real drag was performed.
- [x] Dropping on a project files the task; on Inbox removes its project and
      posts "Removed from {}; still open under All"; dropping where it already
      is does nothing (mock and tests; the real rule is Rust's `drop_command`).
      [~] On the Rust backend the sidebar forwards to the list model's `drop`
      (`TaskListScreenModel.drop`, as `taskDropDestination` does); not
      observed, the list screen was not wired yet.
- [x] Only Project and Inbox accept drops (`SidebarKind.dropTarget`, tests).
- Contract for the List agent: rows are `.draggable(TaskDragItem(taskID:))`
  and call `ShellModel.beginTaskDrag()` when a drag starts (read
  `@Environment(ShellModel.self)`); the shell ends it on drop or when the drag
  leaves the window.

## Menus (`install_menu`)

- [x] Tally menu: About and Quit come from the system app menu (the bundle
      name gives "About Tally" / "Quit Tally" in the real app).
- [x] Verified on Rust backend: a capture, then ⌘Z → "undid: capture task"
      and the row gone; Edit → Redo → "redid: capture task". Fixed on the way:
      SwiftUI applies Commands changes to NSMenu only when a menu opens, so
      ⌘Z kept its launch-time disabled state; `MenuRefresher` (ShellModel.swift)
      refreshes the menus before each command-key press. Synthetic ⇧⌘ key
      events still do not match (the probe artefact below); menu clicks do.
      Undo is also disabled while an overlay is open, the list edits text, a
      screen reported an editor, Rust has one open, or the Focus picker
      filters (`focusPickerFiltering`).
- [x] Undo (⌘Z) and Redo (⇧⌘Z) in the Edit menu forward to the backend;
      disabled when the journal side is empty; repeats ignored (backend
      contract, tests). ⌘Z observed in the probe; Redo observed through its
      menu item (a synthetic ⇧⌘Z key event did not match, a probe artefact).
      Inside a text field they go to the field (`undo:` / `redo:`): not
      exercised, no text field in the gallery.
- [x] Show List ⌘1, Show Day ⌘2, Show Calendar ⌘3, Show Focus ⌘4, Show
      Overview ⌘5, Show Waiting ⌘6 (probe). Verified on Rust backend (keys and
      menu items). Fixed: the items were disabled in the real app
      (`.disabled(target == nil)` never re-evaluated); the target is now
      resolved when the command runs. Mode switches flush animating
      completions (`shell_flush_completions`) and close the delegate picker
      and any overlay.
- [x] Show Triage (no shortcut). New: GPUI reached Triage only by Tab.
- [x] Capture… ⇧⌘N raises `capture()` (probe).
- [x] Back Up Vault ⇧⌘B; posts "backed up to {}" (probe) or "could not back
      up: {}" (tests); repeats ignored (tests). Verified on Rust backend: two
      backups written to `<dev dir>/Backups`, notice shown as the Calendar
      banner (screenshot).
- [x] Keyboard Shortcuts ⌘/ toggles the sheet (probe).
- [x] Verified on Rust backend: Light / Dark / Follow System switch the
      window (`windowAppearance` aqua / darkAqua / nil) and are saved through
      `shell_set_theme_mode`. Fixed: the traffic lights jumped back to the
      corner after a scheme change; the chrome re-places them.
- [x] Appearance submenu Follow System / Light / Dark, with a checkmark on
      the current choice (new); applies at once through the window
      appearance (probe screenshot after choosing Dark); remembering it is
      the backend's (`set_theme_mode`).
- [x] Screen commands clear the app notice except Show List (mock, tests).
- Placement differs: GPUI put everything in one Tally menu. Undo / Redo now
  live in the Edit menu so text fields keep native undo; the rest stays in
  the Tally menu in GPUI's order.

## Keys handled by the shell

- [x] "?" opens the reference in List mode; "?" or esc closes it; other keys
      are swallowed while it is open (probe).
- [x] Tab toggles List ⇄ Triage; key repeats ignored (`phases: .down`) (probe).
      Verified on Rust backend (Tab in, Tab out; Show Triage menu).
- [x] Verified on Rust backend: esc after a backup cleared the notice; ⌘/
      kept it.
- [~] A plain key press dismisses the app notice (`clearNotice()` on every
      unmodified key that reaches the shell; screens that consume a key must
      call it themselves, as GPUI's root handler saw every key first).

## Keyboard reference sheet (`shortcuts.rs`)

- [x] Exact groups and rows; a test parses `shortcuts.rs` and compares every
      scope, key label and action.
- [x] Black 67 % backdrop; 980 wide, max 680 tall panel, 28 padding, 12
      radius, border, surface; "Keyboard" (serif 26) and "? or esc to close";
      300-wide groups wrapping with 24 gaps (two columns, as in GPUI); keys
      serif 12, actions 11.5 muted; scrolls past 560 (screenshots).
- [~] Clicking anywhere on the sheet closes it (as GPUI, where the panel has
      no click handler of its own). Not clicked.

## Startup error (`run_startup_error`)

- [x] 640×280 window titled "Tally — startup problem", only the standard app
      menu (no ShellCommands). Verified on Rust backend with a corrupt
      `tally.db`: 640×280, "The database key does not unlock the task
      database." and its recovery (screenshot). The title bar is hidden like
      the main window's (one scene style), so the title shows only in the
      Window menu.
- [x] "Tally could not start" (serif 28 semibold), the message (18), the
      recovery (14, muted), 32 padding, 16 gaps, follows the system
      appearance (screenshot). Text is selectable (new).

## Icons (`icons.rs`)

- [x] Stored "tabler:<slug>" renders the bundled Tabler 3.55.0 outline SVG,
      tinted, crisp from 12 to 96 pt; unknown or non-tabler values render an
      empty box of the same size (icon sampler screenshots).
- [x] All 5,525 icons present with complete SVG bytes; a test fails when
      `Tabler.bin` and `assets/icons/tabler/svg` disagree.
- [x] `TablerIcons.search(query, category:, limit:)`, `categories`, `all`,
      `has`, `slug`, `pickerLimit`: the Rust ranking and tests ported.

## Light and dark

- [x] Shell, sidebar, drag state, banner, sheet, startup error and icons in
      light and dark (screenshots).

## Wave 4 QA: verified end to end (2026-12-04)

The whole app (`apps/macos/App`, debug build, Rust release library) on seeded dev
vaults, driven in process by `TALLY_DEV_DRIVE` (`Core/DevDriver.swift`: queued
CGEvent keys posted to the app's own pid, in-process clicks, menu items,
screenshots). Report: `docs/superpowers/handover/2026-12-04-swiftui-qa.md`.

- [x] Launch: 1040×720 window, list focused, ↓ works with no click.
- [x] ⌘1–⌘6 switch screens; esc from Calendar, Focus, Overview, Waiting and
  Day returns to the list, and ↓ works there right away.
- [x] Notice rule: after "undid: drop task", ⌘1 keeps it, ⌘3 and ⌘6 clear it.
- [x] Undo/redo across screens: a completion in the list, then ⌘2 and ⌘Z
  → "undid: complete task", counts restored; ⇧⌘Z redoes it.
- [x] Undo is gated while search, the composer, details, management or the
  Focus picker hold the keyboard (the journal was untouched in each).
- [x] ⇧⌘B writes `<dev dir>/Backups/tally-<stamp>.db` and shows "backed up
  to …"; Quit closes the vault ("vault closed") and a relaunch on the same
  folder opens it (lock released) with the captured task still there.
- [x] A corrupt `tally.db` opens the 640×280 startup error window
  ("The database key does not unlock the task database.").
- [x] Close window, then a dock-click reopen: the window comes back key.
- [x] Light, Dark and Follow System from the menu. Fixed: a saved Light or
  Dark choice was lost at launch (SwiftUI reset the window's appearance after
  the chrome set it); the chrome now re-applies the preference whenever the
  window's appearance changes. Verified by relaunching with "light" saved.
- [x] Wakes: a task snoozed for 20 s (`TALLY_DEV_SEED_WAKE_SECS=20`) appeared
  in Inbox (23 → 24) with no input.
- [x] Fixed: after the management panel closed over Day, Calendar, Focus,
  Overview or Waiting, the screen's keys were dead until a click.
- [ ] Sidebar and header project menus open but their panel entries do not
  reach the right management flow: see management.md (Fixes agent).
- [ ] SwiftUI context menus (sidebar project rows, list header) cannot be
  opened by synthetic events; their items were exercised through the same
  intents the buttons send.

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

Code: `apps/macos/TallyUI/Sources/TallyUI/Screens/Shell/`,
`Sources/TallyUI/Shared/Icons/`; tests `Tests/TallyUITests/Shell*.swift`.

## Window

- [~] Opens 1040×720 centred, minimum 760×560 (`open_list`). The sizes are
      `ShellWindowMetrics` and the chrome sets `contentMinSize`; the scene
      (`.defaultSize`) belongs to the wave 2 app. The gallery opens at 1040×720.
- [x] Title "Tally"; title bar transparent; content paints to the top edge.
- [x] Traffic lights float over the sidebar at (16, 14) (screenshots).
- [~] A 36 pt transparent strip across the whole top edge drags the window
      (`drag_strip`), above every screen including Triage; double-click
      follows the system title-bar preference. Not exercised: it needs real
      mouse drags on the user's machine.
- [ ] Reopening (dock click) shows the existing window. Belongs to the wave 2
      app entry (`applicationShouldHandleReopen` or a `Window` scene, which
      already reuses its one window).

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
      out-of-range ones clamp to [150, 440] (tests).

## Sidebar

- [x] Panel background, 1 pt right border, sidebar shadow and highlight;
      scrolls vertically; 12 pt bottom padding.
- [x] Wordmark "Tally" (Newsreader 14 semibold) at top 14, left 88.
- [x] Day row first: calendar icon, "Day", hint "⌘2"; active when the Day
      screen shows; click shows Day.
- [x] Fixed rows in order with icons: Inbox, Today, Waiting, All, with counts.
- [x] Waiting shows "{} due" in danger 10 pt when `due > 0`.
- [x] Counts always show, including 0.
- [x] Hairline after the fixed rows, only when more rows follow.
- [x] Folder rows: ▾ / ▸ chevron, optional icon, label 12.5; click toggles
      collapse and hides / shows its projects; count is the folder total.
- [x] PROJECTS heading above unfiled projects; not clickable.
- [x] Project rows indented 14 per depth; label 13.5 semibold; icon tinted by
      the project colour; a 6 pt dot only with a colour and no icon.
- [x] Rows 30 pt, inset 8 pt, 5 pt rounded wash; 2×14 accent bar when active.
      Hover and pressed washes are built (ButtonStyle) but not exercised.
- [x] Active row: List mode and matching filter, or Waiting mode and the
      Waiting row (tests and banner screenshot).
- [x] Clicking a filter row switches to List from any screen and applies the
      filter; choosing the current filter changes nothing (mock, tests).
- [x] Actions row "+ Project", "+ Folder", "People" raise
      `openManagement(.projects / .folders / .people)` (tests). The panel is
      the Management agent's.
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
- [x] Only Project and Inbox accept drops (`SidebarKind.dropTarget`, tests).
- Contract for the List agent: rows are `.draggable(TaskDragItem(taskID:))`
  and call `ShellModel.beginTaskDrag()` when a drag starts (read
  `@Environment(ShellModel.self)`); the shell ends it on drop or when the drag
  leaves the window.

## Menus (`install_menu`)

- [x] Tally menu: About and Quit come from the system app menu (the bundle
      name gives "About Tally" / "Quit Tally" in the real app).
- [x] Undo (⌘Z) and Redo (⇧⌘Z) in the Edit menu forward to the backend;
      disabled when the journal side is empty; repeats ignored (backend
      contract, tests). ⌘Z observed in the probe; Redo observed through its
      menu item (a synthetic ⇧⌘Z key event did not match, a probe artefact).
      Inside a text field they go to the field (`undo:` / `redo:`): not
      exercised, no text field in the gallery.
- [x] Show List ⌘1, Show Day ⌘2, Show Calendar ⌘3, Show Focus ⌘4, Show
      Overview ⌘5, Show Waiting ⌘6 (probe).
- [x] Show Triage (no shortcut). New: GPUI reached Triage only by Tab.
- [x] Capture… ⇧⌘N raises `capture()` (probe).
- [x] Back Up Vault ⇧⌘B; posts "backed up to {}" (probe) or "could not back
      up: {}" (tests); repeats ignored (tests).
- [x] Keyboard Shortcuts ⌘/ toggles the sheet (probe).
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

- [~] 640×280 window titled "Tally — startup problem", only About and Quit in
      the menu: `StartupErrorView.windowTitle`, `ShellWindowMetrics.startupErrorSize`;
      the scene is the wave 2 app's (no ShellCommands on it).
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

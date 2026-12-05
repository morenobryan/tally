# SwiftUI rewrite: integration notes for waves 2–3

Collected from the wave-1 agent reports. The bridge agent (wave 2) and the
integration agents (wave 3) work through this list.

## Day (`Screens/Day/`, merged a101b72)
- FFI over `DayViewModel`: `open(date)`, `refresh`, `handle(DayKey)`,
  `resolve_held`, notice setter; snapshot with every `DaySnapshot` field;
  strings arrive translated.
- `dateLabel` from `tally_platform::locale::format_weekday_date`.
- Move `planning_explanation` out of `tally-app/src/ui/day.rs` into Rust
  (tally-viewmodel or tally-shell), localised.
- Shell orchestration: `show_day_at` startup template notice, midnight reopen
  when following today, held expiry, `Leave` returns to the list.
- Titles: swap local `dayTitle(_:spans:)` for the shared markdown view.
- Drag payload placeholder `tally-task:<id>`; unify with the shared drag type.
- Re-verify every parity item against Rust (mock planner is simplified).

## Calendar, Focus, Overview (merged b559fd2)
- Adapters: `CalendarViewModel` handle/refresh/follow_today; `FocusViewModel`
  show/refresh/handle; `OverviewViewModel` refresh/move_selection; WIP numbers.
- Shell navigation applies intents: `show_day_at(date)` (pinned when not
  today), `show_day()`, `show_focus_for(project)` (list's project filter wins
  over last choice), `show_list()`.
- Wakes: Calendar refresh at midnight and after edits; Focus when
  `needs_refresh(now, today)`; expose it or drive it from the shell.
- Localised `planning_explanation` (shared with Day), plural helper `tn`
  (PT-BR treats 0 as singular), `weekday_short` following the app language.
- Shell disables Undo/Redo while `focusPickerFiltering` (published as a
  focused scene value).
- Shared task drag payload + sidebar drop side (also Day, List).
- Unify `CalendarBlockKind`/`CalendarFlexibility` with Day's equivalents.
- Titles: swap `focusTitle(_:size:)` for the shared markdown view.

## tally-shell (merged 86695b2): rules the Swift app must follow
- `Shell` is `!Send` (Rc inside): run it on one worker thread (as tally-ffi does).
- Startup: `Shell::load(started)` (real vault + Keychain + appearance file);
  tests and dev use `Shell::load_from(path, keys, appearance, started)`.
  Show `StartupError { message, recovery, diagnostic }` on failure.
- Quit: `close_for_quit()`; hold the returned `VaultLock` until exit.
- Repaint: the shell never repaints; re-read snapshots after every mutating call.
- Wakes: `check_wakes()` when the window first opens, whenever it becomes
  active, then after each returned `delay`; repaint when `changed`.
- Notices: before Show Day/Calendar/Focus/Overview/Waiting (menu or ⌘2–⌘6)
  call `clear_notice()` then `show_*()`; ⌘1 does not clear. Named screens paint
  `named_screen_notice()`; Day's banner is `day.notice`.
- Undo/Redo: `undo_shortcut`/`redo_shortcut(repeat)`; the window adds its own
  text-focus gate (search, composer, details, management fields, non-empty
  capture draft). Enable menu items only when `can_undo`/`can_redo` and no
  editor is focused.
- Completion: `begin_completion(id)` → animate 460 ms (Reduce Motion: commit
  now) → `finish_completion(id)`; show a returned error as the list notice.
- Capture: composer → `capture_from_composer(text)`; global panel →
  `capture(text, None)`.
- Backup (⌘⇧B): `back_up_vault(None, isRepeat)`; notice has one prefix.
- Mode switches: every `show_*` except `show_list` closes management and the
  delegate picker; Escape in Calendar/Focus/Overview/Waiting returns to the
  list via `handle_*`.

## Management (merged b34eb68)
- Adapter over `ManagementViewModel` + `ManagementEdit` commands (`SetIcon`,
  `SetProjectFolder`, `SetProjectColor`, `MoveFolder`, `DeleteFolder`).
- Move snapshot list building out of `tally-app/ui/management.rs` into Rust
  (active projects sorted by lowercase name, resolved folder names, sections
  grouped by project).
- Id-only `open_project_rename` / `start_rename` (Rust looks up names);
  `set_input` must clear the error.
- Swift-reachable icon catalog: `icons::search/categories` lives in GPUI
  `tally-app`; move to Rust lib or use the Shell agent's Swift catalog via
  `ManagementIconCatalog`.
- Shell must call management `close()` when entering Day or Triage.
- View-model bugs found (present in GPUI too; fix in Rust with tests):
  `close()`/`open_projects()` don't clear `renaming_project`;
  `open_projects()` doesn't clear folder `renaming` (↵ on Projects can rename a
  folder); `open_projects()` keeps `folder_picker` and `icon_picker` open.

## Foundation: plurals (lead)
- `LN(count, one, other)` added; the app installs `Localization.pluralizer`
  backed by Rust `tn` (pt-BR: 0 is singular). Screens using a temporary
  plural (Triage "{} remaining", Calendar counts) switch to `LN` in wave 3.

## Triage + Waiting (merged c454b01)
- Triage snapshot: project/section names, due/deadline via
  `i18n::numeric_date`, picker matches (`project_matches`, `section_matches`,
  `person_matches`), formatted `default_chase_date(today)`, `error()`.
- `snoozeTomorrow`: dispatch `SnoozeTomorrow`, then `refresh_rows` +
  `refresh_triage`; localised errors ("waiting tasks keep their chase date"
  for `SnoozeWaiting`, else "could not snooze the task: {}"). This is
  `TaskListView::snooze` logic: move to tally-shell.
- `leave()` = `leave_triage`; after a triage delegation refresh the Waiting
  cache (`apply_triage` logic → tally-shell).
- Waiting `handle` = `handle_waiting` (Escape → `show_list`, `refresh_rows`
  after resume/push); `clear_error` before refresh; per-row `WaitingChase`
  from `chase_on` vs today plus the formatted date.
- Waiting draws its own refusal banner: the shell must not draw it again.
- Titles: swap `triageWaitingTitle(spans)` for the shared markdown view.
- Drag payload for Waiting rows (shared type).

## Capture (merged a1afd3b)
- `CaptureBackend.capture(text)` → `shell.capture(text, None)`, throwing the
  localised "could not capture the task: …" as `BackendError`; `canUndo`,
  `canRedo`, `undoShortcut/redoShortcut(isRepeat)`; refresh every screen after
  a capture or undo.
- App: `CaptureController.install(backend:hotkey:"alt+space", prewarm:,
  returnToList:)`; ⌘⇧N / Capture… → `requestLocal()`; `prewarm()` after the
  list's first frame; when the panel is key, Undo/Redo use
  `undoKeysAvailable` / `undo()` / `redo()`.
- `hotkeyStatus` is `.confirmed` only after a real press arrives (Carbon
  accepts duplicates silently); surface `.unavailable` like GPUI does.
- Focus return and IME need the bundled `.app`.
- Design decision pending: GPUI panel is square; SwiftUI has 12 pt rounded
  corners + border + shadow.

## Shell (merged 43c64f9)
- Snapshot: `view_model.sidebar` + `view_filter` (ids as strings), `mode`,
  `notice` (+ `waiting.error()` while Waiting), `can_undo`/`can_redo`,
  `theme_mode`.
- Intents: `handle_sidebar`, `toggle_folder`, every `show_*`,
  `toggle_triage`, `undo_shortcut`/`redo_shortcut(repeat)`, `back_up_vault`,
  `set_theme_mode`, `clear_notice`, open management on a tab, `drop_task`
  (`drop_command` + `inbox_drop_notice` → tally-shell), capture trigger.
- Startup error: translated `StartupError` message + recovery →
  `StartupErrorView(error:)`.
- Sidebar width: read/write the existing `sidebar-width` file with
  `parse_sidebar_width` (move to Rust) so the preference carries over.
- Task drags: `.draggable(TaskDragItem(taskID:))`, `UTType.tallyTask`
  ("app.tally.task-ref"): declare in the app's Info.plist; List/Day/Waiting
  rows adopt it (replaces the placeholder text payloads).
- App: `.commands { ShellCommands() }` on the scene; reopen on dock click;
  scene default size from `ShellWindowMetrics`.
- Icons: `TablerIcons` (Swift port of icons.rs, tests vs assets) backs
  Management's `ManagementIconCatalog`; no Rust needed.
- Shell must call management `close()` entering Day/Triage (see Management).

## Details (merged f20b4f1)
- Adapter over tally-viewmodel: `DetailsDraft::from_task`, `command`,
  `is_unchanged`; `filtered_projects/sections/persons`; name lookups including
  archived; `i18n::parse_date`, `numeric_date`, `locale::format_month_year`,
  `default_chase_date`; `markdown::parse_title/parse_notes` →
  `InlineSpanModel` / `DetailsNoteBlock`.
- Dispatch `EditTask`; delegation = `person_commands` (`EditTask` then
  `Delegate`) with localised errors. Move `DetailsEditor::person_commands` and
  `open_person_picker` out of GPUI tally-app into tally-shell/viewmodel.
- List hosts it: `details = DetailsEditor(backend:taskID:)` on double-click /
  "Open details…"; `DetailsOverlay(editor:openLink:onClose:)` covering the
  whole window; on `.saved`/`.delegated` refresh rows + Waiting, clear notice,
  reveal selection. While open, list keys and undo/redo stand aside.
- Fold `DetailsInline` into the shared `Shared/Markdown` view.

## List (merged 98d4451) and drag unification (lead)
- One drag type: `UTType.tallyTask` = "dev.tally.task" (ListDrag.swift),
  payload `TaskList.DraggedTask` JSON `{id, title}`; the shell's
  `TaskDragItem` decodes the same JSON. App Info.plist exports `dev.tally.task`.
  Day and Waiting rows switch from placeholder text payloads to `DraggedTask`.
- Snapshot: per-row `title_spans`; heading section id + icon; project header
  from `projects()`, `project_meta()`, `folders()`; `long_date(today)`; picker
  chase date `numeric_date(default_chase_date)`; `completing()`, `error()`;
  rows revision + row diffs (spike row table) for 50k.
- Move from GPUI view code to tally-shell: `TaskListView::snooze` (exact
  SnoozeWaiting wording), `apply_drop` + `inbox_drop_notice` (previous
  project's name), `act_on_task`, refresh after complete/drop/filter/
  clearSearch, `capture_command`, `ManagementEdit::SetProjectColor`.
- Intents (`TaskListIntent`): `openDetails`, `clearAppNotice`,
  `toggleTriage`, `toggleShortcuts`, `openSectionEditor`, `requestArchive`,
  `renameProject`, `changeIcon(.project/.section)`, `dataChanged` (refresh
  sidebar counts and other screens).
- Shell hooks: `chooseFilter`, `.taskDropDestination(target, model:)` on
  Inbox/project rows, `draggingTaskID`, `ProjectContextMenu(project:model:)`,
  `flushCompletions()` before undo/quit/mode switch, `closeDelegatePicker()` on
  mode switch, `editingText` gates undo/redo, shared `appNotice`.
- Writes are synchronous; spike recommends async at 50k (evaluate in wave 3).
- Fold `DetailsInline` into `InlineMarkdownText`; screens swap their local
  plain-text title helpers (`dayTitle`, `focusTitle`, `triageWaitingTitle`)
  for `InlineMarkdownText`.

## Bugs found in shared code (fix before release)
- Date parsing: under a `dd.MM.yy` region, `parse_date("06.12.2")` returns
  0002-12-04 instead of refusing; deleting one digit of a date and saving
  files the task in year 2. In `tally_core::parse_date_input` or
  `tally_platform::locale::parse_date`; present in GPUI too. (Details agent.)
  Fixed in wave 4: `locale::parse_date` accepts a year only as four digits,
  or two where the regional format is `yy`; `parse_date_input` only takes
  four-digit years.

## App root (wave 3, App agent): how integrations plug in
- Root: `Views/AppRootView.swift` = TallyUI `ShellView(backend: ShellAdapter,
  content: { core.screen(for: $0) }, projectMenu:)` with the overlay above it.
- `makeScreen(core:)` is called once per mode (cached in `TallyCore`); keep
  the screen model in the returned view or the Integration, not per call.
- Refresh: observe `core.revision` (`.onChange(of: core.revision)`); it moves
  on undo/redo, capture, wakes that changed data, backup, mode switches, an
  overlay closing and every `core.dataChanged()`. Call `core.dataChanged()`
  after a mutation other screens or the sidebar counts can see.
- Intents: `core.openDetails(taskID:)`, `openManagement(_:)`, `closeOverlay()`,
  `show(_:)`, `toggleTriage()`, `clearNotice()`, `dataChanged()`.
- List: call `core.registerList(model)` with the `TaskListScreenModel`; it
  routes `TaskListIntent`s to `core.handle(_:)` (project-menu flows open the
  management overlay straight on their `ManagementEntry`: section, rename,
  archive, icon), and gives the sidebar `chooseFilter`, `drop`,
  `editingText` and `closeDelegatePicker`.
- Undo gate: an editor AppKit does not see as first responder calls
  `core.setTextEditor("<name>", active:)`.
- Dev: `TALLY_DEV_SCREEN=<mode>` opens on that mode inside the shell
  (`TALLY_DEV_SCREEN_ALONE=1` for the screen alone); `TALLY_DEV_DRIVE`
  (DEBUG) scripts menu items, keys and screenshots (`Core/DevDriver.swift`).

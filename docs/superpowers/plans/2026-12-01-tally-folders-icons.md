# Tally v6 — Folders and Icons Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add one grouping level above projects (Folder), icons on folders/projects/sections from a bundled Tabler set, section headings in the project list, an inline task composer, hover/pressed states, the wordmark beside the traffic lights, and a `?` shortcut sheet.

**Architecture:** Schema v6 adds a `folders` table and `icon` columns; folders are loaded into the controller, mutated through journaled commands with targeted undo operations, and cached in the view model for the sidebar. The app vendors Tabler SVGs, compiles a build-time index, serves them through GPUI's `AssetSource`, and renders them as tinted masks. UI changes layer on the existing Paper & Ink tokens.

**Tech Stack:** Rust 2024, GPUI 0.2.2, SQLCipher/rusqlite, jiff, cargo-nextest.

**Spec:** `docs/superpowers/specs/2026-12-01-tally-folders-icons-design.md`

## Global Constraints

- Offline: no runtime network; the icon set ships in the binary.
- Schema changes append migration v6; v5 vaults and backups must upgrade.
- Only the six new commands journal. Existing project/section/person commands keep today's non-undoable behaviour.
- Icon values are `NULL` or `tabler:<slug>`; unknown slugs render nothing.
- Folder names are display names: spaces allowed, unique case-insensitively via `name_folded`.
- 16 ms interaction and 200 ms startup budgets unchanged.
- Existing keyboard actions keep their behaviour.
- Serif `.New York` for titles, system sans for content; colour tokens from `ui/theme.rs`.

## Review Focus

1. **Migration on a real v5 vault** — every task, project, section, person, block, held row, setting, and undo entry survives; a failed migration leaves `user_version` unchanged.
2. **Folder deletion** — projects are unfiled, never deleted or orphaned; undo restores the folder and its links.
3. **Folder names** — case-insensitive duplicates refused, whitespace-only refused, spaces inside allowed.
4. **Unknown icon slugs** — stored rows naming an icon that is not in the bundle render no glyph and never panic.
5. **Icon index without network** — `cargo build` from a clean checkout works offline and the app starts if the icon blob is missing (falls back to no icons).
6. **Pointer states** — hover/pressed styling never consumes a click or steals keyboard focus from the list.

---

## File Map

**Create**
- `crates/tally-store/src/folder_repo.rs` — folder CRUD, project links, icon writes.
- `crates/tally-app/build.rs` — compile `assets/icons/tabler/*.svg` into `OUT_DIR/tabler.bin`.
- `crates/tally-app/src/ui/icons.rs` — catalogue, search, asset source.
- `crates/tally-app/src/ui/icon_picker.rs` — picker modal.
- `crates/tally-app/src/ui/text_field.rs` — shared single-line field + IME handler.
- `crates/tally-app/src/ui/shortcuts.rs` — shortcut table + sheet.
- `assets/icons/tabler/*.svg`, `assets/icons/tabler/LICENSE` — vendored set (pinned 3.55.0).

**Modify**
- `crates/tally-core/src/entities.rs` — `Folder`, `IconTarget`, icons on project/section.
- `crates/tally-core/src/ids.rs` — `FolderId`.
- `crates/tally-core/src/ports.rs` — folder/icon sink methods, event kinds.
- `crates/tally-core/src/undo.rs` — folder/icon undo ops.
- `crates/tally-core/src/controller.rs` — commands, seed.folders, targeted undo.
- `crates/tally-store/src/migrations.rs` — v6 SQL.
- `crates/tally-store/src/lib.rs`, `project_repo.rs`, `task_repo.rs` — wiring, icons.
- `crates/tally-app/src/app.rs` — load folders, assets, menu item, startup.
- `crates/tally-app/src/view_model.rs` — sidebar tree, headings, picker state, composer state.
- `crates/tally-app/src/ui/*` — sidebar, task_list, management, theme, capture_overlay, mod.

---

### Task 1: Folder entity, IDs, and schema v6

**Files:**
- Modify: `crates/tally-core/src/ids.rs`, `entities.rs`, `ports.rs`, `lib.rs`
- Modify: `crates/tally-store/src/migrations.rs`, `lib.rs`, `project_repo.rs`, `task_repo.rs`
- Create: `crates/tally-store/src/folder_repo.rs`
- Test: inline `#[cfg(test)]` modules plus `crates/tally-store/tests/encrypted_store.rs`

**Interfaces:**
- Produces: `FolderId`; `Folder { id, name, icon, position, created_at }` with `new(name, position, created_at) -> Result<Self, DomainError>`, `rename(&mut self, name)`, `set_icon(&mut self, Option<String>)`, `validate_icon(&str) -> bool`; `IconTarget { Folder(FolderId), Project(ProjectId), Section(SectionId) }`.
- Produces: `TaskStore::{folders, commit_folder, delete_folder, set_project_folder, set_icon}`.
- Produces: `Project.icon: Option<String>`, `Project.folder_id: Option<FolderId>`, `Section.icon: Option<String>`.

- [ ] **Step 1: Write failing domain tests** — folder name rules: `"Side Projects"` accepted, `"  "` → `DomainError::EmptyName`, a 121-char name rejected; icon shape: `"tabler:home"` and `None` accepted, `"home"`, `"tabler:"`, `"tabler:Home"` rejected.
- [ ] **Step 2: Run** `cargo nextest run -p tally-core folder` — expect missing type errors.
- [ ] **Step 3: Add `FolderId`, `Folder`, `IconTarget`, and icon fields** following `Project`'s patterns; expose from `lib.rs`.
- [ ] **Step 4: Add migration v6 SQL** from the spec (folders table, unique folded name index, three columns, project folder index). Add a `# Version 6` doc section.
- [ ] **Step 5: Write failing store tests** — open a v5 fixture, migrate, assert tasks/projects/sections/persons/undo counts unchanged and `PRAGMA user_version = 6`; round-trip a folder; delete a folder and assert its projects keep rows with `folder_id IS NULL`; set/clear an icon on each target; unknown icon text round-trips unchanged.
- [ ] **Step 6: Implement `folder_repo.rs`** and extend `project_repo`/`task_repo` row mapping for `folder_id` and `icon`.
- [ ] **Step 7: Run** `cargo nextest run -p tally-store` — all pass.
- [ ] **Step 8: Commit** `feat(store): folders, icons, and schema v6`.

---

### Task 2: Controller commands and targeted undo

**Files:**
- Modify: `crates/tally-core/src/controller.rs`, `undo.rs`, `ports.rs`, `lib.rs`
- Test: controller tests inline

**Interfaces:**
- Consumes: Task 1 types and sink methods.
- Produces: `Command::{CreateFolder{name}, RenameFolder{id,name}, DeleteFolder(id), MoveFolder{id,position}, SetProjectFolder{project,folder}, SetIcon{target,icon}}`; `ControllerSeed.folders: Vec<Folder>`; `Controller::{folders, project_folder, icons}` accessors.
- Produces: `UndoOp::{RestoreFolder(Folder), DeleteFolder(FolderId), SetProjectFolder{project,folder}, SetIcon{target,icon}}`.

- [ ] **Step 1: Write failing tests** — create/list order; rename to duplicate refused; delete unfiles projects; move reorders densely; set/clear icons on all three targets; undo/redo each of the six; `CreateProject` still adds no undo entry.
- [ ] **Step 2: Run** `cargo nextest run -p tally-core folder` — fail.
- [ ] **Step 3: Implement commands** with `EventKind::{FolderCreated, FolderRenamed, FolderDeleted, FolderMoved, IconChanged}`; keep folders in `Vec<Folder>` sorted by position.
- [ ] **Step 4: Implement targeted undo** — `record_entity_undo(label, undo_ops, redo_ops)` pushes via `sink.push_undo`; `apply_undo`/`apply_redo` handle the new ops by writing through the sink and updating the in-memory folders/projects/sections.
- [ ] **Step 5: Run** the task tests, then `cargo nextest run -p tally-core` — all pass.
- [ ] **Step 6: Commit** `feat(core): folder and icon commands with undo`.

---

### Task 3: View-model sidebar tree and icons

**Files:**
- Modify: `crates/tally-app/src/view_model.rs`, `crates/tally-app/src/app.rs`
- Test: view-model tests inline

**Interfaces:**
- Produces: `SidebarKind::{Folder(FolderId), FolderProject(FolderId, ProjectId), UnfiledProject(ProjectId)}` (existing `Project` kept for compatibility where used).
- Produces: `SidebarItem { kind, label, count, due, icon: Option<String>, depth: u8, collapsed: bool }`.
- Produces: `TaskListViewModel::{folders, toggle_folder(id), folder_collapsed(id)}`; order: folder by position, projects by name inside, unfiled last.
- Produces: `ManagementViewModel::{folders, folder_target, icon_picker}` state used by later tasks.

- [ ] **Step 1: Write failing tests** — tree order; collapsed folder hides children but keeps its count; unfiled group appears only with unfiled projects; icon string is passed through; counts unchanged.
- [ ] **Step 2: Run** `cargo nextest run -p tally-app sidebar` — fail.
- [ ] **Step 3: Implement** the tree build in `refresh`; add collapse state as a `BTreeSet<FolderId>` on the view model.
- [ ] **Step 4: Load `folders` in `TallyApp::load`** and pass to `ControllerSeed`; refresh on undo.
- [ ] **Step 5: Run** view-model tests.
- [ ] **Step 6: Commit** `feat(app): folder tree in the sidebar cache`.

---

### Task 4: Icon pipeline

**Files:**
- Create: `assets/icons/tabler/` (vendored), `crates/tally-app/build.rs`, `crates/tally-app/src/ui/icons.rs`
- Modify: `crates/tally-app/src/app.rs`, `crates/tally-app/src/ui/mod.rs`, `Cargo.toml` if a build-dependency is needed

**Interfaces:**
- Produces: `IconCatalogue::{catalogue(), search(query, category, limit), svg(slug), name(slug)}`; `TallyAssets` implementing `gpui::AssetSource`.
- Produces: `assets/icons/tabler/LICENSE` (MIT).

- [ ] **Step 1: Vendor Tabler 3.55.0 outline SVGs** — download the npm tarball, copy `package/icons/outline/*.svg` and `LICENSE`; record the version in `assets/icons/tabler/VERSION`.
- [ ] **Step 2: Write the failing test** — catalogue has ≥ 5,000 icons; every entry has non-empty SVG bytes; `search("home")` includes `home`; `svg("does-not-exist")` is `None`.
- [ ] **Step 3: Implement `build.rs`** — walk the SVGs, parse `tags:`/`category:` comment lines, write `OUT_DIR/tabler.bin` (`u32 count`, then per icon `u16 name len`, name, `u16 category len`, category, `u16 tags len`, tags, `u32 svg len`, bytes).
- [ ] **Step 4: Implement `icons.rs`** — parse once with `OnceLock`; lowercase search index; prefix/contains ranking; `AssetSource::load("icons/tabler/<slug>.svg")` returns the stored bytes; `list` returns slugs.
- [ ] **Step 5: Pass assets** to both `Application::new()` sites with `.with_assets(TallyAssets)`.
- [ ] **Step 6: Run** `cargo nextest run -p tally-app icons`; then launch; expect no panic.
- [ ] **Step 7: Commit** `feat(app): bundle the Tabler icon set`.

---

### Task 5: Sidebar folders, icons, wordmark, action row

**Files:**
- Modify: `crates/tally-app/src/ui/sidebar.rs`, `task_list.rs`, `theme.rs`

**Interfaces:**
- Consumes: Task 3 sidebar items; Task 4 `icons::svg(slug)`.
- Produces: `ui::icons::icon(name, size, color) -> impl IntoElement` (a tinted `svg()` with a fixed `id`).

- [ ] **Step 1: Add `TITLE_STRIP`-aligned wordmark** at x 88, 13 pt serif; move sidebar content padding to 56.
- [ ] **Step 2: Render folder rows** — chevron, icon, name, count; click toggles collapse; indent project rows by 12 pt with a 14 pt icon.
- [ ] **Step 3: Add the permanent footer row** `+ Project · + Folder · People`, each opening the management panel on its tab.
- [ ] **Step 4: Visual QA** light and dark; folder with no projects, 20 projects, long names truncate.
- [ ] **Step 5: Commit** `feat(app): folders and icons in the sidebar`.

---

### Task 6: Section headings in the list

**Files:**
- Modify: `crates/tally-app/src/view_model.rs`, `crates/tally-app/src/ui/task_list.rs`

**Interfaces:**
- Produces: `ListRow::{Task(TaskId), Heading(SectionId)}`; `display_rows: Vec<ListRow>`; `rows` stays task-only for selection and tests.
- Produces: `section_icon(section) -> Option<&str>` lookup for rendering.

- [ ] **Step 1: Write failing tests** — headings appear only in a project filter; order follows section position; empty sections omitted; unsectioned tasks last; `ViewKey::Down` from the last task before a heading lands on the next task, never a heading.
- [ ] **Step 2: Run** `cargo nextest run -p tally-app heading`.
- [ ] **Step 3: Implement** heading rows at 44 pt, non-selectable, icon + name + hairline; click opens the icon picker for that section.
- [ ] **Step 4: Run** the view-model and key tests.
- [ ] **Step 5: Commit** `feat(app): section headings in the project list`.

---

### Task 7: Icon picker

**Files:**
- Create: `crates/tally-app/src/ui/picker.rs` (icon picker overlay)
- Modify: `crates/tally-app/src/view_model.rs`, `task_list.rs`, `ui/mod.rs`

**Interfaces:**
- Produces: `IconPickerState { target: IconTarget, query: String, selected: usize, category: Option<String>, recents: Vec<String> }`; `open_icon_picker(target)`; `icon_picker_key(...) -> IconPickerAction`.
- Produces: assignment through `Command::SetIcon`.

- [ ] **Step 1: Write failing tests** — typing filters; arrows move by one and wrap rows; Enter returns `Assign(slug)`; empty query lists recents first; Esc closes; assigning updates recents (max 12).
- [ ] **Step 2: Implement the overlay** — search field, recents row, category chips, 8-column grid, "No icon" cell, empty state.
- [ ] **Step 3: Wire** from management rows and section headings; dispatch `SetIcon` and notify.
- [ ] **Step 4: Visual QA** at 760×560 and 1040×720, both schemes.
- [ ] **Step 5: Commit** `feat(app): icon picker`.

---

### Task 8: Management panel

**Files:**
- Modify: `crates/tally-app/src/ui/management.rs`, `view_model.rs`

**Interfaces:**
- Consumes: Tasks 2, 3, 7.
- Produces: `ManagementMode::{Folders, Projects, Sections, People}`; folder create/rename/move/delete actions; project folder chooser.

- [ ] **Step 1: Write failing view-model tests** — create folder; rename loads the name into the input; move up/down sends `MoveFolder`; delete requires confirmation then sends `DeleteFolder`; project folder chooser including "No folder"; sections grouped by project.
- [ ] **Step 2: Implement the four tabs** with icon buttons on every row.
- [ ] **Step 3: Run** `cargo nextest run -p tally-app management`.
- [ ] **Step 4: Commit** `feat(app): folder and icon management`.

---

### Task 9: Shared text field and inline composer

**Files:**
- Create: `crates/tally-app/src/ui/text_field.rs`
- Modify: `crates/tally-app/src/ui/capture_overlay.rs`, `task_list.rs`, `view_model.rs`, `app.rs`

**Interfaces:**
- Produces: `TextFieldState { text, selection, marked }` with `insert`, `backspace`, `delete_forward`, `move_left/right`, `select_all`, `clear`; `TextField` element implementing `EntityInputHandler`.
- Produces: `Command::CaptureContext { text, project, due }` (single command) or a `capture_into` context parameter.
- Produces: `ComposerState { focused, text }` on the list view; `n`/click focuses, Enter files, Esc clears.

- [ ] **Step 1: Extract the field** with no behaviour change; run existing capture tests and a manual capture check.
- [ ] **Step 2: Write failing tests** — composer inherits the project filter; Today sets due today; Inbox/All set neither; one undo entry; keys are gated while focused.
- [ ] **Step 3: Implement the composer row** at the top of the list plus the header `+ New task` action and empty-state copy.
- [ ] **Step 4: Run** `cargo nextest run -p tally-app composer`.
- [ ] **Step 5: Commit** `feat(app): inline task composer`.

---

### Task 10: Hover, pressed, and focus states

**Files:**
- Modify: `crates/tally-app/src/ui/theme.rs`, all UI files with click handlers

**Interfaces:**
- Produces: `Theme.pressed` (`#E7DFCF` light, `#2A2620` dark).

- [ ] **Step 1: Add the token and a `clickable(theme)` helper** that applies hover, active, cursor, and rounded corners consistently.
- [ ] **Step 2: Apply** to sidebar rows, task rows, folder rows, header actions, step buttons, tabs, picker rows, calendar columns, day cards, modal buttons.
- [ ] **Step 3: Visual QA** — every control shows hover and press; no click is swallowed; keyboard focus unaffected.
- [ ] **Step 4: Commit** `feat(app): hover and pressed states across the interface`.

---

### Task 11: Shortcut sheet

**Files:**
- Create: `crates/tally-app/src/ui/shortcuts.rs`
- Modify: `crates/tally-app/src/ui/task_list.rs`, `app.rs`

**Interfaces:**
- Produces: `SHORTCUTS: &[ShortcutGroup]`, `ShortcutGroup { scope, rows: &[(keys, action)] }`; sheet open state on the list view; `ToggleShortcuts` menu action.

- [ ] **Step 1: Write a failing test** — every group non-empty; no duplicate key label within a scope; the table includes `⌘1`–`⌘6`, `⌘Z`, `⇧⌘Z`, `⇧⌘B`, `⌥Space`, `?`.
- [ ] **Step 2: Transcribe** the README keymap into the table.
- [ ] **Step 3: Implement the modal** — three columns, grouped, `?` toggles, Esc closes, menu item.
- [ ] **Step 4: Gate** `?` while any text field is focused.
- [ ] **Step 5: Commit** `feat(app): keyboard shortcut sheet`.

---

### Task 12: Docs, QA, and release

**Files:**
- Modify: `README.md`, `docs/release-notes.md`, `docs/qa/` (new v6 checklist), `scripts/package.sh` if the icon set needs no change (it does not)

- [ ] **Step 1: README** — folders, icons, composer, `?`, folder actions.
- [ ] **Step 2: QA checklist** — every flow, both schemes, migration from a v5 backup, unknown icon fallback.
- [ ] **Step 3: Run** `cargo fmt --check`, `cargo clippy --workspace --all-targets`, `cargo nextest run --workspace`.
- [ ] **Step 4: Package and launch** `scripts/package.sh --install`; verify the installed app opens and folders persist across restart.
- [ ] **Step 5: Commit, PR, merge** to `main`; leave the branch green.

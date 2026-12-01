# Tally v6 — Folders, icons, and interface polish

Date: 2026-12-01
Status: design for approval
Builds on: the Paper & Ink redesign (v5.1)

## Intent

Tally organizes work with one flat project list. People run two lives in it —
work and personal — and today those projects sit side by side with no structure
above them. They also scan the sidebar by name only, which gets slow past ten
projects, and nothing in the window tells a new person how to add a task.

This slice adds one level above projects (**Folder**), gives folders, projects,
and sections a shared icon vocabulary, and closes the interface gaps: the
wordmark moves beside the window controls, controls gain hover and pressed
states, the list gains a visible way to add a task, and `?` opens a keyboard
reference.

## Goals

- A real Folder entity: named, ordered, one level, holding any number of
  projects; a project belongs to at most one folder and can move between them.
- Icons on folders, projects, and sections from a bundled, offline, searchable
  set of about 6,000 marks.
- A picker that makes choosing from 6,000 icons quick: search, categories,
  recents, keyboard-first.
- Sidebar shows folders as collapsible headings with their projects beneath;
  unfiled projects stay under a plain "Projects" heading.
- "Tally" sits immediately to the right of the traffic lights.
- Every clickable control has hover, pressed, and (where text is edited) focus
  states.
- A permanent inline composer at the top of the list plus a header action, so
  creating a task is obvious and fast.
- `?` opens a shortcut sheet; the same sheet is in the Tally menu.

## Non-goals

- Nested folders, folder filters/pages, folder colour, per-icon colour.
- Drag and drop, custom icon upload, icon editing beyond picking.
- Animated transitions. States change immediately.
- Sync, sharing, or network access of any kind.
- Changing the meaning of "section": it remains a subdivision inside a project.

## Constraints

- Local-only and offline: the icon set ships in the binary.
- 16 ms interaction and 200 ms startup budgets stay.
- Schema changes append migration v6; v5 vaults and backups must upgrade.
- The six new commands are journaled with targeted before/after operations, so
  only they become undoable. Existing entity commands keep today's undo
  behaviour; `set_icon` must not drag project or section edits into the journal.
- Existing keyboard actions keep their behaviour.

## Terminology

| Level | Meaning | Example |
| --- | --- | --- |
| Folder | Top grouping, one level, holds projects | Work, Personal |
| Project | A body of work with sections and tasks | Website relaunch |
| Section | A subdivision inside one project | Copy, Design |

## Approaches considered

### Grouping

1. **Folder entity with `projects.folder_id`** (chosen). One nullable reference,
   folder owns name/order/icon, projects movable, undoable. Matches the mental
   model and keeps queries simple.
2. Free-text `projects.folder` label. No migration for a table and no ordering,
   but no identity: two spellings split a folder, renaming is a bulk edit, and
   there is nothing to anchor an icon or a collapse state.
3. Many-to-many tags. More flexible than asked for and changes filtering
   semantics; rejected as scope creep.

### Icons

1. **Tabler outline, vendored** (chosen). About 5,900 distinct 24 px outline
   icons under MIT, each file carrying `tags:` and `category:` comments that
   become the picker's search index. One visual weight, tinted by text colour,
   so icons inherit Paper & Ink.
2. Lucide: about 1,600 icons, ISC, the tightest drawing, but too small for the
   request.
3. Phosphor: about 1,500 shapes in six weights. Feels large on disk but one
   weight covers fewer distinct ideas than Tabler.
4. Material Symbols: about 3,700, Apache-2.0, but a heavier filled style that
   fights the interface.

### Icon picker

1. **Modal grid** (chosen): search field, category row, recents row, 8-column
   grid, arrows/typing/Enter/Esc. Room to browse, consistent with the
   management modal.
2. Popover anchored to the row. Faster for one assignment, but cramped and it
   needs a new popover primitive.

### New task

1. **Inline composer plus header action** (chosen): a permanent "New task…" row
   above the list; typing and Enter files through the existing capture path;
   the header `+ New task` focuses it. Best daily feel and the clearest answer
   to "nowhere tells me how".
2. Header button opening the floating capture panel. Cheap and reuses tested
   code, but it moves the person to another window for a one-line action.

### States

1. **Immediate hover/pressed/focus** (chosen): wash changes with no animation.
   Instant, cheap, protects the frame budget.
2. Animated fades via GPUI's animation API. Softer, but adds per-frame work for
   no informational gain.

## Design

### Data model (schema v6)

```sql
CREATE TABLE folders (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  name_folded TEXT NOT NULL,
  icon TEXT,
  position INTEGER NOT NULL,
  created_at TEXT NOT NULL
);
CREATE UNIQUE INDEX folders_name_unique ON folders(name_folded);

ALTER TABLE projects ADD COLUMN folder_id TEXT REFERENCES folders(id);
ALTER TABLE projects ADD COLUMN icon TEXT;
ALTER TABLE sections ADD COLUMN icon TEXT;
CREATE INDEX projects_folder_id ON projects(folder_id);
```

- `icon` is `NULL` or `tabler:<slug>`. Core validates the shape (set prefix,
  slug of `[a-z0-9-]`, ≤ 64 characters) and does not know the catalogue; the
  app resolves unknown slugs to "no icon".
- Folder names are unique case-insensitively, using the same `name_folded`
  convention as projects. They are display names, not capture tokens, so
  spaces are allowed: folders use `validate_name`, not `validate_token_name`.
- Deleting a folder sets `folder_id = NULL` on its projects in the same
  transaction. It never deletes a project.
- Ordering is `folders.position`; relinking preserves a dense 0..n order.
- Icons are optional everywhere. No icon means no glyph, not a placeholder.

### Domain and controller

New commands, all journaled with before/after snapshots like existing ones:

| Command | Notes |
| --- | --- |
| `create_folder(name)` | Rejects duplicates and empty/too-long names |
| `rename_folder(id, name)` | Same validation, keeps position |
| `delete_folder(id)` | Unfiles its projects |
| `move_folder(id, position)` | Dense reorder |
| `set_project_folder(project, folder?)` | `None` unfiles |
| `set_icon(target, icon?)` | Target: folder, project, or section |

Undo and redo cover all six. Deleting a folder and undoing restores the folder
and its project links. The journal records targeted operations (`folder`,
`project_folder`, `icon`) rather than whole-table snapshots, so project,
section, and person commands added before v6 stay outside undo exactly as they
are today.

### Icon catalogue and assets

- Vendor Tabler outline at a pinned release under `assets/icons/tabler/`, plus
  the upstream MIT `LICENSE`. The set is committed; nothing downloads at
  runtime.
- `crates/tally-app/build.rs` reads every SVG once, extracts the `tags:` and
  `category:` comment lines, and writes a single `OUT_DIR/tabler.bin`:
  count, then per icon `name`, `category`, `tags`, and raw SVG bytes. The
  build fails if a filename or header is malformed.
- `ui/icons.rs` parses that blob once into a static catalogue and exposes
  `search(query)`, `svg(name)`, and `name_of(slug)`.
- `TallyAssets` implements GPUI's `AssetSource`, serving
  `icons/tabler/<slug>.svg` from the blob; both `Application::new()` call sites
  pass it with `.with_assets(...)`.
- Rendering uses `gpui::svg()` at 16 pt (14 pt inside dense rows), coloured by
  the surrounding text colour. Icons are monochrome by design.

### Sidebar

```
Tally                                    ← top strip, next to the lights
Day                               ⌘2
Inbox                              1
Today                              0
Waiting                            0
All                                1

▾ Work                             12    ← folder: chevron, icon, name, count
    ◆ Website relaunch              7    ← project: icon, name, count
    ◆ Quarterly report              5
▸ Personal                          4
Projects                                  ← unfiled heading, only when needed
    ◆ Reading list                  4
+  People
```

- Folder rows toggle collapse; collapsed state is session state, not persisted.
- Clicking a folder row only expands/collapses; it is not a filter. Clicking a
  project keeps today's filter behaviour.
- Folder and project icons render at 14 pt in the row, muted, and switch to the
  selected text colour when the row is selected.
- The "Projects" heading appears only when at least one project has no folder,
  and carries no actions.
- A permanent action row sits at the bottom of the sidebar: `+ Project`,
  `+ Folder`, and `People`. They open the management panel on the matching tab,
  so the panel is reachable even when every project is filed or on a new vault.

### List

- **Section headings.** In a project-filtered list, sections render as heading
  rows in position order: icon, section name, and a hairline baseline. Only
  sections with at least one visible task appear. Unsectioned tasks follow the
  last heading with no heading of their own. All, Inbox, Today, and Waiting stay
  a flat list — headings are a property of one project's view.
- Heading rows keep the same 44 pt height as task rows, so the existing
  virtualized list, scroll-to-index, and selection math keep working without a
  second list primitive.
- Headings are not selectable: `j`/`k` and the arrows step over them, Enter on a
  heading does nothing, and scroll-to-selection lands on a task. A heading can
  be clicked to open its section's icon picker, which is the one interactive
  affordance on the row.
- A composer row sits between the search line and the rows:
  `+  New task…`. Clicking or pressing `n` focuses it; typing edits it; Enter
  files through the same parser as capture and keeps focus for the next task;
  Esc clears and blurs. A focused composer draws a 1 pt accent rule beneath it.
- The header gains a quiet `+ New task` action before the WIP meter; it focuses
  the composer. The empty state reads "Press ⌥Space anywhere, or type below."
- Section headings inside the list show their icon before the name.
- The composer is text-entry state, so undo/redo and list keys are gated while
  it is focused, exactly like search.
- The composer and the capture overlay share one field implementation: the
  overlay's `EntityInputHandler` element and state are lifted into a reusable
  `ui/text_field.rs` with caret positions, selection, and marked (IME) text.
  Capture keeps its behaviour; the composer gains the same editing quality
  inline.

### Management panel

- Tabs become **Folders · Projects · Sections · People**.
- **Folders tab:** creates folders and lists them with icon button, name,
  project count, and row actions — rename (loads the name into the input),
  move up/down, and delete. Delete asks for confirmation and states that the
  folder's projects move to unfiled.
- **Projects tab:** each project row exposes change icon and a folder chooser
  listing every folder plus "No folder".
- **Sections tab:** lists sections grouped under their project name, with a
  `+ Section` action per project heading and an icon button per section. The
  project heading keeps repeated section names unambiguous.
- Every icon button opens the picker modal over the panel.

### Icon picker

- Full-window overlay: title "Choose an icon", search field, recents row (last
  12 assignments in this session), category chips, and a grid of 8 columns.
- Search matches name, tags, and category, case-insensitively; results are
  ranked name-prefix, then name-contains, then tag match.
- Keyboard: typing filters, arrows move by cell/grid, Enter assigns, Esc
  cancels. Clicking a cell assigns. A "No icon" cell clears the assignment.
- Empty results show "No icons match".

### Window chrome and states

- "Tally" moves into the 36 pt top strip at x = 88, vertically centred, set in
  13 pt `.New York` semibold, in secondary text colour. The sidebar's first row
  moves down to 56 pt. The drag strip still spans the full width.
- State table, applied to every clickable element:

| State | Treatment |
| --- | --- |
| Hover | `hover` wash, text to primary, pointer cursor |
| Pressed | `pressed` wash (new token), no movement |
| Selected | `selected` wash, 2 pt accent rule where rows use one |
| Focused (inputs) | 1 pt accent border or underline |
| Disabled | faint text, no pointer, no wash |

- New `Theme` token: `pressed` (`#E7DFCF` light, `#2A2620` dark).

### Shortcut sheet

- Modal overlay, three columns, grouped: Global, List, Day, Triage, Calendar,
  Focus, Overview, Waiting, Capture. Each row is `keys` then `action`.
- Opened by `?` on any non-text screen and by **Tally → Keyboard Shortcuts**;
  closed by `?`, Esc, or clicking outside.
- Content comes from one static table in `ui/shortcuts.rs`. The table is
  display-only: key dispatch stays in the existing handlers, because routing
  every screen through a data table would put nine tested key paths at risk.
  A unit test rejects duplicate key labels within a scope, and the QA checklist
  compares the sheet with the README keymap.

## What is left to the builder

Exact icon glyph choices for folder defaults, grid cell size, category chip
list, column order in the sheet, the precise search ranking weights, and how the
shared text field is split between state and element.

## Testing

- Core: folder create/rename/delete/move, name uniqueness, project move,
  icon set/clear validation, undo/redo of each.
- Store: v5 → v6 migration keeps every row; folder and icon round-trips;
  deleting a folder nulls `folder_id`; backup/restore across v6.
- View model: sidebar tree order, unfiled group, counts, collapse toggling,
  icon resolution (known, unknown, none); heading rows only in a project view,
  in section order, hiding empty sections, with selection skipping headings.
- App: icon catalogue loads, search finds by tag, shortcut table covers every
  binding and has no duplicate key within a scope.
- Manual QA: v6 checklist covering folders, icons, composer, `?`, states, and
  both schemes.

## Slices

1. Schema v6, folder domain, store repositories, icon columns (tests).
2. Controller commands, journal/undo, view-model folder tree (tests).
3. Icon vendoring, build index, asset source, catalogue search (tests).
4. Sidebar folders and icons; project section headings; management panel tabs
   and actions.
5. Icon picker modal.
6. Shared text field, inline composer, title placement, hover/pressed/focus
   pass, shortcut sheet.
7. Docs, QA checklist, package/install, merge.

## Risks

- Vendoring ~6,000 SVGs grows the repository by a few megabytes and the binary
  by a similar amount; the build index keeps startup reading one blob.
- Migration v6 touches existing vaults; the tests must prove v5 rows survive
  and that a failed migration leaves the schema untouched.
- The inline composer must not weaken undo gating or steal keys from the list.
- The picker must stay under a frame per keystroke; search runs over a
  pre-built lowercase index.
- Lifting the capture field into a shared component touches working IME and
  selection code; the overlay's behaviour must be covered by tests or a manual
  QA pass before and after the move.

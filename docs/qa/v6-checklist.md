# v6 QA checklist

## Migrate
1. Back up a v5 vault; open it with this build.
2. Every task, project, section, person, block, setting, and undo entry is
   still there; `PRAGMA user_version` is 6.

## Folders
3. `+ Folder` creates a folder; a duplicate name ignoring case is refused.
4. Clicking a folder expands/collapses its projects; the count stays.
5. A project can be filed from the Projects tab and unfiled again.
6. Reordering with ↑/↓ survives a restart.
7. Deleting a folder asks first, unfiles its projects, and undo restores both.

## Icons
8. The picker opens from a folder, project, and section; search by name and by
   tag (for example "house" finds home).
9. Assigning an icon shows it in the sidebar/heading; clearing removes it.
10. A stored icon name that this build does not know renders no glyph.
11. Icons follow the light and dark schemes.

## Sections
12. A project with sections shows one heading per populated section in
   position order; unsectioned tasks follow with no heading.
13. Arrows step over headings; scroll-to-selection lands on a task.

## Composer
14. Clicking **New task…** or pressing `n` focuses it; caret moves with the
   arrows; Shift+arrows select; ⌘A selects all; ⌘V pastes plain text.
15. Enter files and keeps focus; Esc clears and blurs; undo/redo are gated
   while it is focused.

## Interface
16. `?` opens the reference on every screen and closes with `?` or Esc; the
    menu item opens it too.
17. Every control shows hover and pressed states; the wordmark sits beside the
    traffic lights; the window still drags from the top strip.
18. Both schemes, both window sizes (760×560, 1040×720).

# List quick edits: design

Date: 2026-12-05. Branch `feat/list-quick-edits`, stacked on `feat/start-screen-critique` (PR #38).

## Intent

Make the everyday edits in the task list quicker and more direct. You can manage a folder from where you see it, peek at snoozed work without leaving your view, read priority straight off the completion circle, and change priority from the keyboard the way Todoist does.

## Goals

1. **Folder right-click menu.** A folder row in the sidebar gets a context menu, like projects have: **Rename…**, **Change icon…**, then a divider and **Delete…**. These call the existing management actions (`startRename(folder:)`, `openIconPicker(.folder)`, `requestFolderDelete`), so the confirmation and the "projects become unfiled" behaviour stay as they are today.
2. **Show snoozed (approach A).** A toggle, **View ▸ Show Snoozed** with shortcut ⇧⌘S, shows tasks snoozed into the future in the current list (All, Today, a project). Snoozed rows:
   - are dimmed and sort after every unsnoozed row;
   - show `snoozed until Mon 09:00` in their meta, using the same relative-day wording as due labels;
   - wake when you press `s` on one: the snooze clears and the row becomes a normal row. That's the opposite of what `s` does on an awake task.

   Today shows a snoozed task when it would qualify for Today once awake. The toggle is per session and starts off. The menu item shows a checkmark while it's on. The header count says `· N snoozed` while it's on.
3. **Priority in the circle.** The completion ring is stroked in the priority colour: P1 danger red, P2 ochre, P3 blue (`PaperInk.priority`). P4 keeps the neutral `faint` ring. A started task fills the left half in its priority colour; P4 started tasks use `accent`. The separate priority mark (dot/ring) is removed and its column is reclaimed. Hover and completing keep their current accent look.
4. **Priority shortcuts.** With a list row selected, `1` `2` `3` `4` set P1–P4 through `SetPriority`. This is undoable with ⌘Z and doesn't fire on key repeat. The row re-sorts as priority ordering dictates, and the selection follows the task. The `?` shortcut sheet lists the keys as "1–4 priority". The footer hints stay as they are.

## Follow-ups (go to PR #38, not this branch)

- Overdue tasks sort right after started tasks in All, Today and inside project sections. The order is started, overdue, then the existing order.
- The Today date label uses a proper locale format ("Saturday, 5 December" for en; pt-BR equivalent). Drop the year when it's the current year.

## Non-goals

- Inline (in-place) renaming in the sidebar.
- Folder colours.
- A dedicated Snoozed view, or remembering the toggle across launches.
- Priority keys in other screens (Triage, Focus, Day). Only the list for now.

## Anti-goals

- Snoozed rows must never be mistaken for active work. If the dimming doesn't make that unmistakable, it's a failure.
- A colour-only priority signal would undo critique F4. The ring colour differs in lightness as well as hue, and the accessibility label keeps the priority.

## Approaches considered (snoozed)

- **A. Toggle shown in the current list. Picked.** Snoozed work stays in context. It's for peeking, not for a place you visit.
- **B. A Snoozed view in the sidebar.** Rejected: it separates snoozed tasks from their projects and adds a permanent sidebar row.

## Constraints

- The 16 ms interaction budget. Snoozed rows come from the same single query (`include_snoozed`), never a second pass per frame.
- Rust core first: sorting, labels and the toggle state live in `tally-viewmodel`, cross the FFI, and Swift draws them.
- en + pt-BR for every new string, as the catalog test enforces.
- `scripts/check.sh` green. Commits are made by the user, with signing.

## Left to the builder

- Exact dimming (opacity vs `muted` title colour). Pick whichever reads clearly in both appearances and keeps contrast ≥4.5:1 for the label.
- Where the toggle lives in the view model and the FFI snapshot.
- Whether the ring P3 blue passes ≥3:1 against `selected`. If not, adjust within the palette.

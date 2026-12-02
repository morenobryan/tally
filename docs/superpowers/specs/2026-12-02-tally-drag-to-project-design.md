# Tally drag a task onto a project — design

Status: approved in conversation, 2026-12-02.
Queue position: item 4 of the post-v6 queue (after markdown, PR #18).

## Intent

Filing a task into a project currently takes the context menu, triage, or the
details modal's project picker. When a person is scanning a list and sees a
task in the wrong place, the fastest gesture is to pick it up and drop it on
the project in the sidebar, the way a mail client files a message into a
folder.

## Goals

- Drag a task row from the task list, Day, Focus, or Waiting onto a project in
  the sidebar to file it there.
- Drop on **Inbox** to clear the task's project.
- One drop is one undoable command.

## Non-goals

- Reordering rows, or scheduling by drag (README still lists both as not in
  Tally).
- Dropping onto sections, folders, Today, Waiting, or All.
- Dragging several tasks at once.
- Dragging from triage or the details modal.
- Keyboard-driven drag. The context menu and details modal remain the
  keyboard paths.

## Anti-goals

- A plain click that selects or opens a row starts a drag, or a drag fires
  the row's click action.
- A drop that silently does something other than what the highlighted target
  promised.
- Any slowdown of list scrolling or selection.

## Constraints

- GPUI `=0.2.2` drag-and-drop (`on_drag`, `drag_over`, `on_drop`), no new
  dependencies.
- `tally-core` unchanged: the drop dispatches the existing
  `Command::AssignProject { id, project }`. Its rules apply unchanged: an
  archived project is refused, and changing the project clears the section.
- `./scripts/check.sh` must pass.

## Approaches considered

1. **GPUI's built-in drag payloads (chosen).** Rows call `on_drag` with a
   small `DraggedTask` value and a preview view; sidebar rows accept it with
   `drag_over` (highlight) and `on_drop` (dispatch). This is what GPUI
   provides, needs no hit-testing of our own, and keeps clicks intact because
   GPUI only starts a drag after the pointer moves past a threshold.
2. **Hand-rolled mouse tracking.** Mouse-down on a row, mouse-move to follow,
   hit-test the sidebar on mouse-up. Duplicates what GPUI already does and
   risks fighting the existing click handlers. Rejected.

## Decisions

- **Draggable rows:** every row that represents one task on the list screen,
  Day (planned items, unplanned rows, held rows, held previews), Focus (the
  next item and section tasks), and Waiting. Headings, blocks, and non-task
  rows are not draggable.
- **Payload:** the task's id and its title (for the preview).
- **Preview:** a compact pill showing the task title (styled with the existing
  inline-markdown title renderer, one line, truncated) in the surface colour
  with a border, following the pointer.
- **Drop targets:** sidebar rows of kind Project and Inbox. While a task is
  dragged over one, it shows the hover/selected highlight so the person sees
  where it will land. Other sidebar rows show nothing and ignore the drop.
- **Drop on a project:** dispatch `AssignProject { id, project: Some(p) }`.
  Dropping a task onto the project it is already in is a no-op (no command).
- **Drop on Inbox:** dispatch `AssignProject { id, project: None }`. Dropping
  a task that has no project is a no-op.
- **After a drop:** refresh every cached screen the way the context menu's
  actions do (rows, waiting, day), keep the current selection, and show the
  command's error, such as an archived project, in the existing inline notice
  if it is refused.
- **Undo:** unchanged; the existing journal makes the drop one undo step.
- **Modals:** dragging is not possible while the details modal, management
  panel, shortcuts sheet, or a context menu is open (those overlays cover the
  list anyway).

## What is left to the builder

- Exact preview styling within the Paper & Ink tokens.
- Whether the payload type lives in `ui/task_list.rs` or a small new module.
- How each screen's row gets its drag handler (a shared helper is expected).

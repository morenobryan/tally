# Tally task details — design

Status: approved in conversation, 2026-12-01; implemented on feature/task-details.
Queue position: item 2 of the post-v6 queue (after task right-click actions).

## Intent

Tally can capture a task but cannot change it afterwards. Titles are fixed at
capture, notes can only come from a restored vault, and project, section,
dates, and priority can only be changed through the narrow quick actions in
triage and the context menu. People need to refine a task once they know
more about it — lengthen a title, write a paragraph of context, file it, date
it, and rank it — without dropping and re-capturing.

This adds a task details surface opened from the task list. It is the first
queue item that deliberately lifts the README's "no post-capture editing
outside triage" limitation.

## Goals

- Open one task's details from the list without leaving the window.
- Edit title, notes, project, section, priority, due date, and deadline in one
  place.
- Keep every edit undoable as one journal entry.
- Add notes editing that supports paragraphs, wrapping, caret movement,
  selection, clipboard, and IME.
- Keep the list's keyboard model intact: no new modal window, no focus loss on
  the list.

## Non-goals

- Markdown rendering (queue item 3). This surface stores and edits raw text.
- Drag a task onto a project (queue item 4).
- Translation of the new strings (queue item 5).
- Editing delegation: chase dates and resuming waiting work stay in the
  Waiting screen and triage.
- Editing kind or estimate. They remain planner-owned.
- Recurrence, multi-select editing, or bulk edits.
- Mouse drag-selection inside the notes field (click and shift-click only).

## Constraints

- GPUI 0.2.2, no new dependencies.
- macOS 13 or later.
- `tally-core` stays IO-free; persistence goes through `TaskSink`.
- No schema migration: `Task.notes` already exists in the stored payload.
- The list's 16 ms interaction budget and 200 ms startup budget hold.
- `./scripts/check.sh` must pass.

## Approaches considered

### Surface

1. **In-window modal (chosen).** Matches the management panel and the
   existing overlay layer. No new window, no second focus root, and the list
   stays painted behind a dimmed backdrop.
2. **Persistent right-hand inspector.** Easier to keep open while scanning,
   but it steals width from the 40+ task list, changes the shell layout, and
   duplicates every screen's composition. Rejected for this queue item.
3. **Separate window.** Only justified for global capture; a task is already
   selected in a window. Rejected.

### Notes editing

1. **One paragraph per single-line field.** Reuses the existing field
   untouched, but long paragraphs scroll horizontally and caret movement
   between paragraphs becomes a special case. Rejected.
2. **A real multiline element (chosen).** Wraps at the field width, paints
   caret and selection from GPUI's `WrappedLineLayout`, and scrolls to keep
   the caret visible. More work, but it is the thing the queue item exists
   for.

### Saving

1. **Live apply on every keystroke.** Consistent with Tally's immediate
   commands, but writes one undo entry per keystroke and one audit event per
   character. Rejected.
2. **Staged draft, one commit (chosen).** Text and choices stay local until
   Save; one `EditTask` command writes one event, one journal entry, and one
   `updated_at`. Esc discards.

## Decisions

### Domain

- Add `Command::EditTask { id, title, notes, project, section, priority,
  due_on, deadline_on }`. It is atomic: all fields are validated before any
  row is written.
- Add `EventKind::TaskEdited` (stored as `task_edited`), one event carrying
  the before and after task snapshots, and emit `Change::Updated(id)`.
- Title rules reuse `Task::new`: trim, non-empty, at most
  `MAX_TITLE_GRAPHEMES` (500).
- Notes are trimmed. Whitespace-only becomes `None`. Add
  `MAX_NOTES_GRAPHEMES = 10_000` and `DomainError::NotesTooLong`.
- Due and deadline may each be set or cleared. If both are set and the due
  date is later than the deadline, refuse with `DomainError::DueAfterDeadline`
  and write nothing. This is stricter than capture's "deadline wins" rule
  because silently deleting a field the person typed into the modal is worse
  than an inline error.
- Project and section validation reuse the assign rules: a project must exist
  and not be archived; a section must exist, belong to the chosen project,
  and that project must be active. Changing the project in the modal clears
  the draft's section, mirroring `Task::assign_project`; a stale mismatch that
  reaches save is still refused inline.
- After a successful edit, call `maybe_auto_hold` exactly as `SetPriority`
  does. Editing a task to P1 or to a deadline within one day therefore enters
  the held lane when today has blocks. That may write a second,
  `HeldArrived` event; the edit and the hold remain one journal entry and one
  undo step.
- A save whose normalized result equals the stored task writes no event, no
  journal entry, and does not bump `updated_at`. Compare before dispatching.
- Undo comes from the existing journal diff, so no new undo code.

### Date input

- The due and deadline fields accept the capture grammar's date words:
  `today`, `tomorrow`, an English weekday name, or a strict `YYYY-MM-DD`.
  Empty means "no date".
- Expose one parser from `tally_core::capture` so the modal and capture agree.

### Person

- Inbox and active tasks show a Person control. Choosing a person first
  validates and applies the draft as `EditTask`, then delegates with the
  existing default chase date (`Delegate`). If the draft is invalid, nothing
  is delegated and the error stays inline. If the draft is unchanged, only
  `Delegate` is dispatched.
- This one flow can produce two commands and two undo entries: one edit, one
  delegation. That is deliberate; delegation is a state change, not an edit,
  and is never folded into `EditTask`.
- Waiting tasks show their assignee as read-only text. Resuming stays in the
  Waiting screen.

### Surface behaviour

- The task context menu gains **Open details…** as its first item, above a
  hairline, before Complete.
- The modal is centred over a dimmed backdrop, 560 px wide. Clicking the
  backdrop does nothing; Cancel or Esc closes and discards.
- Fields: title, notes, project, section, person, due, deadline, priority.
- The project and section pickers begin with a **No project** / **No section**
  row so a task can be unfiled from the modal. Choosing a different project
  clears the draft's section.
- Tab and Shift-Tab move between the four text fields (title, notes, due,
  deadline) in that order. Project, section, person, and priority respond to
  clicks; project, section, and person open the existing filter picker with
  arrows and Enter, and Esc closes only the picker.
- `⌘↵` saves. Save validates, dispatches one command, closes the modal,
  refreshes every cached screen, and keeps the list selection.
- A refused save keeps the modal open, preserves the draft, and shows the
  domain message inline.
- Title opens focused with all text selected, so typing replaces it.

### Notes field

- Fixed height of five text lines, soft-wrapped at the field width.
- Supports: caret, shift-selection, click-to-place, backspace, forward
  delete, Enter for a new paragraph, left/right/up/down, Home/End (start and
  end of the whole note), `⌘A`, `⌘C`, `⌘X`, `⌘V`, and IME composition.
- Up/down move by visual line, preserving the horizontal caret position as
  closely as the wrapped layout allows.
- The field scrolls vertically just enough to keep the caret visible.
- Visual selection spans wrapped lines.

## What is left to the builder

- Exact spacing, type sizes, and colours inside the modal, within the Paper &
  Ink tokens.
- The internals of the multiline element: how layout state is stored between
  prepaint and paint, and how selection rectangles are built.
- Whether the click hit-test uses `closest_index_for_position` on the stored
  layout or re-shapes on demand.
- The precise copy of buttons and placeholders, apart from the field names
  above.

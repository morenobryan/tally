# Tally Task Details Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add an in-window task details modal that edits a task's title, notes, project, section, priority, due date, and deadline as one undoable command.

**Architecture:** One new `Command::EditTask` writes one edit event and one journal entry (plus a held event when the edit makes the task urgent). A pure `DetailsDraft` in `tally-app` builds and validates that command. A new multiline `TextArea` element in `ui/text_field.rs` edits notes; a new `ui/details.rs` renders the modal and owns the draft's text state. The list view routes keys and dispatches.

**Tech Stack:** Rust 2024, GPUI 0.2.2, `jiff` civil dates, SQLCipher store (unchanged schema), cargo-nextest.

**Spec:** `docs/superpowers/specs/2026-12-01-tally-task-details-design.md`

## Global Constraints

- GPUI `=0.2.2`, no new dependencies.
- `tally-core` stays IO-free; all persistence goes through `TaskSink`.
- No schema migration: `Task.notes` already exists.
- Title limit stays `MAX_TITLE_GRAPHEMES = 500`; new notes limit is `MAX_NOTES_GRAPHEMES = 10_000`.
- Every new public item needs a doc comment; `clippy::pedantic`, `clippy::nursery`, `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, and `todo` are denied outside tests.
- `cargo fmt --all --check` and `cargo clippy --locked --workspace --all-targets -- -D warnings` must pass.
- `./scripts/check.sh` must exit 0 before the branch is merged.
- The modal is 560 px wide, centred on a dimmed backdrop; backdrop clicks do nothing.
- Save is `⌘↵`; cancel is Esc or Cancel.

## Review Focus

- Pasting text with newlines into the single-line title or date fields: newlines become spaces; the saved title never contains a line break.
- Notes growing past the five-line box: the text wraps, the caret stays visible, and scrolling never moves the caret out of view.
- IME composition in progress when Save is pressed: save is refused until composition commits.
- A task deleted or a project archived while the modal is open: Save refuses with the domain message, keeps the draft, and changes nothing.
- Due date later than deadline, or an unparseable date: Save refuses inline and writes nothing.
- Notes that are only whitespace: saved as no notes.
- Unicode and emoji at the title and notes limits: counted in graphemes.
- Editing to P1 or to a deadline within one day while today has blocks: enters the held lane exactly like the context menu's SetPriority, and one undo restores both the edit and the held row.
- Opening details and saving without changing anything: no audit event, no journal entry, and no `updated_at` bump.

---

### Task 1: Domain `EditTask` command

**Files:**
- Modify: `crates/tally-core/src/ports.rs` (`EventKind`)
- Modify: `crates/tally-core/src/error.rs` (`NotesTooLong`, `DueAfterDeadline`)
- Modify: `crates/tally-core/src/task.rs` (`MAX_NOTES_GRAPHEMES`, title/notes validation, `Task::edit`)
- Modify: `crates/tally-core/src/controller.rs` (`Command::EditTask`, `Debug`, dispatch, `edit_task`, tests)
- Modify: `crates/tally-core/src/capture.rs` (`parse_date_input`)
- Modify: `crates/tally-core/src/lib.rs` (exports)
- Test: `crates/tally-core/src/controller.rs`, `crates/tally-core/src/task.rs`, `crates/tally-core/src/capture.rs`

**Interfaces:**
- Produces: `Command::EditTask { id, title, notes, project, section, priority, due_on, deadline_on }`
- Produces: `pub const MAX_NOTES_GRAPHEMES: usize = 10_000`
- Produces: `pub fn parse_date_input(input: &str, today: LocalDate) -> Option<LocalDate>`
- Produces: `EventKind::TaskEdited` (serialized `"task_edited"`)
- Produces: `Task::edit(&mut self, title: &str, notes: Option<&str>, priority: Priority, due_on: Option<LocalDate>, deadline_on: Option<LocalDate>, now: Timestamp) -> Result<(), DomainError>`

- [ ] **Step 1: Write the failing happy-path test**

Add to `controller.rs` tests, near the other command tests:

```rust
#[test]
fn edit_task_writes_one_event_and_one_undo_entry() {
    let task = active_candidate("draft", Priority::P4, Kind::Admin);
    let original = task.clone();
    let id = task.id;
    let mut c = controller_with(vec![task], test_clock());
    let project = add_project(&mut c, "Home");
    let section = add_section(&mut c, project, "Kitchen");
    let events_before = c.sink().events().len();

    c.dispatch(Command::EditTask {
        id,
        title: "  rewrite the draft  ".into(),
        notes: Some("  two paragraphs\n\nwith detail  ".into()),
        project: Some(project),
        section: Some(section),
        priority: Priority::P1,
        due_on: Some(date(2026, 12, 2)),
        deadline_on: Some(date(2026, 12, 4)),
    }).unwrap();

    let edited = c.get(id).unwrap();
    assert_eq!(edited.title, "rewrite the draft");
    assert_eq!(edited.notes.as_deref(), Some("two paragraphs\n\nwith detail"));
    assert_eq!(edited.project_id, Some(project));
    assert_eq!(edited.section_id, Some(section));
    assert_eq!(edited.priority, Priority::P1);
    assert_eq!(edited.due_on, Some(date(2026, 12, 2)));
    assert_eq!(edited.deadline_on, Some(date(2026, 12, 4)));
    assert_eq!(c.sink().events().len(), events_before + 1);
    assert_eq!(c.sink().events().last().unwrap().kind, EventKind::TaskEdited);
    assert_eq!(c.sink().undo_entries(10).len(), 1);
    c.undo().unwrap();
    assert_eq!(c.get(id).unwrap(), original);
}
```

`controller_with`, `active_candidate`, `add_project`, and `add_section` already exist in the test module.

- [ ] **Step 2: Run it and confirm it fails**

Run: `cargo nextest run -p tally-core edit_task_writes_one_event_and_one_undo_entry`
Expected: FAIL — `Command::EditTask` does not exist.

- [ ] **Step 3: Add the domain error variants and notes limit**

In `error.rs`:

```rust
#[error("notes are {graphemes} graphemes; the maximum is {max}")]
NotesTooLong { graphemes: usize, max: usize },

#[error("due date {due_on} is after the deadline {deadline_on}")]
DueAfterDeadline { due_on: LocalDate, deadline_on: LocalDate },
```

In `task.rs`: `pub const MAX_NOTES_GRAPHEMES: usize = 10_000;` and export it from `lib.rs`.

- [ ] **Step 4: Implement `Task::edit` and reuse title validation in `Task::new`**

Extract the existing trim/length check from `Task::new` into `fn validated_title(title: &str) -> Result<String, DomainError>`, used by both. Add:

```rust
pub fn edit(
    &mut self,
    title: &str,
    notes: Option<&str>,
    priority: Priority,
    due_on: Option<LocalDate>,
    deadline_on: Option<LocalDate>,
    now: Timestamp,
) -> Result<(), DomainError>
```

It validates first, then assigns: title via `validated_title`; notes trimmed, `""` becomes `None`, and grapheme count over `MAX_NOTES_GRAPHEMES` returns `NotesTooLong`; sets priority, dates, and `updated_at = now`.

- [ ] **Step 5: Add the command, event, and handler**

- `EventKind::TaskEdited` with `#[serde(rename = "task_edited")]`, placed after `DueChanged`.
- `Command::EditTask { ... }` after `SetDueToday`.
- `Debug` arm: `Self::EditTask { id, .. } => f.debug_struct("EditTask").field("id", id).finish_non_exhaustive()` — title and notes are private.
- Dispatch arm calling `self.edit_task(id, title, notes, project, section, priority, due_on, deadline_on, now)`.
- `edit_task` validates in this order: task exists (`NotFound`); project exists and is not archived; section exists, belongs to the chosen project, and the project is active; `due_on > deadline_on` refuses (`DueAfterDeadline`). Build the candidate task first; if it equals the stored task, return `Change::Updated(id)` without writing anything. Otherwise one `transition` with `EventKind::TaskEdited`, `Change::Updated(id)`, whose closure calls `task.edit(...)` then `task.assign_section(section, project, now)`, followed by `self.maybe_auto_hold(id, now)` so priority and deadline edits match `SetPriority`.

- [ ] **Step 6: Export the date parser**

In `capture.rs`, make the existing `parse_date` callable as:

```rust
pub fn parse_date_input(input: &str, today: LocalDate) -> Option<LocalDate> {
    parse_date(input.trim(), today)
}
```

Add `pub use capture::parse_date_input;` in `lib.rs`.

- [ ] **Step 7: Add the refusal tests**

Add to `controller.rs`:

```rust
#[test]
fn edit_task_refuses_invalid_input_and_writes_nothing()
```
Cases, each asserting the error and that `c.get(id)` still equals the original:
- empty/whitespace title → `EmptyTitle`
- 501-grapheme title → `TitleTooLong`
- 10_001-grapheme notes → `NotesTooLong`
- a 500-emoji title is accepted and a 501-emoji title is refused, proving the count is graphemes not bytes
- archived project → `ArchivedProject`
- section belonging to another project → `SectionProjectMismatch`
- due `2026-12-05` with deadline `2026-12-04` → `DueAfterDeadline`
- unknown task id → `NotFound`

Add to `controller.rs`:

```rust
#[test]
fn edit_task_auto_holds_an_urgent_edit_like_set_priority()
```
Use `controller_with_templates` to seed one active task and one block on the test date. Dispatch `EditTask` with `priority: P1`; assert one held row for the task, the `TaskEdited` event, and a `HeldArrived` event. Undo once; assert both the task and the held row return to their prior state, and redo restores them.

```rust
#[test]
fn saving_an_unchanged_edit_writes_nothing()
```
Edit a task to the exact values it already has; assert no new event, no new journal entry, and unchanged `updated_at`.

```rust
#[test]
fn edit_task_clears_project_and_section_with_none()
```
Set a project and section, then dispatch `EditTask` with both `None`; assert both fields are cleared and the section does not need a project.

Add to `task.rs`:

```rust
#[test]
fn editing_notes_keeps_paragraphs_and_clears_whitespace()
```

Add to `capture.rs`:

```rust
#[test]
fn date_input_accepts_words_and_rejects_garbage()
```

- [ ] **Step 8: Extend the redaction test**

Add an `EditTask` case to `routine_debug_never_prints_task_text_or_event_snapshots` asserting the canary appears in neither `title` nor `notes` debug output.

- [ ] **Step 9: Run the core tests**

Run: `cargo nextest run -p tally-core`
Expected: PASS, including the new tests.

- [ ] **Step 10: Commit**

```bash
git add crates/tally-core
git commit -m "feat(core): atomic EditTask command"
```

---

### Task 2: Multiline notes state and element

**Files:**
- Modify: `crates/tally-app/src/ui/text_field.rs`
- Test: `crates/tally-app/src/ui/text_field.rs`

**Interfaces:**
- Consumes: nothing from Task 1.
- Produces: `TextFieldState::replace_committed_multiline(&mut self, range: Option<Range<usize>>, text: &str)`
- Produces: `TextFieldState::delete_forward(&mut self)`
- Produces: `TextAreaLayout { lines, line_height, bounds }`, `TextArea<E>` with `active`, `height`, `scroll`, and a shared `Rc<RefCell<Option<TextAreaLayout>>>`
- Produces: `text_area_index_at(layout, point, scroll) -> usize` and `text_area_position_for(layout, index) -> Point<Pixels>`
- Changes: `TextField<E>` gains `active: bool`; `TextFieldHost` loses `field_is_active`.

- [ ] **Step 1: Write the failing state tests**

```rust
#[test]
fn multiline_commit_preserves_newlines_and_normalises_crlf() {
    let mut state = TextFieldState::default();
    state.replace_committed_multiline(None, "one\r\ntwo\rthree\nfour");
    assert_eq!(state.text, "one\ntwo\nthree\nfour");
    assert_eq!(state.selection, 18..18);
    assert_eq!(state.marked, None);
}

#[test]
fn multiline_commit_replaces_the_selection_and_forward_delete_crosses_lines() {
    let mut state = TextFieldState::default();
    state.replace_committed_multiline(None, "ab\ncd");
    state.selection = 2..4;
    state.replace_committed_multiline(None, "X");
    assert_eq!(state.text, "abX");
    state.selection = 1..1;
    state.delete_forward();
    assert_eq!(state.text, "aX");
}
```

- [ ] **Step 2: Run them and confirm they fail**

Run: `cargo nextest run -p tally-app multiline`
Expected: FAIL — methods do not exist.

- [ ] **Step 3: Implement the state methods**

`replace_committed_multiline` mirrors `replace_committed` but normalises `\r\n` and `\r` to `\n` instead of calling `single_line`. `delete_forward` removes the selection, or the next grapheme when the selection is empty.

- [ ] **Step 4: Add the `active` flag refactor**

Add `active: bool` to `TextField`; use it in `paint` instead of `view.field_is_active()`. Remove `field_is_active` from `TextFieldHost`. Update the composer call site and `TaskListView`'s impl.

- [ ] **Step 5: Add `TextArea` and its layout helpers**

`TextArea<E>` is an `Element` like `TextField` with:
- `RequestLayoutState = ()`; layout is `width: relative(1.0)`, `height: self.height`.
- `prepaint` shapes with `window.text_system().shape_text(text, font_size, &runs, Some(bounds.width), None)`, stores `lines`, `line_height`, and `bounds` in the shared layout handle. The placeholder is used when the text is empty.
- `paint` registers input only when `active`, applies a content mask of `bounds`, paints each wrapped line at `bounds.top + i * line_height - scroll`, paints the selection rectangles, and paints the 2 px caret.
- Selection rectangles come from `text_area_position_for` for both ends: one rectangle when the y values match; otherwise start-to-line-end, full middle lines, and line-start-to-end.
- `text_area_index_at` maps a point plus `scroll` onto a line's `closest_index_for_position`; `text_area_position_for` maps a byte index onto `position_for_index`.
- Both helpers clamp out-of-range values instead of panicking.

- [ ] **Step 6: Add a single-line paste guard test**

```rust
#[test]
fn single_line_commit_flattens_pasted_newlines() {
    let mut state = TextFieldState::default();
    state.replace_committed(None, "one\r\ntwo\nthree");
    assert_eq!(state.text, "one two three");
}
```

- [ ] **Step 7: Run the app crate tests**

Run: `cargo nextest run -p tally-app text_field`
Expected: PASS.

- [ ] **Step 8: Commit**

```bash
git add crates/tally-app/src/ui/text_field.rs crates/tally-app/src/ui/task_list.rs
git commit -m "feat(app): multiline text area for notes"
```

---

### Task 3: Pure details draft and validation

**Files:**
- Create: `crates/tally-app/src/details.rs`
- Modify: `crates/tally-app/src/main.rs` (`mod details;`)
- Test: `crates/tally-app/src/details.rs`

**Interfaces:**
- Consumes: `Command::EditTask`, `MAX_TITLE_GRAPHEMES`, `MAX_NOTES_GRAPHEMES`, `parse_date_input` from Task 1.
- Produces: `DetailsDraft { title, notes, due, deadline, project, section, priority }`
- Produces: `DetailsDraft::from_task(&Task) -> Self`
- Produces: `DetailsDraft::command(&self, today: LocalDate) -> Result<Command, String>`
- Produces: `DetailsDraft::is_unchanged(&self, task: &Task) -> bool` (compares the normalized draft with the stored task)

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn draft_from_task_round_trips_every_field()

#[test]
fn save_trims_text_and_parses_dates_against_today()

#[test]
fn save_refuses_empty_title_long_notes_and_bad_dates()

#[test]
fn save_refuses_due_after_deadline_and_allows_equal_dates()

#[test]
fn blank_notes_and_blank_dates_save_as_none()

#[test]
fn draft_is_unchanged_only_after_normalizing()
```

Assert exact `Command::EditTask` fields. Use `FixedClock::at` or a literal `date(2026, 12, 1)` as `today`.

- [ ] **Step 2: Run and confirm they fail**

Run: `cargo nextest run -p tally-app details`
Expected: FAIL — module does not exist.

- [ ] **Step 3: Implement the draft**

- `from_task`: copy title, notes (`unwrap_or_default`), project, section, priority, and format due/deadline as ISO strings (empty when absent).
- `command`: trim title; empty or over 500 graphemes is an error with the same wording as the domain. Trim notes; empty becomes `None`; over 10 000 graphemes errors. Empty date strings become `None`; otherwise `parse_date_input`; `None` result is `"“{input}” is not a date"`. Both dates set and due after deadline is `"the due date is after the deadline"`. Return `Command::EditTask`.

- [ ] **Step 4: Run the tests**

Run: `cargo nextest run -p tally-app details`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-app/src/details.rs crates/tally-app/src/main.rs
git commit -m "feat(app): task details draft and validation"
```

---

### Task 4: Modal shell, title and notes, save and cancel

**Files:**
- Create: `crates/tally-app/src/ui/details.rs`
- Create: `crates/tally-app/src/ui/controls.rs` (move `quiet_button` and `primary_button` from `management.rs`)
- Modify: `crates/tally-app/src/ui/mod.rs`
- Modify: `crates/tally-app/src/ui/task_list.rs`
- Modify: `crates/tally-app/src/ui/management.rs`
- Test: `crates/tally-app/src/ui/details.rs` (state tests only)

**Interfaces:**
- Consumes: `DetailsDraft`, `TextArea`, `TextField`.
- Produces: `DetailsEditor` with `from_task`, `draft`, `active_state`, `active_state_mut`, `notes_layout`, `notes_scroll`, `can_save`, `confirm_picker`, and save/cancel helpers.
- Produces: `DetailsAction { Changed, Delegated, Save }` for picker and key results.
- Produces: `TaskListView::open_details(TaskId)`, `close_details`, `save_details`.

- [ ] **Step 1: Write the failing editor-state test**

```rust
#[test]
fn editor_starts_on_the_title_with_all_text_selected() {
    let task = Task::new("draft", ts(1)).unwrap();
    let editor = DetailsEditor::from_task(&task);
    assert_eq!(editor.focus, DetailsField::Title);
    assert_eq!(editor.title.text, "draft");
    assert_eq!(editor.title.selection, 0..5);
}

#[test]
fn editor_refuses_save_while_composing() {
    let task = Task::new("draft", ts(1)).unwrap();
    let mut editor = DetailsEditor::from_task(&task);
    editor.title.replace_marked(None, "に", None);
    assert!(!editor.can_save());
    editor.title.replace_committed(None, "日本");
    assert!(editor.can_save());
}
```

- [ ] **Step 2: Run it and confirm it fails**

Run: `cargo nextest run -p tally-app editor_starts_on_the_title`
Expected: FAIL.

- [ ] **Step 3: Build the editor and modal**

- `DetailsEditor` holds the task id, four `TextFieldState`s, project/section/priority, focus, picker, error, notes scroll, and the notes layout handle.
- `ui/details.rs::details_modal(theme, editor, controller, entity)` renders the dimmed overlay, 560 px panel, header "Task details", title and notes fields, Cancel/Save buttons, and the inline error.
- Notes renders through `TextArea` with a five-line height and the shared layout handle; title uses `TextField` with `active` set from the focus.
- `TaskListView` holds `details: Option<DetailsEditor>`.
- Move `quiet_button` and `primary_button` from `management.rs` into `ui/controls.rs` unchanged, and update the management imports.
- `task_menu` gains **Open details…** as its first item, followed by a hairline. Its click clears the menu and calls `open_details`.
- `open_details` reads the task from the controller, builds the editor, focuses the view, and notifies. A missing task is a no-op.
- `close_details` drops the editor and returns focus to the list.

- [ ] **Step 4: Route keys**

In `on_key_down`, before the list handling:

- If `details.is_some()`: stop propagation and call `on_details_key`.
- `⌘A`, `⌘C`, `⌘X`, `⌘V` act on the active field.
- Esc closes the picker if one is open, otherwise closes the modal.
- `⌘↵` saves.
- Tab / Shift-Tab cycle Title → Notes → Due → Deadline.
- Enter in Title, Due, or Deadline moves to the next text field; Enter in Notes inserts `\n`.
- Left/Right/Home/End/Backspace/Delete update the active state. Notes additionally supports up/down through `text_area_position_for`/`text_area_index_at`, and calls `scroll_notes_to_caret`.
- Any change clears the editor error and notifies.

`editing_text` returns true while details is open. `text_field_state`/`text_field_state_mut` return the active details field when the modal is open.

- [ ] **Step 5: Save**

`save_details`: refuse while the active field has a marked range; build the draft; on error keep the modal and show it inline; on success dispatch, close the modal, refresh rows and waiting, reveal the selection, and notify. On a dispatch error keep the modal open with the domain message.

- [ ] **Step 6: Wire rendering**

In `TaskListView::render`, add the modal after the menus so it sits on top. Add the `mod details;` and `mod controls;` declarations.

- [ ] **Step 7: Build and manually verify**

Run: `cargo build -p tally-app`
Then: `cargo run --locked -p tally-app --release --features runtime-shaders`

Manual checks, recording a screenshot:
- Right-click a task → Open details… → modal appears, title selected.
- Type a new title, add two paragraphs of notes, press `⌘↵`.
- The list row shows the new title; notes persist after quitting and relaunching.
- Reopen details → the notes are intact; Esc discards a change.
- `⌘Z` restores the whole edit in one step.

- [ ] **Step 8: Commit**

```bash
git add crates/tally-app/src
git commit -m "feat(app): task details modal with title and notes"
```

---

### Task 5: Metadata controls and delegation

**Files:**
- Modify: `crates/tally-app/src/ui/details.rs`
- Modify: `crates/tally-app/src/ui/task_list.rs`
- Modify: `crates/tally-app/src/view_model.rs` (expose `filtered_projects`, `filtered_sections`, `filtered_persons`, and `Picker` mutators)
- Test: `crates/tally-app/src/ui/details.rs`

**Interfaces:**
- Consumes: `Picker`, `filtered_*`, `Delegate`.
- Produces: project/section/person pickers inside the modal, priority chips, and the due/deadline fields.
- Produces: `DetailsDraft::is_unchanged(&Task) -> bool`
- Produces: `DetailsEditor::confirm_picker(controller) -> Option<DetailsAction>` where `DetailsAction` is `Changed`, `Delegated`, or `Save`.
- Produces: `DetailsEditor::person_commands(&self, person, today, task) -> Result<Vec<Command>, String>` returning `[Delegate]` when the draft is unchanged, otherwise `[EditTask, Delegate]`.

- [ ] **Step 1: Write the failing picker tests**

```rust
#[test]
fn project_picker_clears_the_section_when_the_project_changes()
// Seed draft with project A + section A1; choose project B.
// Assert editor.project == Some(B) and editor.section.is_none().

#[test]
fn project_picker_has_a_no_project_row_and_section_has_no_section()
// Assert the project picker's row 0 is "No project" and the section
// picker's row 0 is "No section"; choosing row 0 clears the field.

#[test]
fn person_choice_saves_the_draft_before_delegating()
// Draft title "new"; person_commands(...) returns [EditTask{title:"new"}, Delegate].

#[test]
fn person_choice_skips_the_edit_when_the_draft_is_unchanged()
// Unmodified draft; person_commands(...) returns [Delegate] only.

#[test]
fn person_choice_stops_before_delegating_when_the_draft_is_invalid()
// Draft title ""; person_commands(...) returns Err and no commands.
```

- [ ] **Step 2: Run and confirm they fail**

Run: `cargo nextest run -p tally-app picker`
Expected: FAIL.

- [ ] **Step 3: Implement the controls**

- Project and section buttons show the current name or "No project"/"No section"; clicking opens `Picker::Project`/`Picker::Section`.
- The picker renders a small panel inside the modal with the same filter, arrows, Enter, Esc, and an empty state as triage.
- Confirm project: row 0 is "No project"; other rows use `filtered_projects`. Selecting a different project clears the section.
- Confirm section: row 0 is "No section"; other rows use `filtered_sections` for the draft's project.
- Priority is four chips; the active one is filled.
- Due and deadline use `TextField` with placeholders `due…` and `by…`; they join the Tab cycle.
- Person: for Inbox/Active show a button that opens `Picker::Person`; confirming builds the person commands. Dispatch the `EditTask` first; if it fails, keep the modal open with the error and do not delegate. Then dispatch `Delegate { id, person, chase_on: None }`, close the modal, and refresh. For Waiting show the assignee name and no control.

- [ ] **Step 4: Run the tests**

Run: `cargo nextest run -p tally-app details`
Expected: PASS.

- [ ] **Step 5: Build and manually verify**

Run the app and check:
- Set project and section; save; both show on the row and in the sidebar counts.
- Change project; the section resets.
- Clear project; the section clears too.
- Set due `tomorrow` and deadline `fri`; save; reopen and confirm the ISO dates.
- Type `not-a-date`; Save shows the inline error and writes nothing.
- Set due after deadline; Save refuses.
- Delegate to a person after typing a new title; the modal closes, the task appears in Waiting with the new title and the default chase date, and two undo steps exist (edit, then delegate).
- Delegate with an invalid date; nothing is delegated, the modal stays open, and the date error shows.
- Undo twice restores the task and then the pre-delegation state.
- Picker Esc closes only the picker; a second Esc closes the modal.

- [ ] **Step 6: Commit**

```bash
git add crates/tally-app/src
git commit -m "feat(app): details metadata, dates, and delegation"
```

---

### Task 6: Documentation, QA, and ship

**Files:**
- Modify: `README.md` (task details section; remove the post-capture editing limitation)
- Modify: `docs/release-notes.md`
- Create: `docs/qa/v7-checklist.md`
- Modify: `docs/superpowers/specs/2026-12-01-tally-task-details-design.md` status if needed.

- [ ] **Step 1: Document the surface**

README: add a "Task details" subsection under "The list" covering Open details…, the fields, `⌘↵`, Esc, and the notes grammar. Remove "Post-capture editing outside triage (title, notes, priority, due date)" from the not-in-Tally list.

- [ ] **Step 2: Write the v7 QA checklist**

Cover: opening from the menu; title and notes edit; one-step undo; date parsing and refusals; project/section clearing; priority; delegation; waiting read-only person; backdrop click; Esc layering; restart persistence; IME; long notes scrolling; unicode limits.

- [ ] **Step 3: Update release notes**

Add the slice summary and the new limitation: no drag-selection in notes; no markdown rendering yet.

- [ ] **Step 4: Run the full gate**

Run: `./scripts/check.sh`
Expected: exit 0; report the test count.

- [ ] **Step 5: Package and launch**

Run: `scripts/package.sh --install`
Then launch `/Applications/Tally.app`, open the details modal, and confirm the app stays up. Note any keychain prompt.

- [ ] **Step 6: Commit, PR, merge**

```bash
git add README.md docs
git commit -m "docs: task details"
```

Open a PR, wait for checks, merge to `main`, and confirm `main` is green. Do not leave the worktree with uncommitted changes.

# Tally Drag a Task onto a Project Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** File a task by dragging its row from the list, Day, Focus, or Waiting onto a sidebar project, or onto Inbox to unfile it.

**Architecture:** A pure `tally-app/src/drag.rs` owns the payload (`DraggedTask`), the target mapping (`SidebarKind` → `DropTarget`), and the command a drop produces. The UI attaches GPUI's `on_drag` to task rows, `drag_over`/`on_drop` to sidebar rows, and dispatches through one `TaskListView::drop_task` handler.

**Tech Stack:** Rust 2024, GPUI 0.2.2 (`on_drag`, `drag_over`, `on_drop`), cargo-nextest.

**Spec:** `docs/superpowers/specs/2026-12-02-tally-drag-to-project-design.md`

## Global Constraints

- GPUI `=0.2.2`, no new dependencies. `tally-core` unchanged.
- A drop dispatches only `Command::AssignProject { id, project }`. An already-matching drop dispatches nothing.
- Only sidebar rows of kind `Project` and `Inbox` accept drops.
- Clicks on rows keep working. GPUI suppresses `on_click` during an active drag (gpui `div.rs` ~2158); don't add your own click/drag arbitration.
- Every new `pub(crate)` item has a doc comment. `clippy::pedantic`, `nursery`, `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `todo` are denied outside tests.
- `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `./scripts/check.sh` pass.
- Prefix cargo with `CARGO_TARGET_DIR=/Users/bryan/Developer/tally/target`. Never launch the app; the installed one uses the real vault.

## Review Focus

- A task is deleted or completed while it is being dragged: the drop must do nothing and not panic. `drop_task` looks the task up at drop time. Tested in Task 1 via `drop_command` taking `Option<&Task>`.
- Dropping onto an archived project (stale sidebar): the command's refusal shows in the existing notice and nothing changes. Tested in Task 2.
- Dropping onto the task's current project, or an unfiled task onto Inbox: no command and no undo entry. Tested in Task 1.
- A section-filed task dropped on another project: the section clears, and one undo restores both project and section. Tested in Task 2.
- A drag while a modal or menu is open: not possible, because overlays occlude the rows. No test needed. Covered by a QA checklist item in Task 4.

---

### Task 1: Pure drop model

**Files:**
- Create: `crates/tally-app/src/drag.rs` (+ `mod drag;` in `main.rs`)
- Test: `crates/tally-app/src/drag.rs`

**Interfaces:**
- Produces:
  ```rust
  /// The payload carried while a task row is dragged.
  #[derive(Debug, Clone)]
  pub(crate) struct DraggedTask { pub(crate) id: TaskId, pub(crate) title_spans: Vec<InlineSpan> }

  /// Where a dragged task can land.
  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub(crate) enum DropTarget { Project(ProjectId), Inbox }

  /// Maps a sidebar row to a drop target; only Project and Inbox accept drops.
  pub(crate) const fn drop_target(kind: SidebarKind) -> Option<DropTarget>

  /// The command a drop dispatches, or None when the task is gone or already there.
  pub(crate) fn drop_command(task: Option<&Task>, target: DropTarget) -> Option<Command>
  ```
- `InlineSpan` is `crate::markdown::InlineSpan`. `SidebarKind` is `crate::view_model::SidebarKind`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn only_projects_and_inbox_accept_drops()
// drop_target(Project(p)) == Some(Project(p)); drop_target(Inbox) == Some(Inbox);
// None for Today, Waiting, All, Folder(f), Heading

#[test] fn dropping_on_another_project_assigns_it()
// task in project A; drop_command(Some(&task), Project(B)) == Some(AssignProject{id, project: Some(B)})

#[test] fn dropping_on_inbox_clears_the_project()
// task in A; drop_command(.., Inbox) == Some(AssignProject{id, project: None})

#[test] fn dropping_where_the_task_already_is_does_nothing()
// task in A → Project(A) gives None; unfiled task → Inbox gives None

#[test] fn dropping_a_missing_task_does_nothing()
// drop_command(None, Project(A)) == None
```

- [ ] **Step 2: Run** `cargo nextest run -p tally-app drop` → FAIL.
- [ ] **Step 3: Implement.** Until Task 2 calls these items, a module-level `#![allow(dead_code, reason = "wired up by the drag UI in the next task")]` is allowed. Task 2 removes it.
- [ ] **Step 4: Run** the same tests and clippy → PASS.
- [ ] **Step 5: Commit** `feat(app): drop model for dragging tasks onto projects`

---

### Task 2: Drag from the list onto the sidebar

**Files:**
- Modify: `crates/tally-app/src/ui/sidebar.rs`: in `sidebar_row`, Project and Inbox rows get `.drag_over::<DraggedTask>(|style, _, _, _| style.bg(theme.selected))` and `.on_drop::<DraggedTask>(...)`, which call `TaskListView::drop_task`.
- Modify: `crates/tally-app/src/ui/task_list.rs`: list rows (`("task-row", index)`) get `.on_drag(DraggedTask{..}, |task, _offset, _window, cx| cx.new(|_| DragPreview { .. }))`. Add `drop_task` and the `DragPreview` view.
- Create: `crates/tally-app/src/ui/drag_preview.rs` (+ `pub(crate) mod drag_preview;` in `ui/mod.rs`)
- Test: `crates/tally-app/src/ui/task_list.rs` (or a test module that drives `TaskListView`'s non-UI helper; see Step 1)

**Interfaces:**
- Consumes: `DraggedTask`, `DropTarget`, `drop_target`, `drop_command` (Task 1); `styled_inline`, `TextLook::title` from `ui/markdown.rs`.
- Produces:
  ```rust
  // ui/drag_preview.rs
  /// The pill drawn under the pointer while a task is dragged.
  pub(crate) struct DragPreview { pub(crate) title_spans: Vec<InlineSpan>, pub(crate) theme: Theme }
  impl Render for DragPreview  // one line, truncated, max width 320px, surface bg, border, rounded

  // ui/task_list.rs, on TaskListView
  /// Dispatches the drop's command, refreshes rows, waiting, and day, and shows a refusal in the notice.
  pub(crate) fn drop_task(&mut self, dragged: &DraggedTask, target: DropTarget, cx: &mut Context<'_, Self>)

  // a pure helper so the dispatch path is testable without a window:
  /// Applies a drop to `controller`: Ok(true) when a command ran, Ok(false) for a no-op,
  /// Err(message) when the command was refused.
  pub(crate) fn apply_drop<S: TaskSink>(controller: &mut Controller<S>, id: TaskId, target: DropTarget) -> Result<bool, String>
  ```
- Remove Task 1's temporary `dead_code` allow.

- [ ] **Step 1: Write the failing tests** for `apply_drop` (use `tally_core::test_support`):

```rust
#[test] fn drop_files_the_task_and_one_undo_restores_project_and_section()
// task in A / section A1; apply_drop(.., Project(B)) == Ok(true);
// task.project_id == Some(B), section_id None; controller.undo(); project A, section A1 again

#[test] fn drop_on_an_archived_project_is_refused_and_changes_nothing()
// archive B; apply_drop(.., Project(B)) is Err(_); task unchanged

#[test] fn no_op_drop_writes_no_undo_entry()
// task in A; apply_drop(.., Project(A)) == Ok(false); undo entries unchanged
```

- [ ] **Step 2: Run** `cargo nextest run -p tally-app drop` → FAIL.
- [ ] **Step 3: Implement `apply_drop`, `drop_task`, `DragPreview`, and the sidebar and list-row wiring.** `drop_task` calls `apply_drop`. On `Ok(true)` it refreshes via `app.refresh_rows()`, `app.refresh_waiting()`, and the day refresh used elsewhere, and keeps the selection. On `Err(m)` it sets `self.notice = Some(m)`. Then it notifies.
- [ ] **Step 4: Run** the full `cargo nextest run -p tally-app`, plus clippy and fmt → PASS.
- [ ] **Step 5: Commit** `feat(app): drag a task onto a sidebar project`

---

### Task 3: Drag from Day, Focus, and Waiting

**Files:**
- Modify: `crates/tally-app/src/ui/day.rs` (planned items, unplanned rows, held rows, held previews), `ui/focus.rs` (the next item and section tasks), `ui/waiting.rs` (rows).
- Modify: `crates/tally-app/src/ui/drag_preview.rs` (add the shared helper below).

**Interfaces:**
- Consumes: `DraggedTask` (Task 1), `DragPreview` (Task 2).
- Produces:
  ```rust
  // ui/drag_preview.rs
  /// Makes `row` draggable as `task`, drawing a DragPreview under the pointer.
  pub(crate) fn draggable_task(row: Stateful<Div>, task: TaskId, title_spans: &[InlineSpan], theme: Theme) -> Stateful<Div>
  ```
- Refactor Task 2's list-row wiring to use `draggable_task` too. Each row type already carries `task_id` (or `id` for `TaskListRow`) and `title_spans`. Rows without an element id get a unique one, like `("day-item", index)`.

- [ ] **Step 1: Write the test.** These changes are UI wiring with no new logic. The covering test is a compile plus the existing suites; record that in the report. Then go to Step 3.
- [ ] **Step 3: Implement** the wiring at every task-row site listed above. Non-task rows (headings, blocks, chips) stay undraggable.
- [ ] **Step 4: Run** the full `cargo nextest run -p tally-app`, plus clippy and fmt → PASS.
- [ ] **Step 5: Commit** `feat(app): drag tasks from Day, Focus, and Waiting`

---

### Task 4: Docs, QA, gate

**Files:**
- Modify: `README.md`: add a short "Drag to file" note under "The list". Keep "Drag reordering or drag scheduling" in the not-in-Tally list, and make that line say drag *filing* is now supported.
- Modify: `docs/release-notes.md` (new v9 slice entry, same convention as v8)
- Create: `docs/qa/v9-checklist.md`

- [ ] **Step 1:** Update README and the release notes. State that dropping on Inbox removes the project but does not send the task back to triage.
- [ ] **Step 2:** Write the QA checklist. It covers:
  - dragging from each of the list, Day (each row kind), Focus and Waiting onto a project and onto Inbox
  - the highlight shows only on Project/Inbox rows
  - a click still selects or opens the row, and a short wiggle doesn't start a drag
  - dropping onto the same project does nothing
  - a sectioned task loses its section, and one undo restores both
  - dropping onto a stale archived project shows the notice
  - no drag is possible with a modal or menu open
  - the preview pill truncates long markdown titles
- [ ] **Step 3:** Run `./scripts/check.sh`; it must exit 0. Report the test count.
- [ ] **Step 4:** Build without installing.
  - Run `scripts/package.sh` with no `--install`.
  - The script expects `./target`, so make a temporary `target` symlink to the shared target dir and remove it after.
- [ ] **Step 5: Commit** `docs: drag a task onto a project`. Don't push. The controller handles review, the PR and the merge.

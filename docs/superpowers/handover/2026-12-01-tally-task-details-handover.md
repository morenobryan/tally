# Handover — Tally task details modal

Date: 2026-12-01
Reason: the implementation model hit its 5-hour usage limit during Task 5.
Status: Tasks 1–4 complete and reviewed; Task 5 partial and **does not compile**; Task 6 not started.

## Where everything is

| Thing | Path / value |
| --- | --- |
| Repository | `/Users/bryan/Developer/tally` |
| Worktree (work here) | `/Users/bryan/Developer/tally/.worktrees/task-details` |
| Branch | `feature/task-details` |
| Main at handover | `475e6af` (design + plan docs); feature base `84dc924` |
| Branch HEAD | `4803f4c` (WIP Task 5 checkpoint, does not compile) |
| Last green commit | `a68a135` (Tasks 1–4 complete, reviewed) |
| Design spec | `docs/superpowers/specs/2026-12-01-tally-task-details-design.md` |
| Implementation plan | `docs/superpowers/plans/2026-12-01-tally-task-details.md` |
| SDD ledger + briefs + reviews | `.superpowers/sdd/2026-12-01-tally-task-details/` (git-ignored) |
| Shared build cache | `/Users/bryan/Developer/tally/target` |

The branch is **not merged**. `main` is green at `84dc924` plus the docs commit.

## Goal

Add an in-window task details modal to Tally that edits a task's title, notes,
project, section, priority, due date, and deadline as one undoable command.
This is queue item 2 of the post-v6 queue:

1. ✅ Task right-click actions (already on `main`)
2. ⏳ Task details modal — this branch
3. Markdown titles/descriptions
4. Drag a task onto a project
5. pt-BR translation

## What is complete (Tasks 1–4)

All commits below are on `feature/task-details`, in order.

| Commit | What it does |
| --- | --- |
| `6a3df42` | `feat(core): atomic EditTask command` — `Command::EditTask`, `EventKind::TaskEdited` (`task_edited`), `Task::edit`, `MAX_NOTES_GRAPHEMES = 10_000`, `NotesTooLong`, `DueAfterDeadline`, `parse_date_input`, Debug redaction. |
| `89e9073` | `fix(core): compare editable fields, not timestamps, in EditTask no-op guard` — an unchanged save writes no event/journal and does not bump `updated_at`. |
| `873dcd2` | `fix(store): round-trip TaskEdited event kind` — maps `task_edited` in `tally-store`; without it the workspace did not compile. |
| `1b7e831` | `feat(app): multiline text area for notes` — `TextArea`, `TextAreaLayout`, `text_area_index_at`, `text_area_position_for`, multiline state, `TextField.active` refactor. |
| `46f1f02` | `feat(app): task details draft and validation` — `crates/tally-app/src/details.rs` with `DetailsDraft`, dates/limits/`is_unchanged`. |
| `6a85a6c` | `feat(app): task details modal with title and notes` — modal shell, title/notes editing, Save/Cancel, **Open details…** menu item, `ui/controls.rs`. |
| `a68a135` | `fix(app): clear details error on typed and IME text input` |

### Key decisions already implemented

- Editing is atomic: one `EditTask`, one journal entry. Auto-hold runs after a
  priority/deadline edit, exactly like `SetPriority`, and may add one
  `HeldArrived` event without a second journal entry.
- An unchanged edit writes nothing.
- Notes are trimmed; whitespace-only becomes `None`; limits are 500 title and
  10,000 notes graphemes.
- Due after deadline is refused (`DueAfterDeadline`), not silently corrected.
- The project/section pickers have `No project` / `No section` rows; changing
  the project clears the section.
- A person choice saves the draft first (`EditTask`), then delegates
  (`Delegate`), so unsaved work is not lost. This can produce two undo entries.
- Save is `⌘↵`; Esc cancels; title opens focused and fully selected.
- Undo/redo are gated while the modal is open.

### Test state at `a68a135`

- `cargo nextest run -p tally-core`: 405 passed.
- `cargo nextest run -p tally-app`: 234 passed.
- `cargo clippy -p tally-app --all-targets -- -D warnings`: clean.
- `cargo fmt --all --check`: clean.
- On-screen GUI checks were **not** run: a HOME-isolated vault cannot read the
  login keychain. Do them after installing with the real HOME.

## What is half-done (Task 5)

Commit `4803f4c` (`wip(app): partial task 5 metadata controls`) contains 989
insertions across:

- `crates/tally-app/src/ui/details.rs` — Due/Deadline fields, project/section/
  priority, pickers, person commands, picker UI, and the five Task 5 tests.
- `crates/tally-app/src/ui/task_list.rs` — edit wiring and picker key routing.
- `crates/tally-app/src/view_model.rs` — `filtered_*` and `Picker` helpers made
  `pub(crate)`.

It was written but **never compiled or tested**. `cargo check -p tally-app`
currently reports 5 errors:

1. `ElementId: From<(&str, &str)>` is not satisfied — the details picker row id
   uses a string pair. Use an index (like `("picker-row", index)` in
   `ui/triage.rs`) or an owned name.
2. `set_details_priority` is private — `TaskListView` calls it.
3. `choose_details_picker` is private — same.
4. `details_modal` takes 5 arguments but 4 were supplied — Task 5 added the
   controller back to the signature; update the render call site.
5. Non-exhaustive `DetailsField` match at `ui/task_list.rs:767` — `Due` and
   `Deadline` are not covered. Prefer `editor.next_field()` / `prev_field()`.
6. Warning: unused `Picker` import.

### Task 5 acceptance (from the plan)

- Project and section pickers: row 0 `No project` / `No section`, other rows
  from `filtered_projects` / `filtered_sections`; changing project clears the
  section.
- Priority chips set the draft.
- Due/deadline use the capture date grammar; invalid date or due-after-deadline
  shows an inline error and writes nothing.
- Tab cycle: Title → Notes → Due → Deadline; shift-Tab reverses.
- Picker keys: Up/Down, Enter, Esc, Backspace, printable filter. Esc closes the
  picker only; a second Esc closes the modal.
- Person: Inbox/Active shows the picker; choosing a person runs
  `[EditTask?, Delegate]` (edit only when changed), closes on success, and shows
  the error/keeps the modal if the edit fails. Waiting shows the assignee name
  read-only.
- `confirm_picker` is pure: it updates the draft and returns
  `DetailsAction::{Changed, Delegated(PersonId)}`; the view dispatches.

The five tests already written in `ui/details.rs` cover:

- `project_picker_clears_the_section_when_the_project_changes`
- `project_picker_has_a_no_project_row_and_section_has_no_section`
- `person_choice_saves_the_draft_before_delegating`
- `person_choice_skips_the_edit_when_the_draft_is_unchanged`
- `person_choice_stops_before_delegating_when_the_draft_is_invalid`

They have not run. Fix the compile errors, then run them and the full app suite.

## What remains after Task 5 (Task 6)

From the plan:

1. README: add a "Task details" subsection under "The list"; remove
   "Post-capture editing outside triage…" from the not-in-Tally list
   (`README.md:1183`).
2. `docs/release-notes.md`: slice summary; new limitations (no drag-selection in
   notes, no markdown yet).
3. Create `docs/qa/v7-checklist.md` with the modal checks.
4. Run `./scripts/check.sh` (or `CARGO_TARGET_DIR=... ./scripts/check.sh`) and
   require exit 0.
5. `scripts/package.sh --install`, launch `/Applications/Tally.app`, run the
   manual checks, and confirm the process stays up. Expect a one-time keychain
   prompt after re-signing.
6. Commit docs, open a PR, merge, and confirm `main` is green.

## Rulings made during the SDD run (check these)

1. Task 2's dead-code allowances were temporary; Task 4 removed them.
2. The brief's test used `2..4` on `"ab\ncd"`, which yields `"abXd"`; the
   implementer used `2..5` to match the intended `"abX"` assertion.
3. Task 2 fixed `tally-store`'s `TaskEdited` mapping out of scope because the
   workspace did not compile at `89e9073`; accepted, and the final gate must
   re-check the workspace.
4. `DetailsDraft` has a private `id` field because `Command::EditTask` needs it.
5. `is_unchanged` compares ISO date strings without `today`; a relative word
   counts as changed, then the core no-op guard writes nothing.
6. Task 4 implemented only Title/Notes; Due/Deadline were deferred to Task 5.
7. Task 4 builds its save draft from `DetailsDraft::from_task(&task)` and copies
   fields over it.
8. On-screen checks were deferred because a temporary HOME hides the login
   keychain; do them after install with the real HOME.

## Deferred minors (for the final whole-branch review)

- Section without project reports `SectionProjectMismatch` instead of
  `SectionRequiresProject`.
- `Controller::dispatch` doc-comment error list omits `NotesTooLong` and
  `DueAfterDeadline`.
- The auto-hold test does not assert journal length.
- Task 1's regression test has no RED run in the report.
- Forward-delete lacks the `marked.is_none()` IME guard backspace has.
- `details_title_state`/`details_notes_state` composer fallback is unreachable.
- `error_banner` duplicated between management and details.
- `is_unchanged` clones the whole task; `can_save` checks only the active field.
- `open_details` on a missing task is not a pure no-op.
- Details handlers are not mode-guarded to `AppMode::List`.
- The typed-clears-error fix has no regression test.
- `TextArea::prepaint` duplicates `TextField::prepaint` run construction.
- Layout helpers have no unit tests (hand-verified inverse/clamping).
- Task 3 has several undocumented `pub(crate)` items and a vague `text()` name.

## Practical notes for the next tool

- Prefix cargo commands with
  `CARGO_TARGET_DIR=/Users/bryan/Developer/tally/target` to reuse the build.
- `cargo nextest` and `cargo clippy` are installed; `scripts/check.sh` also runs
  `cargo deny`.
- Do not run a second Tally instance against the user's real vault while the
  installed app is running. No Tally process was left running at handover.
- For manual QA, install with `scripts/package.sh --install` and launch from
  `/Applications`; that uses the real HOME and keychain. A re-signed build may
  prompt once for keychain access — choose **Always Allow**.
- The encrypted vault lives at
  `~/Library/Application Support/Tally/tally.db`; never point a throwaway build
  at it if the installed app is active.

## Ready-to-paste prompt for the next agent

> Continue the Tally task-details branch in
> `/Users/bryan/Developer/tally/.worktrees/task-details` (branch
> `feature/task-details`). Read
> `docs/superpowers/handover/2026-12-01-tally-task-details-handover.md` first,
> then the design spec and plan it links. Tasks 1–4 are complete and reviewed;
> `4803f4c` is a partial Task 5 that does not compile. Fix the five compile
> errors listed in the handover, finish Task 5 against its plan section, run the
> five details tests plus the full app suite, clippy, and fmt, and commit. Then
> do Task 6: README, release notes, v7 QA checklist, `./scripts/check.sh`,
> package/install, manual checks, PR, merge. Use
> `CARGO_TARGET_DIR=/Users/bryan/Developer/tally/target` for cargo commands.
> Do not run a second instance against the user's real vault while the installed
> app is active.

# Tally v2b — manual QA checklist

This is the acceptance pass for **v2b undo and day fixes**: undo/redo for every
undoable command class, per-task unplan in the Day view, and the day keyboard
split. Later v2b work extends this file with migration, next-day defer, and
rollover checks.

The [v2a checklist](v2a-checklist.md) remains the record for day planning,
proposals, the held lane, and the earlier `[`/`]` block-move behaviour that this
slice changes.

Record the machine and build first:

- macOS version and model:
- Display / refresh rate:
- Date, time zone, and whether DST is in effect:
- v2b commit / build (`git rev-parse HEAD`, `cargo build --locked --release -p tally-app`):
- Input sources enabled:

## Safety and setup

- [ ] Use a **disposable macOS account or VM**, synthetic data only, with a
      separate login Keychain containing no real entries. Never point this pass
      at a real vault or Keychain.
- [ ] Build the release binary and run it from Terminal so stderr is visible:
      `cargo build --locked --release -p tally-app`.
- [ ] Confirm the list contains only throwaway tasks and that the
      `dev.tally` / `db-key` item belongs to the disposable account/VM.
- [ ] Reset between numbered items unless an item says otherwise. To reset,
      quit Tally, move the whole `~/Library/Application Support/Tally` directory
      aside, delete the disposable `dev.tally` / `db-key` item, then relaunch to
      create a new vault.

## 1. Undo and redo

Start from a fresh disposable vault. For each command below, make the change,
press **⌘Z**, and verify the exact prior row is back: state, priority, due date,
deadline, project, section, block, plan order, and timestamps where visible.
Press **⇧⌘Z** and verify the change is reapplied.

- [ ] Task state: complete, drop, snooze, and start (including the WIP count).
- [ ] Triage accept, priority, due-today, project assignment, and section
      assignment.
- [ ] Capture. Undo removes the created task (and any held row created with it);
      redo restores it with the same id.
- [ ] Plan accept with at least three tasks. One **⌘Z** restores every moved
      task's block and plan order; **⇧⌘Z** reapplies the whole plan.
- [ ] Block accept.
- [ ] Block create, the kind and flexibility changes, and block delete. Undo of
      a delete recreates the block with the same id and interval, and restores
      its planned tasks' assignments.
- [ ] Move block through re-flow (for example complete a planned task in a
      flexible block, then undo the completion).
- [ ] Held resolution: defer, swap, dismiss, and expiry. A swap undo restores
      both the displaced tasks and the incoming task.
- [ ] Per-task unplan (see section 2).
- [ ] WIP cap change. Undo restores the previous value and it survives a
      relaunch.
- [ ] Creating or archiving a project, section, or person is **not** undoable:
      **⌘Z** must skip it and undo the previous undoable command instead.

For every successful undo or redo:

- [ ] The notice names the entry, for example `undid: complete task` or
      `redid: accept plan`, on every screen (list, Day, triage).
- [ ] The list, sidebar counts, triage queue, and Day timeline all reflect the
      new state without leaving and reopening the screen.
- [ ] **Tally → Undo** and **Tally → Redo** do the same as the shortcuts. The
      item with an empty side is greyed out; undoing enables **Redo**, and
      making a new change clears and disables **Redo** again.
- [ ] Holding **⌘Z** or **⇧⌘Z** issues one command, not a stream of repeats.
- [ ] While the search field is focused, the management name field is open, or a
      triage picker is filtering, **⌘Z** and **⇧⌘Z** do nothing and the menu items
      are greyed; text editing keeps its own keys.
- [ ] The capture overlay exposes **Undo** and **Redo** only while its draft is
      empty and no IME composition is active; the shortcuts act on the shared
      journal there. Typing a draft makes `⌘Z` a text-field no-op for Tally.
      The overlay paints no undo banner; the notice appears on the main screen.
- [ ] The undo/redo notice disappears on the next non-undo mutation, row click,
      sidebar filter, or management submit. A newer inline error is not masked
      by the older success notice.
- [ ] After a failed undo (use the automated failure test as evidence), nothing
      changes and the notice reports the error.

Restart and journal checks:

- [ ] Quit and relaunch. Undo and redo still work across the restart.
- [ ] After more than 50 undoable commands, only the newest 50 can be undone.
- [ ] A refused undo leaves the journal and every row unchanged.
- [ ] A partial failure during a command that already wrote some rows leaves
      that partial effect undoable (re-flow is the easiest case to observe).

## 2. Per-task unplan

Start from a day with one block holding at least three planned tasks, plus a
proposed task that is not yet planned.

- [ ] Open Day. The selected block shows a task cursor on its first planned
      task. Proposed rows are not selected by the cursor.
- [ ] Press `j` and `k`. The task cursor moves one planned task at a time and
      clamps at the first and last task.
- [ ] Press `u`. Only the highlighted task leaves the plan; the block, its
      times, and its other tasks stay. The task appears under **Not planned**
      when the planner considers it a candidate.
- [ ] After the unplan the cursor follows the row that moved into place, and
      clamps at the end when the last task was removed.
- [ ] Unplan the remaining tasks. With no planned work left, the block has no
      task cursor and `u` does nothing.
- [ ] Press `[` and `]` (or the arrows). They move the block selection, not the
      task cursor and not the block's clock time. The footer reads
      `[ ] block`, `j k task`, `u unplan`, and `t kind`.
- [ ] Press `t` to cycle the block kind Deep → Reactive → Admin. `k` is no
      longer the kind key.
- [ ] Press `h` to open the held lane. `j`/`k` move held items, `u` does not
      unplan anything, and `k` does not cycle the block kind. Close the lane and
      confirm the task cursor still points at its planned task.
- [ ] Undo the unplan with **⌘Z**. The task returns to the same block and order,
      and the cursor can select it again.

## 3. Automated evidence

Run `cargo test --workspace`. The v2b undo and unplan evidence includes:

- `undo_shortcut_restores_rows_and_triage_and_names_the_entry`
- `redo_shortcut_reapplies_the_entry_and_refreshes_the_models`
- `undo_and_redo_menu_actions_follow_the_journal`
- `undo_is_ignored_while_search_management_or_a_triage_picker_has_text_focus`
- `capture_overlay_exposes_undo_and_redo_and_forwards_them`
- `non_undo_mutations_and_mouse_actions_clear_stale_undo_feedback`
- `repeated_or_empty_undo_changes_nothing_and_reports_the_refusal`
- `task_cursor_navigates_planned_work_clamps_and_resets_per_block`
- `unplanning_the_highlighted_task_moves_the_cursor_and_leaves_the_block`
- `held_keys_keep_navigating_held_items_and_never_unplan`
- `held_footer_and_day_map_never_offer_d_as_defer`
- the controller undo/redo tests from v2b Tasks 1–3, including exact row
  restoration, multi-row plan undo, restart persistence, and failure atomicity.

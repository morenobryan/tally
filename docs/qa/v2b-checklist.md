# Tally v2b — manual QA checklist

> **Build note (2026-12-05, SwiftUI rewrite).** This checklist is the record for
> its slice and was written for the GPUI app, which is gone. To repeat an item
> today: build with `scripts/package.sh` and run
> `"build/Tally.app/Contents/MacOS/Tally"` from Terminal (in place of
> `cargo build --locked --release -p tally-app` and `./target/release/tally-app`);
> add `TALLY_DEV_VAULT_DIR=$(mktemp -d)` for throwaway data. The startup phase
> line is now printed on every launch as
> `tally: startup: vault … · key … · open … · index … · template … · view model …`;
> `TALLY_TRACE=1` no longer adds a phase line, and the `gpui_*`, `list_window`,
> `capture_setup` and `render_entry` fields no longer exist. Tests named under
> `tally-app` now live in `tally-shell`, `tally-ffi`, or the Swift test target,
> or were retired with the GPUI views.

This is the acceptance pass for **v2b undo and day fixes**: the schema v3 → v4
migration, undo/redo for every undoable command class, per-task unplan, the day
keyboard split, next-day defer and template repair, and the rollover rules. It
is a document, not a test suite: every item is done once, by a person, on a real
Mac, against a release build. In-process tests cover the domain, the store, and
the migration fixtures; this pass is about the seams a test cannot reach —
Keychain, the window server, keyboard routing, focus, and wall-clock time.

The [v2a checklist](v2a-checklist.md) remains the record for day planning,
proposals, the held lane, and the earlier `[`/`]` block-move behaviour that this
slice changes. The [v1 checklist](v1-checklist.md) remains the detailed record
for triage and management.

Record the machine and build first:

- macOS version and model:
- Display / refresh rate:
- Date, time zone, and whether DST is in effect:
- v2a build used to make the schema-v3 migration fixture (`git rev-parse HEAD`):
- v2b commit / build (`git rev-parse HEAD`, `cargo build --locked --release -p tally-app`):
- Input sources enabled:

## Safety and setup

- [ ] Use a **disposable macOS account or VM**, synthetic data only, with a
      separate login Keychain containing no real entries. This is mandatory for
      migration, destructive, held-expiry, and clock-dependent checks. A
      scratch `HOME` does not isolate the Keychain. Never point this pass at a
      real vault or Keychain.
- [ ] Never change the host clock or host system settings. Use `TZ` per
      process, natural elapsed time, or a fixed-clock test for time cases. If
      isolation or a required time window is unavailable, mark the item
      **blocked** instead of bending the host.
- [ ] Build the release binary and run it from Terminal so stderr is visible:
      `cargo build --locked --release -p tally-app`.
- [ ] Check out the **v2a** release binary from the v2a commit/tag for creating
      a schema-v3 fixture in section 4.
- [ ] Confirm the list contains only throwaway tasks and that the
      `dev.tally` / `db-key` item belongs to the disposable account/VM.
- [ ] Confirm the hotkey (`⌥Space`) is free, or note the competing app.
- [ ] Before copying or restoring a vault, quit every Tally instance and wait
      for exit. Keep the encrypted database, any remaining sidecars, and the
      matching restorable Keychain item together. Never copy just `tally.db`
      out of a running vault and assume the WAL is disposable.
- [ ] **Reset between numbered items.** Each numbered item below starts from a
      fresh disposable vault unless it says otherwise. To reset, quit Tally,
      move the whole `~/Library/Application Support/Tally` directory aside,
      delete the disposable `dev.tally` / `db-key` item, then relaunch to
      create a new vault. Never do this outside the disposable account. Items
      that need a fixture say so at the start.

## 1. Undo and redo

Start from a fresh disposable vault. For each command below, make the change,
press **⌘Z**, and verify the exact prior row is back: state, priority, due date,
deadline, project, section, block, plan order, and timestamps where visible.
Press **⇧⌘Z** and verify the change is reapplied. Repeat the round trip twice
where the item names more than one row.

### 1.1 Task commands

- [ ] Task state: complete, drop, snooze, and start, including the **WIP**
      meter moving back and forward.
- [ ] Triage accept.
- [ ] Priority, due-today, project assignment, and section assignment.
- [ ] Capture. Undo removes the created task (and any held row created with it);
      redo restores it with the same id.
- [ ] WIP cap change with **-** and **+**. Undo restores the previous value,
      including removing a cap row that did not exist before, and the value
      survives a relaunch.

### 1.2 Plan and block commands

- [ ] Plan accept with at least three tasks. One **⌘Z** restores every moved
      task's block and plan order; **⇧⌘Z** reapplies the whole plan.
- [ ] Block accept.
- [ ] Block create with `n`. Undo deletes the created block; redo restores the
      same id and interval.
- [ ] Block kind with `t` and flexibility with `c`, one at a time. Undo restores
      the prior kind or flexibility, and a refused kind change writes nothing.
- [ ] Block delete with `d` on an empty block. Undo recreates the block with the
      same id and interval; a populated block is still refused.
- [ ] Block move through re-flow: complete a planned task in a flexible block,
      then undo the completion. The block returns to its original interval and
      its planned tasks keep their assignments.
- [ ] Held swap with two displaced tasks. Undo restores both displaced tasks,
      the incoming task, and the held row in one action.
- [ ] Held defer that fits today. Undo restores the held row and the unplanned
      task; redo reapplies the plan.
- [ ] Per-task unplan (section 2). Undo returns the exact block and order.
- [ ] A next-day defer (section 3). The whole defer is one undo unit, including
      the materialised blocks.

### 1.3 Journal, restart, and failure behaviour

- [ ] The notice names the entry, for example `undid: complete task` or
      `redid: accept plan`, on every screen (list, Day, triage).
- [ ] The list, sidebar counts, triage queue, and Day timeline all reflect the
      new state without leaving and reopening the screen.
- [ ] **Tally → Undo** and **Tally → Redo** do the same as the shortcuts. The
      item with an empty side is greyed out; undoing enables **Redo**, and a new
      task, block, held-lane, or WIP change clears and disables **Redo** again.
      Creating a project, section, or person, or archiving a project, writes no
      journal entry but is still a successful command: it clears **Redo** too.
- [ ] Automatic template materialisation (startup, opening Day, or a midnight
      rollover) does not create undo entries, does not evict history, and does
      not clear a persisted redo side. Reopen on the next day after undoing a
      command and confirm **Redo** still applies it.
- [ ] Holding **⌘Z** or **⇧⌘Z** issues one command, not a stream of repeats.
- [ ] While the search field is focused, the management name field is open, or a
      triage picker is filtering, **⌘Z** and **⇧⌘Z** do nothing and the menu
      items are greyed; text editing keeps its own keys.
- [ ] The capture overlay exposes **Undo** and **Redo** only while its draft is
      empty and no IME composition is active; the shortcuts act on the shared
      journal there. While a draft has text, `⌘Z` is a no-op in the overlay (the custom field has no text undo) and Tally's journal is untouched. The overlay paints no undo banner; the notice appears on
      the main screen.
- [ ] The undo/redo notice disappears on the next non-undo mutation, row click,
      sidebar filter, management submit, or local-date change. A newer inline
      error is not masked by the older success notice.
- [ ] Restart persistence: quit and relaunch. Undo and redo still work in both
      directions across the restart, in the same LIFO order.
- [ ] After more than 50 undoable commands, only the newest 50 can be undone.
- [ ] A new task, block, held-lane, or WIP command after one or more undos
      clears the redo side, including across a restart.
- [ ] Creating a project, section, or person, or archiving a project, writes no
      journal operation but still clears the redo side.
- [ ] Undo after midnight (or after advancing the clock a day): a restored plan
      from the old day is cleared, not left in a past block.
- [ ] Undo of a held resolution after the row expired: the restored held row is
      resolved by the expiry sweep instead of sitting stale in the lane.
- [ ] A defer that re-flows the day is one **Undo** action: the held row, the
      task, and every moved block return together.
- [ ] A refused undo (for example, undo with an empty journal) leaves the
      journal and every row unchanged and reports the refusal.
- [ ] Failed undo atomicity: with the automated failure test as evidence, an
      undo whose row write fails changes nothing in memory or on disk and
      reports the error.
- [ ] Journal loss with a committed command: with the automated store-failure
      test as evidence, a command that commits while its journal append fails
      stays applied and tries to clear the store's redo side. When that cleanup
      succeeds, a restart cannot offer stale redo. If both the journal append and
      the cleanup fail, the old redo rows can survive and a restart may still
      offer them; this double-failure window is documented, not prevented.
- [ ] A partial failure during a command that already wrote some rows leaves
      that partial effect undoable (re-flow is the easiest case to observe).

### 1.4 What cannot be undone

- [ ] Creating a project, section, or person is **not** undoable: **⌘Z** skips
      it and undoes the previous undoable command instead.
- [ ] Archiving a project is **not** undoable and writes no journal entry.
- [ ] Automatic held expiry and the rollover's unplanning are **not** undoable
      and write no journal entry. **⌘Z** after either one undoes the previous
      user command, not the automatic change.
- [ ] Template materialisation during startup, a Day open, or a midnight
      rollover is **not** undoable and writes no journal entry. It does not
      evict history or clear a persisted redo side. Defer repair is the same:
      its blocks are folded into the single `resolve held item` entry, not
      separate `create block` entries. The rollover's own unplanning also
      writes no journal entry.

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

## 3. Next-day defer, expiry, and rollover

These items need a day with the four-block template (Monday–Friday) and a block
that ends after 17:00, or an 18:00 clock. Use a `TZ` whose local time is 18:00,
wait for a natural window, or record the fixed-clock automated test and mark the
manual item blocked. The main 18:00 defer item must run Monday–Thursday so
tomorrow is a weekday with a template.

- [ ] On a Monday–Thursday at 18:00, with today's four template blocks present,
      capture an urgent Deep task (`!p1 /deep`; P1 auto-holds while today has a
      block) and press `h`, then `f`. It lands in tomorrow's 09:00–11:00 block;
      tomorrow's four template blocks appear.
- [ ] One **⌘Z** restores the held row, leaves the task unplanned, and removes
      the blocks that defer created. **⇧⌘Z** reapplies the whole defer. No
      separate `create block` entries appear in the undo sequence.
- [ ] Partial repair (the period case) is automated only: see
      `defer_repairs_a_partially_materialised_tomorrow_after_a_block_failure`.
      Do not try to create a custom tomorrow block by hand; there is no UI for
      arbitrary future blocks. The test proves only missing template intervals
      are created and an existing block is left alone.
- [ ] Weekend no-fit: on Friday at 18:00 (or with Saturday as tomorrow), open
      the held lane with `h`, then defer with `f`. Saturday's template is empty,
      so the held row is removed, the task stays unplanned, and the notice says
      no compatible block was found. No task is silently dropped.
- [ ] A non-empty tomorrow template that is too small for the task is automated
      only: see
      `defer_with_a_non_empty_no_fit_template_keeps_the_blocks_and_reports_a_notice`.
      It proves the task stays unplanned with the notice and the repaired blocks
      stay in place for the next Day open or defer.
- [ ] Expiry emits no journal entry. With
      `automatic_expiry_records_no_journal_entry` as evidence: the sweep defers
      or dismisses the item, the journal stays empty, and **⌘Z** stays greyed (or
      undoes the previous user command if one exists), never the expiry.
- [ ] Rollover preserves tomorrow's plan: defer a task into tomorrow, cross
      midnight, and confirm the task stays planned into tomorrow's block. The
      rollover's unplanning writes no journal entry, and the new day's template
      materialises without adding one either.
- [ ] Rollover clears yesterday's plan: plan a task into today, cross midnight,
      and confirm the task is unplanned and reproposed for the new day. This
      unplanning writes no journal entry, and neither does the new day's
      template.
- [ ] After both rollover cases, undo/redo still operate on user commands and
      never restore the rollover's unplanning or the new template blocks.
- [ ] Undo of a day-1 edit after the rollover does not leave the task planned in
      a day-1 block: the automatic rollover rules run again after the undo.

## 4. Migrate a v3 vault to schema v4

A v2a vault is schema version 3; v2b must reach version 4 without losing a task,
an event, a block, a held row, a template, a project, a section, a person, or a
setting. The journal is new in v4, and migration itself creates no entries.

### Build the v3 fixture

- [ ] In the disposable account with the v2a build and no prior Tally vault,
      launch once so it creates the vault and its `dev.tally` / `db-key` item.
- [ ] Capture synthetic tasks and move them through **every** state: at least
      one inbox, active, waiting, completed, and dropped task. Give some tasks a
      due date, a deadline, an estimate, a start instant, and a project/section.
- [ ] Create a project **Work** with sections **Now** and **Later**, a person
      **Priya**, and change the WIP cap (for example to **5**). Also create a
      second project **Old** and archive it.
- [ ] Open Day and accept a plan so tasks carry `block_id` and
      `planned_order`; create or keep a second empty block; leave at least one
      urgent task in the held lane. Record the exact titles, dates, states,
      blocks, templates, and held rows.
- [ ] Quit v2a with `⌘Q` and wait for all processes to exit. Confirm the store
      directory and any `-wal`/`-shm` files are closed and quiet.
- [ ] Copy the entire `~/Library/Application Support/Tally` directory aside as
      a backup. Keep the original fixture stored separately, then put an
      identical copy of the closed fixture at the live path for the upgrade.
      The acceptance run migrates that **copy**, not the only fixture.

### Migrate and verify

- [ ] Launch the v2b release binary against the copied vault. There is no
      migration prompt; the list opens normally. No startup error, no empty
      list, and no new database.
- [ ] Every captured task is present with its visible fields unchanged: state,
      priority, due date, deadline, estimate, project, and section. The
      automated fixture asserts the stored `block_id` and `planned_order`
      fields that the list does not show.
- [ ] Completed and dropped work stays out of the open list, and the triage
      queue and badges match the recorded fixture. The automated fixture asserts
      the event log; there is no event-log screen to inspect by hand.
- [ ] Day shows the same blocks, intervals, kinds, flexibility, and planned
      order for today. All seven weekday template rows, including an empty
      weekend, are asserted by the automated fixture rather than a UI screen.
- [ ] The held lane still holds the same items with the same task ids and
      expiry instants.
- [ ] Projects, sections, people, and the WIP cap are unchanged. The archived
      **Old** project stays archived: it does not appear in the project picker.
- [ ] **Redo** is greyed on first launch and **Undo** stays greyed even when
      startup materialises today's template: automatic template blocks are not
      journal entries. Migration itself adds no journal entries either.
- [ ] If a pre-migration copy had a redo side (or you create one before the
      restart), startup materialisation on the next day leaves it intact.
- [ ] Make an undoable change, press **⌘Z**, then **⇧⌘Z**. The journal works
      against the migrated rows immediately.
- [ ] Quit and relaunch twice. The schema stays at version 4, rows do not
      duplicate, templates are not re-seeded, and the journal survives.

## 5. Automated evidence

Run `cargo test --workspace`. The v2b undo, defer, migration, and unplan
evidence includes:

- `v3_fixture_migrates_to_v4_without_losing_rows` (synthetic superset fixture:
  schema 4, full task/event/entity equality, all blocks/held rows/seven weekday
  templates preserved, empty journal, post-migration apply, idempotent reopen)
- `a_real_store_defer_then_undo_restores_the_held_row_and_removes_tomorrows_blocks`
  (real `TaskStore`: 4 `BlockCreated` + 1 `HeldResolved`, then one `Undone`,
  with the blocker still planned and the incoming plan cleared)
- `automatic_expiry_records_no_journal_entry`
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
- `undoing_a_completion_restores_the_exact_task_and_one_event`
- `undoing_a_capture_removes_its_task_and_held_row_and_redo_restores_both`
- `undoing_a_multi_block_reflow_restores_every_block_and_leaves_the_unmoved_one`
- `undoing_a_block_move_restores_the_original_interval`
- `undoing_a_block_delete_recreates_the_same_block`
- `undoing_block_kind_and_flexibility_restores_prior_values`
- `undoing_a_held_swap_restores_both_tasks_and_the_held_row`
- `undoing_a_wip_cap_change_restores_a_prior_stored_value`
- `accepting_a_plan_of_three_tasks_undoes_and_redoes_in_one_action`
- `three_undone_entries_redo_back_in_command_order`
- `a_new_command_drops_the_redo_side`
- `a_failed_journal_push_clears_the_stored_redo_side_across_restart`
- `a_failed_undo_leaves_memory_and_the_journal_flag_untouched`
- `a_partial_reflow_failure_records_the_blocks_that_moved`
- `a_restart_seeds_the_journal_and_can_undo`
- `defer_at_six_with_a_full_five_to_seven_block_uses_tomorrow_morning`
- `defer_on_a_weekend_leaves_the_task_unplanned_with_a_notice`
- `defer_repairs_a_partially_materialised_tomorrow_after_a_block_failure`
- `defer_with_a_non_empty_no_fit_template_keeps_the_blocks_and_reports_a_notice`
- `defer_undo_is_one_action_and_leaves_no_orphan_block_entries`
- `a_next_day_defer_undo_survives_a_restart`
- `rollover_keeps_a_plan_made_for_tomorrow_until_its_date_arrives`
- `rollover_clears_another_days_plan_and_reproposes_the_task`
- `a_real_store_completion_reflow_undo_and_redo_round_trip` (real store: the
  default Wednesday template, complete a planned task, one undo restores every
  block, redo reapplies the re-flow)
- `a_real_store_redo_restores_reflowed_blocks_created_in_reverse_id_order`
  (the same round trip when block ids do not follow start order)
- `a_real_store_defer_with_reflow_is_one_entry_that_undoes_the_whole_day`
- `an_automatic_template_materialisation_keeps_redo_across_a_restart`
- `undo_after_rollover_does_not_leave_a_task_in_a_past_block`
- `undo_after_held_expiry_does_not_leave_a_stale_held_row`
- `a_successful_entity_command_clears_the_redo_side_without_a_journal_entry`
- `opening_day_from_search_focus_leaves_undo_available`

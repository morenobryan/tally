# Tally v2a — manual QA checklist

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

This is the acceptance pass for **v2a day planning**: schema v3, day blocks and
the weekday template, planner proposals and plan acceptance, the held lane,
flexible re-flow, and the Day screen, on top of the v0 fast list and v1 triage.
It is a document, not a test suite: every item is done once, by a person, on a
real Mac, against a release build. In-process tests already cover the domain and
the migration fixtures; this pass is about the seams a test cannot reach —
Keychain, the window server, keyboard routing, focus, and wall-clock time.

The [v1 checklist](v1-checklist.md) remains the detailed record for the v1
checks that still apply, and the [v0 checklist](v0-checklist.md) is the
historical v0 record whose procedures still apply where referenced below.

Record the machine and the build first:

- macOS version and model:
- Display / refresh rate:
- Date, time zone, and whether DST is in effect:
- v1 build used to make the v2 migration fixture (`git rev-parse HEAD`):
- v2a commit / build (`git rev-parse HEAD`, `cargo build --locked --release -p tally-app`):
- Input sources enabled:

## Safety and setup

- [ ] Use a **disposable macOS account or VM**, synthetic data only, with a
      separate login Keychain containing no real entries. This is mandatory for
      migration, destructive, held-expiry, and clock-dependent checks. A
      scratch `HOME` does not isolate the Keychain. Never point this pass at a
      real vault or Keychain, and never change the host clock or host system
      settings. Use `TZ` per process, natural elapsed time, or a fixed-clock
      test for time cases. If isolation is unavailable, mark the check
      **blocked**.
- [ ] Build the release binary and run it from Terminal so stderr is visible:
      `cargo build --locked --release -p tally-app`.
- [ ] Build or check out the **v1** release binary from the v1 commit/tag, for
      creating a schema-v2 fixture in item 1.
- [ ] Confirm the list contains only throwaway tasks and that the
      `dev.tally` / `db-key` item belongs to the disposable account/VM.
- [ ] Confirm the hotkey (`⌥Space`) is free, or note the competing app.
- [ ] Before copying or restoring a vault, quit every Tally instance and wait
      for exit. Keep the encrypted database, any remaining sidecars, and the
      matching restorable Keychain item together. Never copy just `tally.db`
      out of a running vault and assume the WAL is disposable.
- [ ] **Reset between items.** Each numbered item below starts from a fresh
      disposable vault unless it says otherwise. To reset, quit Tally, move the
      whole `~/Library/Application Support/Tally` directory aside, delete the
      disposable `dev.tally` / `db-key` item, then relaunch to create a new
      vault. Never do this outside the disposable account. Items that need a
      fixture say so at the start.

## 1. Migrate a copy of a v2 vault

A v1 vault is schema version 2; v2a must reach version 3 without losing a task,
an event, a project, a section, a person, or a setting.

### Build the v2 fixture

- [ ] In the disposable account with the v1 build and no prior Tally vault,
      launch once so it creates the vault and its `dev.tally` / `db-key` item.
- [ ] Capture at least four synthetic tasks with distinct titles: one plain
      inbox task, one Unicode title, one future snooze, and one task to
      complete. Then complete one task, drop another, and start one so the
      event log has `captured`, `completed`, `dropped`, and `started` entries.
      Record the exact titles, dates, and states.
- [ ] Create a project **Work** with sections **Now** and **Later**, a person
      **Priya**, and change the WIP cap (for example to **5**). Accept one
      inbox task and assign it to Work / Now during triage.
- [ ] Quit v1 with `⌘Q` and wait for all processes to exit. Confirm the store
      directory and any `-wal`/`-shm` files are closed and quiet.
- [ ] Copy the entire `~/Library/Application Support/Tally` directory aside as
      a backup. Keep the original fixture stored separately, then put an
      identical copy of the closed fixture at the live path for the upgrade.
      The acceptance run migrates that **copy**, not the only fixture.

### Migrate and verify

- [ ] Launch the v2a release binary against the copied vault. There is no
      migration prompt; the list opens normally. No startup error, no empty
      list, and no new database.
- [ ] Verify every recorded task is still present with its exact title,
      priority, due date, and deadline. The started task is still started, the
      completed task is still absent from the open list, and the future snooze
      is still hidden. The WIP meter still shows the recorded started count and
      cap.
- [ ] Open **All** and the Work project: the accepted task keeps its project and
      section. Open **People**: Priya is still listed. The sidebar counts match
      the rows.
- [ ] Open Day (`⌘2`). On a weekday, today's four stored template blocks appear
      once, each created by one `BlockCreated` event; on a weekend the day is
      empty. Migrated tasks remain unplanned, and nothing is scheduled until you
      accept a proposal. Reopening Day does not duplicate the blocks; if you
      delete all four, reopening restores the template.
- [ ] Press `n` to add a 60-minute block, then `a` to accept today's proposal.
      Quit and relaunch. The block, its planned work, and all migrated rows are
      still present.
- [ ] Relaunch a second time without changing anything. The list, entity names,
      block, plan, and counts are identical; migration did not run again,
      duplicate rows, or reset the cap.
- [ ] The automated migration fixture
      (`cargo test -p tally-store v2_fixture`) is the field-level evidence for
      values the UI cannot display. It builds a raw-SQL version-2 vault with
      five tasks across inbox/active/waiting/done/dropped, all three kinds,
      Unicode notes, a snooze, two projects (one archived), two sections, two
      people, the v1 and v2 event kinds, and `wip_cap = 5`. It asserts schema 3,
      full `Task` and `Event` equality, preserved entities and setting, empty
      blocks/templates/held rows, a post-migration block and section-owning
      planned task that read back correctly, and an idempotent reopen after
      those writes. Run it as supporting evidence, not as a substitute for the
      manual migration above.
- [ ] The older fixture (`cargo test -p tally-store v0_fixture`) proves a v0
      (schema 1) vault takes both steps to schema 3. A fresh vault
      (`fresh_database_gets_schema_version_three`) and the schema-too-new
      refusal are covered by the store tests; record those as supporting
      evidence.

## 2. Day view, proposals, and plan acceptance

Start from a fresh disposable vault.

- [ ] Capture three admin tasks and accept all three during triage (`Tab`,
      `Enter` each). Press `⌘2`. On a weekday the Day screen opens on today with
      the four template blocks, and the three active tasks appear as proposed
      items inside the Admin or Flexible blocks (11:00–12:00 and 15:00–17:00)
      with planner explanations; no task is planned yet. A task that fits no
      Admin/Flexible block stays under **Not planned**. On a weekend the day
      starts empty; use `n` as below.
- [ ] Press `n`. A 60-minute Admin/Flexible block appears at the first free
      07:00–21:00 slot and is selected. The footer shows `a accept all`,
      `↵ accept block`, `↑↓ / j block`, `k kind`, `c commit`,
      `[ ] move 15m`, `n new block`, `d delete`, `h held`, `⌘1 list`,
      `esc list`.
- [ ] Press `a`. Every proposed item that fits becomes `planned` with a
      `used / capacity` count; no block is overfilled and a task too large for
      every block stays under **Not planned**. Press `a` again: nothing
      duplicates and the plan is unchanged.
- [ ] Complete the planned work from the list: press `⌘1`, select a planned
      task, press `Enter`, then press `⌘2`. The completed task has left its
      block, the block shows the freed minutes, and the proposal offers the
      next task for that capacity.
- [ ] Reset. Capture two admin tasks and accept them. Create a block with `n`,
      select it, press `Enter` to accept only that block, and verify only that
      block's items became planned.
- [ ] With a proposal showing, capture a new qualifying task and return to Day.
      The proposal refreshes without accepting the previous one; no task moved
      just because capture happened.
- [ ] Hold the accept keys (`a`, `Enter`). Neither repeats on its own; only
      `j`/`k` navigation repeats. Accepting is atomic; the automated
      `accept_plan_is_atomic_when_one_task_fails` covers a sink failure, and
      `accept_plan_writes_block_and_order_for_every_item` covers exact orders.
- [ ] While the Day screen is open, wait across a capture or wake tick. The
      screen refreshes without stale rows; `⌘1` returns to a list whose
      selection and search were preserved.

## 3. Block rules: overlap, capacity, kind isolation, immovable committed

Start from a fresh disposable vault.

- [ ] Create two blocks with `n` (07:00–08:00 and 08:00–09:00). Select the
      first and press `]`. The first move that would overlap the second is
      refused, the block stays in its last valid position, and no row is lost
      or duplicated. The automated
      `overlapping_blocks_are_refused_and_leave_no_row` covers the store rule.
- [ ] Create a 60-minute Flexible block, accept two admin tasks (30 minutes
      each), and verify `60 / 60 min` for that block. A third task may be
      proposed into another Admin/Flexible block or stay under **Not planned**
      when none has room. The planner never overfills a block; a task larger
      than every block stays under **Not planned**.
- [ ] Move a block to the day edges with `[`/`]`: it clamps at 00:00 and 24:00
      and never produces an inverted or zero-length interval.
- [ ] Press `d` on an empty block: it is deleted and selection moves to a
      neighbour. Press `d` on a block holding planned work: the delete is
      refused, the block and its tasks remain, and the notice says so. The
      automated `deleting_a_populated_block_is_refused_and_keeps_its_tasks`
      covers the store rule.
- [ ] **Kind isolation.** Select the 09:00–11:00 template block, which starts
      Deep/Committed, and accept an Admin task: it is not proposed into that
      block. Press `k` to cycle the block to Reactive and then Admin and watch
      the proposal's kind fit change; press `c` to make it Flexible and confirm
      every kind is accepted. Block rows show the new kind immediately after
      each key. The automated `task_fits`/planner tests cover the full matrix.
- [ ] **Committed blocks never move.** The 09:00–11:00 template block starts
      Committed. Select it, plan work into it, and complete one planned task
      from the list to trigger re-flow: the block does not move. Press `c` to
      make it Flexible and repeat: it may now move. Record
      `reflow_never_overlaps_or_moves_committed` plus
      `reflow_moves_only_flexible_blocks_and_logs_one_event` as the automated
      evidence.
- [ ] Delete every block on the day and press `n` until the 07:00–21:00 window
      is full. The next `n` reports that no free 60-minute slot is left and
      creates nothing. Stay in this Day session: leaving while the day is empty
      and reopening restores the template.

## 4. Accept atomicity and held separation

Start from the item 2 vault, after accepting part of a plan.

- [ ] Open Day, accept a block, and capture a P1 task (see item 5 for the held
      rules). The held task is not in any block and is not offered by the
      proposal. Press `a`; the held task stays out of the plan. The automated
      `accept_plan_never_plans_a_held_task` pins this rule.
- [ ] With a valid proposal, press `a`. Either every listed item becomes
      planned or nothing changes; there is no partial write. Run
      `accept_plan_is_atomic_when_one_task_fails` as the failure-path evidence.
- [ ] Accept a block whose proposal has no items. It is a no-op: no task moves,
      no plan event is invented, and the block stays as it was.
- [ ] Accept again after the plan has been changed by a completion. The stale
      proposal is refused rather than silently dropping or double-planning
      items; the automated `accept_plan_fills_only_the_remaining_room_and_never_reuses_a_slot`
      covers the capacity arithmetic.

## 5. Held lane: urgency, maximum, duplicates, swap preview, defer, expiry

Any urgent task must be captured **after** today has at least one block for the
lane to fill automatically. On a weekday, first delete the four template blocks
with `d` (they are empty) so the swaps and full-block cases below have exactly
the blocks this item creates; a weekend starts empty already. Stay in this Day
session: an emptied day restores its template the next time Day opens.

### Urgency and maximum

- [ ] Fresh vault: create a block with `n`. Capture a task with `!p1 /admin`.
      Press `h`: the lane opens, the header shows `Held 1`, and the row shows
      the title and its proposed action. `h` again closes the lane; `h` reopens
      it with the previous selection.
- [ ] Capture four more P1 tasks, then a sixth. The lane shows at most
      **5** live rows. The sixth capture still succeeds and the task remains
      open and unplanned; it is simply not held.
- [ ] Capture an ordinary P4 task with no near deadline: it does not enter the
      lane and stays **Not planned**.
- [ ] Capture a P4 task with `^today` (deadline today) and another with
      `^tomorrow`: both qualify. A P2 task with a deadline two days out does
      not.
- [ ] Duplicate check: accept a held inbox task in triage, or change its
      priority, and return to Day. It still appears once; one task never owns
      two held rows. The automated
      `holding_an_already_held_task_keeps_the_existing_item` covers the
      repeated hold.
- [ ] Finish a held task from the list. On the next refresh it leaves the lane,
      and a slot frees for another urgent arrival. The automated
      `completing_a_held_task_frees_the_slot` pins this.

### Swap preview states

- [ ] **Fits free:** with a block that has room, press `h`, then `s` once. The
      preview says the item **fits without displacing**, names the target
      block, and shows `s confirm swap · esc cancel`. Press `Esc`: the preview
      closes and the plan is untouched. Press `s` twice: the second press
      confirms, plans the task, and clears the preview.
- [ ] **Displaces N:** fill the day's only block to capacity with accepted
      planned tasks. Capture another urgent task that fits, open the lane, and
      press `s`. The preview lists each task that would leave, its minutes, and
      either its next fitting block or **no fit**. Displacements are chosen
      cheapest first, and the total freed is at least the incoming estimate.
      Confirm with `s`; the incoming task is planned, the displaced tasks are
      unplanned, and flexible blocks re-flow.
- [ ] **No fit:** with the same full block, capture a P1 **Deep** task (its
      90-minute default exceeds the 60-minute block) and press `s`. The notice
      reads `no swap fits today; defer instead`, no preview opens, and the held
      item stays. The automated `a_swap_with_no_fit_is_reported_and_the_item_stays`
      covers the view behaviour, and `swap_without_a_target_is_stale` the core
      refusal.
- [ ] A failed confirm (for example the item disappeared) leaves the held row
      and selection intact so the action can be retried.
- [ ] `x` dismisses the selected row. Only the held item is removed; no task is
      planned or unplanned, and the plan is identical. The automated
      `dismiss_removes_only_the_held_item` pins this.

### Defer and expiry

- [ ] **Defer to today:** with a compatible block having room later today,
      press `f`. The item leaves the lane and the task is planned in the next
      fitting block. Since v2a's defer is minute-aware, the target must end
      after the current local minute; a block that already ended is not used.
      `f` is the only defer key; while the held lane owns the keys, `d` does
      nothing.
- [ ] **No fit today:** with today full and no block tomorrow, press `f`. The
      item leaves the lane, the task stays unplanned, and the notice says
      `no compatible block today or tomorrow; left unplanned`. The automated
      `defer_with_no_fit_leaves_the_task_unplanned_with_a_notice` covers this.
- **Next-day defer is not available in v2a.** The Day view cannot create a
      block on tomorrow, so an item that fits nowhere later today is left
      unplanned. This is a documented limitation, not a blocked check:
      next-day defer arrives with the calendar in v2b.
- [ ] **Expiry:** in the disposable session, launch with a `TZ` that puts local
      time just before the end of a block that contains it (or just before
      23:59 when no block contains it). Create the block and capture a P1 task,
      then leave Tally idle without touching the clock. At the local boundary
      the item is swept and resolved by **defer**, not silently deleted; its
      task is planned if a later block has a fit, otherwise left unplanned. The
      sweep does not surface a notice, so the absence of a notice is not
      evidence that the task was planned. The automated
      `held_items_expire_at_the_end_of_the_current_block_or_the_day` and
      `expiry_defers_rather_than_deletes` pin the timing and action.
- [ ] **Expiry at startup:** quit before the boundary, relaunch after it, and
      confirm the item is gone and the task has been resolved. Expiry runs at
      startup and on wake ticks. A held row whose task no longer exists is
      dismissed on the next sweep.

## 6. Re-flow and completion

Start from a fresh disposable vault. On a weekday, delete the four template
blocks with `d` first so re-flow has only the blocks this item creates. Stay in
this Day session: reopening an emptied day restores the template.

- [ ] Create two Flexible blocks with `n` and move the later one to 12:00 with
      `]`. Accept work into it, then complete one of its planned tasks from the
      list. Return to Day: the flexible block has moved into the earliest
      07:00–21:00 gap of its length, and its remaining tasks moved with it,
      keeping their order. `reflow_keeps_a_moved_blocks_tasks_in_place` covers
      the task behaviour.
- [ ] Create a block with `n` and press `c` to make it Committed, then move a
      Flexible block around it. Trigger re-flow by completing a planned task.
      The Committed block does not move; pressing `c` again makes it Flexible
      and the next re-flow may move it. Record
      `reflow_never_overlaps_or_moves_committed` and
      `reflow_moves_only_flexible_blocks_and_logs_one_event`.
- [ ] Create one block with `n`, move it to 06:00 with four `[` presses, and
      accept work into it. Then fill the whole 07:00–21:00 window with `n`
      blocks (fourteen 60-minute blocks) and trigger re-flow by completing the
      planned task from the list. The 06:00 Flexible block has no free
      60-minute gap left in the window, so it stays where it is and the notice
      reports the stranded block; no block overlaps another. The automated
      `reflow_leaves_a_block_without_a_free_slot_and_reports_it` covers this.
- [ ] **No per-task unplan.** There is no key or menu to remove one task from a
      block while leaving the rest of the plan in place. Completing or dropping
      the task is the only removal path in v2a; record this as a documented
      limitation until undo arrives in v2b.
- [ ] Complete a planned task and verify the completion is durable before any
      re-flow notice: quit and relaunch, and the task is still done even if a
      block move reported a problem.
- [ ] With no Flexible blocks, trigger re-flow. Nothing moves and no
      `BlockMoved` event is invented (`reflow_without_flexible_blocks_is_a_no_op`).
- [ ] **A planned task on a historical day re-flows that day — automated
      evidence in v2a.** The UI cannot create a block on another date, so mark
      the manual check **blocked**; completion clears the task's block and the
      controller re-flows that task's date, covered by the controller tests
      around completion and the review note in the v2a plan.

## 7. Day keys, legends, and state agreement

Start from a fresh disposable vault.

- [ ] Normal Day footer: `a`, `Enter`, `j`/`↓`, `↑`, `k` (cycle kind), `c`
      (toggle Committed/Flexible), `n`, `[`, `]`, `d`, `h`, `⌘1`, `Esc` all work
      as documented. `k` and `c` act only in normal Day mode; while the held
      panel owns the keys, `k` moves the held selection. `⌘2` opens Day from
      both List and Triage; `⌘1` returns to List from both; `Tab` still opens
      Triage from List.
- [ ] Held footer: `j`/`k`, `s`, `f`, `x`, `Esc`. It replaces the normal legend
      while the lane owns the keys, and it never advertises `d` as delete or
      defer. Pressing `d` in that mode does nothing, not even delete a block.
- [ ] `Esc` unwinds one layer at a time: cancel an open swap preview, then
      close the held lane, then leave Day for List. Selection and search in the
      list are preserved.
- [ ] Day header: the held badge count equals the number of held rows, and the
      WIP meter equals the list header's meter. Accepting a plan does not change
      the WIP count; starting a task still does.
- [ ] Sidebar badge agreement with planning: clear search, compare Inbox, Today,
      All, and every project badge with the rows each filter renders. Planned
      and held tasks are still open, so they are counted. Complete and drop one
      each; the badges and rows update together. The v1 item 9 procedure still
      applies, now with planned and held rows in the data.
- [ ] Capture a task while Day is visible; the Day proposal, held badge, and
      list badges all reflect it without a relaunch.
- [ ] Leave the Day screen open across a local midnight (use `TZ`, as in v1
      item 8). The date advances without carrying the previous plan into the new
      day: any task planned into a block on the outgone date is unplanned on the
      first wake tick, and the open Day applies the new day's stored template.
      Reopening Day later does not duplicate those blocks, and emptying the new
      day restores the template on the next open.

## 8. v1 checks carried forward

These are not re-specified here; run the linked procedure against the v2a
release build and record the result. The migration target changes from schema 2
to schema 3, but the rest of the v1 behaviour must be unchanged.

- [ ] v1 item 1 (migrate a v0 vault) still reaches schema 3 with no lost rows;
      the v2a item 1 above is the primary migration rehearsal.
- [ ] v1 item 2: v0 startup, overlay, visible-interaction, durable-capture, 50k,
      and index gates. Use the v0 checklist item numbers it lists. Record the
      full `TALLY_TRACE=1` line.
- [ ] v1 item 3: capture tokens resolve, and unknown/ambiguous/archived names
      stay in the title word for word.
- [ ] v1 item 4: full triage pass, oldest-first order, keys, pickers, and
      held-key behaviour.
- [ ] v1 item 5: WIP cap bounds and persistence, start refusal at the cap, and
      started-task snooze refusal.
- [ ] v1 item 6: archive hides the project, keeps its tasks under All, and frees
      the name.
- [ ] v1 item 7: projects, sections, and people; duplicate and invalid names.
- [ ] v1 item 8: Today rolls over at local midnight without relaunch.
- [ ] v1 item 9: sidebar badges agree with rendered rows (also checked with
      planned and held rows in item 7 above).
- [ ] v0 item 5: wrong and missing key messages, and the single-owner lock.
- [ ] v0 functional items: capture from three apps, Japanese IME, 500-grapheme
      emoji and 501 rejection, DST via `TZ`, completion persistence, snooze
      visibility and live wake, focus restore, capture with the list closed, and
      a taken `⌥Space`.
- [ ] v2a adds startup work: loading blocks, templates, and held items, applying
      today's empty-day template before the expiry sweep, plus the startup expiry
      sweep. Template fsyncs are reported separately as `template_ms`; record the
      first-open cost. The timing gates are unchanged; a regression is a failure,
      not a new baseline.

## 9. Final gate

Run after items 1–8. Record every result; do not reset away evidence.

- [ ] `./scripts/check.sh` exits 0.
- [ ] `cargo bench --locked -p tally-core index_build` is under 60 ms.
- [ ] `cargo test -p tally-store v2_fixture` passes, and its fixture assertions
      match this document.
- [ ] External launch-to-interactive bounds and verified input responses meet
      v0 item 1; diagnostics alone cannot pass this gate.
- [ ] Overlay, visible interaction, durable capture, and 50k startup results are
      recorded separately; blocked or unrun checks are not passes.
- [ ] Every v0 and v1 functional item carried forward above is pass, blocked, or
      failed with evidence. A failed, blocked, deferred, or missing check is not
      a pass.
- [ ] The remaining v2a UI limitations (creating a block on tomorrow, date
      navigation) are recorded as product gaps for v2b, not converted into
      passes.

## Summary

| Item | Pass | Evidence / notes |
| --- | --- | --- |
| 1. v2 copy migrates to schema 3 with no loss; reopen idempotent | | |
| 2. Day proposals, accept all/block, capacity, post-completion refill | | |
| 3. Overlap refusal, capacity, kind isolation, committed immovable | | |
| 4. Accept atomicity and held tasks excluded from plans | | |
| 5. Held urgency, max 5, duplicates, preview states, defer, expiry | | |
| 6. Re-flow moves only flexible blocks, keeps tasks, reports strands | | |
| 7. Day keys/legends, badges, WIP and held counts, midnight | | |
| 8. v1 checks and carried v0 functional checks | | |
| 9. Check gate, bench, migration fixture, external acceptance | | |

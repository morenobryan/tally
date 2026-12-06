# Tally v2c — manual QA checklist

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

This is the acceptance pass for **v2c**: date-parametric Day navigation with its
week strip, per-project Focus, sidebar project health, and the keyboard paths
into and out of them. The standalone Calendar and Overview screens it first
covered were replaced by the Day week strip and the sidebar health counts; the
items below describe those replacements.
It is a document, not a test suite: every item is done once, by a person, on a
real Mac, against a release build. In-process tests cover the view models, the
controller queries, and the civil-date helpers; this pass is about the seams a
test cannot reach — the window server, keyboard routing, the wall clock, and
what the cached screens actually paint.

The [v2b checklist](v2b-checklist.md) remains the record for undo/redo, per-task
unplan, next-day defer, the held lane, and the schema v3 → v4 migration. The
[v2a checklist](v2a-checklist.md) remains the record for day planning, the
proposal, and the held lane; the [v1 checklist](v1-checklist.md) covers triage
and management. This pass only repeats the earlier checks that v2c can disturb.

Record the machine and build first:

- macOS version and model:
- Display / refresh rate:
- Date, time zone, and whether DST is in effect:
- v2b commit / build used for the schema-v4 starting vault (`git rev-parse HEAD`):
- v2c commit / build (`git rev-parse HEAD`, `cargo build --locked --release -p tally-app`):
- Input sources enabled:

## Safety and setup

- [ ] Use a **disposable macOS account or VM**, synthetic data only, with a
      separate login Keychain containing no real entries. This is mandatory for
      template materialisation, date and DST checks, rollover, and any
      destructive step. A scratch `HOME` does not isolate the Keychain. Never
      point this pass at a real vault or Keychain.
- [ ] Never change the host clock or host system settings. Use `TZ` per process,
      a naturally occurring date/time, or the fixed-clock automated tests. If
      the required date, week, or time window is unavailable, mark the item
      **blocked** instead of bending the host.
- [ ] Build the release binary and run it from Terminal so stderr is visible:
      `cargo build --locked --release -p tally-app`.
- [ ] Confirm the list contains only throwaway tasks and that the
      `dev.tally` / `db-key` item belongs to the disposable account/VM.
- [ ] Confirm the hotkey (`⌥Space`) is free, or note the competing app.
- [ ] **Reset between numbered items.** Each numbered item starts from a fresh
      disposable vault unless it says otherwise. To reset, quit Tally, move the
      whole `~/Library/Application Support/Tally` directory aside, delete the
      disposable `dev.tally` / `db-key` item, then relaunch to create a new
      vault. Never do this outside the disposable account.
- [ ] Record the local week used for the boundary items. The reference dates
      below assume a Monday-first local civil calendar in a zone with a DST
      transition; use the equivalent local dates for the machine's zone.

## 1. Day week strip (replaces the Calendar screen)

The Calendar screen is gone: Day carries a strip of seven day cells between its
title row and its blocks. Start from a fresh disposable vault with at least
three synthetic projects, some tasks due on different days, and a few accepted
blocks.

- [ ] The strip shows **Mon** to **Sun** for the week of the day Day is
      showing. Each cell has the short weekday, the day number, a thin
      committed-time bar and "N tasks due" when any are due.
- [ ] Today carries the word **Today** under its date; the day Day is showing
      has the selection fill. When they are the same day both cues show; when
      they differ neither cue appears on the other cell. Today never relies on
      colour alone.
- [ ] `←` / `→` load the previous or next day at once (no `Enter` needed) and
      the strip follows; `⌥←` / `⌥→` page by a week. Crossing a month or year
      boundary keeps the Day header and the selected cell in step.
- [ ] Clicking a cell opens that date. The strip never takes keyboard focus.
- [ ] The totals read in hours ("5 h committed · 2.5 h flexible · 7
      unscheduled") and a cell's tooltip uses hours too ("4 h committed").
      The totals' committed hours equal the sum of that week's committed
      blocks.
- [ ] In a narrow window the strip never scrolls sideways: the totals drop
      under the cells, then the "N due" lines go, then the totals go, and the
      seven cells stay visible.
- [ ] A day with no blocks shows an empty bar and opens with no blocks;
      opening it never materialises a neighbouring date's template.
- [ ] The strip is read-only: dragging does nothing. Blocks move only in Day
      or by flexible re-flow.
- [ ] Opening the strip or changing days does not enable **Undo** and does not
      clear a persisted **Redo** side.

## 2. Past dates, future materialisation, and rollover

Start with today's template present and at least one task that the planner
proposes for a Deep block.

### 2.1 Past dates cannot be planned or edited

- [ ] Select a past weekday that has **no** blocks and press `Enter`. The Day
      view opens on that date, shows no timeline blocks, and creates no
      template. Reopening the date still shows none. (Automated:
      `past_dates_do_not_materialise_a_template_or_change_week_totals`.)
- [ ] On that past date, press `a`, `Enter`, `n`, `u`, `t`, `c`, `d`, and the held keys after pressing `h` to focus the lane: `s`, `f`, `x`. Each mutating key is refused with the notice
      **past dates are read-only; nothing was changed**. The task list, blocks,
      and **Undo** state do not change. (Automated:
      `past_dates_refuse_every_mutating_key_without_writing`.)
- [ ] Open a past date that already has stored blocks. The blocks are visible
      and selectable, but every mutating key above is still refused with the
      same notice and writes nothing; navigation and the held panel still open.
- [ ] Opening a past date does not change the week strip's totals (committed
      minutes, flexible minutes, block count). (Automated:
      `past_dates_do_not_materialise_a_template_or_change_week_totals`.)
- [ ] A refusal on a past date leaves **Redo** exactly as it was; it does not
      add a journal entry or clear the redo side.

### 2.2 Future dates materialise once and accept normally

- [ ] Select a future weekday with no blocks and press `Enter`. Its four
      template blocks appear (weekday template) and the Day view selects the
      first block. Opening the same date again does not duplicate them.
- [ ] Repeat for a future weekend: the empty weekend template materialises no
      blocks, and reopening creates none.
- [ ] Accept a block or the whole plan on a future date. The tasks take that
      date's block and planned order, the proposal empties, and **Undo** is
      enabled with the normal accept label.
- [ ] Opening and accepting on a future date never changes today's blocks,
      today's proposal, the WIP meter, or the held lane.
- [ ] Future materialisation does not create an undo entry, evict journal
      history, or clear a persisted redo side. (Automated:
      `opening_another_date_materialises_only_that_date_and_keeps_today`.)
- [ ] After opening a future date, `⌘1`/`Esc` returns to the list, and `⌘2`
      opens today again rather than the pinned future date.

### 2.3 Rollover interaction

- [ ] From **Focus** or **Day** with only yesterday's blocks present, cross
      local midnight. Today's four weekday template blocks exist even though
      the Day screen was not open; Focus shows a current/next block, and the
      week strip and sidebar counts include today. (Automated:
      `a_midnight_wake_materialises_today_from_calendar_and_focus`.)
- [ ] Accept a task into tomorrow's block. Cross local midnight naturally (or
      use the fixed-clock automated fixture and mark the manual item blocked).
      When tomorrow becomes today, the task stays planned in that block; the
      rollover does not unplan a plan made for the arriving date.
      (Automated: `rollover_keeps_a_plan_made_for_tomorrow_until_its_date_arrives`.)
- [ ] Plan a task into today, then cross midnight. It is unplanned and
      reproposed for the new day, and the new day's template materialises once.
      The rollover writes no journal entry. (Automated:
      `rollover_clears_another_days_plan_and_reproposes_the_task`.)
- [ ] After either rollover, undo/redo still act on user commands and never
      restore the rollover's unplanning or the auto-created template blocks.
- [ ] Open a future date, accept its plan, then return to today and confirm
      held expiry still swept only today's items; the future plan is untouched.

## 3. Focus

Use at least two projects with tasks and sections, plus a third project with
enough names to fill the capped picker (more than about eight active projects).

### 3.1 Isolation and content

- [ ] Select a project in the sidebar, then `⌘4`. Focus opens on that project,
      names it in the header, and shows its WIP meter.
- [ ] Every task under **Next priorities** belongs to that project. Complete or
      start a task in another project and refresh Focus; no other project's task
      appears in the priorities or section groups.
      (Automated: `focus_isolates_the_selected_project_and_never_lists_other_work`.)
- [ ] The screen lists at most three next priorities, in day order (planned
      blocks first, then the unplanned ranking), each with the planner's
      explanation. (Automated:
      `focus_takes_the_top_three_proposal_items_with_their_reasons`.)
- [ ] Already-planned work is grouped by section position order, with **No
      section** last. A section with no planned task is omitted.
      (Automated: `focus_groups_planned_work_by_section_position`.)
- [ ] The **Now / next** card shows the block containing the current local
      minute, or the next block today; after the last block it reads
      **No block left today**.
- [ ] Leave Focus open across a block start or end (for example 09:00, 11:00,
      12:00). The card moves to the new block without reopening the screen.
      (Automated: `focus_refreshes_when_the_clock_crosses_a_block_boundary`.)
- [ ] `Enter` opens today's Day view and leaves the list's project filter
      unchanged when you return to the list.

### 3.2 No project, retention, and archived clearing

- [ ] With no project selected in the list and a brand-new Focus view, the
      screen shows **Choose a project to focus on** and points at `p`; it does
      not guess a project. (Automated:
      `focus_without_a_project_prompts_and_clears_project_data`.)
- [ ] Choose a project with `p`, press `Esc`, then `⌘4` again. Focus keeps the
      chosen project rather than returning to the prompt.
- [ ] Select a different project in the sidebar and press `⌘4`. The sidebar
      choice replaces the retained Focus choice.
- [ ] With that Focus choice retained, archive the project from the list. Reopen
      Focus. The stale project is cleared and the choose-a-project prompt is
      shown; no tasks from the archived project are listed.
      (Automated: `focus_clears_a_retained_project_when_it_is_archived_or_missing`.)

### 3.3 Picker filter, keyboard, and scrolling

- [ ] `p` opens the picker. It lists only non-archived projects, sorted by
      name, and archived projects never appear.
- [ ] Typing filters case-insensitively and resets the highlight to the first
      match. `Backspace` shortens the filter by one grapheme and also resets the
      highlight. A query with no match shows **No active project matches.**
- [ ] `↑` / `↓` move the highlight and clamp at the first and last row;
      repeated presses do not run past the ends. `j` and `k` are ordinary filter
      text: pressing either adds it to the query, filters the rows, and resets
      the highlight instead of moving it.
- [ ] The filter box is a fixed header and does not scroll. Only the rows scroll
      inside the capped 240 px panel. With more projects than fit, moving down
      past the visible rows scrolls the highlighted row into view; moving back
      up scrolls it back.
- [ ] Changing the query or pressing `Backspace` resets the row scroll to the
      top, so the first match is visible again.
- [ ] `Enter` confirms the highlighted project and closes the picker. `Esc`
      closes it without changing the focused project.
- [ ] Control/Alt chords do not open the picker or move its highlight; plain
      `j`/`k` outside the picker do nothing on the Focus screen.

## 4. Sidebar project health (replaces the Overview screen)

The Overview screen is gone: project trouble now shows where you navigate.
Start with three active projects (one with no tasks), one archived project with
tasks, and accepted blocks across the week.

- [ ] The sidebar lists every **non-archived** project and never lists the
      archived one, even though its tasks still exist under **All**.
- [ ] Each project row shows its open count, and an overdue count in the
      danger colour only when it is above 0. The waiting count is in the row's
      tooltip and VoiceOver label, not a third number.
- [ ] The sidebar's header toggle switches between manual order and **Needs
      attention** (overdue descending, then waiting, then name). The choice
      lasts for the session and starts on manual.
- [ ] Archiving a project removes its row; `⌘Z` brings it back, and a list
      filtered on it returns to **All** when the archive is redone.
- [ ] Counts match the rows each project shows in the list.

## 5. Key scoping, undo, and text fields

- [ ] `⌘1` list, `⌘2` day, `⌘3` focus, `⌘4` waiting, and `Tab` triage route to
      the right screen from each other screen. `Esc` leaves focus and waiting
      for the list; Day and triage keep their existing Escape order.
- [ ] `⌘Z` and `⇧⌘Z` work from every v2c screen, show a neutral
      `Undid: …` / `Redid: …` notice over the content on that screen, and
      refresh the week strip, Focus rows, and sidebar counts. (Automated:
      `undo_shortcut_restores_rows_and_triage_and_names_the_entry`,
      `redo_shortcut_reapplies_the_entry_and_refreshes_the_models`,
      `named_screens_receive_the_app_undo_notice`.)
- [ ] While the list search field is focused, the management name field is
      open, a triage picker is filtering, or the Focus project picker is open,
      `⌘Z`/`⇧⌘Z` do nothing and the menu items are greyed. Moving to a v2c
      screen clears stale search focus so Undo becomes available again.
      (Automated:
      `undo_is_ignored_while_search_management_or_a_triage_picker_has_text_focus`,
      `undo_is_ignored_while_the_focus_picker_filters`,
      `opening_day_from_search_focus_leaves_undo_available`.)
- [ ] While the Focus picker is open, printable characters — including `j` and
      `k` — edit its filter instead of triggering screen shortcuts; `Enter`,
      `Esc`, `Backspace`, and the up/down arrows remain picker controls.
      Control/Alt chords are left to the system. (Automated:
      `focus_key_mapping_ignores_control_and_alt_chords`.)
- [ ] Holding `↑`/`↓` repeats picker movement; holding `Enter` or
      another action key issues one command, not a stream.
- [ ] A successful undo/redo notice is replaced by the next mutation or notice;
      a newer inline refusal is not masked by the older success message.
- [ ] Selecting a sidebar row or a week-strip day clears any stale undo/redo
      notice without changing the journal.
- [ ] Undo after archiving a project restores the project (the archive is a
      journal entry); Focus and the sidebar stay consistent with the resulting
      state, and a Focus or list filter on a project that is archived again by
      redo falls back to **All**.

## 6. Performance sanity

This is a sanity pass, not the external launch gate. Run the release binary
against the disposable vault and watch for stalls; use the automated checks for
the cache-first structure.

- [ ] Record the external warm launch-to-interactive measurement with the
      [v0 procedure](v0-checklist.md#1-launch-to-interactive-release-acceptance);
      the target remains **<200 ms**.
- [ ] Switching `⌘3`, `⌘4`, `⌘2`, and `⌘1` twenty times each feels
      immediate; there is no visible scan, spinner, or multi-frame pause, and
      each screen shows the current counts after entry.
- [ ] Holding `←`/`→` through many days, `j`/`k` through many list rows,
      and `↑`/`↓` through many picker matches stays smooth; the capped lists
      scroll without jumping to the top or dropping the highlight.
- [ ] Typing a long filter in the Focus picker repaints the matches each
      keystroke without lag, and clearing it returns the full list.
- [ ] Resize the window while each screen is open. Rows reflow or scroll and
      the footer keys remain visible; no panic, blank frame, or runaway scroll
      position.
- [ ] Leave Focus open for several minutes across a block boundary. The
      one-second wake does not cause visible background work; the card updates
      at the boundary only.
- [ ] With `TALLY_TRACE=1`, the startup line still prints the normal phases; the
      v2c screens add no startup work beyond the existing view-model setup.
- [ ] Rendering reads the caches only: `DayViewModel` (with its week strip),
      `FocusViewModel`, and `WaitingViewModel` rebuild rows on refresh, and the
      screen functions take `&` models rather than querying the controller per
      frame. Confirm by inspection during this pass.

## 7. v2b checks that still apply

Run the full [v2b checklist](v2b-checklist.md). The items below are the ones
v2c is most likely to disturb; repeat them even if the rest of the v2b pass is
carried forward from the previous release.

- [ ] Undo/redo for plan accept, block accept/create/delete/kind/flexibility,
      per-task unplan, held swap/defer, and WIP cap, including the menu items'
      enabled state. (v2b section 1.)
- [ ] Automatic template materialisation at startup, on Day open, and after a
      midnight rollover writes no journal entry and leaves redo intact. (v2b
      section 1.3.)
- [ ] The rollover keeps a plan made for tomorrow and clears a plan left in a
      past date, and undo after rollover does not restore a task into a past
      block. (v2b sections 1.3 and 3.)
- [ ] Held expiry remains automatic and unjournaled; defer to tomorrow repairs
      only missing template intervals. (v2b section 3.)
- [ ] The schema stays at version 4: launch a v2b (v4) vault with this build and
      confirm no migration, no duplicate templates, and no lost task, block,
      held row, project, section, person, or setting. (v2b section 4.)
- [ ] The v2a day keys are unchanged: `a` accept all, `Enter` accept block,
      `[`/`]` block selection, `j`/`k` task cursor, `u` unplan, `t` kind,
      `c` flexibility, `n` new block, `d` delete, `h` held lane.

## 8. Automated evidence

Run `./scripts/check.sh` for the full gate, or `cargo nextest run --workspace`
for the tests alone. The v2c evidence includes:

Civil dates and weeks (`tally-core`):

- `week_start_is_monday_for_a_mid_week_date`
- `week_start_keeps_monday_itself`
- `week_start_goes_back_six_days_for_sunday`
- `week_start_crosses_a_month_and_a_year_boundary`
- `week_days_span_dst_days_as_plain_civil_dates`

Calendar and date-parametric Day (`tally-app`; historical names, the Calendar
and Overview screens have since been replaced by the Day week strip and the
sidebar health counts):

- `opening_another_date_materialises_only_that_date_and_keeps_today`
- `calendar_counts_match_the_blocks_and_open_tasks_due_that_day`
- `calendar_caches_block_bars_for_rendering`
- `calendar_keys_move_weeks_and_days_open_and_return_to_today`
- `calendar_follows_today_across_a_monday_boundary`
- `calendar_wake_refreshes_stale_counts`
- `past_dates_do_not_materialise_a_template_or_change_week_totals`
- `past_dates_refuse_every_mutating_key_without_writing`
- `a_midnight_wake_materialises_the_new_day_once`
- `a_midnight_wake_materialises_today_from_calendar_and_focus`
- `a_following_day_view_advances_across_two_midnights`
- `a_pinned_day_view_survives_two_midnights`
- `a_midnight_wake_refreshes_day_after_an_expired_item_defers`

Focus:

- `focus_isolates_the_selected_project_and_never_lists_other_work`
- `focus_takes_the_top_three_proposal_items_with_their_reasons`
- `focus_groups_planned_work_by_section_position`
- `focus_without_a_project_prompts_and_clears_project_data`
- `focus_clears_a_retained_project_when_it_is_archived_or_missing`
- `focus_picker_filters_moves_and_confirms_a_project`
- `focus_key_mapping_ignores_control_and_alt_chords`
- `focus_current_block_is_the_one_containing_now_or_the_next_today`
- `focus_refreshes_when_the_clock_crosses_a_block_boundary`
- `a_focus_wake_refreshes_at_the_next_block_boundary`

Overview and navigation:

- `overview_counts_match_controller_data_and_hide_archived_projects`
- `overview_week_totals_equal_the_block_sums`
- `overview_selection_clamps_and_an_empty_table_selects_nothing`
- `overview_selection_is_by_project_id_and_survives_refresh`
- `overview_enter_opens_focus_for_the_selected_project`
- `calendar_enter_opens_the_selected_date_and_t_returns_to_today`
- `cmd_3_cmd_4_and_cmd_5_route_to_calendar_focus_and_overview`
- `named_screens_receive_the_app_undo_notice`
- `undo_is_ignored_while_the_focus_picker_filters`

These names are the current evidence; if a test is renamed, update this list and
the item that cites it rather than dropping the check.

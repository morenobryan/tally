# Tally v3 — manual QA checklist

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

This is the acceptance pass for **v3 delegation and chase**: delegating a task to
a person from triage and capture, the Waiting screen and its chase actions, the
derived chase lane, the row metadata and sidebar badge, schema v5, and the WIP
interaction. It is a document, not a test suite: every item is done once, by a
person, on a real Mac, against a release build. In-process tests cover the view
models, the controller commands, the chase arithmetic, and migration; this pass
is about the seams a test cannot reach — the window server, keyboard routing, the
wall clock, and what the cached screens actually paint.

The [v2c checklist](v2c-checklist.md) remains the record for Focus and the
keyboard paths around it. (Its Calendar and Overview walkthroughs describe screens
that no longer exist: the week strip now lives in Day and the health counts in the
sidebar.) The v2b, v2a, v1, and v0
checklists remain the record for undo/redo, the day plan, triage, management, and
launch acceptance. This pass only repeats the earlier checks that v3 can disturb.

Record the machine and build first:

- macOS version and model:
- Display / refresh rate:
- Date, time zone, and whether DST is in effect:
- v2c commit / build used for the schema-v4 starting vault (`git rev-parse HEAD`):
- v3 commit / build (`git rev-parse HEAD`, `cargo build --locked --release -p tally-app`):
- Input sources enabled:

## Safety and setup

- [ ] Use a **disposable macOS account or VM**, synthetic data only, with a
      separate login Keychain containing no real entries. This is mandatory for
      migration, date arithmetic, chase ordering, and the weekend default. Never
      point this pass at a real vault or Keychain.
- [ ] Never change the host clock or host system settings. Use `TZ` per process,
      a naturally occurring date/time, or the fixed-clock automated tests. If
      the required date or weekday is unavailable, mark the item **blocked**
      instead of bending the host.
- [ ] Build the release binary and run it from Terminal so stderr is visible:
      `cargo build --locked --release -p tally-app`.
- [ ] Confirm the list contains only throwaway tasks and that the `dev.tally` /
      `db-key` item belongs to the disposable account/VM.
- [ ] **Reset between numbered items.** Each numbered item starts from a fresh
      disposable vault unless it says otherwise. To reset, quit Tally, move the
      whole `~/Library/Application Support/Tally` directory aside, delete the
      disposable `dev.tally` / `db-key` item, then relaunch to create a new
      vault. Never do this outside the disposable account.
- [ ] Create three people (one name with an internal space, for example
      **Priya Sharma**; one single-token name, for example **Sam**; and one more)
      before the delegation items.

## 1. Delegate from triage and from capture

Start with at least three inbox tasks and the three people above.

### 1.1 Triage picker

- [ ] `Tab` opens triage. The footer shows `d delegate`.
- [ ] Press `d`. A person picker opens, listing every person sorted by name; the
      title reads `Person: <query> · chase <date>`, showing the typed filter
      (empty at first) and the default chase date.
- [ ] Typing filters case-insensitively; `Backspace` shortens by one grapheme;
      a no-match query shows an empty result. `↑`/`↓` move and clamp; `Enter`
      confirms; `Esc` closes without delegating.
- [ ] While the picker is open, printable keys — including `d`, `p`, `s`, `n`,
      `t`, `x`, and `1`–`4` — edit the filter instead of running triage
      shortcuts. Control/Alt chords do nothing.
- [ ] `Enter` on a person delegates the current task: it leaves the triage
      queue, the next inbox task appears, and the Waiting row's total count
      rises by one. The task was Inbox/Active, never waiting already.
- [ ] Delegate the person with a space in their name from triage. It succeeds;
      this is the path `/to:` cannot take.
- [ ] With **no people**, `d` does not open an empty picker; the notice says to
      add someone in People.
- [ ] Delegating does not start the task, does not raise the WIP count, and does
      not send anything to the person; confirm no network activity and no mail
      or notification opens.
- [ ] In the list, select a started **Active** task and press `d`. The person
      picker opens with a title like `Person: · chase <date>`; typing filters,
      arrows move, `Enter` delegates with the default chase, and the WIP meter
      drops by one immediately.
- [ ] `d` on a **waiting** task is refused with a notice and does not open the
      picker. A finished task cannot be delegated either.

### 1.2 Capture `/to:`

- [ ] Capture `Reply to Sam /to:Sam`. The task is filed as waiting, attributed to
      Sam, with a chase two working days out.
- [ ] Capture `Reply to sam /to:SAM`. The same person is matched
      case-insensitively; no duplicate person is created.
- [ ] Capture `Reply to Nobody /to:Nobody`. The task is still filed, unassigned,
      and the exact text (including `/to:Nobody`) stays in the title. Nothing is
      invented or dropped.
- [ ] Capture `Reply to Priya Sharma /to:Priya Sharma`. Because `/to:` is a
      single token followed by a plain word, the token is rejected: the exact
      line stays in the title and the task is filed unassigned. Delegate that
      person from triage instead.
- [ ] A capture that fails to save leaves the whole draft in the overlay,
      including the `/to:` token, and writes nothing.

## 2. The Waiting screen and chase actions

Start with waiting tasks across at least two people, with a mix of due and
future chases.

### 2.1 Grouping and ordering

- [ ] `⌘4` opens **Waiting**. The header reads `N delegated · M to chase` (and
      shows no counts when nothing is delegated).
- [ ] Every row appears under its person's header, and no waiting task appears
      under the wrong person.
- [ ] Person groups are ordered by each group's **earliest** chase, regardless
      of which task was delegated first. Within a group, rows follow chase date,
      then title.
- [ ] Rows show the title, whole days waiting, and the chase date. A chase before
      today is highlighted as overdue; a chase due today is marked separately.
- [ ] `N` equals the total number of waiting tasks and the sidebar **Waiting**
      count. `M` equals the number of chases due today or earlier.
- [ ] The sidebar **Waiting** row shows the total and a second `due` badge only
      when at least one chase is due; it disappears at zero.
- [ ] Defensive-only, not reachable from a normal vault: a crafted legacy
      waiting row with no chase date stays listed with **no chase date**, is not
      counted as due, and is not silently dropped. The v5 migration and store
      invariant prevent this shape from a real database.

### 2.2 Keys, resume, and push

- [ ] `j`/`↓` and `k`/`↑` move the selection and clamp at the first and last row;
      held keys repeat movement. The selected row scrolls into view.
- [ ] `r` resumes the selected task: it disappears from Waiting, returns to the
      list as active, and its assignee, delegated instant, and chase are cleared.
      The person remains only in the audit event. The selection clamps to the
      row that moved into its place, and the sidebar total and due badge drop
      immediately.
- [ ] `p` pushes the selected task's chase to **+2 working days** from today. The
      row stays selected, its chase date updates, and its group may move.
- [ ] `p` on a **Friday** moves the chase to **Tuesday**, not Sunday.
- [ ] `Esc` returns to the list. A resumed task no longer appears under the
      **Waiting** list filter, and the sidebar count drops.
- [ ] The list filter shows waiting tasks ordered chase-due first, then the
      oldest chase, then title. A waiting row's metadata ends with `→ Name`, and
      a due chase adds `chase today` or `chase overdue`.
- [ ] `s` on a waiting task is refused with **waiting tasks keep their chase
      date**; the task stays in the chase lane and its chase does not change.
- [ ] `Space` on a waiting task in the list is refused with a notice and keeps
      its delegation; resume is the only way back to active work.

### 2.3 WIP interaction

- [ ] Start a task, delegate it from triage, and confirm the WIP meter drops by
      one. The task keeps its start instant on resume.
- [ ] With the WIP cap reached by another started task, press `r` on that
      previously started waiting task. Resume is refused with the WIP notice and
      the task stays waiting with its delegation intact.
- [ ] Complete or drop the blocking task, then `r` again: resume succeeds and
      the task counts against WIP with its original start instant.
- [ ] An unstarted waiting task resumes without a WIP check.
- [ ] Completing or dropping a waiting task (from the list) clears its assignee,
      delegation instant, and chase in the same transition.

## 3. Undo, redo, and refresh

- [ ] `⌘Z` after a delegate restores the task to its previous state and the
      Waiting counts return; `⇧⌘Z` delegates it again.
- [ ] `⌘Z` after a resume restores the waiting row, its person, and chase; the
      cursor stays on a visible row. `⇧⌘Z` resumes it again.
- [ ] `⌘Z` after `p` restores the old chase date and row order; redo reapplies
      the push.
- [ ] Undo/redo work from the Waiting screen and show `undid: …` / `redid: …`
      above the content. The Waiting rows update immediately.
- [ ] Leaving Waiting and reopening rebuilds the rows; no stale chase or person
      is shown after an undo made elsewhere.
- [ ] Capturing while Waiting is open adds any delegated task to the screen, and
      a delegated task from triage appears when Waiting is next opened.
- [ ] Capture an urgent P1 while the held lane is visible, then delegate it from
      the list or triage. The held row disappears in the same action and the
      slot is free; no swap or defer remains for delegated work.
- [ ] A v4 journal entry containing a legacy waiting `RestoreTask` (no assignee,
      delegation instant, or chase) undoes and redoes without a corrupt-row
      error; the restored task is active with delegation fields clear.
- [ ] Crossing local midnight while Waiting is open refreshes the day counts, the
      `due` badges, and the days-waiting numbers without reopening the screen.
- [ ] While the list search, a management name field, or a triage picker owns the
      text focus, `⌘Z`/`⇧⌘Z` do nothing and the menu items are greyed.

## 4. Schema v5 and migration

- [ ] Launch a copy of a **v2c (v4)** vault with this build. It upgrades to v5 in
      one transaction; every task, event, project, section, person, setting,
      block, template, and held row is preserved.
- [ ] Existing tasks start with no assignee, no delegation instant, and no
      chase. A legacy `waiting` row that had no assignee is normalized to
      `active` and keeps its start instant; no event is written by the
      migration.
- [ ] Reopening the same vault does nothing: no second migration, no duplicate
      templates, no lost data, and the schema stays at 5.
- [ ] A v3 (schema 5) vault backed up before this pass cannot be opened by an
      older v2c binary; that binary refuses rather than damaging it.
- [ ] The migration writes no chase badge: the Waiting count starts at zero until
      something is delegated.

## 5. Key scoping and navigation

- [ ] `⌘1` list, `⌘2` day, `⌘3` focus, `⌘4` Waiting, and `Tab` triage route to the
      right screen from each other screen. `Esc` leaves Waiting and focus for the
      list; Day and triage keep their existing Escape order.
- [ ] The menu's **Show Waiting** item opens the same screen as `⌘4`.
- [ ] In Waiting, `j`, `k`, `r`, `p`, and `Esc` act only on Waiting; Control/Alt
      chords do nothing. `r`/`p` do not repeat on a held key.
- [ ] Selecting the sidebar **Waiting** row filters the list; it does not open
      the ⌘4 screen, and the two counts still agree.
- [ ] Selecting another sidebar row leaves Waiting for the list with that filter.

## 6. v2c checks that still apply

Run the full [v2c checklist](v2c-checklist.md). The items below are the ones v3
is most likely to disturb; repeat them even if the rest of the v2c pass is
carried forward from the previous release.

- [ ] `⌘1`–`⌘4` routing, `Esc` on focus, and `⌘Z`/`⇧⌘Z` from every screen still
      behave as documented. (v2c section 5, minus its retired `⌘5`/`⌘6` rows.)
- [ ] Day's week strip stays read-only for past days and the week boundaries are
      unchanged. (v2c sections 1.1 and 1.2, now in Day.)
- [ ] Past dates still refuse every mutating key, and future dates materialise
      once. (v2c section 2.)
- [ ] Focus isolation, the picker filter, and retention/archived clearing are
      unchanged. (v2c section 3.)
- [ ] The sidebar's overdue and waiting counts, the WIP meter, and Day's week
      totals still match the controller; the waiting count now includes delegated
      work. (v2c section 4's counts, now in the sidebar and Day.)
- [ ] The v2b undo/redo, held-lane, rollover, and block-editing checks still
      pass. (v2b checklist.)
- [ ] The v2a/v1 triage keys other than `d` are unchanged, and the capture token
      grammar still keeps unknown tokens in the title.

## 7. Automated evidence

Run `./scripts/check.sh` for the full gate, or
`cargo nextest run --workspace` for the tests alone. The v3 evidence includes:

Core delegation and chase (`tally-core`):

- `delegate_moves_inbox_to_waiting_and_sets_the_fields`
- `delegate_from_active_keeps_started_and_activated_instants`
- `default_chase_date_skips_the_weekend`
- `default_chase_date_from_a_weekend_is_tuesday`
- `resume_returns_to_active_and_clears_delegation`
- `push_chase_updates_a_waiting_task`
- `push_chase_rejects_a_date_before_today`
- `completing_a_waiting_task_clears_delegation`
- `dropping_a_waiting_task_clears_delegation`
- `a_waiting_task_cannot_be_snoozed_and_keeps_its_chase`
- `delegate_defaults_the_chase_and_writes_one_event`
- `delegating_a_held_task_removes_the_held_row`
- `a_person_token_followed_by_a_plain_word_is_rejected`
- `a_person_token_before_another_token_still_resolves`
- `starting_a_waiting_task_is_refused_and_keeps_its_delegation`
- `resuming_started_work_at_the_wip_cap_is_refused_until_a_slot_frees`
- `undoing_a_delegation_restores_the_inbox_row_and_redo_reapplies_it`
- `undoing_a_resume_restores_the_waiting_row_and_redo_reapplies_it`
- `undoing_a_push_chase_restores_the_previous_date_and_redo_reapplies_it`

Storage and migration (`tally-store`):

- `v4_fixture_migrates_to_v5_without_losing_rows`
- `v4_legacy_waiting_restore_task_normalizes_on_undo_and_redo`
- `round_trips_a_delegated_task_exactly`
- `malformed_delegation_columns_are_corrupt`
- `waiting_without_an_assignee_is_corrupt`
- `waiting_without_delegation_fields_is_corrupt`
- `every_event_kind_round_trips_through_storage`

View models and app (`tally-app`):

- `waiting_rows_group_by_person_and_order_groups_by_earliest_chase`
- `waiting_filter_orders_by_chase_and_appends_person_and_chase_metadata`
- `waiting_sidebar_counts_every_row_and_the_due_badge`
- `resume_removes_the_row_and_clamps_the_selection`
- `push_chase_updates_the_row_moves_the_group_and_keeps_the_selection`
- `resume_of_the_last_waiting_task_clears_the_selection`
- `waiting_keys_map_and_ignore_chords`
- `list_delegation_moves_started_active_work_to_waiting_and_frees_wip`
- `waiting_keeps_a_chase_less_row_and_counts_it`
- `cmd_6_opens_waiting_and_escape_returns_to_the_list`
- `clicking_the_active_waiting_sidebar_row_leaves_waiting_mode`
- `undo_of_a_resume_restores_the_waiting_row_and_selection`
- `resume_at_the_wip_cap_shows_on_waiting_and_does_not_leak_to_the_list`
- `triage_delegation_then_waiting_shows_the_new_count`
- `a_waiting_wake_rebuilds_the_chase_and_days_waiting`
- `capture_refreshes_the_waiting_cache_for_a_delegated_task`
- `delegate_key_opens_a_person_picker_and_delegates_with_the_default_chase`
- `space_refuses_to_start_waiting_work_and_keeps_its_delegation`

These names are the current evidence; if a test is renamed, update this list and
the item that cites it rather than dropping the check.

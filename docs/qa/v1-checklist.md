# Tally v1 — manual QA checklist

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

This is the acceptance pass for **v1 triage**: projects, sections, people
records, the keyboard triage screen, the WIP cap, and schema v2 on top of the v0
fast list. It is a document, not a test suite: every item is done once, by a
person, on a real Mac, against a release build. Unit, property, and integration
tests already cover the domain and the migration fixture; this pass is about the
seams a test cannot reach — Keychain, IME, the window server, focus, and
wall-clock time.

The [v0 checklist](v0-checklist.md) is kept as the historical v0 record. Its
detailed procedures still apply wherever they are referenced below.

Record the machine and the build first:

- macOS version and model:
- Display / refresh rate:
- Date, time zone, and whether DST is in effect:
- v0 build used to make the migration fixture:
- v1 commit / build (`git rev-parse HEAD`, `cargo build --locked --release -p tally-app`):
- Input sources enabled:

## Safety and setup

- [ ] Use a **disposable macOS account or VM**, synthetic data only, with a
      separate login Keychain containing no real entries. This is mandatory
      for migration, destructive, recovery, and clock-dependent checks. A
      scratch `HOME` does not isolate the Keychain. Never point this pass at a
      real vault or Keychain, and never change the host clock or host system
      settings. Use `TZ` per process, natural elapsed time, or a fixed-clock
      test for time cases. If isolation is unavailable, mark the check
      **blocked**.
- [ ] Build the release binary and run it from Terminal so stderr is visible:
      `cargo build --locked --release -p tally-app`.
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

## 1. Migrate a copy of a v0 vault

Start in a fresh disposable account with the v0 binary and no prior Tally
vault. A v0 vault is schema version 1; v1 must reach version 2 without losing a
row or an event.

### Build the v0 fixture

- [ ] Check out or build the v0 release binary from the v0 commit/tag. Run it
      once so it creates the vault and its `dev.tally` / `db-key` item.
- [ ] Capture at least three synthetic tasks that v0 can actually create: one
      unsnoozed inbox task with a Unicode title, one task snoozed into the
      future, and one completed task. Use capture tokens for due and deadline
      dates, priorities, and kinds. Leave the unsnoozed inbox task visible for
      the triage assignment below. Record the exact titles, dates, and states.
- [ ] v0 has no way to set notes, an estimate, a waiting state, or a dropped
      state. Those values are covered by the automated migration fixture below,
      not by this manual capture. Do not try to invent them in the v0 UI.
- [ ] Quit v0 with `⌘Q` and wait for all processes to exit. Confirm the store
      directory and any `-wal`/`-shm` files are closed and quiet.
- [ ] Copy the entire `~/Library/Application Support/Tally` directory aside as
      a backup. Keep the original fixture stored separately, then put an
      identical copy of the closed fixture at the live path for the upgrade.
      The acceptance run migrates that **copy**, not the only fixture.

### Migrate and verify

- [ ] Launch the v1 release binary against the copied vault. There is no
      migration prompt; the list opens normally. No startup error, no empty
      list, and no new database.
- [ ] Verify every recorded task is still present with its exact title,
      priority, due date, and deadline. The unsnoozed inbox task is visible and
      does not count as started (WIP stays 0). The completed task remains
      absent from the open list.
- [ ] The future snooze stays hidden before its wake time. If the fixture's
      wake is near, verify it reappears unchanged; otherwise confirm it is
      still hidden after relaunch and rely on the automated test for the
      stored instant.
- [ ] Notes, kind, estimate, exact state, and the event log are not displayed
      in the v1 UI. The automated migration test below asserts complete
      `Task` equality for every field (including waiting and dropped fixtures),
      the four v0 event kinds (`captured`, `completed`, `dropped`, `snoozed`),
      and the event JSON round trip; record it as the field-level evidence for
      those values. A separate v2 round-trip test covers `started`, `triaged`,
      and entity events, which v0 could not write.
- [ ] Open **All** and project views: the migrated tasks have no project or
      section. Nothing was invented or attached during migration.
- [ ] Create a project, a section inside it, a person, and change the WIP cap.
      Assign the visible migrated inbox task to the project and section during
      triage. Quit and relaunch: all four entities, the assignment, and the cap
      persist.
- [ ] Relaunch a second time without changing anything. The list, entity names,
      and counts are identical; migration did not run again, duplicate rows, or
      reset the cap.
- [ ] The automated migration test
      (`cargo test -p tally-store v0_fixture`) covers row-by-row task equality,
      the four v0 event kinds, `schema_version == 2`, the new tables, and
      idempotent reopen. Run it as supporting evidence, not as a substitute for
      the manual migration above.

## 2. v0 startup and latency gates

Start from a fresh disposable vault, unless a v0 procedure names its own
fixture (the 50k check does). These gates still apply to the v1 build. Run the
detailed procedures in the linked v0 checklist sections, on the same release
machine, with the same rules about predeclaring samples and keeping blocked
results blocked.

- [ ] **Launch-to-interactive < 200 ms**: v0 checklist item 1. The external
      filmed/measured protocol is still required; a warm in-process trace or
      `render_entry` line cannot pass it.
- [ ] **Overlay opens < 50 ms** for early and warmed opens: v0 checklist item 9.
- [ ] **Visible interaction < 16 ms** for selection, search, completion,
      snooze, start, triage accept, and picker movement: v0 checklist item 15.
- [ ] **Durable capture commit < 10 ms** from keypress to the committed write
      returning, checked on ordinary and 50k fixtures: v0 checklist item 15.
- [ ] **50k encrypted fixture startup < 200 ms** with the production-shaped
      fixture: v0 checklist item 14.
- [ ] **Index-only microbenchmark < 60 ms**: `cargo bench --locked -p tally-core
      index_build`; v0 checklist item 13.
- [ ] The v0 functional items still apply; run them against the v1 build using
      the v0 procedures: capture from three apps (item 2), Japanese IME
      (item 3), 500-grapheme emoji and 501 rejection (item 4), wrong/missing
      key messages and single-owner lock (item 5), DST via `TZ` (item 6),
      completion persistence (item 7), snooze visibility and live wake
      (item 8), focus restore (item 10), capture with the list closed (item
      11), and a taken `⌥Space` (item 12).
- [ ] v1 adds no new startup work that changes these gates: the index load now
      also reads projects, sections, persons, and the WIP setting. Record the
      full `TALLY_TRACE=1` line with the results.

## 3. Capture tokens: resolved, unknown, ambiguous

Start from a fresh disposable vault.

- [ ] Create projects **Work** and **Personal**, and sections **Ops** and
      **Legacy** inside Work. Capture
      `Plan the offsite @work #ops !p2 /deep ~tomorrow`. The title is
      `Plan the offsite`; the task is P2, deep, due tomorrow, in Work / Ops.
      Both tokens are gone from the title.
- [ ] Capture with the names in different case: `Plan @WORK #OPS`. They resolve
      the same way. Names compare with Unicode `to_lowercase` (not full case
      folding): create **Équipe** and confirm `Plan @équipe` resolves.
- [ ] While Ops is still the only section with that name, capture `Plan #ops`
      with no `@project`: it resolves to Work / Ops and supplies Work.
- [ ] Capture `Plan @personal #ops`: Work's section is rejected for Personal,
      the project token still applies, and `#ops` stays in the title.
- [ ] Capture `Mail @ghost about #nope`. Nothing resolves, the task still
      files, and the full text `Mail @ghost about #nope` remains in the title,
      exactly word for word. Tally did not create a project or section.
- [ ] Now create a second project **Beta** with its own section **Ops**.
      Capture `Plan #ops` with no `@project`: the name is ambiguous across
      projects, so it stays in the title and the task has no project. Repeat as
      `Plan @beta #ops`: it resolves to Beta / Ops.
- [ ] A title made only of resolved tokens (`@beta #ops`) is refused as an
      empty title; the draft stays in the field.
- [ ] Finally archive Work here (the confirmation flow itself is checked in
      item 6). Capture `Plan @work #legacy`: both tokens stay in the title,
      because capture never files into an archived project or its section.
      **Legacy** is unique to Work, so the result does not depend on Beta.

## 4. Triage full pass

Start from a fresh disposable vault. Create project **Personal** with section
**Errands**, then capture five inbox tasks. Note their creation order.

- [ ] Press `Tab` from the list. Triage opens on the **oldest** task; the header
      shows `5 remaining`. Pressing `Tab` again returns to the list without
      changing anything.
- [ ] On task 1, press `2`. The card shows P2, the task stays current, and the
      remaining count is unchanged.
- [ ] Press `t`. The due date becomes today. If the task has an earlier
      deadline, the due date is cleared instead of contradicting it.
- [ ] Press `p`, type `personal` (it contains the `p`, `s`, and `n` shortcut
      letters, which must be filter text while the picker is open), use
      `↑`/`↓` to highlight the match, and press `Enter`. The project line
      updates. Press `s`; the section picker lists only that project's
      sections. Choose Errands and confirm.
- [ ] Press `Enter` to accept task 1. It leaves the inbox for **All**, the
      remaining count drops to 4, and task 2 becomes current.
- [ ] On task 2 (still unassigned), press `s`: the notice reads
      `pick a project first` and no picker opens.
- [ ] Press `n`. The task disappears, the next task becomes current, and the
      count drops. The snoozed task is hidden from Inbox and All for about
      tomorrow 09:00 local.
- [ ] Press `x` on another task. It disappears and the count drops. It does not
      appear in **All**.
- [ ] Press `Enter` on another task. It moves to **All** as active but is not
      started: the WIP meter does not change. Switching to All shows it.
- [ ] Press `p` to open the project picker, then press `Esc`: it closes only
      the picker. Press `Esc` again with no picker open: triage closes and the
      list shows the remaining tasks with no stale selection. Press `Tab` to
      re-enter triage before the next step.
- [ ] While triage is open, capture a new task with `⌥Space`. The queue
      refreshes and the new task is counted without leaving triage.
- [ ] Hold each decision key (`Enter`, `1`–`4`, `t`, `p`, `s`, `n`, `x`) on
      separate fresh inbox tasks, capturing extra tasks as needed. No held key
      should act on more than one task; only navigation repeats.
- [ ] Empty the inbox, capturing extra tasks for the remaining decisions if
      needed. The screen says `Inbox empty`, the remaining count is 0, and
      `Tab` returns to the list.

## 5. WIP refusal at the cap

Start from a fresh disposable vault.

- [ ] Capture three tasks in this order: `accept-me`, `start-me`, and
      `refuse-me`. All are open and in the inbox, and the header shows
      `WIP 0 / 8`.
- [ ] Press `Tab`; `accept-me` is oldest and current. Accept it with `Enter`,
      then press `Tab` to return to the list. It is active but unstarted, and
      WIP stays `0 / 8`.
- [ ] Start `start-me` with `Space`: it becomes active, `started / cap` becomes
      `1 / 8`, and the task is durably changed after relaunch.
- [ ] Click the **-** button until the cap reaches **1**. Clicking **-** again
      does nothing. With `start-me` still started, select `refuse-me` and press
      `Space`: the notice reports that 1 task is already started with a cap of
      1, and `refuse-me`'s state and `started_at` do not change.
- [ ] Select `start-me` in the list and press `Enter` to complete it. The meter
      drops to 0 and `Space` on `refuse-me` now succeeds. Dropping the selected
      task with `x` also lowers the meter.
- [ ] Start another task, then press `s`. The notice says a started task must
      be completed or dropped first; the task's state, rows, and WIP stay
      unchanged. Press `x`: the task is dropped and WIP drops by one.
- [ ] Click the **+** button past 32 and confirm the cap saturates at **32**.
      Quit and relaunch: the chosen cap persists. Click **-** back to 1 and
      relaunch again; it persists at 1.
- [ ] `accept-me` was accepted before any start and never counted, and it still
      does not count now. Waiting and terminal tasks also never count; the
      automated tests cover those states directly.

## 6. Archive behaviour

Start from a fresh disposable vault.

- [ ] Create project **ArchiveMe** and capture `File the report @archiveme`.
      Confirm the project row and count in the sidebar, and confirm the token is
      gone from the title.
- [ ] Select ArchiveMe and choose **Archive** in the header. The confirmation
      explains that tasks stay under All and archiving cannot be undone. Cancel
      once and verify nothing changes, then confirm.
- [ ] The project row disappears from the sidebar. Its task is still visible
      under **All**, with its project assignment intact. The project filter is
      cleared rather than left pointing at a hidden project.
- [ ] Capture `Rename files @ArchiveMe` immediately. The task is created with
      the whole draft as its title, the token no longer resolves, and triage
      shows the task as `No project`.
- [ ] Drop that rejected task in triage with `x` and press `Tab` to return to
      the list, so the inbox is clear for the next capture.
- [ ] Create a new project named `archiveme` (different case). It succeeds and
      appears in the sidebar; the archive requirement is name reuse.
- [ ] Capture `Rename files @ArchiveMe` again. The token now resolves to the
      new project and is removed from the title, which is just
      `Rename files`; triage shows that project on the task.
- [ ] Quit and relaunch. The archived project stays hidden, its old task stays
      under All, and the new project remains.

## 7. Projects, sections, people, duplicates

Start from a fresh disposable vault.

- [ ] From the sidebar **+**, create **Work**. It appears immediately with a
      zero count. Create **Personal**.
- [ ] Attempt to create **work** (deliberate duplicate). The panel stays open,
      keeps the typed text, and shows `a project with that name already
      exists`. Clear the field (or close and reopen the panel), create
      **Équipe**, then attempt **équipe**: the Unicode `to_lowercase`
      duplicate is refused. This compares lowercase forms, not full Unicode
      case folding; a case-folding-only pair is not expected to collide.
- [ ] Attempt to create **Deep Work** and a section named **In Progress**. Both
      are refused because project and section names may not contain internal
      whitespace. A person named **Priya Patel** is allowed.
- [ ] Select Work and choose **Add section**. Create **Now** and **Later**;
      both list under the project. Create **now** again: refused as a duplicate
      section. Create a section named **Now** in Personal: allowed, because
      section names are only unique within a project.
- [ ] Submit a blank name and a name longer than 100 grapheme clusters. Both
      are refused with an inline message, and the panel keeps the input.
- [ ] Open **People**, create **Priya**, then **priya**: the second is refused.
      The person appears in the list.
- [ ] `Esc` closes the panel without creating anything, including when an
      archive confirmation is open (which cancels the archive).
- [ ] Quit and relaunch. Projects, sections, and people are all still listed in
      their expected order.

## 8. Today rollover at midnight

Start from a fresh disposable vault. Do this in the disposable session without
changing the host clock. Either wait for natural local midnight or launch with
a `TZ` whose local midnight falls during the session, e.g.
`TZ=Pacific/Kiritimati ./target/release/tally-app`.

- [ ] Seed exactly three open tasks with distinct titles: **A** due today
      (`~today`), **B** due tomorrow (`~tomorrow`), and **C** due the local
      date two days out, captured with an explicit `~YYYY-MM-DD`. Before
      midnight, **Today** shows only A; B and C are excluded.
- [ ] Leave the list open and idle across local midnight. Do not click, type,
      relaunch, or press a refresh key.
- [ ] Within about a second of the new local date, **Today** includes A and B
      (A is now overdue and B is due today), but not C. The Today badge matches
      the rows. Search text and a still-visible selection are preserved.
- [ ] An undated task never appears in Today.
- [ ] Quit and relaunch after the rollover. The same rows and badge are shown
      without waiting for another boundary.

## 9. Sidebar badge and row agreement

Start from a fresh disposable vault. Create one project **Review** and capture
at least four inbox tasks, so the project and triage checks below have data.

- [ ] Clear search, ensure no task is snoozed into the near future, and compare
      each row's badge with the number of rows its filter renders: Inbox,
      Today, All, and every active project.
- [ ] Future-snooze one task. It leaves the rows **and** decrements every badge
      that counted it: Inbox, All, Today when applicable, and its project. The
      hidden task does not inflate any count.
- [ ] Assign a task to a project during triage. The project badge and All
      update together; the total under All is unchanged by the assignment.
- [ ] Complete one task from the list and drop another from triage. Each leaves
      the rows and decrements the same badges. No badge shows a stale count
      after a restart.
- [ ] Archive Review after at least one open task is assigned to it. Its row
      and badge disappear; its remaining tasks stay under All and the All count
      does not change.

## 10. Final gate

Run after items 1–9. Record every result; do not reset away evidence.

- [ ] `./scripts/check.sh` exits 0.
- [ ] `cargo bench --locked -p tally-core index_build` is under 60 ms.
- [ ] External launch-to-interactive bounds and verified input responses meet
      v0 item 1; diagnostics alone cannot pass this gate.
- [ ] Overlay, visible interaction, durable capture, and 50k startup results
      are recorded separately; blocked or unrun checks are not passes.
- [ ] Every v0 functional item carried forward above is pass, blocked, or
      failed with evidence. A failed, blocked, deferred, or missing check is not
      a pass.

## Summary

| Item | Pass | Evidence / notes |
| --- | --- | --- |
| 1. v0 copy migrates to schema v2 with no loss; reopen is idempotent | | |
| 2. v0 startup, overlay, interaction, capture, 50k, and index gates | | |
| 3. Capture resolves names; unknown/ambiguous/archived stay as text | | |
| 4. Triage full pass, order, keys, pickers, held keys | | |
| 5. WIP cap persists, bounds hold, start refused at cap | | |
| 6. Archive hides project, keeps tasks under All, frees the name | | |
| 7. Projects, sections, people; duplicate and invalid names | | |
| 8. Today rolls over at local midnight without relaunch | | |
| 9. Sidebar badges agree with rendered rows | | |
| 10. Check gate, benches, and carried v0 functional checks | | |

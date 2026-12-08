# Calendar Events on the Day Screen Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Show the user's macOS calendar events, read-only, inside and between the Day screen's block cards, with a Settings window to choose calendars and whether all-day and declined events show.

**Architecture:** Swift reads EventKit and hands Rust a plain list of events for the open date. A pure Rust function in `tally-core` places them against the day's blocks; the Day view model filters by the stored prefs, orders and labels the rows (en + pt-BR); Swift draws. Prefs are one JSON value in the vault's settings table, written by a controller command with no undo entry.

**Tech Stack:** Rust (jiff, serde_json, UniFFI), SwiftUI/AppKit, EventKit (macOS 14+).

**Spec:** `docs/superpowers/specs/2026-12-08-calendar-events-design.md`. Mockup: `.superpowers/brainstorm/77696-1796748669/content/calendar-day.html` in the main checkout (`/Users/bryan/Developer/tally`), not in this worktree.

**Worktree:** `/Users/bryan/Developer/tally/.worktrees/calendar-events`, branch `feat/calendar-events`, based on `main`. The in-flight `feat/recurring-tasks` branch adds `repeatLabel` to `DayItemRow`; whichever merges second resolves that conflict in `DayModels.swift`, `DayAdapter.swift` and `tally-ffi/src/screens/day.rs`.

## Global Constraints

- Rust core first: placement, filtering, ordering, labels and every user-visible string live in Rust; Swift only reads EventKit and draws.
- Every new string is added to the sorted `PT_BR` table in `crates/tally-viewmodel/src/i18n.rs` (the completeness test at `i18n.rs:2550` fails otherwise).
- Contrast: text ≥ 4.5:1, indicators ≥ 3:1, type ≥ 11 pt, no meaning by colour alone. The calendar colour dot is exempt (decoration; the calendar name carries the meaning).
- No EventKit query on a key press or a frame; fetch only on day open and on `EKEventStoreChanged` (debounced 300 ms), off the main thread.
- Event titles are never written to the vault. Only `calendar_prefs` is stored.
- Prefs changes record an audit event but no undo entry.
- Everything off by default: no calendar enabled, `show_all_day = false`, `show_declined = false`.
- Info.plist usage text (both `NSCalendarsFullAccessUsageDescription` and `NSCalendarsUsageDescription`): "Tally shows events from your calendars next to your day's blocks. It never changes them."
- `scripts/check.sh` passes at the end of every task that touches its scope.
- Ship rule for this repo: when done, commit, open a PR, merge it, then rebuild, reinstall and relaunch the app (`scripts/package.sh`), without asking.

## Review Focus

1. **An event crossing midnight** (23:00 Mon – 00:30 Tue) opened on Tuesday: shows `Mon 23:00–00:30`, clamped to 00:00–00:30 for placement, and is not dropped. Pinned in Task 1 (`place_clamps_an_event_from_the_previous_day`) and Task 3 (`time_label_names_the_other_day`).
2. **DST day** (the day clocks change in the system zone): minutes from midnight are computed from the zoned date-time, not `hours × 60` arithmetic, so a 09:00 meeting still lands at minute 540. Pinned in Task 1 (`place_uses_wall_clock_minutes_on_a_dst_day`, zone `America/Sao_Paulo` or `America/New_York`).
3. **Events delivered for a date the user already left** (fetch returns after pressing → in the week strip): ignored, the open day is not overwritten. Pinned in Task 4 (`stale_calendar_events_are_ignored`).
4. **A calendar whose id changed after a resync**: still enabled by account + title on the Day screen, and the stored id is updated when Settings opens. Pinned in Task 1 (`prefs_match_a_renamed_id_by_account_and_title`) and Task 4 (`settings_snapshot_updates_a_changed_id`).
5. **Access refused or not yet asked**: the Day screen looks exactly as before (no rows, no warning), and nothing crashes when EventKit returns no calendars. Pinned in Task 6 (`dayWithoutEventsMatchesToday`) and checked by hand in Task 7.

---

### Task 1: Core types, prefs and placement

**Files:**
- Create: `crates/tally-core/src/calendar_events.rs` (tests in a `#[cfg(test)] mod tests` at the bottom, as in `day.rs`)
- Modify: `crates/tally-core/src/lib.rs` (add `pub mod calendar_events;` and re-export the public items)

**Interfaces:**
- Produces:
  - `#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)] pub struct CalendarRef { pub id: String, pub account: String, pub title: String }`
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct CalendarEvent { pub calendar: CalendarRef, pub calendar_color: String /* "#RRGGBB" */, pub title: String, pub start: Timestamp, pub end: Timestamp, pub all_day: bool, pub declined: bool }`
  - `#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)] pub struct CalendarPrefs { pub enabled: Vec<CalendarRef>, pub known: Vec<CalendarRef>, pub show_all_day: bool, pub show_declined: bool }`
  - `pub const CALENDAR_PREFS_KEY: &str = "calendar_prefs";`
  - `impl CalendarPrefs { pub fn parse(stored: Option<&str>) -> Self; pub fn to_stored(&self) -> String; pub fn is_enabled(&self, calendar: &CalendarRef) -> bool; pub fn is_known(&self, calendar: &CalendarRef) -> bool; pub fn set_enabled(&mut self, calendar: &CalendarRef, on: bool); pub fn reconcile(&mut self, available: &[CalendarRef]) -> bool; pub fn visible(&self, event: &CalendarEvent) -> bool }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct Placement { pub event: usize, pub start_min: u16, pub end_min: u16 }` (minutes clamped to `0..=1440`)
  - `#[derive(Debug, Clone, Default, PartialEq, Eq)] pub struct DayEvents { pub by_block: Vec<(BlockId, Vec<Placement>)>, pub gaps: Vec<Placement>, pub all_day: Vec<usize> }`
  - `pub fn place(events: &[CalendarEvent], blocks: &[Block], date: LocalDate, zone: &jiff::tz::TimeZone) -> DayEvents`

Rules:
- Matching (`is_enabled`, `is_known`): same `id`, or else same `account` **and** `title`.
- `reconcile`: for each available calendar matched in `enabled`/`known` by account+title but not by id, replace the stored entry's `id`. Returns whether anything changed. Does **not** add new calendars to `known` (Task 4 does that on Settings open).
- `visible`: `is_enabled(&event.calendar)` and (`!event.declined || show_declined`) and (`!event.all_day || show_all_day`).
- `parse`: `None`, empty or invalid JSON → `CalendarPrefs::default()`.
- `place`: events are considered in start order (ties: end, then title). Timed events: convert `start`/`end` to the zone, clamp to `[date 00:00, date+1 00:00)` in wall-clock minutes (`0..=1440`), drop if the clamped range is empty. Each kept event goes to every block with `block.start_min < end_min && start_min < block.end_min` (half-open); if none, to `gaps`. `by_block` lists only blocks that got at least one placement, in block start order. All-day events go to `all_day` if they overlap the date (half-open, in the zone), never to blocks or gaps. `blocks` may include other dates; only `block.date == date` count.

- [ ] **Step 1: Write the failing tests** in `calendar_events.rs`:

```rust
// helpers: ev(cal, "HH:MM", "HH:MM") on 2026-12-08 in UTC; blk("HH:MM","HH:MM") on 2026-12-08
#[test] fn place_puts_an_event_inside_the_block_it_overlaps()        // 10:00–10:30 in 09:00–11:30 → by_block[0] == (b1, [Placement{0, 600, 630}])
#[test] fn place_puts_a_spanning_event_in_both_blocks()               // 12:00–13:00 over 11:30–12:30 and 12:45–14:00 → in both
#[test] fn place_sends_an_event_outside_every_block_to_gaps()         // 13:00–13:30 → gaps == [Placement{0, 780, 810}]
#[test] fn place_treats_touching_edges_as_not_overlapping()           // 08:00–09:00 next to 09:00 block → gaps
#[test] fn place_clamps_an_event_from_the_previous_day()              // Mon 23:00 – Tue 00:30 opened Tue → Placement{start_min:0,end_min:30}
#[test] fn place_clamps_an_event_into_the_next_day()                  // 23:30 – next 01:00 → end_min 1440
#[test] fn place_drops_zero_length_and_other_day_events()
#[test] fn place_uses_wall_clock_minutes_on_a_dst_day()               // zone America/New_York, 2026-11-01, 09:00 local → start_min 540
#[test] fn place_lists_all_day_events_separately()                    // never in by_block or gaps
#[test] fn place_ignores_blocks_on_other_dates()
#[test] fn prefs_parse_missing_or_garbage_as_all_off()                // parse(None), parse(Some("")), parse(Some("{")) == default
#[test] fn prefs_round_trip()                                         // parse(Some(&p.to_stored())) == p
#[test] fn prefs_match_a_renamed_id_by_account_and_title()            // enabled {id:"a",acc:"G",title:"Work"}; is_enabled({id:"b",acc:"G",title:"Work"}) == true
#[test] fn prefs_reconcile_updates_the_stored_id()                    // returns true; enabled[0].id == "b"; second call returns false
#[test] fn prefs_visible_filters_declined_and_all_day_by_switches()
```

- [ ] **Step 2: Run and see them fail**

Run: `cargo nextest run -p tally-core calendar_events`
Expected: FAIL to compile (`calendar_events` module missing).

- [ ] **Step 3: Implement** the types and functions above in `calendar_events.rs`. Wall-clock minutes: `ts.to_zoned(zone.clone())`, compare `.date()` with `date` to clamp, then `hour*60 + minute`.

- [ ] **Step 4: Run and see them pass**

Run: `cargo nextest run -p tally-core calendar_events && cargo clippy -p tally-core --all-targets -- -D warnings`
Expected: all PASS, no warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/tally-core/src/calendar_events.rs crates/tally-core/src/lib.rs
git commit -m "feat(core): place calendar events against the day's blocks"
```

### Task 2: Prefs in the controller and at startup

**Files:**
- Modify: `crates/tally-core/src/controller.rs` (`ControllerSeed`, `Controller` fields, `Command`, `Change`, dispatch, its `Debug`/label matches near lines 397, 610, 667, 722, 1300)
- Modify every `ControllerSeed { .. }` literal: `crates/tally-core/src/test_support.rs`, `crates/tally-core/src/held.rs`, `crates/tally-mcp/src/tools.rs` (around line 257), `crates/tally-shell/src/shell.rs` (around line 253), `crates/tally-shell/src/test_support.rs`, `crates/tally-shell/src/screens/focus.rs`, `crates/tally-shell/src/shell/tests.rs`, `crates/tally-shell/src/shell/refresh_tests.rs`, `crates/tally-viewmodel/src/view_model.rs` (tests), `crates/tally-store/tests/encrypted_store.rs` (find them with `grep -rn "cap_persisted" crates`)
- Test: `crates/tally-core/src/controller.rs` tests; `crates/tally-store/tests/encrypted_store.rs`

**Interfaces:**
- Consumes: `CalendarPrefs`, `CALENDAR_PREFS_KEY` (Task 1).
- Produces:
  - `ControllerSeed.calendar_prefs: CalendarPrefs`
  - `Command::SetCalendarPrefs(CalendarPrefs)` → `Change::CalendarPrefsSet`
  - `Controller::calendar_prefs(&self) -> &CalendarPrefs`

Behaviour: `SetCalendarPrefs` writes `CALENDAR_PREFS_KEY` = `prefs.to_stored()` through `self.sink.set_setting` with an `EventKind::SettingChanged` event (before/after `{ "key", "value" }`, like `set_wip_cap`), updates the field, and records **no** undo entry. The command's label is `"change calendar settings"`. Shell startup reads the key with `store.get_setting(CALENDAR_PREFS_KEY)` and seeds `CalendarPrefs::parse(..)`; MCP seeds `CalendarPrefs::default()` (it never reads events).

- [ ] **Step 1: Write the failing tests**

```rust
// controller.rs tests
#[test] fn set_calendar_prefs_persists_and_takes_effect() // dispatch → Ok(Change::CalendarPrefsSet); c.calendar_prefs() == &prefs; sink saw key "calendar_prefs" with prefs.to_stored()
#[test] fn set_calendar_prefs_adds_no_undo_entry()       // undo history length unchanged; Command::Undo then does not revert prefs
// encrypted_store.rs
#[test] fn calendar_prefs_survive_reopen()               // dispatch SetCalendarPrefs, reopen vault, seed parse == prefs
```

- [ ] **Step 2: Run and see them fail**

Run: `cargo nextest run -p tally-core set_calendar_prefs && cargo nextest run -p tally-store calendar_prefs`
Expected: FAIL to compile.

- [ ] **Step 3: Implement** the seed field, controller field, accessor, command and change; update every seed literal; read the key at shell startup.

- [ ] **Step 4: Run and see them pass**

Run: `cargo nextest run --workspace && cargo clippy --workspace --all-targets -- -D warnings`
Expected: all PASS.

- [ ] **Step 5: Commit**

```bash
git add -A crates
git commit -m "feat(core): store calendar prefs without undo"
```

### Task 3: Day view model rows

**Files:**
- Modify: `crates/tally-viewmodel/src/view_model.rs` (`DayBlockRow` ~4148, `DayTimeline` ~4170, `DayViewModel` ~4263, `refresh` ~4418, `day_block_row` ~5253)
- Modify: `crates/tally-viewmodel/src/i18n.rs` (`PT_BR` table)
- Test: `view_model.rs` tests module

**Interfaces:**
- Consumes: `CalendarEvent`, `place`, `DayEvents`, `Placement`, `Controller::calendar_prefs` (Tasks 1–2).
- Produces:
  - `pub struct DayEventRow { pub start_min: u16, pub time_label: String, pub title: String, pub calendar_name: String, pub calendar_color: String, pub note: String }`
  - `pub struct BlockEvent { pub before_item: u16, pub row: DayEventRow }`
  - `pub struct GapEvent { pub after_block: Option<BlockId>, pub row: DayEventRow }` (`None` = before the first block, or the day has no blocks)
  - `DayBlockRow.events: Vec<BlockEvent>`; `DayTimeline.gap_events: Vec<GapEvent>`; `DayTimeline.all_day: Vec<String>` (titles in start order)
  - `DayViewModel::set_calendar_events(&mut self, date: LocalDate, events: Vec<CalendarEvent>, zone: jiff::tz::TimeZone) -> bool` (returns `false` and changes nothing when `date != self.date`; otherwise stores and the caller refreshes)
  - `DayViewModel` clears stored events when `self.date` changes in `open`/`refresh`, so another day never shows stale events.

Rules:
- `refresh` keeps only `prefs.visible(e)` events, calls `place`, and builds rows.
- `before_item`: task `i`'s computed start = `block.start_min + Σ items[..i].minutes` (planned and proposed alike). `before_item` = first `i` whose computed start ≥ the placement's `start_min`, else `items.len()`.
- `time_label`: real start–end as `HH:MM–HH:MM` in the zone; a side whose local date ≠ the open date is prefixed with `weekday_short(lang, weekday)` + space, e.g. `Mon 23:00–00:30` in English and `seg 23:00–00:30` in pt-BR.
- `note`, per block: "continued" if the event's real start < block start; "continues after" if real end > block end; both → `"continued · continues after"` (each part translated, joined by ` · `); gap rows have `""`.
- `after_block` for a gap: the last block (by start) whose `end_min ≤ placement.start_min`, else `None`.
- New strings (en → pt-BR): `"continued"` → `"continuação"`, `"continues after"` → `"continua depois"`, `"All day"` → `"Dia todo"`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn day_rows_show_an_event_inside_its_block_before_the_task_at_the_same_minute() // block 09:00 tasks [60m, 30m]; event 10:00 → before_item == 1
#[test] fn day_rows_put_a_late_event_after_the_last_task()                              // before_item == items.len()
#[test] fn day_rows_note_continued_and_continues_after()                                // 3 blocks, one event across all; middle note == "continued · continues after"
#[test] fn day_rows_place_gap_events_after_the_previous_block()                         // after_block == Some(first block id)
#[test] fn day_rows_list_events_on_a_day_without_blocks()                               // gap_events.len()==2, both after_block None
#[test] fn day_rows_hide_disabled_calendars_declined_and_all_day_by_default()
#[test] fn day_rows_show_all_day_titles_when_switched_on()                              // all_day == vec!["Ana's birthday"]
#[test] fn time_label_names_the_other_day()                                             // "Mon 23:00–00:30"
#[test] fn calendar_events_for_another_date_are_refused()                               // set_calendar_events(other, ..) == false
#[test] fn opening_another_day_clears_events()
#[test] fn cursor_never_lands_on_an_event_row()                                         // Down/Up across a block with events selects only task ids
#[test] fn calendar_strings_have_pt_br()                                                // t_in(PtBr, "continued") == "continuação", etc.
```

- [ ] **Step 2: Run and see them fail**

Run: `cargo nextest run -p tally-viewmodel day_rows time_label calendar_ cursor_never opening_another_day`
Expected: FAIL to compile.

- [ ] **Step 3: Implement** the types, `set_calendar_events`, the clearing on date change, and row building inside `refresh`/`day_block_row` (pass the placements for the block into `day_block_row`).

- [ ] **Step 4: Run and see them pass**

Run: `cargo nextest run -p tally-viewmodel && cargo clippy -p tally-viewmodel --all-targets -- -D warnings`
Expected: all PASS (including the PT_BR completeness test).

- [ ] **Step 5: Commit**

```bash
git add crates/tally-viewmodel
git commit -m "feat(viewmodel): calendar event rows on the Day timeline"
```

### Task 4: Shell and bridge

**Files:**
- Modify: `crates/tally-shell/src/screens/day.rs` (add `set_day_calendar_events`)
- Create: `crates/tally-shell/src/screens/calendar.rs` (settings snapshot logic) and register it in `crates/tally-shell/src/screens.rs`
- Modify: `crates/tally-ffi/src/screens/day.rs` (records, snapshot fields, `block()` mapper ~492, new export)
- Create: `crates/tally-ffi/src/screens/calendar.rs` (+ `calendar_tests.rs`), register in `screens/mod.rs`
- Test: `crates/tally-ffi/src/screens/day_tests.rs`, `crates/tally-ffi/src/screens/calendar_tests.rs`, shell tests next to the code

**Interfaces:**
- Consumes: Tasks 1–3.
- Produces (Rust shell):
  - `Shell::set_day_calendar_events(&mut self, date: LocalDate, events: Vec<CalendarEvent>) -> bool` (uses `jiff::tz::TimeZone::system()`; refreshes the day when accepted)
  - `Shell::calendar_settings(&mut self, available: Vec<CalendarRef>) -> CalendarSettingsView` — reconciles ids, computes `new` flags against the prefs **before** adding, then adds every available calendar to `known` and dispatches `SetCalendarPrefs` if anything changed.
  - `Shell::set_calendar_enabled(&mut self, calendar: CalendarRef, on: bool)`, `Shell::set_calendar_show_all_day(&mut self, on: bool)`, `Shell::set_calendar_show_declined(&mut self, on: bool)` — each dispatches `SetCalendarPrefs` and refreshes the day.
  - `CalendarSettingsView { groups: Vec<(String /*account*/, Vec<(CalendarRef, String /*color*/, bool /*on*/, bool /*new*/)>)>, show_all_day: bool, show_declined: bool, labels: CalendarSettingsLabels }` — groups in account-name order, calendars in title order. Colour comes from the `available` input (`CalendarInfo.color`).
  - `CalendarSettingsLabels` (all via `t`): `"Calendar"`, `"Show all-day events"`, `"Show events I declined"`, `"New"`, `"Events are only shown. Tally never changes your calendar, and the planner doesn't count them."`, `"Tally can show events from the calendars on this Mac next to your blocks. It only reads them."`, `"Allow calendar access…"`, `"Calendar access is off. Turn it on in System Settings › Privacy & Security › Calendars."`, `"Open System Settings"`. Add each to `PT_BR`.
- Produces (UniFFI, on `TallySession`):
  - `#[derive(uniffi::Record)] CalendarInfo { id: String, account: String, title: String, color: String }`
  - `#[derive(uniffi::Record)] CalendarEventInput { calendar_id: String, calendar_account: String, calendar_title: String, calendar_color: String, title: String, start_epoch_s: i64, end_epoch_s: i64, all_day: bool, declined: bool }`
  - `#[derive(uniffi::Record)] DayEvent { time_label, title, calendar_name, calendar_color, note: String }`; `DayBlockEvent { before_item: u32, event: DayEvent }`; `DayGapEvent { after_block: Option<String>, event: DayEvent }`
  - `DayBlock.events: Vec<DayBlockEvent>`; `DaySnapshot.gap_events: Vec<DayGapEvent>`, `DaySnapshot.all_day: Vec<String>`, `DaySnapshot.all_day_label: String` (`t("All day")`)
  - `fn day_set_calendar_events(&self, date: String, events: Vec<CalendarEventInput>) -> DaySnapshot`
  - `CalendarSettingsSnapshot { groups: Vec<CalendarGroup { account: String, calendars: Vec<CalendarRow { id, title, color: String, on: bool, new: bool }> }>, show_all_day: bool, show_declined: bool, labels: CalendarSettingsText }` (record mirroring the labels)
  - `fn calendar_settings(&self, calendars: Vec<CalendarInfo>) -> CalendarSettingsSnapshot`; `fn calendar_set_enabled(&self, calendar: CalendarInfo, on: bool) -> CalendarSettingsSnapshot` (re-reads with the passed list kept from the last `calendar_settings` call); `fn calendar_set_show_all_day(&self, on: bool) -> CalendarSettingsSnapshot`; `fn calendar_set_show_declined(&self, on: bool) -> CalendarSettingsSnapshot`

- [ ] **Step 1: Write the failing tests**

```rust
// tally-shell
#[test] fn stale_calendar_events_are_ignored()            // open Tue, set events for Mon → false, timeline has no events
#[test] fn settings_snapshot_marks_unseen_calendars_new_then_known() // first call new==true & on==false; second call new==false
#[test] fn settings_snapshot_updates_a_changed_id()       // enabled by old id; available has new id same account+title → on==true; stored id updated
#[test] fn toggling_a_switch_refreshes_the_day()          // show_all_day on → day.timeline.all_day non-empty
// tally-ffi
#[test] fn day_snapshot_carries_block_gap_and_all_day_events()
#[test] fn day_set_calendar_events_rejects_a_bad_date()   // "nope" → snapshot unchanged
```

- [ ] **Step 2: Run and see them fail**

Run: `cargo nextest run -p tally-shell calendar && cargo nextest run -p tally-ffi calendar`
Expected: FAIL to compile.

- [ ] **Step 3: Implement** the shell methods and the bridge records/exports; convert epoch seconds with `Timestamp::from_second`.

- [ ] **Step 4: Run and see them pass, and regenerate bindings**

Run: `cargo nextest run --workspace && cargo clippy --workspace --all-targets -- -D warnings && scripts/build-ffi.sh`
Expected: all PASS; `apps/macos/App/Generated` updated.

- [ ] **Step 5: Commit**

```bash
git add -A crates apps/macos/App/Generated
git commit -m "feat(ffi): calendar events and settings over the bridge"
```

### Task 5: Day screen draws events (TallyUI)

**Files:**
- Modify: `apps/macos/TallyUI/Sources/TallyUI/Screens/Day/DayModels.swift` (mirror `DayEventRow`, `DayBlockEvent`, `DayGapEvent`; `DayBlockRow.events`, `DayTimeline.gapEvents`, `DayTimeline.allDay`, `DayTimeline.allDayLabel`, all defaulting to empty so existing call sites compile)
- Modify: `apps/macos/TallyUI/Sources/TallyUI/Screens/Day/DayScreen.swift` (`DayTimelineColumn` ~449, `DayBlockCard` ~615, header ~359)
- Create: `apps/macos/TallyUI/Sources/TallyUI/Screens/Day/DayEventViews.swift` (`DayEventRowView`, `DayGapEventRow`, `DayAllDayLine`)
- Modify: `apps/macos/TallyUI/Sources/TallyUI/Screens/Day/DayGallery.swift`, `MockDayBackend.swift` (gallery states)
- Test: `apps/macos/TallyUI/Tests/TallyUITests/DayEventTests.swift` (new), `PaperInkContrastTests.swift`, `TypeScaleTests.swift`

**Interfaces:**
- Consumes: the snapshot shape from Task 4 (mapped in Task 7).
- Produces: `DayEventRowView(row: DayEventRow)`; `static func DayBlockCard.interleave(items: [DayItemRow], events: [DayBlockEvent]) -> [DayCardLine]` where `enum DayCardLine: Hashable, Identifiable { case task(DayItemRow), event(DayEventRow, index: Int) }`.

Drawing (match the approved mockup):
- Event row: clock SF Symbol (`clock`) in `PaperInk.muted`, time label in `PaperInk.muted` with monospaced digits, title in `PaperInk.text`, optional note in `PaperInk.muted` italic 11 pt, then right-aligned 7 pt dot in the calendar colour and calendar name in `PaperInk.muted` 12 pt. Same leading inset as task rows. Not tappable, not draggable, no hover, `accessibilityLabel` = "time, title, calendar, note".
- Gap row: same row, 2 pt dashed `PaperInk.border` line on its leading edge, inset under the cards' glyph column, placed after the card named by `afterBlock` (or before the first card / under the empty-day copy when `nil`).
- All-day line: under `DayHeader`, `allDayLabel` uppercased 11 pt semibold `PaperInk.muted` (not `faint`: it must meet 4.5:1), then titles joined by ` · ` in 12.5 pt `PaperInk.muted`. Hidden when `allDay` is empty.
- Empty day: the existing copy and "Add a block" stay; gap rows follow underneath.

- [ ] **Step 1: Write the failing tests** in `DayEventTests.swift`:

```swift
func testInterleavePutsEventBeforeItsTask()          // items [a,b], events [before_item 1] → [.task(a), .event, .task(b)]
func testInterleaveAppendsLateEvents()               // before_item 2 → last
func testGapRowsFollowTheirBlock()                    // timeline layout helper returns gap after block id
func testEmptyDayStillListsEvents()
func testDayWithoutEventsMatchesToday()               // snapshot with no events renders the same lines as before (no all-day line, no gap rows)
func testEventRowTextMeetsContrast()                  // muted/text on surface and selected ≥ 4.5 (add to PaperInkContrastTests if that is where pairs live)
func testEventTypeMeetsFloor()                        // every font size used ≥ 11
```

- [ ] **Step 2: Run and see them fail**

Run: `swift test --package-path apps/macos/TallyUI --filter DayEventTests`
Expected: FAIL to compile.

- [ ] **Step 3: Implement** the models, views and gallery states ("Day with events" light + dark, "Empty day with events").

- [ ] **Step 4: Run and see them pass**

Run: `swift test --package-path apps/macos/TallyUI`
Expected: all PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/macos/TallyUI
git commit -m "feat(macos): draw calendar events on the Day screen"
```

### Task 6: Settings window (TallyUI)

**Files:**
- Create: `apps/macos/TallyUI/Sources/TallyUI/Screens/Settings/CalendarSettingsModels.swift`, `CalendarSettingsView.swift`, `CalendarSettingsBackend.swift`, `MockCalendarSettingsBackend.swift`
- Modify: the gallery registry that lists screens (where `DayGallery` is registered)
- Test: `apps/macos/TallyUI/Tests/TallyUITests/CalendarSettingsTests.swift`

**Interfaces:**
- Produces:
  - `public enum CalendarAccess: Sendable { case notDetermined, denied, granted }`
  - `public struct CalendarSettingsSnapshot` mirroring Task 4's record (`groups`, `showAllDay`, `showDeclined`, `labels`)
  - `@MainActor public protocol CalendarSettingsBackend: AnyObject { var access: CalendarAccess { get }; func load() -> CalendarSettingsSnapshot; func requestAccess() async -> CalendarAccess; func setEnabled(_ id: String, _ on: Bool) -> CalendarSettingsSnapshot; func setShowAllDay(_ on: Bool) -> CalendarSettingsSnapshot; func setShowDeclined(_ on: Bool) -> CalendarSettingsSnapshot; func openPrivacySettings() }`
  - `public struct CalendarSettingsView: View { public init(backend: CalendarSettingsBackend) }`

Layout (match the mockup): one "Calendar" pane; per account a rounded `PaperInk.surface` group with an uppercase account header and one `Toggle(.checkbox)` row per calendar (colour dot + title, "New" tag in `PaperInk.muted` when `new`); then a group with two `Toggle(.switch)` rows; then the hint text. `notDetermined` shows the explanation and the "Allow calendar access…" button; `denied` shows the refusal line and "Open System Settings". All text from `labels`.

- [ ] **Step 1: Write the failing tests**

```swift
func testDeniedShowsTheSystemSettingsButtonOnly()
func testNotDeterminedShowsTheAllowButton()
func testGrantedListsGroupsInSnapshotOrder()
func testToggleCallsBackendWithCalendarId()
func testNewTagShowsOnlyForNewCalendars()
```

- [ ] **Step 2: Run and see them fail**

Run: `swift test --package-path apps/macos/TallyUI --filter CalendarSettingsTests`
Expected: FAIL to compile.

- [ ] **Step 3: Implement** the models, view, mock and three gallery states (not determined, denied, granted with a "New" calendar), light and dark.

- [ ] **Step 4: Run and see them pass**

Run: `swift test --package-path apps/macos/TallyUI`
Expected: all PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/macos/TallyUI
git commit -m "feat(macos): calendar settings window"
```

### Task 7: EventKit, wiring and packaging (App)

**Files:**
- Create: `apps/macos/App/Sources/Tally/Core/CalendarSource.swift`
- Create: `apps/macos/App/Sources/Tally/Core/CalendarFeed.swift`
- Create: `apps/macos/App/Sources/Tally/Adapters/CalendarSettingsAdapter.swift`
- Modify: `apps/macos/App/Sources/Tally/Adapters/DayAdapter.swift` (map new snapshot fields in `block(_:)` ~186 and `map`; call the feed when the snapshot's date changes)
- Modify: `apps/macos/App/Sources/Tally/Core/TallyCore.swift` (own the `CalendarFeed`; `func calendarChanged()` bumps `revision` only)
- Modify: `apps/macos/App/Sources/Tally/TallyApp.swift` (add `Settings { … }` scene, only when `AppLaunch.app != nil`; otherwise an empty `Settings { EmptyView() }`)
- Modify: `apps/macos/App/Package.swift` if EventKit needs `linkerSettings: [.linkedFramework("EventKit")]`
- Modify: `scripts/package.sh` (Info.plist heredoc ~100: both usage keys with the text from Global Constraints)

**Interfaces:**
- Consumes: Task 4 bridge methods; Task 5 models; Task 6 `CalendarSettingsBackend`, `CalendarSettingsView`.
- Produces:
  - `protocol CalendarReading: AnyObject { var access: CalendarAccess { get }; func requestAccess() async -> CalendarAccess; func calendars() -> [CalendarInfo]; func events(on date: String) async -> [CalendarEventInput] }` and `final class CalendarSource: CalendarReading` over one `EKEventStore`.
  - `@MainActor final class CalendarFeed { init(session: TallySession, source: CalendarReading, onChange: @escaping () -> Void); func show(date: String) }` — remembers the last requested date; fetches off the main thread; on return calls `session.daySetCalendarEvents` only if the date is still the requested one, then `onChange()`. Observes `.EKEventStoreChanged`, debounced 300 ms, and refetches the current date. Does nothing unless `access == .granted`.

EventKit details:
- `events(on:)`: local midnight to next midnight via `Calendar.current`; `predicateForEvents(withStart:end:calendars: nil)`.
- Declined: `event.attendees?.first(where: \.isCurrentUser)?.participantStatus == .declined`.
- Colour: `NSColor(cgColor: calendar.cgColor)?.usingColorSpace(.sRGB)` → `#RRGGBB`.
- Account: `calendar.source.title`.

- [ ] **Step 1: Build the app with the new files stubbed against the bridge**

Run: `scripts/build-ffi.sh && swift build --package-path apps/macos/App`
Expected: builds.

- [ ] **Step 2: Implement** `CalendarSource`, `CalendarFeed`, `CalendarSettingsAdapter` (holds the last calendar list for `calendar_set_enabled`), the `DayAdapter` mapping, the `TallyCore` hook, the Settings scene, and the plist keys.

- [ ] **Step 3: Full check**

Run: `scripts/check.sh`
Expected: `==> check passed`.

- [ ] **Step 4: Package and check by hand** (`scripts/package.sh`, install, launch)
  - Before granting: Day screen unchanged; ⌘, shows the Allow button.
  - Grant: calendars listed by account, all unchecked and marked "New".
  - Enable a work calendar: today's meetings appear inside the right blocks, gap events between cards, a weekend day lists its events under the empty copy.
  - Toggle all-day and declined: rows appear and disappear without reopening the day.
  - Add an event in Calendar.app: it appears within about a second.
  - Deny in System Settings and relaunch: no rows, no warning, Settings shows the refusal line.

- [ ] **Step 5: Commit**

```bash
git add apps/macos/App scripts/package.sh
git commit -m "feat(macos): read EventKit and wire calendar settings"
```

### Task 8: Ship

- [ ] **Step 1:** `scripts/check.sh` → `==> check passed`.
- [ ] **Step 2:** Push `feat/calendar-events` (set upstream to `origin/feat/calendar-events`), open a PR to `main` summarising the feature and linking the spec, merge it.
- [ ] **Step 3:** In this worktree (never the main checkout, which holds uncommitted `feat/recurring-tasks` work): `git fetch origin && git checkout --detach origin/main`, run `scripts/package.sh`, reinstall and relaunch the app.

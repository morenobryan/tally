# Calm Wayfinding Redesign: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development. Steps use checkbox (`- [ ]`) syntax.

**Goal:** Re-dress the whole app in the approved Calm Wayfinding direction, using the Pencil & Cream palette with priority-coloured rings. It adds a Now strip with a tally gauge, a List board with a day-plan rail on Today, ribbon selection, keycap footers and calmer copy, applied to every screen.

**Architecture:**
- **Rust first:** the copy in `tally-viewmodel` i18n, and a new `NowStrip` view model cached by the Shell and refreshed on the existing recheck timer.
- **Then the bridge:** `ShellSnapshot.now_strip`, rebuilt with `scripts/build-ffi.sh`.
- **Then Swift:**
  - tokens in `PaperInk`;
  - the new shared pieces in `S/Shared/` (`TallyGauge`, `NowStripView`, ribbon selection, keycaps);
  - finally, each screen.

**Tech Stack:** Rust (tally-viewmodel, tally-shell, tally-ffi with UniFFI), SwiftUI/AppKit (TallyUI, TallyGallery).

**Spec:** `docs/superpowers/specs/2026-12-07-calm-wayfinding-redesign-design.md`. The approved visual reference is `.impeccable/mocks/wayfinding-calm/a-light.html`, `a-dark.html` and their PNGs.

## Global Constraints
- `S/` means `apps/macos/TallyUI/Sources/TallyUI/`.
- **Gate:** `scripts/check.sh` must end with `==> check passed`.
- **Never commit, stage or stash.** The user signs commits.
- **Strings:** every new or changed string has en and pt-BR entries in `crates/tally-viewmodel/src/i18n.rs` (and its `i18n/` table). Swift reads them through `L`/`LF`. Swift never hard-codes copy.
- **Contrast and type tests:** `PaperInkContrastTests` (text at least 4.5:1, indicators at least 3:1, both appearances, every surface the colour sits on) and `TypeScaleTests` (11 pt floor) stay green. Every new pair is added to them.
- **No colour-only meaning:**
  - priority = ring shape (P1 double, P2 heavy, P3 normal, P4 thin) plus colour;
  - started = half-fill;
  - snoozed = dash;
  - overdue = the ◷ glyph plus wording;
  - block kind = its initial (D/R/A) plus colour.
- **Anti-goals (never ship):** signal yellow, heavy black rules, red badges, and bold "Overdue". `danger` text is weight 500 at most.
- **Performance:** the List keeps the 16 ms budget. Nothing in the strip, the rail or the gauge queries per frame. The List row renderer stays CALayer (`TaskRowCell`/`TaskTable`), not SwiftUI.
- **No behaviour change** to keys, undo, data or mutating commands. The WIP-cap right-click menu and VoiceOver actions keep working wherever the cap is shown.
- **Fonts:** bundled Newsreader (titles, and the gauge count) and Instrument Sans (UI). No new fonts.
- **Gallery:** every new piece and state gets a TallyGallery entry. Use `TALLY_GALLERY_QUIET=1` for captures.
- **Palette values:** use the spec's Palette and Block kinds tables verbatim. A value may be nudged only to meet a floor, with a comment in `PaperInk.swift` saying so.

## Review Focus
1. **The minute ticking over:** the strip's "47 min left" and its state (current → between → day done) change at block boundaries and every minute, with no user action. Owned by Task 3, which tests the boundary instant.
2. **Started above the cap, and caps above 8:** the gauge must not overflow the strip or draw 32 strokes. Owned by Task 4: gallery states for 4/3 and 5/12, plus a unit test on the stroke model.
3. **pt-BR length:** the strip's line two and the List's due cells must not clip in Portuguese at the minimum window width. Owned by Tasks 3 and 5: a pt-BR gallery capture of each.
4. **The selected row in dark mode:** the ring colour, the ribbon and the muted text on the dark highlight must all clear their floors. Owned by Task 1's contrast tests over the `selected` pairs.
5. **Today's rail at narrow widths:** below the threshold the rail hides and the list keeps every column. Owned by Task 5: a layout test at 900 pt and at 1300 pt.

---

### Task 1: Pencil & Cream tokens and block-kind colours
**Files:** `S/Theme/PaperInk.swift`, `S/Shared/PlanningChrome.swift` (`kindColor`), `S/Shared/TaskRing.swift` (doc comments only, if a role changes), `apps/macos/TallyUI/Tests/TallyUITests/PaperInkContrastTests.swift`, plus `ColourOneJobTests.swift` where it pins old values.
**Produces:**
- `PaperInk.ribbon: Color`: the indicator role. It replaces the sage `accent` for selection.
- `PaperInk.mark: Color` and `PaperInk.markText: Color`.
- the existing role names keep their names with new values.
- `accent` keeps its name and becomes the ribbon colour, so the existing call sites follow. `ribbon` is an alias of `accent`.

- [ ] **Step 1:** Extend `PaperInkContrastTests` with failing tests that pin the spec's new values and floors:
  - **text** (`text`, `muted`, `danger`, `selectedText`) at least 4.5:1 on `background`, `panel`, `surface` and `selected`;
  - **indicators** (`accent`/`ribbon`, `mark`, `priority(1...4)`, `kindColor` ×3) at least 3:1 on the same four;
  - **`markText` on `mark`** at least 4.5:1;
  - each check runs in light and in dark.
- [ ] **Step 2:** Run `swift test --package-path apps/macos/TallyUI --filter PaperInkContrastTests`. Expected: FAIL on the old values.
- [ ] **Step 3:** Set the values from the spec's tables:
  - `background`, `panel`, `surface`, `border`, `text`, `muted`, `selected`, `accent` (`#9C7238` / `#C79A5B`), `mark` and `markText`, `danger`;
  - `priority(1...4)`;
  - `kindColor`: Deep `#5F7A5E`/`#9DB89A`, Reactive `#A0603F`/`#D9977A`, Admin `#7D5A78`/`#C29BBC`;
  - re-derive `hover`, `pressed`, `selectedBlock`, `link`, `dangerBackground` and `scrim` to the rules in their doc comments;
  - update the comments' measured ratios.
- [ ] **Step 4:** Run the full Swift tests. Expected: PASS. Update other tests that pinned old hex values; never loosen a floor.
- [ ] **Step 5:** Capture `list-light`, `list-dark`, `day-light` and `day-dark` in the gallery for the reviewer.

### Task 2: Calmer copy in Rust
**Files:**
- `crates/tally-viewmodel/src/i18n.rs` (and `i18n/` tables);
- `crates/tally-viewmodel/src/view_model.rs` (`meta_line`, `TaskListRow` construction near line 88);
- the FFI list row if a field is added;
- Swift call sites in `S/Screens/Shell/SidebarView.swift` (the `{} overdue` and `{} due` labels) and `S/Shared/KeyFooter.swift` (the ↵ hint word, if it lives in Swift);
- their tests.

**Produces:**
- `i18n::list_due_label(lang, date, today) -> String`: "Today", "Tomorrow", a weekday for 2 to 6 days ahead, otherwise "20 Nov". Overdue gives "◷ From yesterday", "◷ From Tue" (2 to 6 days late, using the weekday) or "◷ From 20 Nov".
- `TaskListRow.due_label` uses `list_due_label`. Focus keeps `due_label`.
- `chase_label`:
  - past dates give "to chase since yesterday", "to chase since Tue" (2 to 6 days late, using the weekday) or "to chase since 20 Nov";
  - today, tomorrow and future dates are unchanged.
- In `meta_line`, " · chase overdue" becomes " · to chase", and the leading priority label is dropped. The meta then starts with "by Fri" when there is a deadline, otherwise with the project. No leading " · ".
- The sidebar's "{} overdue" becomes "{} late" (in both the compact text and the tooltip/accessibility label). The Waiting row's "{} due" becomes "{} to chase".
- The footer's ↵ hint word becomes "done" wherever it said "complete".

- [ ] **Step 1:** Write failing Rust tests in `i18n.rs`:
  - `list_due_label` for -1, -3, -10, 0, 1, 4 and 12 days, in En and PtBr: exact strings, with pt-BR wording in the glossary's voice (for example "◷ Desde ontem", "Hoje");
  - the `chase_label` past cases in both languages;
  - in `view_model.rs`: a `meta_line` test for a P2 task with a deadline and project ("by Fri · Launch"), and one for a Waiting task past chase ("Launch · → Ana · to chase").
- [ ] **Step 2:** Run `cargo nextest run -p tally-viewmodel`. Expected: the new tests FAIL.
- [ ] **Step 3:** Implement. Remove the obsolete table entries ("chase {} day overdue", " · chase overdue", "{} overdue", "{} due") only if no caller is left.
- [ ] **Step 4:** Run `scripts/check.sh`. Expected: `==> check passed`, after updating the Rust and Swift tests that pinned the old strings (`CopyTests`, `RoundTwoCopyAndCarriedTests`, `WaitingTests`, `TriageTests`, and the FFI `*_tests.rs`).

### Task 3: The NowStrip view model and bridge
**Files:**
- Create `crates/tally-viewmodel/src/now_strip.rs` (export it from `lib.rs`).
- `crates/tally-shell/src/shell.rs`: cache it and refresh it in `refresh_all_screens`, `refresh_after_write` and the recheck path near line 905.
- `crates/tally-ffi/src/screens/shell.rs`: the bridge records and the `ShellSnapshot.now_strip` field.
- `crates/tally-ffi/src/screens/shell_tests.rs`.
- Swift: `S/Screens/Shell/ShellBackend.swift` and `MockShellBackend.swift`, to carry it to the model.

**Produces:**
```rust
pub enum NowStripState { Current, Between, DayDone, NoPlan }
pub struct RailBlock { pub id: BlockId, pub start_min: u16, pub end_min: u16, pub kind: BlockKind,
    pub flexibility: Flexibility, pub time_label: String /* "09:00–11:00 Deep" */,
    pub detail_label: String /* "Committed · now" | "Flexible · next" | "Committed" */,
    pub initial: String /* "D" | "R" | "A", localised */, pub is_current: bool }
pub struct NowStrip { pub state: NowStripState, pub pill: String /* "NOW" | "NEXT" | "" */,
    pub line_one: String, pub line_two: String, pub started: u32, pub cap: u8,
    pub blocks: Vec<RailBlock> /* today's blocks, start order */ }
pub fn now_strip<S: TaskSink>(controller: &Controller<S>, now: Timestamp, today: LocalDate) -> NowStrip;
pub fn now_strip_boundary<S: TaskSink>(controller: &Controller<S>, now: Timestamp, today: LocalDate) -> Option<Timestamp>;
```
- Bridge records: `BridgeNowStrip`, `BridgeNowStripState` and `BridgeRailBlock`, mirroring the fields above.
- Swift: `ShellModel.nowStrip: BridgeNowStrip`.

**Copy (en):**
| State | `line_one` | `line_two` |
|---|---|---|
| Current | "Deep work · until 11:00 · 47 min left" | "Then Reactive at 11:00 · Deep at 13:00 · Admin at 15:00" (the rest of today; empty if none) |
| Between | "Deep work · at 13:00 · in 25 min" | the blocks after that one, as above |
| DayDone | "Today's blocks are done" | empty |
| NoPlan | "No blocks planned · ⌘2 to plan" | empty |

- **Minutes:** "min left" and "in N min" switch to "1 h 05 min" style at 60 and above.
- **Kind words** reuse the existing kind labels ("Deep work" is a new phrase for the current or next block only).

**Steps:**
- [ ] **Step 1:** Write failing tests in `now_strip.rs`, using `tally_core::test_support` (`FixedClock`, `controller_with`, `default_template`):
  - one per state;
  - minutes left at 10:13 in a 09:00–11:00 block, giving "47 min left";
  - the boundary at 10:59 → 11:00 flips Current to the next block's Current or Between;
  - `now_strip_boundary` returns the next minute tick or the block edge, whichever is sooner;
  - `started` and `cap` equal the List's `wip`;
  - pt-BR strings for each state.
- [ ] **Step 2:** Run `cargo nextest run -p tally-viewmodel now_strip`. Expected: FAIL.
- [ ] **Step 3:** Implement:
  - reuse the selection logic of `focus_block` (`view_model.rs:3366`) by moving it into `now_strip.rs`, with Focus calling it;
  - cache the strip in the Shell;
  - fold `now_strip_boundary` into the Shell's existing recheck delay so the strip refreshes every minute without a per-frame query;
  - add an FFI test asserting `shell_snapshot().now_strip` is populated.
- [ ] **Step 4:** Run `scripts/check.sh`. Expected: `==> check passed`. Give `MockShellBackend` four canned strips, one per state, for the gallery.

### Task 4: Shared chrome (gauge, Now strip, keycaps, ribbon selection, sidebar)
**Files:**
- Create `S/Shared/TallyGauge.swift` and `S/Shared/NowStripView.swift`, plus a `RibbonSelection` view modifier in `S/Shared/Foundation.swift` or its own file.
- Modify `S/Shared/ScreenHeader.swift` (`WipStatus` becomes a thin wrapper over the `TallyGauge` text, or is removed), `S/Shared/KeyFooter.swift`, `S/Shared/TaskRing.swift` (`bar(selected:)` → ribbon), `S/Screens/List/TaskRowCell.swift` (the marker layer becomes the inset ribbon and rounded highlight) and `S/Screens/Shell/SidebarView.swift`.
- Gallery files and tests: `ScreenHeaderTests`, `KeysAndFootersTests` and `ShellTests`.

**Produces:**
- `struct TallyGauge: View { init(started: UInt32, cap: UInt8, style: Style, adjust: ((Int8) -> Void)?) }`, where `enum Style { case strip, compact }`. It carries the WIP help tooltip, the right-click menu and the VoiceOver actions moved from `WipStatus`. Static helpers:
  - `strokes(started:cap:) -> (filled: Int, empty: Int, over: Int)?`: nil when `cap > 8`;
  - `accessibilityText(started:cap:) -> String`: "4 started, limit 3, 1 over" / "2 started, limit 3", from new i18n entries.
- `struct NowStripView: View { init(strip: BridgeNowStrip, adjust: ((Int8) -> Void)?) }`, laid out to the sketch:
  - a 12 pt radius `selected` card with 76 pt minimum height;
  - the pill in `mark`/`markText` for NOW, outlined in `muted` for NEXT;
  - the hairline divider, then the gauge on the right.
- `ScreenHeader` gains `nowStrip: BridgeNowStrip?`. When it is set, the header draws the strip above the title row, and the title row drops its WIP text. Otherwise, when `wip` is set, it draws `TallyGauge(style: .compact)` in place of the old text.
- `RibbonSelection` gives a selected row a `selected` fill, a 10 pt radius and a 3 pt inset `accent` ribbon on the leading edge.
- `KeyFooter` keycaps: each key glyph sits in a box with a 1 pt `border` stroke, a 5 pt radius and 6 pt horizontal padding, followed by its word in `muted`. The drop ranks and the pinned "? keys" are unchanged.
- Sidebar:
  - the current item gets `RibbonSelection`, with the ribbon hanging off the sidebar's leading edge;
  - the late count shows as "N late" in `danger` weight 500, replacing the alert glyph;
  - Waiting shows "N to chase".

**Steps:**
- [ ] **Step 1:** Write failing tests:
  - `TallyGauge.strokes`: (2,3) → (2,1,0); (4,3) → (3,0,1); (3,3) → (3,0,0); (5,12) → nil; (0,1) → (0,1,0);
  - `accessibilityText` in en;
  - `ScreenHeader` with a strip hides the WIP text;
  - each footer key renders inside a keycap (structure test in `KeysAndFootersTests`);
  - the sidebar late label is "3 late".
- [ ] **Step 2:** Run `swift test --package-path apps/macos/TallyUI`. Expected: FAIL.
- [ ] **Step 3:** Implement. The gauge drawing:
  - strokes are 3×16 pt capsules with 4 pt gaps, in `text` when filled and as a 1 pt `muted` outline when empty;
  - over-cap strokes come after an 8 pt gap, in `danger`;
  - the count is Newsreader 40 pt in the strip and 15 pt when compact, with "/ cap" in `muted` (in `danger` when over).
- [ ] **Step 4:** Add gallery entries for the strip in all four states, the gauge at 2/3, 3/3, 4/3 and 5/12, both gauge styles, the keycap footer and the sidebar. Capture light and dark, plus the pt-BR strip.
- [ ] **Step 5:** Run `scripts/check.sh`. Expected: `==> check passed`.

### Task 5: List board and the Today rail
**Files:**
- `S/Screens/List/TaskRowCell.swift`, `TaskTable.swift`, `TaskListScreen.swift`, `ListChrome.swift` and `ListGallery.swift`;
- create `S/Screens/List/DayPlanRail.swift`;
- tests: `ListSidebarCaptureLayoutTests` and `ListScreenModelTests`.

**Consumes:** `ShellModel.nowStrip` (Task 3), `NowStripView` and `RibbonSelection` (Task 4), and `TaskListRow.due_label` from Task 2.

**Produces:**
- The List header shows `NowStripView` on every list filter.
- Rows (58 pt, two lines):
  - the ring on the left;
  - the title on line one;
  - `meta` on line two in `muted`;
  - a State column (84 pt): "Started" or blank;
  - a Due column (150 pt, right-aligned): `due_label`, toned by `due_tone` (Overdue = `danger` weight 500).
- A column-header row: "Task", "State" and "Due", 11 pt uppercase `muted`, with 0.06 em tracking. The strings are new i18n entries.
- `struct DayPlanRail: View { init(blocks: [BridgeRailBlock]) }`, shown only on the Today filter:
  - a 296 pt wide card, 12 pt radius, 1 pt `border`;
  - the header "Day plan · 5 Dec" (new i18n template);
  - per block: a 26 pt circle glyph with `initial` (an ink ring, with `mark` fill and `markText` when `is_current`), then `time_label` and `detail_label`;
  - the current block gets `RibbonSelection`.
  - It hides when the list area is narrower than 1100 pt.
  - Empty `blocks` shows "No blocks planned" muted, plus a "⌘2 Day" keycap.

**Steps:**
- [ ] **Step 1:** Write failing tests:
  - the Today layout at 1300 pt shows the rail, and at 900 pt hides it with all three columns kept;
  - the row height is 58;
  - the due cell for an overdue fixture reads "◷ From yesterday" with the overdue tone;
  - there is no priority text anywhere in the row.
- [ ] **Step 2:** Run the Swift tests. Expected: FAIL.
- [ ] **Step 3:** Implement in the CALayer renderer. Keep row reuse and per-row cost flat. Measure with `ListBench` before and after; the result goes in the report.
- [ ] **Step 4:** Add gallery captures: Today in light and dark with the rail, All tasks, the narrow-width Today, and the pt-BR Today.
- [ ] **Step 5:** Run `scripts/check.sh`. Expected: `==> check passed`.

### Task 6: Day in the card language
**Files:** `S/Screens/Day/DayScreen.swift`, `WeekStrip.swift`, `S/Shared/PlanningChrome.swift`, `DayGallery.swift`; tests in `DayTests.swift` and `DayFocusStructureTests.swift`.

**Produces:**
- **Blocks:** 12 pt radius cards on `surface` with a 1 pt `border`, and the kind stripe in the muted `kindColor`.
- **The current block:** `RibbonSelection` plus the kind-initial glyph with the `mark` fill.
- **The selected block:** the `selected` fill.
- **The week strip and the lanes** (Not planned, Held) use the same card radius and borders.
- **The header:** `ScreenHeader` with `wip` and no strip, so it shows the compact `TallyGauge` wired to `DayScreen.adjustWipCap`.

**Steps:**
- [ ] **Step 1:** Write failing tests:
  - the Day header contains a compact `TallyGauge` with `adjust` set;
  - the current block's accessibility label still names it as now;
  - each kind's glyph shows its initial.
- [ ] **Step 2:** Run the Swift tests. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Recapture every Day gallery state (day, empty, held, lane, past, pinned, preview, admin-selected) in light and dark.
- [ ] **Step 5:** Run `scripts/check.sh`. Expected: `==> check passed`.

### Task 7: Focus and Waiting with the strip
**Files:** `S/Screens/Focus/FocusScreen.swift`, `FocusGallery.swift`, `S/Screens/Waiting/WaitingScreen.swift`, `WaitingGallery.swift`; tests in `FocusTests` and `WaitingTests`.

**Produces:**
- Both screens' `ScreenHeader` gets `nowStrip`.
- `FocusNextPanel` drops its block heading line (and the "No block left today." line), keeping its task list and cursor.
- Selection uses `RibbonSelection`.
- Waiting rows show the new chase wording from Task 2.

**Steps:**
- [ ] **Step 1:** Write failing tests:
  - Focus's header has a strip;
  - `FocusNextPanel` no longer renders the block heading;
  - Waiting's header has a strip.
- [ ] **Step 2:** Run the tests. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Recapture the Focus and Waiting gallery states in light and dark.
- [ ] **Step 5:** Run `scripts/check.sh`. Expected: `==> check passed`.

### Task 8: Triage, Details, Management and Capture, plus the whole-app sweep
**Files:** the screens under `S/Screens/Triage/`, `Details/`, `Management/` and `Capture/`, and their galleries and tests.

**Produces:**
- **Triage:** the header shows a compact `TallyGauge` (read-only, so `adjust` is nil, as today) and uses `RibbonSelection` where it selects.
- **Details, Management and Capture:** the new tokens, with `RibbonSelection` on any selected list row, keycap footers and no layout changes.
- **A sweep over every gallery screen in both appearances:** remove the remaining old-only treatments (the full-height accent bar, sage, the alert glyph for overdue, bold danger text). Each removal is listed in the report.

**Steps:**
- [ ] **Step 1:** Write a failing source test, in `PolishTests`, that greps `S/` for the retired call sites:
  - `TaskRingLook.bar(` (now the ribbon);
  - the `"tabler:alert-circle"` glyph in the sidebar;
  - `weight: .bold` combined with `PaperInk.danger`.
  - It expects none.
- [ ] **Step 2:** Run it. Expected: FAIL while old sites remain.
- [ ] **Step 3:** Implement across the four screens and the sweep.
- [ ] **Step 4:** Recapture every gallery state, light and dark, into `scratchpad/tally-wayfinding/` for the final review.
- [ ] **Step 5:** Run `scripts/check.sh`. Expected: `==> check passed`.

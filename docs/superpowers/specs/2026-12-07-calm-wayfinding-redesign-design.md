# Calm Wayfinding redesign: design

Date: 2026-12-07. Status: draft for approval.
Sketches: `.impeccable/mocks/wayfinding-calm/` (`a-light.html`, `a-dark.html` and their PNGs are the approved reference; `index.html` compares them).
Product record: `PRODUCT.md`.

## Intent

The revamp round offered four directions. The user picked **Terminal Wayfinding** for its structure: a "now" strip, a started-count gauge, a list read like a departure board, and the day plan always in view. They asked for a different palette, "calmer and less stressful… a companion to help you out with your tasks… as un-aggressive as possible", keeping the **paper and ink, Moleskine-like** feel they chose before. They picked palette **A, Pencil & Cream**, and asked to **keep colour on the checkmark rings to show priority** instead of a priority column.

Why it matters: Tally is used all day by one person. The current app already has the paper and ink feel, but the loop (capture, triage, plan, work under the cap, finish or chase) is spread across screens. You only see the day plan on Day, and the WIP cap is a line of text. The wayfinding layout keeps *where am I in my day* and *how much have I started* in view on every screen, in a calm voice.

## Goals

1. A new palette, Pencil & Cream, in light and dark, replacing the PaperInk values. Selection becomes a soft ochre highlight with a tan ribbon on its left edge, replacing the sage accent.
2. A **Now strip** at the top of the main screens:
   - the current block, with kind, end time and minutes left;
   - the blocks still to come today, on a second line;
   - on the right, the started count, "2 / 3", with a small tally-mark gauge: filled strokes for started tasks, empty strokes for the remaining room under the cap.
3. A **List as a board** with columns for Task (ring, title, project and section), State and Due. There is no priority column: priority lives on the ring.
4. A **day-plan rail** on the right of Today: today's blocks, with the current one highlighted and ribboned.
5. **Calmer wording**, in Rust, for both en and pt-BR:
   - "From yesterday" for overdue, with a ◷ glyph;
   - "N late" for project counts;
   - "N to chase" for Waiting;
   - "done" for the ↵ key hint;
   - the Now strip's "until 11:00 · 47 min left" and "Then Reactive at 11:00 · Deep at 13:00".
6. **Keycaps** in the footer: each key in a small rounded box.
7. The same language on every screen: Day, Focus, Waiting, Triage, Details, Management and Capture all move to the new tokens, selection and ribbon, and are adjusted so none looks half-old.

## Non-goals

- No change to behaviour, keys, the undo model, data or the FFI's mutating commands. This is a visual and copy redesign.
- No new features beyond showing existing data in new places: the Now strip and the rail read data that the Day and Focus view models already compute.
- No font change. Keep the bundled Newsreader (titles) and Instrument Sans (UI). The Hind and New York faces in the sketches are stand-ins.
- No change to the icon or the app name.

## Anti-goals (failure even if it works)

- Anything that reads as alarm: signal yellow, heavy black rules, red badges, bold-red "Overdue".
- Colour as the only signal. Priority keeps its ring shapes (P1 double, P2 heavy, P3 normal, P4 thin), overdue keeps its glyph and wording, and started keeps its half-fill.
- A slower List. The 16 ms budget holds, and the strip and rail must not query per frame.
- Losing a test-enforced guarantee: `PaperInkContrastTests`, `TypeScaleTests` and the 11 pt floor.

## Constraints

- **Rust owns the rules and every string.** New labels (the strip's lines, "From yesterday", "N late", "N to chase", "done") are produced in `tally-viewmodel` i18n for en and pt-BR and cross UniFFI. Swift draws them.
- **Contrast:** text at least 4.5:1, indicators at least 3:1, on every surface they sit on, in both appearances, enforced by extending `PaperInkContrastTests`.
- **Native macOS feel:** the real traffic lights, the sidebar behaviour, menus, ⌘ digits and `?` help are unchanged.
- **The gallery** (TallyGallery) keeps a mock for every screen and state. New pieces (the strip, the rail, the keycaps) get gallery entries.
- The usual gate, `scripts/check.sh`, must pass.

## Palette (Pencil & Cream)

These are the approved values from the sketch, mapped onto the existing `PaperInk` roles. The builder may nudge a value only to meet a contrast floor, and records the change in `PaperInk.swift`.

| Role | Light | Dark | Notes |
|---|---|---|---|
| background (paper) | `#F6F1E7` | `#211F1B` | |
| panel (sidebar) | `#ECE5D6` | `#191815` | |
| surface (cards, fields) | `#FBF8F1` | `#2A2722` | builder's call: a step lighter than the paper, matching today's role |
| border / rule | `#E0D8C8` | `#34312B` | hairlines only |
| text (ink) | `#2F2C28` | `#ECE6DA` | |
| muted | `#625C52` | `#ABA397` | 4.5:1 on paper, panel and selected |
| selected (highlight) | `#F0E3BC` | `#3A3322` | rows, the Now strip, the current block |
| accent / ribbon | `#9C7238` | `#C79A5B` | indicators. The sketch's light `#B9894A` is only 2.4:1 on the highlight, so the light value is darkened to clear 3:1 (3.37 on the highlight) |
| mark (pills, the current block's glyph) | `#6E5F3E` (paper text on it) | `#D9C48F` (dark text on it) | |
| danger / late | `#97492F` | `#E39A82` | |
| priority 1 | `#9A4535` | `#DE7A63` | double ring |
| priority 2 | `#9C6E26` | `#DDB878` | heavy ring |
| priority 3 | `#45657D` | `#86ABC9` | normal ring |
| priority 4 | `#857D6E` | `#8F8679` | thin ring |

**Block kinds** (user's choice: muted earth tones, replacing today's green, violet and magenta in `PlanningChrome.kindColor`). One colour per kind keeps Day's lanes scannable, and the D/R/A initial stays the non-colour cue. Each clears 3:1 on paper, surface, panel and the highlight in both appearances:

| Kind | Light | Dark |
|---|---|---|
| Deep (sage) | `#5F7A5E` | `#9DB89A` |
| Reactive (clay) | `#A0603F` | `#D9977A` |
| Admin (dusky plum) | `#7D5A78` | `#C29BBC` |

In the List rail the kind glyphs stay monochrome as in the sketch: an ink ring, with a `mark` fill when current. The kind colours appear on Day, the week strip and Focus.

`hover`, `pressed`, `selectedBlock`, `link`, `dangerBackground` and `scrim` are re-derived by the builder from these, to the same rules their doc comments state today.

## Layout, by piece

### Shared: ScreenHeader and the Now strip

- `ScreenHeader` gains an optional Now strip above the title row. It is a rounded rectangle (12 pt radius) in `selected`:
  - **left, line one:** a "NOW" pill in `mark`, then the current block's text;
  - **left, line two:** the blocks still to come;
  - **right,** after a hairline divider: the "2 / 3" count in the serif face (the "/ 3" muted) and the tally gauge.
- Data comes from the existing current-block logic (`FocusBlock`: the block containing now, or the next block) plus the day timeline. A new Rust view-model struct (`NowStrip`) carries the two finished strings and the started and limit counts, refreshed on the existing recheck timer. Nothing is computed per frame.
- **Strip states.** A `NowStripState` enum in Rust carries the copy, with en and pt-BR for each. These are my calls, approved with this doc:
  - **Current:** a block contains now. "NOW" pill, then "Deep work · until 11:00 · 47 min left". Line two: "Then Reactive at 11:00 · Deep at 13:00".
  - **Between:** before the first block, or in a gap. "NEXT" pill in muted outline (not filled), then "Deep work · at 13:00 · in 25 min". Line two lists the rest.
  - **Day done:** blocks were planned but all are over. "Today's blocks are done", muted, with no pill.
  - **No plan:** no blocks today. "No blocks planned · ⌘2 to plan", muted.
  - The gauge shows in every state.
- **Shown on:** List (all lists), Focus and Waiting. **Not on:** Day, which shows the plan itself and so would repeat it; Triage, Details and Capture.
- The existing "N started · limit M" line in the header moves into the gauge. The header's right side keeps the open count.
- **Screens without a strip (Day, Triage)** show a compact gauge in the header in place of the text line: the count, then the strokes, with no strip.
- **The gauge carries the cap controls wherever it appears:** the right-click raise and lower menu, and the VoiceOver adjustable actions that `WipStatus` has today, so the cap can still be changed from Day.
- **Tally gauge drawing:**
  - one stroke per unit of the cap, up to 8 strokes;
  - above a cap of 8, the strokes are left out and only the count shows;
  - started tasks past the cap draw as extra strokes after a small gap, in `danger`, and the count's "/ 3" turns `danger`;
  - no badge, fill or bold, keeping with the no-alarm anti-goal;
  - the VoiceOver label says "4 started, limit 3, 1 over".

### Shared: selection and ribbon

- A selected row is `selected` fill, 10 pt corner radius, and a 3 pt `accent` ribbon on its left edge, inset. This replaces today's accent bar.
- The same treatment applies to the sidebar's current item, where the ribbon hangs off the sidebar's left edge, as in the sketch, and to Day's current block.

### Shared: KeyFooter keycaps

- Each key glyph sits in a rounded box with a 1 pt `border` stroke and a 5 pt radius, followed by its action word in muted. The existing drop ranks and the pinned "? keys" stay.

### List

- **Columns:** Task (ring, title, then a second line in muted), State ("Started" or blank), and Due (right-aligned). There is a small column-header row in uppercase muted 11 pt.
- **The second line** is today's `meta_line` minus the priority label, which the ring now carries. The hard deadline ("by Fri"), project, section, and for delegated tasks "→ person" and the chase wording all stay. No information is dropped.
- **Due column copy:** the List's Due column drops the "due " prefix ("Today", "Tomorrow", "Fri", "20 Nov") because the header says Due. A new List-only label function does this; Focus keeps `due_label` as is. A task with no due date shows a blank cell, not "No date".
- **Overdue wording:** "◷ From yesterday" for one day late, and "◷ From 20 Nov" (or the weekday, under a week) for older, in en and pt-BR. `DueTone::Overdue` draws `danger` at weight 500, never bold.
- **No priority column.** The ring carries priority: colour plus shape, with the half-fill for started and the dash for snoozed, exactly as `TaskRingLook` does today with the new colours.
- **The day-plan rail** appears only on Today:
  - it is 296 pt wide, a rounded bordered card, listing today's blocks;
  - each block has a circular glyph with its kind's initial (D, R or A), the time range and kind, and "Committed" or "Flexible" plus "now" or "next";
  - the current block is highlighted and ribboned;
  - it hides below a window-width threshold (builder's call, around 1100 pt) so the list keeps its room.
- **Row height:** about 58 pt, two lines. The builder keeps the existing `TaskTable` and `TaskRowCell` (CALayer) renderer and changes its drawing; it is not rewritten in SwiftUI.

### Sidebar

- New colours, the ribbon on the current item, and counts and ⌘ digits as today. The project late count reads "N late" in `danger` text weight 500. Waiting shows "N to chase".

### Day, Focus, Waiting, Triage, Details, Management and Capture

- All move to the new tokens, selection and ribbon, and keycap footer.
- **Day:** blocks become rounded cards. The current block is highlighted and ribboned, with the kind-initial glyph. The week strip and the lanes follow the same card language.
- **Focus:** gets the Now strip. `FocusNextPanel` drops its block heading line, which the strip now shows, and keeps its task list.
- **Waiting:** gets the Now strip.
- **Chase wording**, everywhere it appears (Waiting rows, row meta, Triage):
  - "chase 2 days overdue" becomes "to chase since Tue";
  - " · chase overdue" becomes " · to chase";
  - "chase today" stays.
  - The en and pt-BR tests are updated to match.
- **Triage, Details, Management and Capture:** recoloured, with selection and ribbon applied wherever they show a selected item. No layout change beyond that.
- The builder runs a visual pass over every gallery screen in both appearances and fixes anything that still uses old-only treatments: the heavy accent bar, sage, or the old "Overdue" styling.

### The companion note

The sketch showed an italic serif line at the foot of the rail ("One thing started is closer to done than three…"). It is **out of scope** for this pass: it would need real rules for what it says, and invented advice would break the "never decorative at the cost of speed" principle. It is left as a later idea.

## Approaches considered

1. **Shared pieces first, then every screen, in one branch (chosen).** Tokens, the strip, the ribbon, keycaps and the sidebar first, so every screen inherits them; then the List board and rail; then a pass over every other screen. One merge, with the whole app consistent at the end. The user said "your pick".
2. **List and shared pieces only:** faster, but Day and Focus would look like the old app under new colours.
3. **Two branches:** lets the user live with the List first, at the cost of a mixed look in between.

## Left to the builder

- The exact surface, hover and pressed values, within the contrast floors.
- The rail's hide threshold.
- The pt-BR wording of the new strings, in the existing glossary's voice.
- How the strip's recheck rides the existing `delay_until_recheck` timer.
- Gallery entries for the new pieces and states: strip with a plan, strip with no plan, rail with the current block, keycaps.

## Done means

- Every gallery screen, in light and dark, matches the sketch's language.
- `scripts/check.sh` passes, with the extended contrast tests covering every new pair.
- Both languages show the new copy.
- The app is rebuilt and installed from main, as after the critique rounds.

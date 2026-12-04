# Focus parity checklist

Spec: `crates/tally-app/src/ui/focus.rs`, `FocusViewModel` in
`crates/tally-viewmodel/src/view_model.rs`, `on_focus_key` in
`crates/tally-app/src/ui/task_list.rs`, `show_focus` / `show_focus_for` /
`handle_focus` / `app_text_editor_open` in `crates/tally-app/src/app.rs`, and
the tests `focus_isolates_the_selected_project_and_never_lists_other_work`,
`focus_takes_the_top_three_proposal_items_with_their_reasons`,
`focus_groups_planned_work_by_section_position`,
`focus_without_a_project_prompts_and_clears_project_data`,
`focus_clears_a_retained_project_when_it_is_archived_or_missing`,
`focus_picker_filters_moves_and_confirms_a_project`,
`focus_key_mapping_ignores_control_and_alt_chords`,
`focus_current_block_is_the_one_containing_now_or_the_next_today`,
`focus_refreshes_when_the_clock_crosses_a_block_boundary`,
`undo_is_ignored_while_the_focus_picker_filters`,
`overview_enter_opens_focus_for_the_selected_project`.

SwiftUI: `apps/macos/TallyUI/Sources/TallyUI/Screens/Focus/`.
Legend: [x] observed working; [ ] not yet, with the reason.

Observed on 2026-12-04 with `TALLY_GALLERY=focus swift run TallyGallery`
(and `TALLY_GALLERY_FOCUS=prompt`) in light and dark, keys posted as synthetic
CGEvents (p, k, ⌘Z, ⌫, ↓, ↵, a a a, esc), and `FocusTests` (10 tests). Data
rows are checked against the faithful mock; the Rust tests remain the
authority.

## Layout

- [x] Header with a project: label "Focus", title = project name; without one:
      label "No project selected", title "Focus". Right meta "WIP {n} / {cap}".
- [x] No project: centred prompt "Choose a project to focus on" (22pt serif,
      muted) and "Press p, or select a project in the list first." (12pt faint).
- [x] Body with a project: left column (Now / next card, Next priorities
      panel), right 300pt column of section cards; 20pt gap.
- [x] "Now / next" card: kind stripe (2×24pt), "HH:MM – HH:MM" in 18pt serif,
      meta "<Kind> · <Committed|Flexible>"; or "No block left today.".
- [x] "Next priorities": up to three items numbered 1–3 (14pt serif accent),
      title 13pt truncated, the planner explanation under it (11pt faint,
      indented 22pt) when not empty; empty: "Nothing proposed for this
      project today."; the panel scrolls past 280pt.
- [x] Section cards: section name (25pt bold serif) and task count (11pt
      faint); one truncated title per planned task (12.5pt); empty column:
      "No planned work yet."; the column scrolls.
- [x] Titles render through one local function (`focusTitle` in
      FocusScreen.swift), easy to swap for the List agent's shared
      inline-markdown view; until then `**bold**` shows its markers.
- [x] Footer hints: "p project · ↵ day · esc list"; with the picker open:
      "type filter · ↑↓ move · ↵ select · esc close".
- [x] Light and dark appearance (screenshots).

## Project picker

- [x] p opens a panel under the header (panel fill, bottom border, ≤240pt):
      "PROJECT" label and a filter field with an accent border showing the
      query, or "type to filter" when empty.
- [x] Rows: every active (unarchived) project sorted by case-folded name; the
      highlighted row is filled; rows scroll inside 180pt and the highlight is
      scrolled into view (`ScrollViewReader`; seen with 7 rows, which fit).
      Deliberate deviation: GPUI's `selected` fill is invisible on `panel` in
      light mode (#E9E2D2 on #E9E1D4), so light uses `surface`; dark keeps
      `selected`.
- [x] Typing filters by case-folded substring and resets the highlight to the
      top; Backspace removes one grapheme and resets the highlight.
- [x] ↑ / ↓ move the highlight, clamped (no wrap). j and k are typed text
      while the picker is open.
- [x] ↵ chooses the highlighted project, closes the picker and refreshes;
      with no matches ↵ does nothing.
- [x] No matches: "No active project matches.".
- [x] esc closes the picker only (stays on Focus).
- [x] The picker owns the keyboard: printable keys filter instead of firing
      shortcuts; Control/Option chords are ignored.
- [x] Undo/redo are gated while the picker filters. The screen publishes
      `focusPickerFiltering` as a focused scene value and
      `snapshot.pickerFiltering`; the shell's Undo/Redo items must disable on
      it. In the gallery a ⌘Z button bound to it stayed at "fired 0" for a
      synthetic ⌘Z while filtering and reached "fired 1" once the picker
      closed.

## Keys without the picker (`focus_key_for`)

- [x] p : open the picker.
- [x] ↵ : with a project, intent "open today's Day" (list filter unchanged);
      without one, nothing.
- [x] esc : intent "leave to the list".
- [x] Other letters do nothing; ⌘ chords pass through to menus.
- [x] Only ↑ / ↓ accept key repeat.

## Data (backend / Rust)

- [x] Never lists other work: next and sections only hold the focused
      project's tasks.
- [x] Next = first three proposal items for the project in day order
      (planned blocks first, then unplanned), with their explanations.
- [x] Sections ordered by section position (then name, id); unsectioned work
      last as "No section".
- [x] Current block = the block containing now, else the next block today.
- [x] A project archived between refreshes falls back to the prompt.
- [x] Opening Focus: the list's project filter wins; otherwise the last picker
      choice is kept.
- [ ] Drag a Next or section task onto the sidebar to refile
      (`draggable_task`). Rows are `.draggable` with the task ULID as text and
      a title preview; the shared drag payload type and the drop side belong
      to List/Shell (wave 2). Not observed: there is no drop target in the
      gallery.
- [ ] Refresh at block boundaries (`needs_refresh` on the 1 s wake). The
      shell's wake loop must call `FocusModel.refresh()`; wave 2.
- [ ] Explanations localized (`planning_explanation` in ui/day.rs). Swift
      shows `FocusItem.explanation` as given; the bridge must send it
      translated.

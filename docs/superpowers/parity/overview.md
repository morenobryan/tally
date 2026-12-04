# Overview parity checklist

Spec: `crates/tally-app/src/ui/overview.rs`, `OverviewViewModel` in
`crates/tally-viewmodel/src/view_model.rs`, `on_overview_key` in
`crates/tally-app/src/ui/task_list.rs`, `show_overview` / `handle_overview` in
`crates/tally-app/src/app.rs`, and the tests
`overview_counts_match_controller_data_and_hide_archived_projects`,
`overview_week_totals_equal_the_block_sums`,
`overview_selection_clamps_and_an_empty_table_selects_nothing`,
`overview_selection_is_by_project_id_and_survives_refresh`,
`overview_enter_opens_focus_for_the_selected_project`.

SwiftUI: `apps/macos/TallyUI/Sources/TallyUI/Screens/Overview/`.
Legend: [x] observed working; [ ] not yet, with the reason.

Observed on 2026-12-04 with `TALLY_GALLERY=overview swift run TallyGallery`
(and `TALLY_GALLERY_OVERVIEW=empty`) in light and dark, keys posted as
synthetic CGEvents (15× j, k, ↵, esc), and `OverviewTests` (7 tests). Data
rows are checked against the faithful mock; the Rust tests remain the
authority.

## Layout

- [x] Header: label "All projects", title "Overview", right meta
      "WIP {n} / {cap}".
- [x] Summary line: "THIS WEEK" + "{c} min committed · {f} min flexible ·
      {n} block(s)" and "UNSCHEDULED" + count, 12pt text colour.
- [x] Table header (9.5pt faint, uppercase, bottom border): PROJECT (flex),
      OPEN (56pt), OVERDUE (64pt), WAITING (100pt).
- [x] Rows 38pt, 5pt corners, 12.5pt: name truncated (selected-text colour
      when selected), open (muted), overdue (danger when > 0, else faint),
      waiting (text when > 0, else faint).
- [ ] Selected row: `selected` fill (observed); other rows: `hover` fill
      under the pointer (implemented with `.onHover`, not observed: the
      driver posts only keys).
- [x] Empty: "No active projects." (12pt muted).
- [x] The table scrolls; moving the selection scrolls it into view.
- [x] Footer hints "j k project · ↵ focus · esc list · read-only".
- [x] Light and dark appearance (screenshots).
- [x] Read-only: rows have no click or context-menu actions (as in GPUI).

## Keys (`overview_key_for`)

- [x] j / ↓ : next project, clamped at the last row.
- [x] k / ↑ : previous project, clamped at the first row.
- [x] ↵ : intent "open Focus for the selected project"; nothing with an empty
      table.
- [x] esc : intent "leave to the list".
- [x] Control/Option chords ignored; ⌘ chords pass through to menus.
- [x] Only j/k/↑/↓ accept key repeat.

## Data (backend / Rust)

- [x] Rows = active projects sorted by case-folded name, then id; archived
      projects hidden.
- [x] Open = non-terminal unsnoozed tasks; overdue = due or deadline before
      today; waiting = state Waiting.
- [x] Selection is stored by project id: it survives a refresh that keeps the
      project and falls back to the first row otherwise; an empty table
      selects nothing.
- [x] Week totals: committed and flexible minutes and the block count for
      Monday–Sunday of today's week; unscheduled = active tasks with no block.
- [ ] PT-BR plural rule for "{} block(s)" (0 singular in PT-BR). Swift picks
      the singular only for 1 until the bridge exposes a plural helper.

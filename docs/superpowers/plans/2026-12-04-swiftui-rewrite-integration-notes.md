# SwiftUI rewrite: integration notes for waves 2–3

Collected from the wave-1 agent reports. The bridge agent (wave 2) and the
integration agents (wave 3) work through this list.

## Day (`Screens/Day/`, merged a101b72)
- FFI over `DayViewModel`: `open(date)`, `refresh`, `handle(DayKey)`,
  `resolve_held`, notice setter; snapshot with every `DaySnapshot` field;
  strings arrive translated.
- `dateLabel` from `tally_platform::locale::format_date_full`.
- Move `planning_explanation` out of `tally-app/src/ui/day.rs` into Rust
  (tally-viewmodel or tally-shell), localised.
- Shell orchestration: `show_day_at` startup template notice, midnight reopen
  when following today, held expiry, `Leave` returns to the list.
- Titles: swap local `dayTitle(_:spans:)` for the shared markdown view.
- Drag payload placeholder `tally-task:<id>`; unify with the shared drag type.
- Re-verify every parity item against Rust (mock planner is simplified).

## Calendar, Focus, Overview (merged b559fd2)
- Adapters: `CalendarViewModel` handle/refresh/follow_today; `FocusViewModel`
  show/refresh/handle; `OverviewViewModel` refresh/move_selection; WIP numbers.
- Shell navigation applies intents: `show_day_at(date)` (pinned when not
  today), `show_day()`, `show_focus_for(project)` (list's project filter wins
  over last choice), `show_list()`.
- Wakes: Calendar refresh at midnight and after edits; Focus when
  `needs_refresh(now, today)`; expose it or drive it from the shell.
- Localised `planning_explanation` (shared with Day), plural helper `tn`
  (PT-BR treats 0 as singular), `weekday_short` following the app language.
- Shell disables Undo/Redo while `focusPickerFiltering` (published as a
  focused scene value).
- Shared task drag payload + sidebar drop side (also Day, List).
- Unify `CalendarBlockKind`/`CalendarFlexibility` with Day's equivalents.
- Titles: swap `focusTitle(_:size:)` for the shared markdown view.

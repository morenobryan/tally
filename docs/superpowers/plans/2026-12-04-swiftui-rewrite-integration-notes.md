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

# Calendar parity checklist

Spec: `crates/tally-app/src/ui/calendar.rs`, `CalendarViewModel` in
`crates/tally-viewmodel/src/view_model.rs`, `on_calendar_key` in
`crates/tally-app/src/ui/task_list.rs`, `show_calendar` / `handle_calendar` in
`crates/tally-app/src/app.rs`, and the tests
`calendar_counts_match_the_blocks_and_open_tasks_due_that_day`,
`calendar_enter_opens_the_selected_date_and_t_returns_to_today`,
`calendar_follows_today_across_a_monday_boundary`,
`calendar_wake_refreshes_stale_counts`.

SwiftUI: `apps/macos/TallyUI/Sources/TallyUI/Screens/Calendar/`.
Legend: [x] observed working (gallery run, screenshot, synthetic key or
`swift test`); [ ] not yet, with the reason.

Observed on 2026-12-04 with `TALLY_GALLERY=calendar swift run TallyGallery`
in light and dark, keys posted as synthetic CGEvents (j j l ↵, h k t esc), and
`CalendarTests` (8 tests). Data rows are checked against the faithful mock;
the Rust tests remain the authority for the real counts.

## Layout

- [x] Header: uppercase label "<week start> – <week end>" (short dates) above
      the 38pt bold serif title "Calendar"; right-aligned meta
      "read-only · move blocks in Day".
- [x] Seven equal columns, Monday through Sunday, 10pt gaps, 24pt gutters.
- [x] Column header: uppercase short weekday (9.5pt, muted) and the month-day
      ("Dec 3") in 19pt serif; today's month-day in text colour, others muted.
- [x] Today's column shows a 5pt accent dot beside the weekday.
- [x] Selected column: accent border and `selected` fill; others border colour
      and `surface` fill; 8pt corners.
- [x] Block bars: 2×16pt kind stripe (Deep accent, Reactive priority-2, Admin
      faint) and the start time `HH:MM` (10.5pt muted) on a `hover` fill, 4pt
      corners; the bar list scrolls inside the column.
- [x] Empty day: "No blocks" (11pt faint).
- [x] Column footer: "{n} open" (text colour when n > 0, faint at 0) and
      "{n} block(s)" (faint), 10pt, above a top border.
- [x] Screen footer: hints "h l week · j k day · ↵ open day · t today ·
      esc list · read-only" (11pt faint) above a top border.
- [x] Light and dark appearance (screenshots).
- [x] Read-only: no drag, drop, click-to-edit or context menu.

## Keys (`calendar_key_for`)

- [x] h / ← : previous week, keeping the weekday (stops following today).
- [x] l / → : next week, keeping the weekday.
- [x] j / ↓ : next day, clamped to Sunday of the shown week.
- [x] k / ↑ : previous day, clamped to Monday of the shown week.
- [x] t : back to today's week with today selected (following again).
- [x] ↵ : intent "open Day at the selected date" (the shell opens Day pinned
      to that date).
- [x] esc : intent "leave to the list".
- [x] Control or Option chords are not calendar keys.
- [x] Only movement keys accept key repeat; a held ↵ / esc / t fires once.
- [x] ⌘ chords pass through to menus (⌘1…⌘7, ⌘Z). Deliberate deviation: GPUI
      matched `h`/`l` even with ⌘ held, but AppKit menus took ⌘H first anyway.

## Data and refresh (backend / Rust)

- [x] Opening the calendar anchors to today's week and selects today
      (`show` → `follow_today` + refresh).
- [x] A moved week stays put across refreshes; a following week re-anchors to
      today's Monday.
- [x] Counts: blocks on the date; open (non-terminal, not snoozed) tasks due
      that date.
- [x] Day movement only changes the selection (no rebuild); week movement and
      `t` rebuild the week.
- [ ] Wake refresh at midnight and after edits elsewhere. The shell's wake
      loop calls `CalendarModel.refresh()`; it needs the bridge (wave 2). The
      mock reproduces the re-anchoring (`testFollowingWeekReanchorsAcrossMonday`).
- [ ] Weekday names follow the app language (Rust `weekday_short`). Swift
      formats them with the system locale for now; wave 2 should take the
      label from the bridge or the translator.
- [ ] PT-BR plural rule for "{} block(s)" (Rust `tn`, where 0 is singular).
      Swift picks the singular only for 1 (`CalendarChrome.plural`) until the
      bridge exposes a plural helper.

# Calendar events on the Day screen

Date: 2026-12-08
Status: approved
Mockup: `.superpowers/brainstorm/77696-1796748669/content/calendar-day.html` in
the main checkout (approved; not committed, as `.superpowers/` is ignored)

## Intent

The user plans the day in blocks, but meetings live in his calendar. Today he has
to hold both in his head to see that a 3-hour Deep block is really two hours
of deep work around a standup. This feature puts calendar events on the Day
screen, next to the blocks they interrupt, so the plan and the calendar read
as one day.

It is display only. Events never change blocks, the planner or the calendar.

## Goals

- Show the events of the opened day on the Day screen, placed inside the
  blocks they overlap, or between blocks when they overlap none.
- Let the user choose which calendars appear, and whether all-day events and
  events they declined appear.
- Work with every account macOS Calendar knows (Google, iCloud, Exchange)
  without a sign-in of Tally's own.

## Non-goals

- The planner does not see events. Block usage ("90 of 150 min") counts tasks
  only. (A planner that subtracts meeting time is a possible later feature.)
- Tally never writes to a calendar: no creating, moving or responding to events.
- Events do not become blocks.
- The MCP `day_plan` tool does not return events.
- The Today screen's Day plan rail (`DayPlanRail.swift`) does not show events.
- The week strip does not change.

## Anti-goals

- A plan that looks different because of a calendar the user did not choose.
  Everything is opt-in.
- Calendar data in the vault. Event titles are read live and held in memory
  only; the vault stores only the user's choices.
- Breaking the 16 ms budget: no EventKit query on a key press or a frame.
- Warnings or nags when calendar access is refused.

## Constraints

- Rust core first: placement, filtering, labels and every string are computed
  in Rust and cross the UniFFI bridge. Swift reads EventKit and draws.
- Every new string exists in English and pt-BR (`tally-viewmodel` i18n).
- Contrast and type rules (`PaperInkContrastTests`, `TypeScaleTests`) hold
  for the new rows: text at least 4.5:1, indicators 3:1, 11 pt floor, no
  meaning by colour alone.
- Minimum system is macOS 14 (`scripts/package.sh`), which has
  `EKEventStore.requestFullAccessToEvents`.
- The app is not sandboxed and is signed with a stable self-signed identity,
  so a granted calendar permission survives rebuilds.

## Approaches considered

- **A. Swift reads, Rust places (chosen).** A Swift adapter reads EventKit and
  hands the core a plain list of events. The Rust view model filters, places
  and labels them. Keeps the Rust-first rule and lets the overlap cases be unit
  tested without a calendar.
- **B. All in Swift.** The adapter merges events into the Day snapshot itself.
  Quicker, but breaks the Rust-first rule, tests the logic only through the UI,
  and puts pt-BR strings outside the core.
- **C. Rust reads EventKit** through Objective-C bindings in `tally-platform`.
  The permission prompt, change notifications and completion handlers are
  awkward from Rust, and it adds a dependency for no gain over A.

The user picked A.

## Design

### What the user sees (decided with the user)

Day screen (see the mockup):

- An event that overlaps a block is a row inside that block's card, in time
  order among the task rows. Its row shows a clock mark, the time range
  (`10:00–10:30`), the title, and on the right the calendar's colour dot and
  name.
- The time range is always the event's real start and end, never clipped to
  the block or the day (my call). When an end or start falls on another day,
  that side gets the short weekday (`Mon 23:00–00:30`).
- An event shows in every block it overlaps. In each one it gets a note (my
  call): "continued" when it started before the block, "continues after" when
  it ends after the block, and both, joined by " · ", when both are true.
- The calendar's colour dot is decoration. The calendar name next to it
  carries the meaning, so the dot is exempt from the 3:1 indicator rule and is
  drawn in the calendar's own colour, unadjusted (my call). The same goes for
  the dots in the Settings window.
- An event that overlaps no block is its own row between the cards, at its
  time order, drawn on a dashed line in the gutter.
- On a day with no blocks, the empty message and "Add a block" stay as they
  are, and the day's events are listed under them as gap rows, in time order
  (decided with the user).
- All-day events, when shown, are one line under the day header:
  `ALL DAY  Ana's birthday · Release freeze`.
- Event rows cannot be selected, dragged, planned or completed. The arrow keys
  skip them. Footer key hints do not change.
- Past and future days show their events too.

Settings window (new, ⌘,):

- A standard SwiftUI `Settings` scene with one section, Calendar.
- One checkbox per calendar, grouped by account (source title), each with its
  colour dot. A calendar Tally has not seen before starts unchecked and shows
  "New" until the window is next opened.
- Two switches: "Show all-day events" and "Show events I declined". Both start
  off.
- Before access is decided: a short explanation and "Allow calendar access…".
  After a refusal: one line pointing to System Settings › Privacy & Security ›
  Calendars and a button that opens that pane. The Day screen never shows a
  warning.

### Where each part lives

**Swift, `apps/macos/App`**

- `Core/CalendarSource.swift` (new): owns one `EKEventStore`.
  - `authorizationStatus` and `requestAccess()` (`requestFullAccessToEvents`).
  - `calendars()`: id (`calendarIdentifier`), title, account title
    (`source.title`), colour as sRGB hex.
  - `events(from:to:)`: one `predicateForEvents` query across all event
    calendars, mapped to the bridge's `CalendarEventInput`.
  - Declined: the attendee with `isCurrentUser` has `participantStatus ==
    .declined`. Events with no attendees are never declined.
  - Observes `EKEventStoreChanged` and calls back so the adapter can refetch.
- `Adapters/DayAdapter.swift`: when a day opens or the store changes, fetch
  the opened date's events off the main thread, then hand them to the bridge
  on the main thread and repaint. Refetch is debounced (my call: 300 ms) since
  `EKEventStoreChanged` fires in bursts during sync.
- `TallyApp.swift`: add a `Settings { CalendarSettingsView(...) }` scene.
  Its view lives in `TallyUI` with a mock backend for the gallery, like the
  other screens.
- `scripts/package.sh`: add `NSCalendarsFullAccessUsageDescription` (and
  `NSCalendarsUsageDescription` for older checks) to the Info.plist, with the
  text: "Tally shows events from your calendars next to your day's blocks. It
  never changes them."

**Rust, `tally-core`**

- `calendar_events.rs` (new; `calendar.rs` already means working-day
  arithmetic):
  - `CalendarEvent { calendar_id, title, start: Timestamp, end: Timestamp,
    all_day: bool, declined: bool }`.
  - `CalendarPrefs { enabled: BTreeSet<String>, known: BTreeSet<String>,
    show_all_day: bool, show_declined: bool }` with parse and serialise to the
    settings table.
  - `place(events, blocks, date, zone) -> DayEvents`: a pure function.
    Converts instants to minutes from local midnight on `date` with the
    clock's `TimeZone`, clamps events that start before midnight or end after
    it to the day, drops zero-length results, and assigns each timed event to
    every block it overlaps (half-open ranges: an event ending at 10:00 does
    not overlap a block starting at 10:00). Events that overlap no block go to
    the gaps list. All-day events go to their own list.
- One settings key, `calendar_prefs`, holding the prefs as JSON:
  `{ "enabled": [ { "id", "account", "title" } ], "known": [...],
  "show_all_day": bool, "show_declined": bool }`. A missing or unreadable
  value means everything off. It is written by a new controller command,
  `Command::SetCalendarPrefs`, through `TaskSink::set_setting` like the WIP
  cap, so each change is one write and one audit event. (Revised while
  planning: four keys would have meant four audit events per change.)
- A calendar matches a stored entry by id first, then by account plus title
  (my call). Some accounts (Exchange, a re-added Google account) hand out new
  ids after a resync. Without the fallback, a calendar the user turned on
  would come back unchecked and marked "New", and its events would vanish
  quietly. When the fallback matches, the stored id is updated.
- My call: changing these preferences does not add an undo entry. They are app
  preferences changed in a Settings window, not plan data, and macOS settings
  windows do not undo. Each write still records its audit event, as the WIP cap
  does.

**Rust, `tally-viewmodel`**

- `DayViewModel` gains an in-memory `calendar_events: Vec<CalendarEvent>` for
  the opened date and the cached prefs. `refresh` filters by prefs and calls
  `place`.
- `DayBlockRow` keeps `items` as task rows only and gains `events:
  Vec<BlockEvent { before_item: u16, row: DayEventRow }>`. `before_item` is
  the index in `items` the event is drawn before (`items.len()` means after
  the last task); Swift interleaves the two lists by it. (Revised while
  planning: about 15 call sites read `items` as tasks, so a mixed enum would
  have touched all of them for no benefit.) An event goes before the first task
  row whose computed start is at or after the event's start (so an event and a
  task starting at the same minute show the event first, as in the mockup).
  Because blocks do not schedule tasks to minutes, a task's "start" is the
  block start plus the minutes of the task rows before it, counting proposed
  rows too, since they are drawn in the same list (my call).
- `DayEventRow { time_label, title, calendar_name, calendar_color, note }`
  where `note` is `""`, "continues after" or "continued".
- `DayTimeline` gains `gap_events: Vec<(after_block: Option<BlockId>,
  DayEventRow)>` and `all_day: Vec<String>` (titles).
- Cursor movement (`day_key_for`, selection in `refresh`) only ever lands on
  task rows; event rows are skipped by construction since they carry no task id.
- New strings: "All day", "continues after", "continued", the Settings labels,
  the access copy. pt-BR: "Dia todo", "continua depois", "continuação", etc.
  (final pt-BR wording is the builder's, reviewed in the PR).

**Rust, `tally-shell`**

- `Shell::set_day_calendar_events(date, events)` stores the events on the Day
  view model and refreshes it; a date other than the open one is ignored.
  Startup reads `calendar_prefs` into the controller seed, as it does the WIP
  cap. Task-only logic (cursor, drag, plan, unplan) is unchanged, since
  `items` still holds only tasks.

**Rust, `tally-ffi`**

- `CalendarEventInput` record (epoch seconds for start and end) and
  `CalendarInfo` record (id, title, account, colour).
- `DayBridge::day_set_calendar_events(date, events) -> DaySnapshot`. Events
  for a date other than the opened one are ignored (the user moved on before
  the fetch returned).
- `calendar_settings(calendars: Vec<CalendarInfo>) -> CalendarSettingsSnapshot`
  (groups, checked state, "New" flags, the two switches) and
  `calendar_set_enabled(id, on)`, `calendar_set_show_all_day(on)`,
  `calendar_set_show_declined(on)`. Opening the window records every listed id
  as known.
- `DaySnapshot`'s block items and new gap/all-day fields mirror the view model;
  `DayModels.swift` mirrors them field for field as today.

### Performance

EventKit is queried only on day open and on store change, off the main thread.
`place` runs inside `refresh`, which already runs once per change; a day has
tens of events at most. Rendering copies cached rows, as today.

### Testing

- `tally-core`: unit tests for `place`: inside one block, across two blocks,
  in a gap, touching edges (half-open), starting the previous day, ending the
  next day, a DST day, zero-length, all-day. Prefs parse/serialise round trip
  and missing keys meaning "all off".
- `tally-viewmodel`: event rows ordered among task rows; disabled calendar,
  declined and all-day filtering; cursor skips event rows; strings in both
  languages.
- `tally-ffi`: snapshot carries event rows; stale date ignored.
- `TallyUI`: gallery states for the Day screen with events (light and dark) and
  the Settings window in its three states; contrast and type-scale tests cover
  the new rows.
- Manual: grant access in the packaged app, check a real Google calendar.

## Left to the builder

- Exact SwiftUI structure of the event row and gap row, within the mockup.
- Final pt-BR wording.
- Whether "New" clears on window close or next open, as long as it is visible
  the first time a calendar appears.
- How `CalendarSource` is injected for tests (protocol plus mock is expected).

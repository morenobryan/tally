# Soak: latency and memory under constant interaction

Two measurements of large lists under sustained use: a Rust soak through the
bridge the app calls, and the release app driven by its autopilot. Neither
is part of `check.sh`; they are measurements, not gates. The target is every
interaction under 100 ms and memory that levels off instead of growing.

## The fixture

`TALLY_DEV_SEED_HISTORY=1` (or `seed::seed_vault_with(dir, n, true)`) seeds a
lived-in vault instead of the plain open-task fixture: `n` tasks over two
years, about 78% done and 3% dropped, the rest open (inbox, delegated, due
dates, deadlines, a few snoozed or started, 5% repeating), 15% with markdown
notes, and four blocks on every weekday from 60 days back to 14 ahead, with
the open dated tasks planned into them. At 10,000 tasks the All list shows
about 1,700 open rows; at 50,000, about 8,800.

## Rust soak

```sh
cargo test --release -p tally-ffi -- --ignored --nocapture --exact soak_tests::soak_at_1k
cargo test --release -p tally-ffi -- --ignored --nocapture --exact soak_tests::soak_at_10k
cargo test --release -p tally-ffi -- --ignored --nocapture --exact soak_tests::soak_at_50k
```

Run one size per process (the footprint is the whole process's).
`TALLY_SOAK_OPS=30000` makes a soak longer than its default 6,000
interactions.

Each interaction is the call sequence the Swift app makes for it, intent
then the snapshots it re-reads (`crates/tally-ffi/src/soak_tests.rs` names
each one), timed end to end across the worker hop. A round browses and
filters the list, opens details and saves a title and notes edit, completes
(begin, then finish), undoes and redoes, snoozes, starts, sets priorities,
types a search a character at a time and clears it, plans into a block,
captures from the composer and the panel, visits Day (blocks, tasks, other
dates), Focus, Waiting and Triage, and runs the wake tick. The client keeps
the row-table mirror `ListAdapter.swift` keeps, so the mirror's growth shows
too. The footprint (`footprint(1)`, the `phys_footprint` Activity Monitor
shows) is sampled every 500 interactions.

### Latency (ms, 6,000 interactions, release, Mac14,2)

p50 / p99 / max for each interaction, from one run per size on a quiet
machine:

| interaction | 1k | 10k | 50k |
|---|---|---|---|
| list j/k | 0.03 / 0.09 / 0.2 | 0.01 / 0.04 / 0.1 | 0.01 / 0.15 / 0.5 |
| list sidebar filter | 0.25 / 0.8 / 1.0 | 0.54 / 1.3 / 2.1 | 3.4 / 7.8 / 11.9 |
| search keystroke | 0.08 / 0.3 / 0.4 | 0.10 / 0.6 / 0.7 | 0.44 / 2.9 / 3.9 |
| details open | 0.04 / 0.1 / 0.1 | 0.02 / 0.03 / 0.03 | 0.02 / 0.03 / 0.04 |
| details save + close | 6.5 / 9.5 / 9.5 | 6.4 / 10.9 / 14.3 | 8.9 / 11.9 / 12.4 |
| complete (finish) | 6.5 / 21 / 23 | 6.3 / 18.5 / 20.9 | 8.5 / 15.4 / 20.7 |
| undo | 3.4 / 8.9 / 10.3 | 3.1 / 6.2 / 9.2 | 5.5 / 9.0 / 19.2 |
| snooze | 6.0 / 11.1 / 11.3 | 6.0 / 7.1 / 13.4 | 8.6 / 18.9 / 21.6 |
| start | 6.0 / 9.3 / 10.9 | 6.0 / 16.0 / 16.1 | 9.0 / 20.8 / 21.4 |
| priority | 6.0 / 9.1 / 10.2 | 6.0 / 9.0 / 9.0 | 8.5 / 15.0 / 22.1 |
| plan into block | 5.6 / 13.4 / 13.4 | 6.3 / 15.6 / 15.6 | 8.9 / 11.9 / 12.6 |
| capture (composer) | 6.6 / 9.1 / 9.1 | 6.1 / 16.0 / 16.0 | 8.5 / 11.2 / 11.2 |
| screen to Day | 1.2 / 2.6 / 2.6 | 4.0 / 4.6 / 4.6 | 20.7 / 23.1 / 23.7 |
| Day ←/→ (another date) | 0.8 / 2.2 / 2.2 | 3.5 / 4.2 / 4.3 | 20.2 / 22.0 / 23.6 |
| screen to Focus | 0.5 / 1.2 / 1.5 | 2.1 / 2.2 / 2.2 | 12.3 / 13.3 / 14.1 |
| screen to List / Waiting | 0.2 / 0.6 / 0.8 | 0.4 / 0.9 / 0.9 | 2.4–3.0 / 5.7 / 5.8 |
| triage key | 6.1 / 11.1 / 14.0 | 6.0 / 14.4 / 15.3 | 6.6 / 17.3 / 18.6 |
| wake tick | 0.01 / 0.04 / 0.06 | 0.00 / 0.01 / 0.01 | 0.01 / 0.02 / 0.03 |

No interaction reaches 100 ms in Rust at any size. Writes cost 5–10 ms, most
of it the SQLCipher commit. Day and Focus scale with the open tasks (the
planner scores every one): about 20 ms per date at 50k. With other builds
loading the machine (load average above 15) the same runs showed maxima up
to 85 ms at 10k and 300 ms at 50k, all from CPU contention.

### Memory (footprint MiB)

"The fix" is `fix(ffi): keep each task's slot` (branch
`fix/list-slot-reuse`), which landed separately.

| | 1k | 10k | 50k |
|---|---:|---:|---:|
| after seeding, before opening | 4.7 | 13 | 25 |
| after open and first snapshots | 7.1 | 26 | 77 |
| after 6,000 interactions, before the fix | 12 | 40–43 | 122–136 |
| row-table slots after 6,000, before the fix | 2,484 | 18,964 | 97,382 |
| after 6,000 interactions, with the fix | 11 | 30 | 88–109 |
| row-table slots after 6,000, with the fix | 223 | 1,768 | 8,837 |

Before the fix the list's row table (Rust `ListBridge::slots` and its Swift
mirror in `ListAdapter`) only grew: every changed row took a new slot, and
switching between a project and any other view changes every one of the
project's rows (a project view drops the project from the meta line). With
each task keeping its slot, the table holds one row per task the list has
shown. With the fix the footprint rises once, as the first visit to All
fills the table (76 → 103–107 MiB at 50k), then stays flat; a
30,000-interaction soak at 10k stays at 26–33 MiB, the table growing only by
the tasks the soak captured.

## The app

```sh
scripts/build-ffi.sh
swift build -c release --package-path apps/macos/App
scripts/perf-soak-app.sh 10k 10000 25
```

The script opens a throwaway history vault in `build/v<label>` (never the
real vault), runs the list autopilot (`TALLY_LIST_KEYS`, see
`ListBench.swift`) for the given rounds of about 88 timed steps each
(~6.5 minutes for 25), samples `footprint` every 10 s, and runs `vmmap
--summary` and `leaks` at the end. Each step is timed on the main thread
from the key's dispatch (or a `do:` action's call) to the end of that
run-loop turn, so it includes Rust, the snapshot conversion, SwiftUI's
update, layout and the Core Animation commit. Posted ⌘ keys do not reach
SwiftUI's menus, so screen switches, filters and undo are `do:` steps that
call what the menu items call. `TALLY_REDUCE_MOTION=1` makes ↵ complete at
once, so the completion's commit is timed with its key.

### Results at 10k tasks (2,200 timed steps)

"After" has the three fixes from the same pass: the row-table slots
(`fix/list-slot-reuse`), the details editor leak
(`fix/details-editor-leak`) and the lazy Not planned lane
(`fix/day-unplanned-lazy`).

| | before | after |
|---|---|---|
| all steps p50 / p95 / p99 / max (ms) | 2.2 / 149 / 770 / 1,448 | 1.7 / 69 / 101 / 442 |
| steps over 100 ms | 137 | 25 |
| show Day p50 / max | 1,267 / 1,448 | 98 / 442 |
| Day ←/→ p50 | 396–507 | 49–50 |
| show Focus p50 | 766 | 37 |
| footprint over the run | 76 MB → 176–468 MB, swinging | 79 → 84 MB, flat |
| leaks at the end | 25 details editors (one per open), ~3.8 KB each | none from Tally objects |

List keys stay at 1–2 ms p50 and under 70 ms p99 (j/k 12 ms p50 where the
key lands on Day). Filters, undo and redo, Triage and Waiting run 20–80 ms
p50, nearly all of it SwiftUI redrawing the window after the snapshot.

At 50k (8,800 list rows, 1,311 steps, after the fixes): all steps p50 1.8,
p95 97, p99 174 ms; footprint 123 → 141 MB and flat after the first minute.
Showing Day takes 179 ms p50 and Day ←/→ 98 ms p50: every Day snapshot
carries the whole Not planned lane (one item per unplanned open task, about
8,800 here) across the bridge and through `ForEach`.

### What stays over 100 ms

- **Showing Day**, about 100–115 ms p50 whatever the vault size (it is the
  same at 1k): the shell swaps screens, so each visit builds the Day screen
  and its model (a new `DayAdapter` reading a snapshot) from scratch. Keeping
  the Day screen's model across visits, as the list keeps its own, is the
  next step.
- **At 50k, Day ←/→ and showing Day** add the Not planned lane's size on top.
  Sending the lane in pages, or only its count and visible window, would cap
  it.
- Occasional single steps of 100–190 ms on filters and Triage, all in
  SwiftUI's window update.

`leaks` still reports one or two untyped blocks (544 KB, and 2 MB at 50k)
with no Swift or Objective-C type; their count does not grow with the run.

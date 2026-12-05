# Tally v0 — manual QA checklist

> **Build note (2026-12-05, SwiftUI rewrite).** This checklist is the record for
> its slice and was written for the GPUI app, which is gone. To repeat an item
> today: build with `scripts/package.sh` and run
> `"build/Tally.app/Contents/MacOS/Tally"` from Terminal (in place of
> `cargo build --locked --release -p tally-app` and `./target/release/tally-app`);
> add `TALLY_DEV_VAULT_DIR=$(mktemp -d)` for throwaway data. The startup phase
> line is now printed on every launch as
> `tally: startup: vault … · key … · open … · index … · template … · view model …`;
> `TALLY_TRACE=1` no longer adds a phase line, and the `gpui_*`, `list_window`,
> `capture_setup` and `render_entry` fields no longer exist. Tests named under
> `tally-app` now live in `tally-shell`, `tally-ffi`, or the Swift test target,
> or were retired with the GPUI views.

This is the acceptance pass for the v0 fast list. It is a document, not a test
suite: every item below is done once, by a person, on a real Mac, against a
release build. Unit and property tests already cover the domain; this pass is
about the seams a test cannot reach — keychain, IME, the window server, focus,
and wall-clock time.

Record the machine and the build first:

- macOS version and model:
- Display / refresh rate:
- Date, time zone, and whether DST is in effect:
- Commit / build (`git rev-parse HEAD`, `cargo build --locked --release -p tally-app`):
- Input sources enabled:

## Safety and setup

- [ ] Use a **disposable macOS account or VM**, synthetic data only, with a
      separate login Keychain containing no real entries. This is mandatory
      for destructive, recovery, and clock-dependent checks. A scratch
      `HOME` does not isolate the Keychain. Never change the host clock,
      host system settings, or any real database or Keychain item. Use `TZ`
      per process, natural elapsed time, or a fixed-clock test for time cases.
      If isolation is unavailable, mark the corresponding check **blocked**.
- [ ] Build the release binary and run it from Terminal so stderr is visible:
      `cargo build --locked --release -p tally-app`.
- [ ] Verify the list contains only throwaway tasks and that the
      `dev.tally` / `db-key` item belongs to the disposable account/VM.
- [ ] Confirm the hotkey (`⌥Space`) is free, or note the competing app.
- [ ] Before making or restoring a file backup, quit every Tally instance for
      the vault and wait for exit. Preserve the encrypted DB with any remaining
      sidecars and its matching restorable Keychain item. Never copy just
      `tally.db` out of a running vault and assume the WAL is disposable.

## 1. Launch-to-interactive release acceptance

**Status: accepted by the owner by direct observation (2026-11-30); the filmed
protocol below has not been run.** Launching the release build showed the list on
screen and it responded to input. This is an owner acceptance, not a measured
bound.
The release target is **<200 ms from external launch to a visible task list
that has visibly responded to input**, revised from 100 ms on 2026-11-30. Do
not use a trace line or a window server entry as proof of pixels or input
readiness.

**Measured context (2026-11-30, Mac14,2, macOS 27.2.1, release fixture
probe):** five matched warm pairs measured no material warm startup difference
between precompiled and runtime-shader builds: medians 134 ms precompiled versus
136 ms runtime, with a median paired difference of −4 ms. The precompiled warm critical path
was keyboard-layout query 37 ms, AppKit `sharedApplication` 18 ms, window/view
creation 30 ms, order-front 15 ms, and first scene 10 ms. The keyboard and
AppKit spans alone are ~55 ms before Tally's own setup, which motivated the
target revision. Runtime shaders added a one-time ~350–510 ms Metal
shader-cache fill on the first launch of each new binary; precompiled shaders
removed that cost without changing warm startup and are the release default.
These timings are in-process diagnostics, not the external measurement below,
and exclude pre-main launch, presentation, and input. Warm app runs on the
real vault measured 146, 153, 165, and 177 ms to first render (key resolution
11–15 ms, list window 66–89 ms), all within 200 ms; the first launch of a new
ad-hoc-signed binary instead spent 4,230 ms in Keychain access because macOS
prompted for the key item, which is a signing/distribution issue rather than a
startup-code one. None of these can pass this acceptance item; the external
protocol is retained and remains pending.

- [ ] In the disposable session on the target machine, set up the unmodified
      release binary with a matching synthetic encrypted store and Keychain
      item. Seed at least two visible tasks; identify the first and second
      rows and their selection highlights. Set up the command
      `./target/release/tally-app` in a terminal, ready to submit. Trace
      off for acceptance; keep any first-install or cache-warming run separate.
- [ ] Use an external high-speed camera (e.g. 240 fps) with the keyboard and
      the whole list area in the same shot. **Before starting**, write down
      the exact sample count (at least three), fixture, cache conditions,
      and every numbered launch ID for this batch. Predeclare any separate
      warm-up, first-run, or diagnostic launches as such. Record every
      planned launch, fully quitting Tally between runs. Do not clear OS caches or change
      system settings; report these as fresh processes with an existing store.
      For each run press Return to launch and promptly press Down once.
      Verify on the recording that the list appeared and selection visibly
      moved from the first row to the second in response to that press.
      If input is lost or the transition cannot be verified, keep that run
      as unverified rather than silently dropping or replacing it. Record any
      unplanned launch separately with its reason.
- [ ] Count from the last frame before the launch key begins moving to the
      first frame showing the resulting second-row selection on the visible
      list; divide the frame difference by the recorded frame rate. Record
      both frame numbers, the frame showing the initial list, the input press
      and result, and the elapsed bound. Use the recording timestamps if
      frames are not uniformly spaced; include frame quantization and use
      the conservative edge when choosing frames.

This conservative interval includes keyboard, launcher, display and operator
delay. A verified upper bound below 200 ms on **every** predeclared run suffices for this
setup; a bound at or above 200 ms does not establish an application-only miss
but cannot pass. If a precise result is needed and the manual bound is
inconclusive, keep acceptance blocked until an isolated external harness
verifies both endpoints on a common clock. No such harness is validated here.
The warm in-process proxy is within the revised target but cannot pass this
item; an external batch is still required.

For separate diagnostic runs, use `TALLY_TRACE=1 ./target/release/tally-app`
and save each stderr line. `render_entry` is measured from inside `main` to
entry into the first list render callback, before the list is drawn. The line
is emitted after that milestone and window setup are both known. It is only
a [phase diagnostic](../../README.md#startup-phase-diagnostic), not the release
measurement.

## 2. Capture from three different apps

Pick three apps with different window/IME behaviour, for example Safari,
Finder, and a terminal or editor.

- [ ] App A is frontmost. Press `⌥Space`. The panel appears without a titlebar,
      the caret is in the field, and it is ready for typing. (Tally may take
      over the menu bar so macOS input methods can compose; the point of the
      check is that the panel appears over App A and closes back to it.)
- [ ] Type `qa capture from A` and press `Enter`. The panel closes, focus
      returns to App A, and the list (when brought forward) shows the task as
      P4/admin with the full title.
- [ ] Repeat for App B and App C with distinct titles. All three tasks exist
      once each — no duplicates, no lost words.
- [ ] In one of the three, press `Esc` after typing. No task is filed and the
      panel closes.

| App | Title used | Filed once | Focus returned |
| --- | --- | --- | --- |
| A | | | |
| B | | | |
| C | | | |

## 3. Japanese IME composition

Requires a Japanese input source (Hiragana) in System Settings → Keyboard →
Input Sources.

- [ ] In the disposable session with Hiragana already available, bring another
      app frontmost, press `⌥Space`, and switch to Hiragana. If unavailable,
      mark this check blocked rather than changing host input sources.
- [ ] Type romaji `nihon`. The text shows as marked/composing (underline),
      not plain Latin.
- [ ] Press `Enter` once. This must only end the composition; the panel stays
      open and no task is filed. The composed text is now unmarked.
- [ ] Press `Enter` again. The panel closes and the list shows `にほん` intact.
- [ ] Repeat with a mixed title such as `会議の準備 !p2`: the token is applied,
      the Japanese text is unchanged, and the title is not split or reordered.

## 4. 500-grapheme emoji title

- [ ] Put exactly 500 family-emoji grapheme clusters on the clipboard:

      ```sh
      python3 -c 'import sys; sys.stdout.write("👨‍👩‍👧‍👦" * 500)' | pbcopy
      ```

- [ ] Press `⌥Space`, paste with `⌘V`, and press `Enter`. If the build has no
      working paste path, record this UI check as blocked; do not change host
      text replacement settings or enable automation. If accepted, verify
      that all 500 graphemes render as whole family emoji, not broken pieces.
- [ ] Put 501 clusters on the clipboard, paste into a fresh capture, and press
      `Enter`. The panel **stays open**, the text stays in the field, and the
      notice reads
      `could not capture the task: title is 501 graphemes; the maximum is 500`.
- [ ] Press `Esc`; the rejected text is discarded only because you cancelled,
      not because the app cleared it.

## 5. Wrong-key and missing-key recovery messages

Use only the isolated account/VM and its synthetic Keychain. Quit Tally before
switching fixtures; create copies only after a clean exit. Preserve separate
matching copies or a disposable VM snapshot so no real backup or restoration
is needed.

### Wrong key (database present, key present but does not unlock it)

- [ ] Prepare two disposable installs A and B whose first runs generated
      independent keys. In B, create a recognizable synthetic task and verify
      B can reopen the fixture with key B. Cleanly quit both copies. In A,
      move A's entire store directory aside, then put B's intact, closed
      encrypted store in its place without copying B's Keychain item. Keep
      key A unchanged. Do not corrupt a header or mix SQLite sidecars from
      different fixtures.
- [ ] Launch the app. A startup window (not a silent new list) says
      **"The database key does not unlock the task database."** and explains
      that the matching key must be restored; stderr has the same message.
- [ ] Quit, restore A's matching synthetic store directory, and relaunch.
      Verify A's synthetic tasks return.

### Missing key (database present, no keychain item)

- [ ] Use a fresh disposable session with no `dev.tally` / `db-key` item.
      Before Tally's first launch, copy in an intact, closed synthetic store
      from another disposable install without copying its Keychain item.
- [ ] Launch the app. The startup window says
      **"The task database exists, but its key is missing from your keychain."**
      It must **not** create a new database or empty the list.
- [ ] In a matching disposable install, quit, keep its synthetic
      key and move its entire store directory aside before relaunching.
      The message is **"A database key exists, but the database file is
      missing."** The key is unchanged and no replacement DB appears.
      Restore its matching synthetic store directory and relaunch.
- [ ] While one disposable instance owns its vault, launch a second
      process from Terminal. It says **"Tally is already running for this
      database."** and tells you to use or quit the running copy. Verify
      the first instance can still capture with the original key. Close the
      list and repeat; ownership only ends at process shutdown.

## 6. DST change via `TZ`

`TZ` changes the zone the app uses for local dates; the instant of "now" is
still the system clock. Launch from Terminal so the variable reaches the app;
changing it after launch does nothing.

- [ ] Cheap offset check (any day): launch with an extreme zone and capture
      `~today` and `~tomorrow`:

      ```sh
      TZ=Pacific/Kiritimati ./target/release/tally-app   # UTC+14
      TZ=Pacific/Midway ./target/release/tally-app       # UTC-11
      ```

      Both due dates must follow that zone's local date, not UTC.
- [ ] On the actual spring-forward or fall-back boundary in the selected
      zone, launch in the disposable session without changing the clock:

      ```sh
      TZ=America/New_York ./target/release/tally-app
      ```

      Capture `~tomorrow` before the change: the due date is the next local
      calendar date, not ±1 day. Snooze a task with `s`; when it reappears
      (item 8), its 09:00 wake time is local on the next date, not 08:00 or
      10:00.
- [ ] If the date does not line up, mark the interactive transition check
      deferred. Use fixed-date domain tests for calendar arithmetic; they do
      not replace an interactive boundary check. Never adjust the host clock.

## 7. Completion persists across restart

- [ ] Capture `qa completion persists`.
- [ ] Select it and press `Enter`. It leaves the open list; the header's count
      decreases.
- [ ] Quit Tally (`⌘Q`) and relaunch. The completed task is still gone from the
      open list, and the other test tasks are still there.
- [ ] Optional: `strings ~/Library/Application\ Support/Tally/tally.db ~/Library/Application\ Support/Tally/tally.db-wal | grep -a "qa completion persists"`
      finds nothing, confirming the title is encrypted at rest.

## 8. Snooze visibility after restart vs. live wake

- [ ] Capture `qa snooze reappears`, select it, press `s`. It disappears from
      the list immediately.
- [ ] Quit and relaunch before the wake time. It is still hidden (a restart
      must not resurrect a snooze early).
- [ ] Wait for natural time to pass the wake timestamp. Close and relaunch
      Tally: the same task is back, unchanged. A fixed-clock test can verify
      the time predicate but not this GUI/persistence path.
- [ ] Separately, leave the list open and idle across a wake timestamp. Do
      not type, click, force a refresh or relaunch. Verify the task appears
      and the search and still-visible selected task do not change. For a
      short trial, seed a synthetic task with a near-future wake in the
      disposable fixture before launching.
- [ ] Independently check wake after sleep/resume and after reactivating the
      list when the deadline passed while inactive. Do not change host
      power or clock settings to make this run.

## 9. Overlay latency (early and warmed opens)

Measure the press-to-visible path, not your typing speed.

- [ ] Predeclare the launch IDs and open counts for both immediate first
      opens and warmed opens (at least five warmed opens). Include requests
      that can beat the deferred prewarm. Record the keyboard and screen
      together at a known high frame rate; check that the panel is visible
      and receives the intended input. Record all samples, including
      outliers, lost input and first-open misses. The v0 budget remains
      strictly **<50 ms**; a 12-frame upper bound at 240 fps is 50 ms, not a pass.

| Open | Approx. frames (240 fps) | Approx. ms | Notes |
| --- | --- | --- | --- |
| 1 | | | |
| 2 | | | |
| 3 | | | |
| 4 | | | |
| 5 | | | |

## 10. Focus returns to the previous app

- [ ] Open a non-Tally app (A) and note the menu-bar app name.
- [ ] Press `⌥Space`; while the panel is visible, the menu bar may show Tally
      (input methods need an active app).
- [ ] Press `Esc`. Within a moment the menu bar shows A again and A receives
      typing.
- [ ] Repeat with `Enter` (after typing a short task), three times. Focus
      returns to A every time. Note any failure.
- [ ] With an unfinished draft from A in the panel, switch to B, then
      reopen capture. The same draft remains in one panel, typing reaches
      the panel, and closing returns focus to B. Test repeated requests
      during open and close; check that no duplicate panels remain.

## 11. Capture with the list closed

- [ ] With the list window open, close it with its close button. The process
      stays alive.
- [ ] Press `⌥Space`, type `qa list closed`, and press `Enter`.
- [ ] The panel closes after saving. Use **Tally → Show List** (`⌘1`);
      the task appears exactly once. Independently verify reopening the list
      from the Dock, and verify the task persists after a clean quit.

## 12. `⌥Space` when another app already owns it

- [ ] Quit Tally.
- [ ] In the disposable session use a competing app already holding
      `⌥Space`; if unavailable, mark blocked rather than changing host settings.
- [ ] Launch Tally from Terminal with stderr visible. It prints
      `tally: global hotkey alt+space is unavailable: …` and the list window
      still opens and works with the keyboard.
- [ ] Press `⌥Space`: the other app responds, not Tally. No Tally panel opens
      and Tally does not hang.
- [ ] From Tally choose **Tally → Capture…** (`⌘⇧N`). The panel accepts
      input and saves without the global shortcut.
- [ ] Release the shortcut in the other app, quit Tally, and relaunch. The
      capture panel works again.

## 13. Index-only microbenchmark (release machine)

Not part of `./scripts/check.sh`; run it on the same machine as the cold-start
measurement.

- [ ] `cargo bench --locked -p tally-core index_build` completes and reports
      `index_build_50k` under **60 ms**.
- [ ] Record the criterion estimate:

      `index_build_50k time: [ …… ]`

This times in-memory `TaskIndex::new` only, not fixture generation, SQLCipher,
row decoding, view-model refresh, window setup, or interactive startup.

## 14. Production-shaped 50k encrypted startup

- [ ] In the disposable session, create the synthetic Keychain key via a normal
      first launch and quit cleanly. Use a fixture builder local to that session
      against the app's SQLCipher schema and the matching **synthetic** key
      (e.g. `TaskStore::open` and `TaskSink::commit_insert`/`commit_update`).
      Create 50,000 uniquely titled tasks with realistic variation in title
      length, notes, dates, state, priority, and snooze deadlines. Populate
      normal capture and change events; keep at least two visible open tasks.
      Verify exact row count, close the store cleanly, and verify it reopens
      with the matching key before timing. Record fixture mix and size.
- [ ] Apply the external <200 ms release criterion in item 1 to the unmodified
      release app with this fixture. Separately collect the phase trace, list count and expected
      rows. Predeclare this batch independently. Report freshness/cache
      conditions, every external bound and input outcome, plus vault, key,
      open, row-load/index, view-model and GPUI
      phases. Do not compare these numbers to the index-only 60 ms gate.
- [ ] Do not run on a real account, copy real data, use desktop automation,
      or request permission or setting changes. **Status: blocked / not run**
      until an isolated fixture and external measurement are available.

## 15. Keyboard and interaction budgets

- [ ] Navigate a list longer than a viewport in both directions. The
      highlighted row stays in view; press-and-hold navigation still repeats.
      Hold `Enter` and then `s` on separate synthetic rows. Neither command
      affects more than one row per press. Hold `Enter` to exit search and
      separately to submit a local capture; the resumed list must not
      complete a task from the held key.
- [ ] Check that `⌘V` folds a multiline title into one line without losing
      words, Backspace deletes a family emoji or combining-mark cluster in
      one step, and a rejected capture preserves its leading/trailing
      whitespace for editing.
- [ ] Predeclare input cases, sample count and fixture for the **<16 ms**
      visible response budget. Measure from input to externally visible
      selection, search-filter, completion and snooze changes. Use enough
      timing resolution for conservative bounds; record unverified input
      rather than dropping it.
- [ ] Separately measure the **<10 ms** durable capture budget across
      predeclared ordinary and 50k fixture captures. An external upper bound
      from keypress to the panel closing after a verified successful save
      suffices; an inconclusive display-bound result needs a separately
      documented monotonic measurement from command receipt to committed
      transaction return, excluding repaint but not the durable write.
      Check the reopened fixture for the captured task. Do not infer either
      budget from startup traces, feeling fast, or the index microbenchmark.

## Final gate

- [ ] `./scripts/check.sh` exits 0.
- [ ] `cargo bench --locked -p tally-core index_build` is under 60 ms.
- [ ] External launch-to-interactive bounds and verified input responses meet
      item 1; diagnostics alone cannot pass this gate. **Pending:** the warm
      in-process proxy is within 200 ms, but external measurement is not run.
- [ ] Record the separate 50k encrypted startup result, early and warmed
      overlay timings, visible interaction and durable commit timings,
      and all other functional results. Do not count a failed, blocked,
      deferred, or missing check as a pass.

## Summary

| Item | Pass | Evidence / notes |
| --- | --- | --- |
| 1. External launch-to-interactive < 200 ms, all predeclared runs | Accepted by owner | Owner saw the window appear and respond to input; warm app proxy 146–177 ms (4 runs); filmed protocol not run |
| 2. Capture from three apps | | |
| 3. Japanese IME composition | | |
| 4. 500-grapheme emoji title; 501 rejected | | |
| 5. Wrong-key and missing-key messages | | |
| 6. DST via `TZ` | | |
| 7. Completion persists | | |
| 8. Snooze visible after restart | | |
| 8. Snooze wakes idle, after resume and on activation | Blocked | Automated clock/model tests only |
| 9. Early and warmed overlay opens < 50 ms | Blocked | No isolated external result for this build |
| 10. Focus returns to previous app | | |
| 11. Capture saves with list closed and the list reopens | | |
| 12. Hotkey already taken | | |
| 13. Index bench < 60 ms | | |
| 14. Production-shaped 50k encrypted startup | Blocked | No isolated external result |
| 15. Visible interaction <16 ms and durable capture commit <10 ms | Blocked | No valid timing evidence for this build |

# Tally v0 — manual QA checklist

This is the acceptance pass for the v0 fast list. It is a document, not a test
suite: every item below is done once, by a person, on a real Mac, against a
release build. Unit and property tests already cover the domain; this pass is
about the seams a test cannot reach — keychain, IME, the window server, focus,
and wall-clock time.

Record the machine and the build first:

- macOS version and model:
- Display / refresh rate:
- Date, time zone, and whether DST is in effect:
- Commit / build (`git rev-parse HEAD`, `cargo build --release -p tally-app`):
- Input sources enabled:

## Safety and setup

- [ ] **Back up both halves of the data before any key or recovery test.**
      Quit Tally, then copy `~/Library/Application Support/Tally/tally.db*` and
      export the `dev.tally` / `db-key` keychain item (Keychain Access →
      right-click → Export). The database cannot be read without that key.
      Ideally run the recovery items in a scratch macOS user account; the
      keychain item is per-user, not per-database, so a scratch `HOME` alone
      shares the same key.
- [ ] Build the release binary and run it from Terminal so stderr is visible:
      `cargo build --release -p tally-app`.
- [ ] Note the current task list. The QA items add test tasks to your real
      database; there is no delete UI in v0, so use a throwaway list or accept
      that the tasks stay behind.
- [ ] Confirm the hotkey (`⌥Space`) is free, or note the competing app.

## 1. Cold start under 100 ms

- [ ] Quit Tally completely. Run three consecutive traced launches, quitting
      between each:

      ```sh
      TALLY_TRACE=1 ./target/release/tally-app 2> /tmp/tally-trace-1.log
      ```

      Repeat for `-2.log` and `-3.log`. The first launch may create the
      database and key; use that as a separate setup launch if you want three
      warm-database numbers, and say which is which.

- [ ] Each log contains a line of the form
      `tally startup: key=Nms open=Nms index=Nms first_frame=Nms` (exactly one
      such line), and `first_frame` is **under 100** on all three runs.
- [ ] The app is interactive immediately: the list paints with rows and the
      search field already responds to `⌘K`.

Record all three lines:

| Run | key ms | open ms | index ms | first_frame ms |
| --- | --- | --- | --- | --- |
| 1 | | | | |
| 2 | | | | |
| 3 | | | | |

If any run misses 100 ms, keep the line and the phase breakdown; do not round
it to a pass.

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

- [ ] With another app frontmost, press `⌥Space` and switch to Hiragana.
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

- [ ] Press `⌥Space`, paste with `⌘V` (if the overlay ignores paste in this
      build, use a macOS Text Replacement or an AppleScript `keystroke` instead),
      and press `Enter`. The task is accepted; the title is exactly 500
      graphemes and still renders as whole family emoji, not broken pieces.
- [ ] Put 501 clusters on the clipboard, paste into a fresh capture, and press
      `Enter`. The panel **stays open**, the text stays in the field, and the
      notice reads
      `could not capture the task: title is 501 graphemes; the maximum is 500`.
- [ ] Press `Esc`; the rejected text is discarded only because you cancelled,
      not because the app cleared it.

## 5. Wrong-key and missing-key recovery messages

These are destructive to the *test copy* only; restore the backup afterwards.
Quit Tally before each step.

### Wrong key (database present, key present but does not unlock it)

- [ ] Copy `tally.db`, `tally.db-wal`, and `tally.db-shm` to a safe place. With
      Tally quit, remove the WAL and SHM files and corrupt the first page of the
      live database:
      `rm "$HOME/Library/Application Support/Tally/tally.db-wal" "$HOME/Library/Application Support/Tally/tally.db-shm"`
      and
      `dd if=/dev/urandom of="$HOME/Library/Application Support/Tally/tally.db" bs=1 count=64 conv=notrunc`.
- [ ] Launch the app. A startup window (not a silent new list) says
      **"The database key does not unlock the task database."** and explains
      that the matching key must be restored; stderr has the same message.
- [ ] Quit, restore all backed-up database files, and relaunch. The real tasks
      are back.

### Missing key (database present, no keychain item)

- [ ] With Tally quit, back up and then delete the keychain item:
      `security delete-generic-password -s dev.tally -a db-key`.
- [ ] Launch the app. The startup window says
      **"The task database exists, but its key is missing from your keychain."**
      It must **not** create a new database or empty the list.
- [ ] Restore the keychain item (import the exported item, or add it back from
      Keychain Access) and relaunch. The tasks are back.
- [ ] Optional: with the key still present, move `tally.db*` away and launch.
      The message is **"A database key exists, but the database file is
      missing."** Restore the file and relaunch.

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
- [ ] On the actual spring-forward or fall-back day (or with the Mac's clock
      set to the day before a transition), launch with the transitioning zone:

      ```sh
      TZ=America/New_York ./target/release/tally-app
      ```

      Capture `~tomorrow` before the change: the due date is the next local
      calendar date, not ±1 day. Snooze a task with `s`; when it reappears
      (item 8), its 09:00 wake time is local on the next date, not 08:00 or
      10:00.
- [ ] Restore the system clock, quit Tally, and relaunch normally.

## 7. Completion persists across restart

- [ ] Capture `qa completion persists`.
- [ ] Select it and press `Enter`. It leaves the open list; the header's count
      decreases.
- [ ] Quit Tally (`⌘Q`) and relaunch. The completed task is still gone from the
      open list, and the other test tasks are still there.
- [ ] Optional: `strings ~/Library/Application\ Support/Tally/tally.db ~/Library/Application\ Support/Tally/tally.db-wal | grep -a "qa completion persists"`
      finds nothing, confirming the title is encrypted at rest.

## 8. Snooze reappears

- [ ] Capture `qa snooze reappears`, select it, press `s`. It disappears from
      the list immediately.
- [ ] Quit and relaunch before the wake time. It is still hidden (a restart
      must not resurrect a snooze early).
- [ ] Move the Mac's clock to just after tomorrow 09:00 local (System Settings
      → General → Date & Time; turn off "set time automatically"), or wait.
      Relaunch Tally: the task is back in the list, unchanged.
- [ ] Restore the clock and relaunch. The task remains in the list.

## 9. Overlay latency (five opens)

Measure the press-to-visible path, not your typing speed.

- [ ] Best: record the screen with a 240 fps phone camera or a high-frame-rate
      capture. Press `⌥Space` five times, closing the panel each time. At
      240 fps, 50 ms is 12 frames; the panel should become visible within
      12 frames of the key press.
- [ ] Alternative: post a synthetic `⌥Space` with `CGEvent` and poll
      `CGWindowList` for the panel; the v0 development pass used this method and
      measured 34–49 ms steady state.
- [ ] All five opens feel immediate. Record any outlier honestly; the v0 budget
      is **< 50 ms** for the overlay.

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

## 11. The list-closed capture notice

- [ ] With the list window open, close it with its close button. The process
      stays alive (the hidden capture window keeps it running).
- [ ] Press `⌥Space`, type `qa list closed`, and press `Enter`.
- [ ] The panel stays open, the text is still in the field, and the notice
      reads **"the task list is closed — reopen it to save this"**. Nothing is
      filed and nothing is lost.
- [ ] Quit the still-running Tally process (`killall tally-app` from Terminal,
      since there is no visible Tally window to quit from), relaunch, and
      confirm the list is back. (There is no in-app way to reopen the list in
      v0; relaunching is the documented path.)

## 12. `⌥Space` when another app already owns it

- [ ] Quit Tally.
- [ ] Configure another app to own `⌥Space` (for example Raycast, Alfred, or
      Keyboard Maestro), or otherwise leave it registered by another process.
- [ ] Launch Tally from Terminal with stderr visible. It prints
      `tally: global hotkey alt+space is unavailable: …` and the list window
      still opens and works with the keyboard.
- [ ] Press `⌥Space`: the other app responds, not Tally. No Tally panel opens
      and Tally does not hang.
- [ ] Release the shortcut in the other app, quit Tally, and relaunch. The
      capture panel works again.

## 13. Index benchmark (release machine)

Not part of `./scripts/check.sh`; run it on the same machine as the cold-start
measurement.

- [ ] `cargo bench -p tally-core index_build` completes and reports
      `index_build_50k` under **60 ms**.
- [ ] Record the criterion estimate:

      `index_build_50k time: [ …… ]`

## Final gate

- [ ] `./scripts/check.sh` exits 0.
- [ ] `cargo bench -p tally-core index_build` is under 60 ms.
- [ ] All twelve functional items above are checked, or every failure is
      written down with what was expected and what happened.
- [ ] The three cold-start lines, the five overlay timings, and the benchmark
      line are copied into the release note or task report.

## Summary

| Item | Pass | Evidence / notes |
| --- | --- | --- |
| 1. Cold start < 100 ms, three runs | | |
| 2. Capture from three apps | | |
| 3. Japanese IME composition | | |
| 4. 500-grapheme emoji title; 501 rejected | | |
| 5. Wrong-key and missing-key messages | | |
| 6. DST via `TZ` | | |
| 7. Completion persists | | |
| 8. Snooze reappears | | |
| 9. Overlay < 50 ms, five opens | | |
| 10. Focus returns to previous app | | |
| 11. List-closed capture notice | | |
| 12. Hotkey already taken | | |
| 13. Index bench < 60 ms | | |

# Parity: global capture overlay

Source of truth: `crates/tally-app/src/ui/capture_overlay.rs` (view, `CaptureState`,
`prepare`, `finish`, keys), `crates/tally-app/src/app.rs` (`install_capture`,
`CaptureRequests`, `show_overlay`, `open_overlay`, `capture_window_options`,
`schedule_prewarm`, `should_prewarm`, `clear_if_current`, the ⌘⇧N binding and the
`Capture…` menu item, `capture`/`capture_into`, `undo_shortcut`/`redo_shortcut`),
`crates/tally-platform/src/hotkey.rs` and `frontmost.rs`, and the GPUI tests
named below.

SwiftUI implementation: `apps/macos/TallyUI/Sources/TallyUI/Screens/Capture/`.
Tests: `apps/macos/TallyUI/Tests/TallyUITests/Capture*Tests.swift`.

How things were observed:
- **unit**: `swift test` (`CaptureLogicTests`, `CaptureControllerTests` with a fake
  window environment, `CaptureFieldTests` with the real panel and field editor,
  `CaptureHotkeyTests`).
- **selftest**: `TALLY_CAPTURE_DRIVE=selftest TALLY_CAPTURE_TRIGGER=cgevent
  TALLY_CAPTURE_PREVIOUS=com.apple.finder`: the gallery in a throwaway `.app`,
  opened by a real ⌃⌥⌘Space press through WindowServer and Carbon, keys posted to
  its own pid only. Every check below marked selftest passed (19/19).
- **screenshot**: light and dark captures of the panel.

Legend: `[x]` observed working, `[~]` differs from GPUI or only partly observed
(reason given), `[ ]` not done.

## Entry points

- [x] Global hotkey registered with Carbon `RegisterEventHotKey` (no Accessibility
      permission, no event tap). `CaptureController.install(hotkey:)` defaults to
      `alt+space` (`DEFAULT_CAPTURE_HOTKEY`); the gallery uses `ctrl+alt+cmd+space`
      and refuses ⌥Space. Observed: posted ⌃⌥⌘Space presses reached the gallery
      (selftest, bench).
- [x] Spec parsing matches `HotkeySpec::parse`, with the same error kinds (unit:
      ports of `hotkey_spec_parses_default`, `…_accepts_aliases_and_is_case_insensitive`,
      `…_rejects_unknown_and_malformed_specs`, `the_default_capture_hotkey_is_alt_space`).
- [x] An unparsable or refused hotkey is logged
      (`tally: global hotkey … is unavailable: …`) and local capture still works (unit).
- [~] Added: `hotkeyStatus` is `.registered` until a Carbon press arrives, then
      `.confirmed`. Carbon returns `noErr` when another process owns the combination
      and keeps delivering to the owner (spike finding), so registration alone proves
      nothing. GPUI has no such state. In-process triggers never confirm (unit).
- [x] Local capture (⌘⇧N / `Capture…`) via `requestLocal()`; the gallery binds ⌘⇧N
      with SwiftUI `.keyboardShortcut` (selftest). The real menu item is the Shell's.

## Request handling (`install_capture`)

- [x] Hotkey wakes coalesce; local requests are never dropped (unit: port of
      `hotkey_wake_is_coalesced_without_losing_local_requests`).
- [x] The frontmost app is snapshotted for a hotkey request before any window work and
      dropped when it is Tally (`is_current_process`); local requests remember none (unit).
- [x] A press while visible keeps the draft and re-shows the panel (selftest); the return
      target is replaced when the press came from another app, when the request is
      local, or when the panel is not key (`prepare(…, replace_invoker ||
      !window.is_window_active())`) (unit).
- [x] With no visible panel the prewarmed one is used, or one is built on demand (unit).
- [x] At most one hidden panel (`pending_prewarm_never_creates_a_second_panel`) (unit).
- [x] A late close for a panel that is no longer current changes nothing
      (`late_close_cannot_forget_a_newer_panel`) (unit).
- [x] Prewarm runs just after launch (`schedule_prewarm`); `install` defers it two
      main-queue turns and `prewarm()` is public for the app to call after its first
      frame. Observed: first opens after launch took 21–42 ms (prewarmed).
- [~] After close a ready panel exists again. GPUI builds a new window; SwiftUI resets
      and reuses the rendered panel (spike: faster). Same visible result, an empty field
      with no notice (selftest "reopened panel is empty with no notice").

## Window (`capture_window_options`, `show_overlay`)

- [x] 560 × 112 pt (`CAPTURE_WIDTH`, `CAPTURE_HEIGHT`), borderless, not movable,
      pop-up level, centred on the screen with the pointer (screenshots, 1120 × 224 px at 2×).
- [~] Joins all Spaces and full-screen apps (`collectionBehavior`): set, not observed
      (testing it would mean changing Spaces on the user's machine).
- [x] Created hidden and unfocused, ordered front only on request; the field is focused
      while hidden; one invisible frame is rendered while warming.
- [x] Shown first, then the app is activated so input methods compose, then key status is
      reasserted. SwiftUI activates after the first frame commit (spike). Observed: field
      focused at commit 30/30.
- [~] Corners: GPUI paints a square surface; the panel uses a 12 pt rounded surface, 1 pt
      border and window shadow (the spike design). Needs a design call.

## View

- [x] Header `CAPTURE` (10 pt, muted) and `↵ add · esc cancel` (10 pt, faint); padding
      18 × 14, gap 10, surface background, Instrument Sans (screenshots).
- [x] Field: one line, 16 pt, placeholder `What needs doing?` in muted, accent caret,
      `selected` selection colour (screenshots).
- [x] Notice: the refusal in the danger colour at 14 pt under the field (screenshots, light
      and dark).
- [~] The notice stays until the panel closes or the next submit, as in GPUI (the spike
      cleared it on typing; reverted). Implemented; not separately observed.
- [x] Light and dark follow the appearance (screenshots).
- [x] Strings through `L("…")`: `CAPTURE`, `↵ add · esc cancel`, `What needs doing?`,
      `Capture…` (window title), all in the PT_BR catalog.

## Keys

- [x] ↵ files the draft and closes on durable success (selftest).
- [x] ↵ on a blank draft does nothing, keeps the text, shows no notice
      (`capture_commit_rejects_blank_text_and_keeps_it`) (unit, selftest).
- [x] ↵ while composing never files and inserts nothing
      (`ime_composition_blocks_commit…`) (unit with `setMarkedText`); dead keys compose
      (selftest: ⌥e e → é, marked text in between).
- [~] A real CJK input method was not exercised: switching input sources changes system
      settings. The gate does not depend on the IME: the delegate refuses ↵ whenever the
      field editor has marked text.
- [x] An auto-repeated ↵ is ignored (`native_key_is_repeat`) (unit).
- [x] ⌘↵, ⌥↵, ⌃↵ do nothing; ⌥↵/⌃↵ insert no line break (unit, selftest).
- [x] A refusal keeps the exact draft and shows the message
      (`failed_submission_preserves_exact_draft_and_selection_until_success`)
      (unit, selftest). The selection is untouched (the field is not edited).
- [x] The draft goes to the backend untrimmed (unit).
- [x] esc closes without filing and discards the draft (unit, selftest).
- [x] Typed, committed and pasted line breaks become spaces, CRLF as one space
      (`single_line`) (unit; selftest ⌘V).
- [x] ⌫ removes a whole grapheme cluster (unit, selftest).
- [x] Tab neither inserts a tab nor moves focus (unit).
- [~] Editing keys come from the native field editor: arrows, ⌥/⌘ moves, ⌘⌫ etc. The panel
      performs ⌘A/C/X/V/Z itself so they work without an Edit menu: ⌘A and ⌘V observed
      (selftest), ⌘C/⌘X not separately observed.
- [~] ⌘Z with a non-empty draft: GPUI does nothing; here it is the field editor's own text
      undo. It never reaches Tally's journal (selftest), the property the GPUI test checks.

## Undo and redo forwarding

- [x] With an empty draft and no composition, ⌘Z / ⌘⇧Z go to the app's
      `undo_shortcut` / `redo_shortcut` when the journal can undo / redo, and the overlay
      stays open (`capture_overlay_exposes_undo_and_redo_and_forwards_them`) (unit,
      selftest).
- [x] Auto-repeat is passed as `isRepeat`; the backend ignores it (unit).
- [x] `undoKeysAvailable` mirrors `undo_keys_available`, so the Shell menu can validate
      Undo/Redo while the panel is key; `undo()`/`redo()` forward from the menu (unit).
- [~] The `undid: …` notice is app state shown in the list, not in the overlay, as in GPUI.
      The mock records it as `lastNotice`.

## Focus return (`finish`, `frontmost.rs`)

- [x] Closing re-activates the app that was frontmost before the press (selftest with
      Finder; bench 29/30, the one miss was another agent's window taking focus).
- [x] Closing after a local request, or after a press made from Tally itself, brings the
      list window forward instead (unit; selftest for local).
- [x] A previous app that has quit, or a refused activation, is logged
      (`tally: could not return focus to the previous application`) (unit).
- [~] An unbundled executable (plain `swift run`) never becomes frontmost, so focus return
      was checked with the gallery wrapped in a throwaway `.app`.

## Latency (v0 gate: overlay opens < 50 ms)

- [x] Release build, 60 Hz display, real Carbon presses: warm event→vsync p50 25.7 ms,
      p95 35.1 ms, max 37.7 ms (n=30, 1-min load 5.5–5.7); event→commit p50 3.2 ms;
      focused at commit 30/30. First open after launch (cold, prewarmed): 21–42 ms over
      six launches at load 6–20.

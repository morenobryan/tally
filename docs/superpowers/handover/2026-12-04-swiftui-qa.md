# SwiftUI rewrite: wave 4 end-to-end QA

Date: 2026-12-04/05. Branch: the QA worktree on top of `feat/swiftui-rewrite`
(2dbe9db, "reconcile the list bridge changes…").

## How it was checked

- `scripts/build-ffi.sh` (Rust release library), then `swift build` of
  `apps/macos/App` (debug). Every run used a fresh `mktemp -d` dev vault,
  `TALLY_DEV_SEED=300` (50,000 for performance), `TALLY_DEV_HOTKEY=none`.
- Driven in process by `TALLY_DEV_DRIVE` (`apps/macos/App/Sources/Tally/Core/DevDriver.swift`),
  extended for this pass:
  - `cgkey` / `cgtype`: keys as CGEvents posted to the app's own pid. They go
    through the event queue, so local key monitors (details, management,
    composer Tab guard, menu refresh) see them. The old `key` step uses
    `NSApp.sendEvent`, which skips local monitors (why ⌘↵ in details seemed
    dead at first).
  - Arrow / letter key codes, `hold:<key>:<n>` (timed auto-repeat), `rows`,
    `sidebar`, `mgmt`, richer `log` (first responder, list focus, selection,
    counts, undo gate).
  - `click` / `rclick` (in-process NSEvents), `drag` (CGEvents),
    `ctxmenu` (builds an AppKit context menu and performs an item),
    `openmenu` (acts on a tracked context menu), `project:<action>:<label>`
    (the intents the project menu's items send), `drop:<task|first|selected>:<target label>`,
    `details:first`, `ax:<class>` (accessibility dump), `quit`.
  - Steps are scheduled before they run, so a step that enters a tracking
    loop does not stall the script.
- Dev seed: `TALLY_DEV_SEED_WAKE_SECS=N` adds one inbox task "wake check"
  snoozed for N seconds (`crates/tally-ffi/src/seed.rs`, with a test).
- Screenshots with `screencapture -l <window id>` of the app's own window.
- `swift test` (TallyUI, 274 tests) and the Rust i18n and seed tests pass.

## Checklist results

| # | Area | Result |
|---|---|---|
| 1 | Launch: list focused, ↓ at once; `n` / ⌘K caret; 1040×720; Light / Dark / Follow System | Pass after fix (saved appearance lost at launch) |
| 2 | List → Details: double-click, "Open details…", save updates row, delegation → Waiting + count, undo after save | Pass after fixes (focus after close, notice repaint) |
| 3 | List → sidebar: filters, folder collapse, counts after complete / capture / drop / delegate, drop on project and Inbox | Pass through the sidebar drop path; a real drag could not be performed |
| 4 | Project context menu: rename, icon, colour, add section, archive | **Fails** (not fixed, Fixes agent's area): every panel entry opens the plain Projects tab. Colour works |
| 5 | Screens: ⌘1–⌘6, Tab ⇄ Triage, data current after edits, esc to list, notice rules | Pass after fixes (Tab in composer, keyboard after modal over a screen) |
| 6 | Capture: ⇧⌘N, filing refreshes, esc, blank ↵, undo | Pass |
| 7 | Undo/redo across screens, gated while editing (search, composer, details, management, Focus picker), menu enablement | Pass |
| 8 | Wakes: snoozed task reappears without input | Pass (20 s snooze, Inbox 23 → 24) |
| 9 | Backup with notice; quit releases vault; relaunch keeps data | Pass |
| 10 | Corrupt `tally.db` → startup error window | Pass (640×280, "The database key does not unlock the task database.") |
| 11 | Performance at 50k | Numbers below |
| 12 | Accessibility basics | Fixed the cheap gaps; rest listed below |

## Failures found and fixes

1. **Keyboard lost after a modal** (list). Closing details or management left
   no first responder; ↓ did nothing until a click. `TallyCore.closeOverlay`
   now sets the list's focus back. (Commit d28933d.)
2. **Keyboard lost after a modal over another screen.** The sidebar's
   + Project / + Folder / People open the panel over Day, Calendar, Focus,
   Overview or Waiting; after it closed, their keys (esc included) were dead.
   New `ScreenFocus.reclaim()` (TallyUI `Shared/ScreenFocus.swift`), posted by
   the core when the overlay closes outside the list; the screens that focus on
   appear listen with `.reclaimsFocus`. (e0830e6.)
3. **Tab in the composer switched to Triage.** The field editor turns Tab into
   focus navigation before SwiftUI's `onKeyPress` on the field is asked, the
   focus lands on the shell, and the shell toggles Triage. GPUI's composer kept
   Tab. A local key monitor (`ComposerTabGuard`) swallows Tab while the
   composer has the caret; `ListKeyRouting.composerSwallows` with a test.
   Search still toggles on Tab, as GPUI does. (d28933d.)
4. **Opening details kept a stale notice** in the shell until the modal closed;
   `openDetails` now re-reads the shell. (d28933d.)
5. **Saved Light / Dark lost at launch.** SwiftUI reset the window's
   appearance after the chrome applied it (the Appearance menu worked only
   because it came later). `ShellWindowChrome` now observes the window's
   `appearance` and re-applies the preference; the list's dev-only
   `preferredColorScheme` became an app-wide appearance. Verified by
   relaunching on a vault with `light` saved. (cfb55ff.)
6. **Accessibility.** Task rows (layer-drawn AppKit cells) were invisible to
   VoiceOver: now buttons labelled "title, priority, meta" with Complete and
   Open details… custom actions (checked with the `ax` dump). Labels for the
   management entity icon buttons, icon-row actions, folder ↑ ↓ ✕, icon cells
   and colour swatches (selected trait), and the details calendar's ‹ ›
   (also VoiceOver actions). PT_BR entries for the new Swift-only labels and the
   WIP stepper labels, kept in use by a catalog test. (cfb55ff.)

## Reported, not fixed (Fixes agent's areas)

- **Project menu → management flows (item 4).** `TallyCore.handle` stores
  rename / change icon / add section / archive in `managementRequest` and
  opens `.projects`, but nothing calls `takeManagementRequest()`, so
  `ManagementIntegration` is never opened with `.rename/.icon/.section/.archive`.
  Observed for all four (snapshot: no renaming project, no section target, no
  icon picker, no confirmation), from both the sidebar menu and the list
  header (the header's + and archive buttons go through the same path).
  Suggested fix: `openManagement` for these intents should build the overlay
  with `ManagementIntegration.makeOverlay(core:entry:onClose:)` and the
  matching `ManagementEntry`.
- **Write refresh cost at 50k** (for the agent optimising refreshes): numbers
  below.

## Performance (50,000 tasks, debug Swift, release Rust, load 1.4–3.5)

- Held ↓, 200 auto-repeat presses back to back, main thread per key
  (dispatch to end of run-loop turn): p50 0.50 / 0.52 ms, p95 2.5 / 2.1 ms,
  max 16 / 12 ms. Bridge: `handleKeyInMode` 0.01–0.15 ms, `snapshot`
  0.1–0.4 ms.
- Completion: `finishCompletion` 219, 234, 221 ms, then 28–31 ms to apply the
  49,999-row snapshot.
- Search: `setQuery` 17–50 ms per keystroke (50 ms at the first letter,
  11,706 matches), snapshot 3–12 ms.
- Sidebar switch (`handleSidebar`): 52 and 75 ms.

## Still needs a person

- Real IME (Japanese, Pinyin) in search, composer, details, management and
  the capture panel.
- VoiceOver itself: labels were checked through the accessibility API, not
  listened to; SwiftUI controls without explicit labels read their text.
- Real drags: a task onto a project and onto Inbox (List, Day, Waiting, Focus
  rows). Synthetic mouse events posted to the process do not start an AppKit
  drag session; the drop logic was checked through the sidebar drop path.
  The sidebar resize handle and the window drag strip also need a real pointer.
- SwiftUI context menus (sidebar project row, list header) open only for a
  real right-click; their items were exercised through the intents they send.
  The AppKit task-row menu was built and performed in process.
- A real global hotkey press (⌥Space in a release bundle) and focus return to
  the previous app.
- A dock click (reopen was exercised through the delegate's
  `applicationShouldHandleReopen`).
- Filmed timings: launch, capture open, held ↓ and completion at 50k in a
  release build on an idle machine.
- Keyboard-only use of management row actions (icon button, folder chooser,
  ↑ ↓ ✕, tabs) needs Full Keyboard Access, as in GPUI.
- Not driven at all: undo of a Waiting resume, capture or a wake while Triage
  shows, the "Tally is quitting" placeholder, a midnight rollover in the UI
  (Rust tests cover it).

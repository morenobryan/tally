# SwiftUI spike: results and recommendation

Date: 2026-12-04 · Branch `spike/swiftui` · Plan:
`docs/superpowers/plans/2026-12-04-swiftui-spike.md` · Measured by agent E2.

## What was built

`apps/macos-spike` is a SwiftUI shell (SwiftPM, macOS 14+) over the Rust view
model. Wave 1 moved `view_model`, `i18n`, `markdown`, `details` and `drag` out
of `tally-app` into `crates/tally-viewmodel`. `crates/tally-ffi` exports a
`SpikeSession` over UniFFI 0.33: a worker thread owns the `!Send` view model,
and a row table plus a row revision means unchanged rows never cross the bridge
again. The Swift side has the list window: sidebar, the task list as an
NSTableView with Core Animation cells, the search field, the composer, keyboard
routing, and the ink-strike completion. It also has a details-modal prototype
(`TALLY_SPIKE_DEMO=details`) and the global capture overlay (an NSPanel with a
Carbon hotkey). It opens a disposable spike vault
(`~/Library/Application Support/TallySpike/`) with a fixed dev key, and never
uses the Keychain.

## How it was measured

- Release build (`scripts/build-ffi.sh`, then `swift build -c release`),
  wrapped in a minimal `.app` (`dev.tally.spike`), started by running the
  bundle's executable directly. Five extra launches through `open` gave the
  same totals (379–431 ms for the mock).
- Machine: Mac with one display, 3008×1269 pt at **60.00 Hz**, macOS 27.2.
- **Load:** a first pass ran at a 1-minute load of 12–21, after waiting the
  full 15 minutes for it to drop below 6. The load then fell, and every gate
  was measured again at **2.3–4.8**. The tables use the low-load pass; the
  high-load pass gave the same results within about 30 ms (launch) and 3 ms
  (keys). The capture bench ran at 6.8–10.9.
- **Launch-to-interactive** (`Perf/LaunchTimer.swift`) runs from the kernel's
  process start time to the presented frame after the window became key, with
  the list drawn. This is an in-process proxy that is stricter than the GPUI
  app's 134–177 ms trace numbers, which start at `main` and stop at first
  render, before the window is key and before presentation. **It is not the
  external filmed protocol in the v0 checklist, item 1.**
- **Key latency** (`Perf/KeyLatency.swift`): CGEvents posted to the spike's pid
  by the autopilot go through the WindowServer. The clock starts at the event
  timestamp. "Idle" is the end of the run-loop turn, after the Core Animation
  commit; "frame" is the display link's `targetTimestamp` for that commit.
  "Frame" is an estimate. "Dispatch" (event timestamp to handler) was 7–9 ms
  p50 even for the mock, so part of every number is the synthetic-event hop.
- **Platform floor:** three throwaway apps were timed exactly like the spike,
  11 launches each, at load 4–9, with the first launch excluded as cold:

  | Floor app | Launch-to-interactive (10 warm runs) |
  |---|---|
  | Pure AppKit (NSWindow + 40 NSTextField labels, no SwiftUI linked) | 210–274 ms, p50 ≈ 256 |
  | AppKit lifecycle + `NSHostingView` (40 SwiftUI `Text`s) | 256–291 ms, p50 ≈ 270 |
  | SwiftUI `App` + `Window` (same content) | 244–302 ms, p50 ≈ 289 |

  **On this machine and by this method, no AppKit app comes in under 200 ms.**
  Most of the floor is AppKit start-up and window activation (key arrives at
  about 220 ms in pure AppKit). Read launch numbers against this floor.

## Gate table

Gates come from `docs/qa/v1-checklist.md` §2 and `docs/qa/v0-checklist.md`.
"Fail" means this proxy measured at or above the budget; none of these numbers
replaces the external protocols.

| Gate | Case | Measured | Load (1-min) | Result |
|---|---|---|---|---|
| Launch-to-interactive < 200 ms | mock, 60 rows (UI baseline), 10 runs | p50 **372**, p95 388 ms | 2.6–2.7 | Fail (floor ≈ 256) |
| | rust, 200 tasks, 10 runs | p50 **368**, p95 477 ms | 2.5–2.8 | Fail |
| | rust, 5,000 tasks, 10 runs | p50 **401**, p95 441 ms | 2.5–3.5 | Fail |
| 50k startup < 200 ms | rust, 50,000 tasks, 9 runs¹ | p50 **637**, p95 706 ms | 3.5–4.8 | Fail |
| | 50k with the first-page prototype (step 7), 10 runs | p50 **525**, p95 779 ms² | 3.4–3.6 | Fail (−110 ms) |
| Visible interaction < 16 ms: selection (↓/↑/j/k, 300 keys) | 200 / 5k / 50k | key→idle p50 15.1 / 16.0 / 14.7, p95 20.7 / 20.0 / 18.8 ms · key→frame p50 41.5 / 41.5 / 41.2, p95 44.9 / 45.6 / 45.5 ms · 300/300 keys reached the backend in every run | 2.3–3.2 | Main-thread work passes (bridge 0.2 ms; handler ≈ idle − dispatch ≈ 6 ms). Presented frame fails by this proxy; the mock gives the same 39 ms, so it is the pipeline, not the bridge |
| …completion (↵: next row selected, animation starts) | 5k / 50k | key→idle p50 19–23 / 19–20 ms, p95 ≤ 28 ms · key→frame p50 42–48 / 48–49 ms | 3.2–3.7 | Borderline (selection-like) |
| …completion commit (after the 460 ms animation) | 5k / 50k | bridge call p50 41 / 166 ms · commit→idle p50 49–52 / 171–173 ms · commit→frame p50 75–83 / 191–196 ms | 3.2–3.7 | **Fail at 50k** (Rust ≈ 98 ms of it) |
| …search typing (60 characters) | 5k / 50k | key→idle p50 18–21 / 13–15, p95 34 / 65–67 ms · key→frame p50 43 / 40–42, p95 58–62 / 82–84 ms · `setQuery` bridge p50 2.2 / 20.7 ms | 3.2–3.7 | Fail at p95 (50k) |
| …esc clears search (back to every row) | 5k / 50k | key→idle p50 35–42 / 92–93 ms (bridge `send` p50 8.5 / 64.5 ms) | 3.2–3.7 | Fail at 50k |
| …sidebar switch (inbox/today/projects ⇄ All) | 5k / 50k | `chooseSidebar` p50 6.3 / 64.6 ms · call→idle p50 10–11 / 69 ms · call→frame p50 22–30 / 86–87 ms | 3.2–3.7 | Pass at 5k (main thread), fail at 50k |
| …capture from the composer (↵) | 5k / 50k | key→idle p50 72–78 / 183–188 ms · key→frame p50 90–94 / 200–207 ms | 3.2–3.7 | Fail (store write + refresh) |
| Overlay opens < 50 ms | warm, 20 opens via the Carbon hotkey ⌃⌥⌘Space | event→vsync p50 **33.1**, p95 **46.9**, max 48.0 ms · event→commit p50 15.5 ms · focused at commit 20/20 | 10.9 | Pass (in-process) |
| | cold: first open after each of 6 launches | 24.3, 33.4, 35.9, 35.8, 25.7, 32.7 ms (event→vsync) | 6.8–10.9 | Pass (in-process) |
| | without prewarm (`TALLY_SPIKE_CAPTURE_PREWARM=0`), first open | 65.6 ms | 6.8 | Fail: prewarm is required |
| | focus back to Finder after esc | 30/30 | | Pass |
| Index bench < 60 ms | `cargo bench -p tally-core --bench index_build` | 4.98 ms (index_build_50k) | 12.7–15.6 | Pass (core, UI-independent) |

¹ One of ten 50k launches was refused activation (window never key; 996 ms)
and is excluded. ² p95 comes from one run whose vault index read took 181 ms
(usually 67–72 ms).

Raw logs are not committed. Each number comes from the `tally-spike` stderr
lines the env vars in `App/TallySpikeApp.swift` produce. The autopilot
sequence for the row-changing runs is in **Reproducing** below.

## Where the time goes

**Launch, mock (UI only), from `main`:** fonts registered +17 ms, backend
+18 ms, `willFinishLaunching` +86 ms, first SwiftUI body +156 ms,
`didFinishLaunching` +230 ms, window attached +246 ms, key +322 ms, frame
+362 ms; process→main is about 16 ms. Against the pure-AppKit floor (≈ 256 ms),
SwiftUI itself costs about 15–35 ms (the floor apps above) and the spike's own
content (fonts, the scene, sidebar, NSTableView, chrome) about 85 ms.

**Launch at 50k:** the backend phase is 250–270 ms, made of:

| Phase | Time | Owner |
|---|---|---|
| Store open (SQLCipher, lock, migrations) | 2–4 ms | Rust core (shared with GPUI) |
| Read rows + build index | 69–89 ms (pure index build: 5 ms) | Rust core (shared) |
| Startup writes | 7–10 ms | Rust core (shared) |
| View-model first refresh | 57–69 ms | Rust view model (shared) |
| First snapshot: Rust builds the 50k-row table | 8.7 ms | Rust bridge |
| …UniFFI lowering/lifting 50k rows with strings + adapter building `[TaskRowModel]` | ≈ 95–100 ms | **Bridge (spike-only)** |

The first-page prototype removes most of that last row from the critical path:
the first frame shows 60 rows, and the remaining 49,985 arrive
**104 ms later** (on screen 139 ms after interactive). The result is
637 → 525 ms p50. What remains above the mock baseline is the Rust open,
≈ 140 ms, which the GPUI app pays too.

**Completion commit at 50k** (`cargo test --release -p tally-ffi --lib --
--ignored --nocapture phases`, load 13–16):

| Phase | Time | Owner |
|---|---|---|
| Dispatch (store write) | 41.6–46.1 ms | Rust core (shared) |
| View-model refresh | 50.5–52.0 ms | Rust view model (shared) |
| Snapshot build (49,999-slot order, 0 new rows) | 4.6–5.2 ms | Rust bridge |
| UniFFI transfer of the order + worker hop + adapter re-slicing 50k rows | ≈ 65–70 ms (166 ms call − 98 ms Rust) | **Bridge/adapter (spike-only)** |
| `ListModel.apply` (50k-row `!=`, slot rebuild) + table reload + CA commit | ≈ 5 ms (idle − call) | SwiftUI/AppKit |
| Commit → presented | ≈ 20–25 ms | Display pipeline |

The same split holds for "All" at 50k (sidebar, or esc clearing the search):
`send`/`chooseSidebar` take 64 ms over the bridge, and the Swift side adds
about 5 ms. **SwiftUI/AppKit is never the bottleneck.** Selection moves cost
0.12–0.25 ms over the bridge at any size, and main-thread work after the
backend returns is 2–10 ms. The 50k problems are, in order, the shared Rust
work (≈ 98 ms per write) and the bridge re-sending a 50k-element order and
rebuilding a 50k-element Swift array on every row change (≈ 65 ms).

**Key→frame floor:** at 60 Hz the presented-frame estimate sits about 25 ms
after idle for the mock, at every size. That is Core Animation's commit, the
render server and the vsync, plus the synthetic-event dispatch (7–9 ms). Even
a no-op key gives about 39 ms by this proxy, so by this method the < 16 ms
"visible" gate cannot be met by any Core Animation app. It needs the external
high-speed-camera protocol, with GPUI measured the same way for comparison.

## What needed AppKit or Carbon

- **List:** an `NSTableView` with AppKit, layer-backed cells. Hosted SwiftUI
  rows were about 2–3× slower and `LazyVStack` about 3× slower at 50k. The
  completion strike and fade run on Core Animation (`CABasicAnimation`), so
  they never block the main thread.
- **Keyboard focus:** mostly pure SwiftUI (`@FocusState`, `.onKeyPress` with
  phases for auto-repeat). The table never becomes first responder.
- **Window chrome:** `NSWindow` tweaks through a hook view (transparent title
  bar, full-size content, no tabbing or restoration), plus activation through
  `activateIgnoringOtherApps:` when launched from a terminal.
- **Details modal:** works with a thin AppKit layer: an `NSEvent` key monitor
  plus marked-text checks (about 40 lines). `NSTextField`/`NSTextView` fields
  give IME for free. About 1,200 Swift lines against about 3,300 in Rust.
- **Capture overlay:** a non-activating `NSPanel`, a Carbon
  `RegisterEventHotKey` hotkey, an `NSTextField` field, and a prewarmed,
  reused panel (without prewarm the first open is 66–91 ms).
- **Bridge:** UniFFI 0.33 proc macros with no `unsafe` exception, and a worker
  thread owning the `!Send` view model.
- **Measurement:** `CADisplayLink`, run-loop observers and `NSEvent` monitors
  (spike-only).

## Fixed and added during measurement

- **Bug fixed (`Views/RootView.swift`):** `.defaultFocus($focus, .list)` kept
  pulling focus back to the list. **`n` and ⌘K never moved focus into the
  composer or the search field, even in a key, active window** (the handler
  ran, but the `@FocusState` assignment was undone). With the modifier
  removed, `onAppear` still gives the list the keyboard at launch, and `n`,
  composer typing, ↵ capture, esc back to the list, ⌘K, search typing and
  esc all work under the autopilot. This settles the "not yet verified" `n`/⌘K
  item mechanically. A human still has to check it with a real keyboard.
- **Instrumentation (`Perf/`, env-gated by the autopilot):**
  `TALLY_SPIKE_AUTOPILOT_KEYS` now also takes `return`, `esc`, `space`, `n`,
  `cmdk`, `type:<text>` (`_` for a space), `sidebar:<id|projectN>`,
  `wait:<ms>` and `log:`. `KeyLatency` prints key→frame and key→idle per kind
  of key (`return`, `return (field)`, `type`, …). `TimedBackend` times
  `complete`, `setQuery`, `chooseSidebar` and `capture` from the call to idle
  and to the frame. Completion is measured this way, from commit to frame: the
  call happens when the 460 ms animation ends, so the animation's duration is
  excluded by construction. The ↵ key itself is measured separately.
- **Prototype (step 7), off by default:** `TALLY_SPIKE_FIRST_PAGE=N`.
  `SpikeSession::first_page(limit)` (crates/tally-ffi) returns a fresh row
  table holding only the first N rows, with revision 0. `RustBackend` uses it
  for the launch snapshot and fetches every row once launch is interactive,
  through `DevProbe.refresh`. Any other call before then gets every row at
  once. The contract is unchanged. A known shortcut: the header count shows N
  until the rest arrives, so the real version should carry the total. It can
  be removed separately: `list.rs`/`session.rs` `first_page`,
  `RustBackend.firstPage`/`settle()`, and `DevProbe.refresh`.

## Open risks and untested items

- **No same-method GPUI baseline.** The rules forbid running the real app or
  touching its vault or Keychain, so GPUI was not timed with this proxy. The
  launch verdict above is relative to the AppKit floor, not to GPUI. This is
  the most important missing number.
- The external protocols (filmed launch, camera-measured < 16 ms, early
  overlay open) were not run for either UI.
- Real Japanese/Pinyin IME is untested in the list fields, the details modal
  and the capture overlay; only `setMarkedText` was driven programmatically.
  The details picker's filter does not go through IME.
- `@FocusState` can drift from AppKit's first responder (the details modal
  needs a key monitor; the list needed the `.defaultFocus` fix). Expect more
  of this as screens are added.
- The bridge is synchronous on the main thread. A 160 ms write at 50k freezes
  input for that long. GPUI has the same Rust cost, but the bridge adds about
  65 ms on top.
- Not measured: snooze, start and drop keys at 50k (the same code path as
  completion), scrolling at 50k with this build, dark mode, VoiceOver,
  drag-and-drop, multiple windows, and memory.
- One launch in ten at 50k was refused activation by the system, which is
  normal for a terminal launch but should be watched in a real bundle.

## Recommendation: **go with conditions**

The SwiftUI layer itself is cheap enough for Tally. On this machine its launch
overhead over pure AppKit is about 15–35 ms, main-thread work per key is a few
milliseconds, and the capture overlay opens in 33 ms p50 and 47 ms p95. What
fails the gates is shared Rust work, which fails GPUI too, plus a fixable
bridge cost. Commit to the rewrite only after these conditions are met:

1. **Measure GPUI with the same proxy and the external protocol** on a
   disposable vault (no Keychain). Continue only if the SwiftUI shell's
   launch-to-interactive is within about 30 ms of GPUI's (mock-size and 50k).
   Today the spike sits 116 ms above the AppKit floor, and most of that is the
   spike's own content, which can be cut: use the AppKit lifecycle instead of
   SwiftUI `App` (≈ 20 ms in the floor test), and register fonts lazily or off
   the critical path.
2. **Fix the bridge before porting more screens.** Send row diffs
   (insert/remove/move) instead of the full order on every change, keep the
   Swift row array incremental, and ship the first-page launch snapshot with a
   total count. Target: the bridge adds ≤ 10 ms to any 50k call (it adds about
   65 ms today).
3. **Take writes off the main thread.** Make `complete`/`capture`/`snooze`
   async: optimistic UI now, commit in the background, reconcile on the
   snapshot. Otherwise the shared 98 ms Rust write blocks input at 50k.
4. **Fix the shared Rust costs on their own merit:** the view-model refresh
   (≈ 51–69 ms at 50k) and the store write (≈ 42 ms). These block the 50k gate
   for GPUI as well.
5. **Human checks before sign-off:** real Japanese and Pinyin IME in every
   field; `n`, ⌘K, esc and ↵ focus flows with a real keyboard; VoiceOver on
   the list.

If condition 1 shows GPUI launching materially faster (more than about 50 ms
better at the same size), the answer becomes no-go for the list window:
Tally's top requirement is speed, and a rewrite should not give up launch time.

## Rough migration estimate (one engineer, after the conditions)

| Area | GPUI today (lines) | Estimate |
|---|---|---|
| App shell, lifecycle, menus, shortcuts, theme, fonts (`app.rs`, `theme.rs`, `shortcuts.rs`, `icons.rs`) | ≈ 5,700 | 6–9 days |
| Bridge to production: full view-model surface, async writes, row diffs, errors | n/a | 8–12 days |
| Task list + sidebar + search + composer (spiked; `task_list.rs`, `sidebar.rs`, `text_field.rs`, drag preview) | ≈ 5,700 | 7–10 days (drag-and-drop, hover, context menus, accessibility) |
| Details modal (prototype exists; `details.rs`, `markdown.rs`) | ≈ 2,600 | 6–8 days |
| Capture overlay (prototype exists; `capture_overlay.rs`) | ≈ 800 | 3–4 days |
| Management (projects, folders, people) | ≈ 1,100 | 4–6 days |
| Triage, Day, Calendar, Focus, Overview, Waiting | ≈ 2,000 | 10–14 days |
| Gates, IME, VoiceOver, packaging, QA | n/a | 8–10 days |
| **Total** | ≈ 18,000 | **≈ 52–73 engineer-days (2.5–3.5 months)** |

## Reproducing

```sh
scripts/build-ffi.sh && (cd apps/macos-spike && swift build -c release)
# wrap .build/release/TallySpike in a .app (CFBundleIdentifier dev.tally.spike,
# NSPrincipalClass NSApplication) with TallySpike_TallySpike.bundle copied into
# Contents/Resources and next to Contents, then:
TALLY_SPIKE_BACKEND=rust TALLY_SPIKE_RESEED=1 TALLY_SPIKE_SEED=50000 \
  TALLY_SPIKE_AUTOPILOT=1 TALLY_SPIKE_AUTOPILOT_KEYS= TallySpike.app/Contents/MacOS/TallySpike   # seed once
TALLY_SPIKE_BACKEND=rust TALLY_SPIKE_AUTOPILOT=1 TALLY_SPIKE_AUTOPILOT_KEYS= …/TallySpike        # launch timing
TALLY_SPIKE_BACKEND=rust TALLY_SPIKE_AUTOPILOT=1 TALLY_SPIKE_LATENCY_EVERY=0 …/TallySpike        # navigation
# row-changing (10 completions, 3 searches, 10 sidebar switches, 5 captures):
TALLY_SPIKE_AUTOPILOT_KEYS='wait:300,3xdown,1xreturn,wait:700,…(×10),1xcmdk,type:review,1xesc,1xcmdk,type:call,1xesc,1xcmdk,type:fix_the,1xesc,sidebar:inbox,sidebar:all,sidebar:project1,sidebar:all,sidebar:today,sidebar:all,sidebar:inbox,sidebar:all,sidebar:project2,sidebar:all,1xn,type:buy_milk,1xreturn,type:call_ana,1xreturn,type:fix_tap,1xreturn,type:book_flights,1xreturn,type:pay_rent,1xreturn,1xesc'
# capture overlay (never ⌥Space; Finder as the previous app):
TALLY_SPIKE_CAPTURE=1 TALLY_SPIKE_HOTKEY=ctrl+alt+cmd+space TALLY_SPIKE_CAPTURE_BENCH=20 \
  TALLY_SPIKE_CAPTURE_PREVIOUS=com.apple.finder TALLY_SPIKE_CAPTURE_EXIT=1 …/TallySpike
# first-page prototype:
TALLY_SPIKE_FIRST_PAGE=60 TALLY_SPIKE_BACKEND=rust …
```

## Addendum: same-method GPUI baseline (condition 1)

Measured after the main pass, with one external harness for both apps so the
method is identical: launch through LaunchServices (activating), take the new
process's kernel start time, poll the window server every 2 ms until the app
owns an on-screen layer-0 window and is frontmost, then quit it normally and
wait 2 s. Ten timed runs each; one untimed warm-up launch seeds the spike
vault. Release builds; load average 5.2–6.8.

| App | p50 | p95 | min | max |
|---|---|---|---|---|
| GPUI Tally 0.1.0 (installed build, the user's real vault; launch and quit only) | 288 ms | 328 ms | 230 ms | 328 ms |
| SwiftUI spike, Rust backend, 200 tasks | 376 ms | 427 ms | 367 ms | 427 ms |
| SwiftUI spike, Rust backend, 5,000 tasks | 389 ms | 447 ms | 363 ms | 447 ms |

GPUI is about 90 ms faster at p50, past the ~50 ms threshold condition 1 set.
**Verdict for the list window as built: no-go.** Caveats: the real vault's
task count is not known to the spike (no task data was read), and the
harness's end point is "window on screen and frontmost", not a painted frame;
both apps are held to the same end point.

Known contributors to the gap, from the main pass: SwiftUI's `App`
lifecycle (about 33 ms over AppKit hosting SwiftUI), runtime font
registration (about 33 ms; a bundled app can use `ATSApplicationFontsPath`
instead), and the first full snapshot across the bridge. Closing ~90 ms is
plausible but unproven; re-run this harness after any attempt.

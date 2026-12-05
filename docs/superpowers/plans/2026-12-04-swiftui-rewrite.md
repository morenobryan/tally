# SwiftUI rewrite plan

**Decision (user, 2026-12-04):** replace the GPUI interface with SwiftUI and
remove GPUI completely. Native controls matter more than the ~90 ms launch
gap measured in the spike (`docs/superpowers/handover/2026-12-04-swiftui-spike-results.md`).

## Rules for every agent

1. **SwiftUI first.** Use SwiftUI wherever it can deliver the behaviour. Reach
   for AppKit only when SwiftUI cannot meet a behaviour or a performance need,
   and mark each use with a `// AppKit:` comment saying why. Known cases from
   the spike: the 50k-row list (NSTableView), the capture panel (non-activating
   NSPanel), the global hotkey (Carbon), key monitoring around IME.
2. **Preserve behaviour.** The GPUI app is the specification. Before building a
   screen, write `docs/superpowers/parity/<screen>.md`: every behaviour of
   that screen (keys, clicks, menus, refusals, notices, focus, animation,
   empty states, light/dark), taken from the Rust UI code and its tests. Each
   item is ticked only after you observe it working, or marked with why not.
3. **Logic stays in Rust.** Swift renders snapshots and forwards intent. Do not
   re-implement domain rules in Swift. If a screen needs logic that lives in
   `crates/tally-app` today, it belongs in `crates/tally-shell` (Rust),
   written by the Rust agent. Note it in your report.
4. **Backends are protocols.** Each screen defines `protocol <Screen>Backend`
   in its folder, mirroring the Rust view model's API (method names, snapshot
   fields), plus a behaviourally faithful mock. The real app adapts them over
   the bridge in wave 2.
5. **Strings go through `L("…")` / `LF("…{}", x)`** (plain literals only),
   so the Rust PT_BR catalog stays the single source of translations.
6. **Theme:** use `PaperInk` and `TallyType`/`TallyShadow` (Theme/). Match the
   Rust look; screenshots in light and dark.
7. **Tests:** `swift test` covers Swift-side logic (key routing, snapshot
   handling, view models); Rust tests cover behaviour.
8. **Safety:** never run `/Applications/Tally.app`, open the real vault at
   `~/Library/Application Support/Tally`, touch the Keychain, change system
   settings, or post ⌥Space. Test windows may take focus; keep runs short.

## Layout

```
apps/macos/TallyUI/        SwiftPM package: all screens, no Rust dependency
  Sources/TallyUI/Theme/      PaperInk, TallyType, TallyShadow (lead)
  Sources/TallyUI/Shared/     Foundation (L, fonts, AppMode, InlineSpanModel,
                              BackendError), Gallery registry (lead);
                              Icons/ (Shell agent); Markdown/ (List agent)
  Sources/TallyUI/Screens/<S>/  one folder per screen, owned by its agent
  Sources/TallyGallery/       TALLY_GALLERY=<screen> runs a screen on its mock
  Tests/TallyUITests/
apps/macos/App/            (wave 2) the real app: links the Rust bridge,
                           adapters, App entry, bundling
crates/tally-shell/        (wave 1) GPUI-free app orchestration from tally-app
crates/tally-ffi/          the UniFFI bridge (exists from the spike)
crates/tally-viewmodel/    view models (exists)
apps/macos-spike/          reference only; deleted in wave 4
```

## Waves

**Wave 1 (parallel):**

| Agent | Owns | Scope (Rust reference) |
|---|---|---|
| R1 shell core | `crates/tally-shell/`, `crates/tally-app/` | move every GPUI-free piece of `app.rs`/`startup.rs` (startup load with VaultLock + Keychain, startup errors, capture, undo/redo, completion begin/flush, backup, wakes, template materialisation, rollover, theme preference, mode state) into `tally-shell` with its tests; `tally-app` keeps working on top of it |
| Shell | `Screens/Shell/`, `Shared/Icons/` | window shell, sidebar (`sidebar.rs`), mode switching, menus and shortcuts (`install_menu`), shortcuts sheet (`shortcuts.rs`), startup error screen, appearance menu, backup action, Tabler icons |
| List | `Screens/List/`, `Shared/Markdown/` | `task_list.rs` list column: header (WIP meter ±), project header, search, rows with inline markdown, headings, composer, footer, completion animation, keyboard, delegate picker, context menus, drag and drop, double-click to open details |
| Details | `Screens/Details/` | `details.rs` modal, notes markdown view, delegate flow |
| Management | `Screens/Management/` | `management.rs`: projects, folders, sections, people, icons, colours |
| Triage + Waiting | `Screens/Triage/`, `Screens/Waiting/` | `triage.rs`, `waiting.rs` |
| Day | `Screens/Day/` | `day.rs`: blocks, proposals, held lane |
| Calendar + Focus + Overview | `Screens/Calendar/`, `Screens/Focus/`, `Screens/Overview/` | `calendar.rs`, `focus.rs`, `overview.rs` |
| Capture | `Screens/Capture/` | `capture_overlay.rs` + hotkey + prewarm + focus return |

**Wave 2:** the bridge over `tally-shell` (real vault, all view models) and
`apps/macos/App` (entry, adapters per screen, bundling with icon and
`ATSApplicationFontsPath`).

**Wave 3:** per-screen integration against the real backend; parity checklists
re-verified end to end.

**Wave 4:** delete `crates/tally-app`, GPUI and the spike; update `check.sh`
(Swift build and test), CI, `scripts/package.sh`, README; the i18n catalog test
scans Swift `L("…")` literals; final QA pass and launch measurement.

## Wave 3 ownership (integration)

Each agent wires its screen end to end: Rust orchestration moved out of GPUI
view code into its `crates/tally-shell/src/screens/<name>.rs` (`impl Shell`),
bridge exports in `crates/tally-ffi/src/screens/<name>.rs`, the Swift adapter
and screen in `apps/macos/App/Sources/Tally/Integration/<Name>Integration.swift`
(plus `Adapters/<Name>*.swift`), then re-verifies its parity checklist
against the real backend on a dev vault
(`TALLY_DEV_VAULT_DIR=$(mktemp -d) TALLY_DEV_SEED=N TALLY_DEV_SCREEN=<mode>`).
Swift-side fixes to its own TallyUI screen folder are allowed.

| Agent | Owns |
|---|---|
| App | everything in `apps/macos/App` except other agents' Integration/Adapters files; `screens/shell.rs` + `screens/capture.rs` in tally-ffi; `scripts/package-macos.sh`; TallyUI `Screens/Shell/` + `Screens/Capture/` fixes |
| List | list (ffi, shell, Integration, `ListAdapter.swift`), TallyUI `Screens/List/` + `Shared/Markdown/` |
| Details | details (ffi, shell, Integration), TallyUI `Screens/Details/` |
| Management | management (ffi, shell, Integration), the management view-model bug fixes in tally-viewmodel, TallyUI `Screens/Management/` |
| Triage + Waiting | triage, waiting |
| Day | day |
| Calendar + Focus + Overview | calendar, focus, overview |

Shared files (`crates/tally-ffi/src/common.rs`, `screens/mod.rs`,
`crates/tally-shell/src/shell.rs`, `crates/tally-viewmodel/src/view_model.rs`,
TallyUI `Shared/`): minimal, additive edits only; say exactly what changed.
`planning_explanation` now lives in `tally_viewmodel::explain`.

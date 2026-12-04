# SwiftUI spike plan

**Question the spike answers:** can a SwiftUI shell over the existing Rust view
model meet Tally's gates (launch-to-interactive < 200 ms, visible interaction
< 16 ms, 50k-task vault startup < 200 ms; see `docs/qa/v1-checklist.md` §2)
with keyboard-first behaviour intact, and what does the bridge cost?

**Scope:** the list window only: sidebar, task list (rows, section headings,
selection, keyboard navigation, completion), search field, new-task composer.
No details modal, triage, day, calendar, focus, overview, capture overlay.

**Out of scope:** shipping. Nothing here replaces the GPUI app. The spike
never opens the real vault or touches the Keychain.

## Architecture

```
SwiftUI views ──▶ TallyBackend (Swift protocol, Contract/Backend.swift)
                    ├─ MockBackend          (wave 1, UI work)
                    └─ RustBackend adapter  (wave 2)
                          ▼
                 tally-ffi  (UniFFI, crates/tally-ffi)
                          ▼
                 tally-viewmodel  (extracted from tally-app, crates/tally-viewmodel)
                          ▼
                 tally-core · tally-store
```

- **Bridge:** UniFFI 0.33 in proc-macro mode (no UDL). The bridge crate keeps
  the workspace lints, `unsafe_code = "forbid"` included: rustc does not report
  `unsafe_code` for tokens from an external proc macro, so UniFFI's generated
  scaffolding needs no exception (verified in wave 1).
- **Spike vault:** `~/Library/Application Support/TallySpike/spike.db`, opened
  with `TaskStore::open(path, key)` and a fixed, documented dev key. Never
  `VaultLock::resolve_key`/`MacKeychain`. Fixture seeding writes N tasks
  (default 200; 5k and 50k modes) with projects, sections and people.
- **Swift package:** `apps/macos-spike` (SwiftPM, macOS 14+, Swift 6 tools in
  Swift 5 language mode). The Rust static library and UniFFI's generated Swift
  and C header are produced by `scripts/build-ffi.sh` into
  `apps/macos-spike/Generated/` (git-ignored) and linked in wave 2.

## The contract (owned by the lead)

- `apps/macos-spike/Sources/TallySpike/Contract/Backend.swift`: the view
  models (`TaskRowModel`, `HeadingModel`, `SidebarItemModel`, `ListSnapshot`),
  `ListKey`, and the `@MainActor protocol TallyBackend`. Every call returns
  the next snapshot to draw.
- `apps/macos-spike/Sources/TallySpike/Theme/PaperInk.swift`: Paper & Ink
  colours (light/dark dynamic) and metrics, identical to
  `crates/tally-app/src/ui/theme.rs`.

Agents do not edit contract files. If one is wrong, say so in the report.

## Wave 1 (parallel, isolated worktrees)

| Agent | Owns | Delivers |
|---|---|---|
| A · view-model crate | `crates/tally-viewmodel/`, `crates/tally-app/` | `view_model`, `i18n` (+`i18n/errors.rs`), `markdown`, `details`, `drag` moved into a library crate; `tally-app` uses it; `scripts/check.sh` green |
| B · bridge infra | `crates/tally-ffi/`, `scripts/build-ffi.sh` | UniFFI setup; spike vault open + fixture seeding (`seed(count)`), a `SpikeSession` object with a minimal export (open, task count) proving the toolchain end to end; build script emitting the static lib, Swift bindings, header and modulemap into `apps/macos-spike/Generated/` |
| C · app shell | `App/`, `Mock/`, `Perf/`, `Resources/` in the Swift package | window chrome (transparent title bar, 1040×720, min 760×560), font registration, realistic `MockBackend` (fixtures; `TALLY_SPIKE_ROWS=5000`), launch-to-interactive and key-to-frame timing printed to stderr like `TALLY_TRACE` |
| D · list UI | `Views/`, `Input/` in the Swift package | `RootView` with sidebar + list, rows (priority dot, title, meta, rounded inset selection pill), section headings, search and composer inline fields (bare at rest, boxed when focused), keyboard (↑/↓, j/k, ↵ complete, space, s, x, n, ⌘K, esc), the ink-strike completion animation |

## Wave 2 (one agent, after wave 1 merges)

E · integration: `SpikeSession` exports over `tally-viewmodel` matching the
contract; `RustBackend: TallyBackend` adapter; link the generated library in
`Package.swift`; run against 200, 5k and 50k seeded vaults; measure the gates;
write `docs/superpowers/handover/2026-12-04-swiftui-spike-results.md` with
numbers, what worked, what needed AppKit, and a go/no-go recommendation.

## Done means

- `scripts/check.sh` stays green on the branch (Rust side).
- `swift build` succeeds in `apps/macos-spike`.
- The results document exists with measured numbers, not estimates.

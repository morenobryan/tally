# Tally

Tally is a local, encrypted, keyboard-first to-do app for macOS. It is built in
slices; this repository contains the **v0 fast list**: capture a task from
anywhere with a global hotkey, see it in one list, scan it, complete it, snooze
it, and search it. There are no accounts, no sync, and no network calls.

## Requirements

- macOS on Apple silicon or Intel.
- Rust **1.100.0**, pinned by `rust-toolchain.toml`. `rustup` installs it
  automatically on first build.
- Xcode Command Line Tools, for the macOS frameworks GPUI and the keychain code
  link against.
- Xcode's Metal Toolchain, for the GPUI Metal shaders that the release build
  compiles and embeds:

  ```sh
  xcodebuild -downloadComponent MetalToolchain
  ```

  On a machine without it, build with `--features runtime-shaders` to compile
  the shaders at launch instead (see [Startup cost](#startup-cost-and-acceptance)).
- For the full gate only: `cargo-nextest` and `cargo-deny`.

```sh
cargo install cargo-nextest cargo-deny --locked
```

SQLCipher and its OpenSSL are compiled from vendored sources by `rusqlite`;
Homebrew libraries are not required.

## Build and run

```sh
cargo run --locked -p tally-app --release
```

The first build compiles GPUI and the bundled SQLCipher, which takes a while.
Later builds are incremental. The binary lands at
`target/release/tally-app`; run it directly to open the release build:

```sh
./target/release/tally-app
```

Without Xcode's Metal Toolchain, use the fallback feature. It compiles shaders
at launch and is for development only, not startup acceptance:

```sh
cargo run --locked -p tally-app --release --features runtime-shaders
```

A debug build works too, but use the release binary for
[startup acceptance](docs/qa/v0-checklist.md#1-launch-to-interactive-release-acceptance).

On first launch Tally creates its database and a random 256-bit key. It opens a
single task-list window and registers the capture hotkey.

## Where your data lives

- **Database:** `~/Library/Application Support/Tally/tally.db`, plus the usual
  SQLite `-wal` and `-shm` files while Tally is running. It is encrypted with
  SQLCipher; the plaintext never touches disk.
- **Key:** a 32-byte generic password in your login keychain, service
  `dev.tally`, account `db-key`. Tally reads it at startup and applies it to
  the SQLCipher connection before reading the database. Provisioning never
  replaces an existing item.
- **Lock:** `tally.db.lock` prevents another Tally process from opening this
  vault. The file may remain after quitting; that does not mean Tally is
  running. Do not delete or replace it to get past an already-running error.

For a file backup, quit Tally with **⌘Q** and wait for all instances using the
vault to exit. Back up the closed encrypted database and its **matching,
restorable Keychain item** as a pair. Keep the database and any SQLite
sidecars that remain together: a nonempty `-wal` can contain committed tasks
not yet in `tally.db`. Never copy `tally.db` alone while Tally is running or
mix sidecars from different copies. For an online backup, use a consistent
encrypted snapshot of the SQLite files and preserve its matching key; v0
does not supply an online backup tool. Verify recovery on an isolated copy.

## Recovering from a missing or wrong key

Tally never silently creates a new database over existing data. Depending on
what is missing, its startup window (and stderr) says one of:

| Symptom | Message | What to do |
| --- | --- | --- |
| Another process holds the vault | "Tally is already running for this database." | Use the existing Tally or quit it with ⌘Q, then retry. Do not remove the lock file. |
| Database exists, keychain item does not | "The task database exists, but its key is missing from your keychain." | Restore the `dev.tally` / `db-key` item, or the whole login keychain, from a backup. If you restored `tally.db` from a backup, restore its key too. |
| Keychain item exists, database does not | "A database key exists, but the database file is missing." | Restore `~/Library/Application Support/Tally/tally.db` from a backup with the matching key. |
| Keychain item does not unlock the file | "The database key does not unlock the task database." | Restore the matching key. Without it the encrypted data cannot be recovered. |

There is no in-app key export or re-entry screen in v0. Recovering the
keychain item requires a matching restorable Keychain backup. If the very
first launch was interrupted before a database file was created, the leftover
key looks identical to a missing database. Only if you are certain no tasks
were ever saved should you quit Tally and remove the orphaned `dev.tally` /
`db-key` item to retry setup. Otherwise recover the matching database rather
than deleting its key.

For recovery testing, use a disposable macOS account or VM with synthetic
data and a separate Keychain. Do not change a real database or Keychain to
simulate a failure. See the [recovery checklist](docs/qa/v0-checklist.md#5-wrong-key-and-missing-key-recovery-messages).

## Using Tally

### Capture from anywhere

Press **⌥Space** (`Option`+`Space`). A borderless panel opens over the current
app, focused, with one field:

- **Enter** files the task into the inbox (P4, admin) and closes the panel.
- **Esc** cancels without filing.
- **⌘V** pastes plain text, folding line breaks into spaces.
- When the panel closes, focus returns to the app you were in.

The field understands a small deterministic token grammar. Recognized tokens
are removed from the title; anything else stays in the title, word for word.

| Token | Meaning |
| --- | --- |
| `!p1` … `!p4` | priority |
| `/deep`, `/reactive`, `/admin` | kind of work |
| `~today`, `~tomorrow`, `~fri`, `~2026-12-01` | due date |
| `^today`, `^tomorrow`, `^fri`, `^2026-12-01` | deadline |

Examples:

```text
Reply to Priya !p2 ~tomorrow
Draft the migration plan /deep ^2026-12-04
Book the dentist ~fri
```

Titles are trimmed and limited to 500 Unicode grapheme clusters. A rejected
or failed save leaves the exact draft in the field; Tally closes the panel
only after a successful save or when you cancel.

Capture still files when the task-list window is closed. Use **Tally →
Show List** (**⌘1**) or reopen from the Dock to see your tasks again. Use
**Tally → Capture…** (**⌘⇧N**) to capture from Tally without the global shortcut.

### The list

| Key | Action |
| --- | --- |
| `j` / `↓`, `k` / `↑` | move the selection |
| `Enter` | complete the selected task |
| `s` | snooze the selected task until tomorrow at 09:00 local time |
| `⌘K` | focus the search field |
| `Esc` | clear the search and return focus to the list |

Search is a case-insensitive substring match over titles and notes, evaluated
against the in-memory index. The list shows open tasks (inbox, active, waiting);
future snoozes are hidden. An open list refreshes at expiry without clearing
its search or moving a still-visible selection. Activation also checks for
overdue wakes. Completed tasks stay in the database and event log but leave
the open list. Held `Enter` or `s` does not intentionally issue repeated
commands; held navigation still moves the selection.

If the hotkey cannot be registered — usually because another app already owns
`⌥Space` — Tally prints
`tally: global hotkey alt+space is unavailable: …` to stderr and the list stays
fully usable, including local **Capture…**. Free the shortcut in the other app
and relaunch to restore the global hotkey; v0 has no hotkey-remapping UI.
The Carbon hotkey does not require Accessibility permission.

## Known v0 limitations

- **The revised <200 ms launch-to-interactive target is not yet externally
  measured.** A warm in-process proxy is 134–136 ms to first render, within the
  target but not acceptance evidence. See
  [startup cost](#startup-cost-and-acceptance); the external checklist
  procedure remains the release acceptance method.
- **Focus restore is best-effort.** Tally asks the previous app to activate
  after closing the overlay; a slow or unresponsive app may take a moment.
- **Limited text editing.** Capture supports marked IME text, paste and
  grapheme backspace, not a general-purpose editor with arbitrary cursor
  movement, selection or click-to-position. The list's search field is simpler.
- **Snooze has one target:** tomorrow at 09:00 local. There is no snooze menu
  or custom wake time in v0.

## Startup cost and acceptance

The release build compiles GPUI's Metal shaders at build time and embeds the
resulting library; that is the release default. On this Mac (Mac14,2, macOS
27.2.1), five matched warm pairs measured no warm startup difference between
precompiled shaders and `--features runtime-shaders`: medians of 134 ms
precompiled versus 136 ms runtime, with a median paired difference of −4 ms.
Precompiled shaders removed a one-time ~350–510 ms Metal shader-cache fill on
the first launch of each new binary; later launches of that binary did not
repeat it.

The launch-to-interactive release target is **<200 ms**, revised from 100 ms on
2026-11-30. Measurement showed GPUI 0.2.2/AppKit initialization alone takes
~55 ms before Tally's callback: 37 ms querying the keyboard layout and 18 ms in
AppKit `sharedApplication`. A warm in-process proxy reaches entry into the
first task-list render at 134–136 ms. That proxy is within 200 ms, but it
excludes pre-main launch, presentation, and input, so it is not
launch-to-interactive evidence. The [external launch
procedure](docs/qa/v0-checklist.md#1-launch-to-interactive-release-acceptance)
remains the release acceptance method and has not been run for this build.

## Tests, lints, and benchmarks

The single verification entry point is:

```sh
./scripts/check.sh
```

It runs, in order: `cargo fmt --all --check`,
`cargo clippy --locked --workspace --all-targets -- -D warnings`,
`cargo nextest run --locked --workspace --no-tests=fail`, and
`cargo deny --locked check`. It must exit 0 before a release.

The index benchmark is deliberately **not** part of `check.sh` (it is a
measurement, not a correctness gate). Run it on the machine whose cold start
you care about:

```sh
cargo bench -p tally-core index_build
```

`index_build` builds 50,000 tasks with `Task::new` inside the bench (no fixture
data is committed) and reports the time for `TaskIndex::new` alone. The v0
microbenchmark target is under 60 ms; it excludes store open, task reads and
decoding, view-model refresh, and UI. The [50k encrypted fixture check](docs/qa/v0-checklist.md#14-production-shaped-50k-encrypted-startup)
is separate.

### Startup phase diagnostic

Set `TALLY_TRACE=1` to print one diagnostic line to stderr after startup
setup and first task-list render entry have both been observed:

```sh
TALLY_TRACE=1 ./target/release/tally-app
```

```text
tally startup phases: vault=Nms key=Nms open=Nms index=Nms view_model=Nms gpui_init=Nms gpui_ready=Nms list_window=Nms capture_setup=Nms render_entry=Nms
```

`index` includes task loading/decoding and controller/index construction.
`gpui_init` times `Application::new`; `gpui_ready` times `run` to its callback.
`list_window` covers list window/options setup and may include render entry.
`vault` covers vault path preparation and locking; `key` includes validation
of the database path and Keychain work. `capture_setup` covers menu/hotkey
registration and scheduling, not hidden overlay creation. The initial hidden
panel is prewarmed after a list frame opportunity; its separate `tally capture
prewarm` line times window setup. A capture request that arrives first can pay
window creation on demand and must be included in early-open measurements.
`render_entry` is elapsed from inside `main` to entry
into the first list render. It excludes pre-main work and does not establish
that any pixels are visible or that input responds. Fields can overlap that
milestone; do not sum them or treat `render_entry` as an acceptance
measurement.
No phase trace is printed without `TALLY_TRACE=1`.

The app loads the key, store, and index synchronously. It uses GPUI's event
loop and executor, including an async hotkey listener; the app does not
start a separate async runtime. This is not an async-free startup.

The manual acceptance pass for a release is in
[`docs/qa/v0-checklist.md`](docs/qa/v0-checklist.md).

## v0 scope boundary

This slice is the fast list, not the full product described in the design.
Deliberately **not** here yet:

- Projects, sections, people, and delegation.
- The day planner, calendar blocks, the held lane, and WIP limits.
- Recurring tasks, reminders, notifications, and launch at login.
- Undo, task editing (title/notes/priority after capture), and drag reordering.
- The read-only MCP server, the Unix socket, and diagnostics.
- Sync, accounts, sharing, and any network I/O.

`@project`, `#section`, and `/to:person` are reserved by the capture grammar for
later slices; today they stay in the title rather than being applied.

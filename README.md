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
- For the full gate only: `cargo-nextest` and `cargo-deny`.

```sh
cargo install cargo-nextest cargo-deny --locked
```

SQLCipher and its OpenSSL are compiled from vendored sources by `rusqlite`;
Homebrew libraries are not required.

## Build and run

```sh
cargo run -p tally-app --release
```

The first build compiles GPUI and the bundled SQLCipher, which takes a while.
Later builds are incremental. The binary lands at
`target/release/tally-app`; run it directly to measure the release startup path:

```sh
./target/release/tally-app
```

A debug build works too, but the startup budget is measured against the release
binary.

On first launch Tally creates its database and a random 256-bit key. It opens a
single task-list window and registers the capture hotkey.

## Where your data lives

- **Database:** `~/Library/Application Support/Tally/tally.db`, plus the usual
  SQLite `-wal` and `-shm` files while Tally is running. It is encrypted with
  SQLCipher; the plaintext never touches disk.
- **Key:** a 32-byte generic password in your login keychain, service
  `dev.tally`, account `db-key`. Tally reads it at startup with `PRAGMA key`
  before any other statement.

Back up both the database **and** the keychain item (or `login.keychain-db`).
The database is useless without its key, and Tally deliberately refuses to
paper over a mismatch.

## Recovering from a missing or wrong key

Tally never silently creates a new database over existing data. Depending on
what is missing, its startup window (and stderr) says one of:

| Symptom | Message | What to do |
| --- | --- | --- |
| Database exists, keychain item does not | "The task database exists, but its key is missing from your keychain." | Restore the `dev.tally` / `db-key` item, or the whole login keychain, from a backup. If you restored `tally.db` from a backup, restore its key too. |
| Keychain item exists, database does not | "A database key exists, but the database file is missing." | Restore `~/Library/Application Support/Tally/tally.db` from a backup. Only remove the keychain item if you intend to start over. |
| Keychain item does not unlock the file | "The database key does not unlock the task database." | Restore the matching key. Without it the encrypted data cannot be recovered. |

There is no in-app key export or re-entry screen in v0. Recovering the
keychain item means restoring it with Keychain Access or from a keychain backup
(Time Machine keeps `~/Library/Keychains/login.keychain-db`).

If you have decided the data is not worth keeping, this **destroys every task**
and starts a fresh install:

```sh
rm ~/Library/Application\ Support/Tally/tally.db*
security delete-generic-password -s dev.tally -a db-key
```

Relaunch Tally afterwards; it generates a new key and database.

## Using Tally

### Capture from anywhere

Press **⌥Space** (`Option`+`Space`). A borderless panel opens over the current
app, focused, with one field:

- **Enter** files the task into the inbox (P4, admin) and closes the panel.
- **Esc** cancels without filing.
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

Titles are trimmed and limited to 500 Unicode grapheme clusters. An over-long
or empty title is rejected with the text kept in the field, so nothing is lost.

If the task-list window has been closed, Tally cannot file a capture. The
overlay keeps your text and says "the task list is closed — reopen it to save
this". v0 has no command to reopen the list once it is closed; quit Tally,
relaunch, and capture again.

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
future snoozes are hidden until their moment. Completed tasks stay in the
database and event log but leave the open list.

If the hotkey cannot be registered — usually because another app already owns
`⌥Space` — Tally prints
`tally: global hotkey alt+space is unavailable: …` to stderr and the list stays
fully usable. Free the shortcut in the other app and relaunch; v0 has no
hotkey-remapping UI.

## Known v0 limitations

- **Cold start is above the 100 ms design target** on the current build. The
  traced phases show the keychain, database, and index together take about
  10 ms; the rest is GPUI application and first-window startup. This build uses
  GPUI's `runtime_shaders` feature because the development host has only the
  Command Line Tools, so Metal shaders are compiled at launch instead of at
  build time; that is likely part of the gap. Measure your own machine with
  `TALLY_TRACE=1` before trusting a number.
- **The list cannot be reopened after its window is closed** without quitting
  and relaunching. The capture overlay stays usable but cannot file; see above.
- **Focus restore is best-effort.** Tally asks the previous app to activate
  after closing the overlay; a slow or unresponsive app may take a moment.
- **Input is append-and-backspace.** The overlay has no arrow-key editing,
  selection, click-to-position, or dedicated paste binding; IME composition is
  supported.
- **Snooze has one target:** tomorrow at 09:00 local. There is no snooze menu
  or custom wake time in v0.

## Tests, lints, and benchmarks

The single verification entry point is:

```sh
./scripts/check.sh
```

It runs, in order: `cargo fmt --all --check`,
`cargo clippy --workspace --all-targets -- -D warnings`,
`cargo nextest run --workspace --no-tests=pass`, and `cargo deny check`. It must
exit 0 before a commit.

The index benchmark is deliberately **not** part of `check.sh` (it is a
measurement, not a correctness gate). Run it on the machine whose cold start
you care about:

```sh
cargo bench -p tally-core index_build
```

`index_build` builds 50,000 tasks with `Task::new` inside the bench (no fixture
data is committed) and reports the time for `TaskIndex::new` alone. The v0
target is under 60 ms.

### Cold-start trace

Set `TALLY_TRACE=1` to print one line to stderr when the list first renders:

```sh
TALLY_TRACE=1 ./target/release/tally-app
```

```text
tally startup: key=Nms open=Nms index=Nms first_frame=Nms
```

The fields are: keychain key resolution, `SQLCipher` open plus migrations,
reading every task and building the index, and the top of `main` to the first
render (the total). The 100 ms cold-start budget applies to `first_frame`.
Without `TALLY_TRACE=1` the app is silent.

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

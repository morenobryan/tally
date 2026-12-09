# Tally

Tally is a local, encrypted, keyboard-first to-do app for macOS. It is built in
slices; this repository contains **v5 backups and release polish** — one-action
encrypted vault backups with documented restore — on top of **v4 diagnostics**,
a Model Context Protocol (MCP) server for local AI clients, **v3
delegation and chase**, the v2c focus and day week strip, the v2a day
planner, and v2b undo: capture a task from anywhere with a global hotkey, drain
the inbox one task at a time, organise work into projects and sections, keep a
visible WIP limit, delegate work to people and chase it, plan today into time
blocks with accept-or-refuse proposals, handle urgent interruptions in a held
lane, see the week at the top of Day, focus one project, see each project's
overdue count in the sidebar, and back up the vault without quitting — while still completing,
snoozing and searching the fast list from v0. There are no accounts, no sync,
and no network calls. The app is native SwiftUI over a Rust core (see
[Architecture](#architecture)). Vaults created by v0 or v1 are
upgraded automatically to schema v8 (see
[Upgrading older vaults](#upgrading-older-vaults)). The MCP server is a
separate process; see
[Reading Tally with an AI client](#reading-tally-with-an-ai-client-mcp).

## Requirements

- **macOS 14 (Sonoma) or later**, on Apple silicon or Intel. The Swift packages
  target macOS 14.
- **Xcode** with Swift 6 (Swift tools 6.0), for `swift build`, `actool` (the
  app icon) and `codesign`. The Command Line Tools alone build the Swift
  packages; packaging the app icon needs the full Xcode.
- Rust **1.100.0**, pinned by `rust-toolchain.toml`. `rustup` installs it
  automatically on first build.
- For the full gate only: `cargo-nextest` and `cargo-deny`.

```sh
cargo install cargo-nextest cargo-deny --locked
```

SQLCipher is compiled from vendored sources by `rusqlite` and encrypts with
Apple's CommonCrypto (Security.framework), so neither OpenSSL nor Homebrew
libraries are required. Leave `OPENSSL_DIR` unset: when it is set,
`libsqlite3-sys` links that OpenSSL instead.

## Build and run

The app is two Swift packages over a Rust static library. Build the Rust bridge
and its Swift bindings first, then the app:

```sh
scripts/build-ffi.sh                       # crates/tally-ffi → apps/macos/App/Generated/
swift build --package-path apps/macos/App
```

Re-run `scripts/build-ffi.sh` after any change to the Rust crates. The first
build compiles the bundled SQLCipher, which takes a while; later builds are
incremental. `scripts/build-ffi.sh --debug` builds the Rust library without
optimisations (faster to compile, not representative for timing).

For daily use, build the app bundle (see [Install as a Mac app](#install-as-a-mac-app)):

```sh
scripts/package.sh            # build/Tally.app
```

On first launch the packaged app creates its database and a random 256-bit
key. It opens a single task-list window and registers the capture hotkey.

### Development runs and the dev vault

A development run never touches the real vault. Point it at a throwaway one:

```sh
TALLY_DEV_VAULT_DIR=$(mktemp -d) TALLY_DEV_SEED=500 swift run --package-path apps/macos/App Tally
```

- `TALLY_DEV_VAULT_DIR=<dir>` opens (and creates) a vault in `<dir>` with a
  fixed development key, never the Keychain. The folder may not be
  `~/Library/Application Support/Tally`. The appearance preference lives in the
  same folder.
- `TALLY_DEV_SEED=N` seeds an empty dev vault with N synthetic tasks.
- **The DEBUG guard:** a debug build (`swift build`, `swift run`) refuses to
  start without `TALLY_DEV_VAULT_DIR` and shows a startup error instead; the
  code path that opens the real vault is not compiled into debug builds.
- A **release** build (`swift build -c release`, `scripts/package.sh`) opens
  the real vault unless `TALLY_DEV_VAULT_DIR` is set, so set it whenever you
  try a release binary on throwaway data:

  ```sh
  TALLY_DEV_VAULT_DIR=$(mktemp -d) TALLY_DEV_HOTKEY=none "build/Tally Dev.app/Contents/MacOS/Tally"
  ```

- `TALLY_DEV_HOTKEY=<spec|none>` picks a dev run's capture hotkey (default
  ⌃⌥⌘Space; `none` registers nothing). A dev run refuses ⌥Space so it never
  takes the real app's shortcut.
- `TALLY_DEV_SCREEN=<mode>` opens on a screen (`list`, `day`, `focus`,
  `waiting`, `triage`); `TALLY_DEV_QUIT_AFTER=<seconds>`
  quits on a timer for scripted runs.

Each screen also runs alone on a mock backend, with no Rust at all:

```sh
TALLY_GALLERY=list swift run --package-path apps/macos/TallyUI TallyGallery
```

### The MCP server

The MCP server is a separate Rust binary in the same workspace:

```sh
cargo build --locked --release -p tally-mcp
./target/release/tally-mcp
```

Without a client on the other end of stdin, `tally-mcp` waits silently. See
[Reading Tally with an AI client](#reading-tally-with-an-ai-client-mcp) for the
client configuration.

## Architecture

```text
apps/macos/App        the app: SwiftUI entry, one adapter per screen over the bridge
apps/macos/TallyUI    every SwiftUI screen, with a protocol backend and a mock each
crates/tally-ffi      the UniFFI bridge: snapshots out, intents in (libtally_ffi.a)
crates/tally-shell    app orchestration: startup, vault lock and Keychain key,
                      capture, undo/redo, wakes, rollover, backups, per-screen logic
crates/tally-viewmodel  per-screen view models and the pt-BR catalog
crates/tally-core     domain: tasks, planning, delegation, the controller
crates/tally-store    the SQLCipher store, migrations, the undo journal
crates/tally-platform macOS pieces Rust needs: Keychain, vault paths, date formats
crates/tally-mcp      the stand-alone MCP server
```

Logic stays in Rust: Swift renders snapshots and forwards intents. Each TallyUI
screen defines a `<Screen>Backend` protocol mirroring its Rust view model; the
app implements it over the bridge, and a mock implements it for the gallery and
`swift test`. AppKit appears only where SwiftUI cannot meet a behaviour or a
performance need, each marked with an `// AppKit:` comment: the large task list
(`NSTableView`), the capture panel (a non-activating `NSPanel`), the global
hotkey (Carbon `RegisterEventHotKey`), and key monitoring around input methods.
User-visible Swift strings go through `L("…")`, `LF("…", …)` and `LN(n, "…",
"…")`, backed by the Rust pt-BR catalog, so translations have one source.

## Language

Tally follows the first preferred macOS language at launch: Portuguese uses
Brazilian Portuguese, and other languages use English. Relaunch Tally after
changing the preference. Capture syntax remains English, including `~tomorrow`,
except that a `*` repeat rule may also be pt-BR (see [Recurring tasks](#recurring-tasks));
the date fields also accept English date words, the macOS regional date format, and `YYYY-MM-DD`.

## Design and appearance

Tally uses one visual system, **Paper & Ink**: a warm paper canvas, ink serif
titles (Newsreader), Instrument Sans for content, hairline structure, and a single
sage accent. Colour is punctuation — the selection rule, priority dots, errors —
not decoration. The window has no system title bar: the sidebar and content run
to the top edge and the traffic lights sit on the sidebar, so the chrome blends
into the interface.

Light and dark are separate schemes, designed independently. By default Tally
follows the system appearance; the **Tally → Appearance** menu pins one instead:

| Choice | Result |
| --- | --- |
| Follow System | Track the macOS light/dark setting |
| Light | Always Paper |
| Dark | Always Lamp |

The choice is written to
`~/Library/Application Support/Tally/appearance` as one word (`system`, `light`,
or `dark`). Delete the file to return to the default.

The app icon follows the same appearances: paper in Light, graphite in Dark,
and a system-tinted monochrome mark in Tinted on macOS 26 or later. Older
macOS versions use the static fallback icon compiled alongside it.

### Install as a Mac app

```sh
scripts/package.sh                    # build/Tally.app
scripts/package.sh --dev              # build/Tally Dev.app, graphite + amber icon
scripts/package.sh --install          # also copy Tally.app into /Applications
scripts/package.sh --dev --install    # Tally Dev.app into /Applications
```

The script runs `scripts/build-ffi.sh` (release), builds the Swift app in
release, writes the bundle and its `Info.plist` (bundle id `dev.tally`, or
`dev.tally.dev` for the dev variant), copies the fonts (loaded through
`ATSApplicationFontsPath`) and the SwiftPM resource bundles, compiles the
layered icon with `actool`, and signs everything. When `/Applications`
is not writable, `--install` uses `~/Applications`.

Signing prefers an **Apple Development** certificate (free with an Apple ID:
Xcode ▸ Settings ▸ Accounts ▸ Manage Certificates ▸ + ▸ Apple Development).
It carries a Team ID, and the Keychain keys "Always Allow" for the vault key
on it, so after allowing once, new builds open the vault without asking. If
`security find-identity -v -p codesigning` does not list it as valid, install
Apple's [WWDR G3 intermediate](https://www.apple.com/certificateauthority/AppleWWDRCAG3.cer)
in the login keychain.

Without one, `scripts/package.sh` uses the self-signed **Tally Local Code
Signing** certificate if `scripts/make-signing-cert.sh` created it, else
ad-hoc signing; either way each new build is a new app to the Keychain, so
macOS asks again for the vault key (or pauses a few seconds) at launch.
`TALLY_SIGN_IDENTITY` overrides the identity (`-` forces ad-hoc).

The two bundles share the same vault and lock, so run one at a time. Both read
the vault key from the same Keychain item (service `dev.tally`, account
`db-key`), so a vault created by an earlier Tally build keeps opening. Unless
the build is signed with an Apple Development certificate, each new build makes
macOS ask again for keychain access to the vault key (see above). A packaged
release build opens the real vault unless
`TALLY_DEV_VAULT_DIR` is set (see
[Development runs and the dev vault](#development-runs-and-the-dev-vault)).

### Folders, icons, and shortcuts

Projects live under one optional folder — Work, Personal, a client — in the
sidebar. Folders are display names (spaces allowed), can be reordered, and
deleting one unfiles its projects without deleting them. Create them from
**+ Folder** in the sidebar or the Folders tab of the management panel.

Drag to rearrange:

- **Projects:** drag a project in the sidebar onto another project to place it
  just above or below it (an accent line shows where), joining that project's
  folder; drop it on a folder row to file it last in that folder. A move
  switches the sidebar to manual order so it shows, and ⌘Z undoes it.
- **Sections:** in a project view, drag a section heading to a new place
  between sections; a line marks the spot. "No section" always stays last.
- **Tasks into sections:** in a project view, drop a task on a section heading
  or on any task in that section to file it there; drop it under "No section"
  to take it out of its section.

Folders, projects, and sections can carry an icon from the bundled Tabler set
(about 5,500 marks, MIT). Click the icon button in the management panel or a
section heading to search by name, tag, or category. Icons are monochrome and
inherit the text colour; an icon name that this build does not know renders
nothing rather than failing.

The list has a permanent **New task…** row: click it or press `n`, type, and
press Enter. It uses the same capture grammar as everywhere else. On **Today**
a task typed there is due today, unless its text gives a due date (`~fri`); in a
project view it files into that project. The global capture window (`⌥Space`)
never adds a date. Press `?` on
any non-text screen, or choose **Tally → Keyboard Shortcuts**, for the full
reference.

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
  The MCP reader does not take this lock.
- **Backups:** `~/Library/Application Support/Tally/Backups/`, created private
  to this user (`0700`). Each backup is one encrypted copy named
  `tally-YYYYMMDD-HHMMSS.db` (`0600`), readable only with the same Keychain
  key. See [Backing up and restoring](#backing-up-and-restoring).
- **Folders and icons:** stored in the same encrypted vault (schema v6) and
  included in backups. Schema v7 adds the sidebar's manual project order
  (`projects.position`); an upgraded vault starts in name order, exactly as
  before. Schema v8 adds the recurrence columns on tasks.
- **Appearance:** `~/Library/Application Support/Tally/appearance`, one word
  (`system`, `light`, or `dark`). Set by the Tally → Appearance menu.
- **MCP audit log:** `~/Library/Application Support/Tally/mcp-audit.log`, a
  plain-text JSONL file written by `tally-mcp`. It records tool metadata only —
  never task text, titles, notes, or person names. It is created owner-only
  (`0600`, inside the `0700` support folder), append-only, and not rotated;
  delete it to clear the trail. See
  [Privacy and the audit log](#privacy-and-the-audit-log).

MCP reads use a read-only connection and work concurrently with the app. Write
tools acquire the exclusive vault lock and require Tally to be closed; they use
the same domain commands and undo journal as the app.

Tally can write a consistent encrypted backup while the vault is open; see
[Backing up and restoring](#backing-up-and-restoring). For a manual file copy,
quit Tally with **⌘Q** and wait for all instances using the vault to exit. Back
up the closed encrypted database and its **matching, restorable Keychain item**
as a pair. Keep the database and any SQLite sidecars that remain together: a
nonempty `-wal` can contain committed tasks not yet in `tally.db`. Never copy
`tally.db` alone while Tally is running or mix sidecars from different copies.
Verify recovery on an isolated copy.

## Backing up and restoring

### Back up the vault

Choose **Tally → Back Up Vault** or press **⇧⌘B** (Cmd+Shift+B). Tally writes
one backup to:

```text
~/Library/Application Support/Tally/Backups/tally-YYYYMMDD-HHMMSS.db
```

The name uses local wall-clock time. A second backup in the same second gets
`-1`, `-2`, and so on; an existing backup is never overwritten. The folder is
created private to this user (`0700`), and each backup file is owner-only
(`0600`). Tally shows `backed up to <path>` or
`could not back up: <error>` in the notice banner; there is no file dialog.

A backup is a byte copy of the encrypted SQLCipher database, not a plaintext
export. It is protected by the same 256-bit key from the login Keychain
(service `dev.tally`, account `db-key`), so it contains no readable task text.
It contains the vault database only — not the Keychain key or the plain-text MCP
audit log. Tally never writes the key into the backup, and it has no key export.
The v5 decision supersedes the design document's earlier plaintext-export and
key-display language; see the
[v5 backup decision](docs/superpowers/specs/2026-11-25-tally-design.md#v5-backup-decision-2026-12-01).

Before a manual copy, restore, or any other operation that replaces the vault or
its sidecars, quit Tally **and any MCP client**, then confirm no reader process
remains:

```sh
pgrep -fl 'target/release/tally-mcp'
```

The command must print nothing. The in-app backup can run while Tally is open,
but a concurrent reader or writer can still make the checkpoint busy; Tally
then refuses and you retry once it has finished.

Before copying, Tally checkpoints the write-ahead log
(`PRAGMA wal_checkpoint(TRUNCATE)`) and requires `PRAGMA integrity_check` to
return exactly `ok`. The copy is written to `<backup>.db.tmp`, flushed to disk,
then renamed into place; the parent folder is flushed after the rename. A
failed copy or rename removes the temporary file and leaves no partial file
under the final name. An interrupted backup's stale `tally-*.db.tmp` is removed
before the next one; unrelated files in the folder are left alone.

Tally is the only writer, and the backup runs synchronously on the UI thread
between commands, so no command can commit between the checkpoint and the copy.
A concurrent reader or writer can prevent the truncating checkpoint. Tally then
refuses the backup rather than copy an inconsistent vault; wait for it to
finish or try again later. A read-only session cannot back up at all.

### Restore from a backup

A backup is only a copy of the encrypted database. **The matching Keychain key
is required to read it.** Without that key the backup is unrecoverable: there is
no recovery screen, no key export, and no plaintext fallback. Restoring the
database without its key leaves Tally unable to open it — it reports that the
key is missing, or that the key does not unlock the database when a wrong key is
present.

To restore on the same Mac:

1. Quit Tally with **⌘Q**. Quit any MCP client and confirm no `tally-mcp`
   process remains (`pgrep -fl 'target/release/tally-mcp'` prints nothing), then
   wait for Tally to exit.
2. In `~/Library/Application Support/Tally/`, delete `tally.db-wal` and
   `tally.db-shm` if they exist. Do not restore old sidecars next to the backup;
   they belong to the database being replaced.
3. Replace `tally.db` with the chosen backup. Copy it to `tally.db` (or move it
   and keep another copy elsewhere); do not leave the backup file in the
   support folder under another name.
4. Relaunch Tally. The restored vault opens with the existing Keychain key.

The backup is a point-in-time snapshot: work done after it was written is not
in it. A backup is restored as it was written and needs no migration; an older Tally still
refuses a newer schema rather than damaging it.

To restore on another Mac, you need **both** the backup and the `dev.tally` /
`db-key` Keychain item that belongs to it. Create
`~/Library/Application Support/Tally/` if needed, copy the backup to
`~/Library/Application Support/Tally/tally.db`, and import the Keychain item
with Keychain Access or restore the login keychain from a Keychain backup. Tally
does not export or re-enter the key. A backup copied to another Mac without that
item is useless ciphertext, and a key from a different vault does not unlock it.
Keep the database and its key together as one backup unit, and rehearse a
restore on a disposable account or VM before relying on it.

## Upgrading older vaults

v0 used **schema version 1**, v1 used **schema version 2**, v2a used **schema
version 3**, v2b used **schema version 4**, v3, v4, and v5 used **schema
version 5**, folders and icons added **schema 6**, the manual project order
**schema 7**, and recurring tasks **schema 8**, which this build uses. A vault
takes every step above its stored version on first launch, so a v0 vault takes
all of them. The schema 7→8 step adds the nullable `recur_rule`,
`recur_anchor`, `series_id`, `pref_block_start_min`, `pref_block_kind`, and
`pref_block_offered_on` columns on tasks; existing tasks are not repeating and
no row is rewritten. The schema 3→4 step adds the `undo_log` journal
table and its `seq` index; it rewrites no existing table. The schema 2→3 step
added the `blocks`, `day_templates`, and `held_items` tables and the nullable
`block_id`, `planned_order`, and `activated_at` columns on tasks. The schema
1→3 step added projects, sections, persons, settings, and the task's
`project_id` and `section_id`.

Every upgrade runs in a transaction before any data is loaded, and each step
records its version only after it succeeds, so a crash leaves the last good
schema intact. Every existing task, event, project, section, person, setting,
block, template, and held row is preserved. A v3 vault upgrades with an empty
journal, so nothing from before v2b can be undone. Migrated tasks keep their
project and section and start with no block: the day plan is empty until you
accept a proposal. Today's weekday template materialises on the first v5
startup, so the Day view opens with its stored blocks and nothing scheduled.
Reopening a v5 vault does nothing.

The migrations add storage without rewriting events. The v5 step alone
normalizes a legacy `waiting` row with no assignee to `active`, keeping its
start instant; it writes no event and preserves every stored event. Migrations
cannot be reversed by an older Tally: an older binary refuses a newer schema
instead of damaging it. Back up the closed vault and its matching Keychain item
before the first v2a launch if the data matters. The
[v2a checklist](docs/qa/v2a-checklist.md#1-migrate-a-copy-of-a-v2-vault) covers a
rehearsal from a v2 copy; the [v1
checklist](docs/qa/v1-checklist.md#1-migrate-a-copy-of-a-v0-vault) keeps the
v0→v2 procedure for much older vaults.

## Recovering from a missing or wrong key

Tally never silently creates a new database over existing data. Depending on
what is missing, its startup window (and stderr) says one of:

| Symptom | Message | What to do |
| --- | --- | --- |
| Another process holds the vault | "Tally is already running for this database." | Use the existing Tally or quit it with ⌘Q, then retry. Do not remove the lock file. |
| Database exists, keychain item does not | "The task database exists, but its key is missing from your keychain." | Restore the `dev.tally` / `db-key` item, or the whole login keychain, from a backup. If you restored `tally.db` from a backup, restore its key too. |
| Keychain item exists, database does not | "A database key exists, but the database file is missing." | Restore `~/Library/Application Support/Tally/tally.db` from a backup with the matching key. |
| Keychain item does not unlock the file | "The database key does not unlock the task database." | Restore the matching key. Without it the encrypted data cannot be recovered. |

There is no in-app key export or re-entry screen in Tally. Recovering the
keychain item requires a matching restorable Keychain backup. If the very
first launch was interrupted before a database file was created, the leftover
key looks identical to a missing database. Only if you are certain no tasks
were ever saved should you quit Tally and remove the orphaned `dev.tally` /
`db-key` item to retry setup. Otherwise recover the matching database rather
than deleting its key.

For recovery testing, use a disposable macOS account or VM with synthetic
data and a separate Keychain. Do not change a real database or Keychain to
simulate a failure. See the [recovery checklist](docs/qa/v0-checklist.md#5-wrong-key-and-missing-key-recovery-messages).

## Reading Tally with an AI client (MCP)

`tally-mcp` is a local
[Model Context Protocol](https://modelcontextprotocol.io) server. An MCP-capable
client — Claude Desktop, Claude Code, an editor, or anything else that speaks
MCP — launches it and asks diagnostic questions: where the week went, what is
aging in waiting-on, what was dropped, how estimates compare with actual work.
The server speaks newline-delimited JSON-RPC 2.0 over stdin/stdout. It makes no
network calls; nothing leaves the machine unless the client sends it to its
model provider.

### Build and client configuration

`scripts/package.sh` builds the server into the app bundle, signed like the
app, so it always matches the vault version the installed app writes:

```sh
claude mcp add --scope user tally /Applications/Tally.app/Contents/MacOS/tally-mcp
```

The first call asks once for Keychain access to the vault key; choose
**Always Allow**. To run it outside the bundle, `cargo build --release -p
tally-mcp` produces `target/release/tally-mcp`. Point a stdio MCP client at
the absolute path of either:

```json
{
  "mcpServers": {
    "tally": {
      "command": "/Users/you/Developer/tally/target/release/tally-mcp",
      "args": []
    }
  }
}
```

The surrounding file name and any client-specific keys vary; the two fields
that matter are `command` and `args`. No arguments, environment variables, or
working directory are required. Like the app, the server resolves `HOME` to
find `~/Library/Application Support/Tally/tally.db`.

Read and write tools work whether Tally is open or closed. While Tally runs it
holds the vault lock and listens on `app.sock` beside the vault (mode 0600 in
the 0700 support folder); a write tool is handed to the app over that socket
and runs on its live controller, so the window updates at once and `⌘Z` in
Tally undoes it. With Tally closed there is no socket, and `tally-mcp` takes
the vault lock, reloads the vault and dispatches through the domain controller
itself.

### Tools

The nine report and lookup tools are read-only. Each successful
`tools/call` returns MCP content whose single `text` part is a stable JSON
payload with `generated_at` and the normalized `filters`; report dates are
inclusive local dates. List pages are limited to 500 rows, and report
collections cap at 500. A tool error uses `isError: true` with a text message
instead of a payload.

| Tool | One-line description |
| --- | --- |
| `list_tasks` | Filtered task summaries (`state`, project, person, priority, kind, due/deadline range) with `limit`/`offset`; future snoozes are hidden unless `include_snoozed: true`; never returns notes. |
| `get_task` | One full task by ULID; `notes` is omitted unless `include_notes: true`. |
| `search_tasks` | Case-insensitive substring search over titles and notes; returns id, title, state, and project id, never note text. |
| `day_report` | Historical planned minutes by kind and project, completion/drop/snooze/held counts, WIP peak, and carryover as of the range end from plan/delegation/resume events. |
| `waiting_report` | Waiting-on ageing by person, including due-today and overdue counts, with each waiting task and days waited. |
| `project_health` | Per non-archived project: open, overdue, waiting, and stale-active counts, plus days since its latest block. |
| `completion_history` | Created, completed, and dropped counts for every local date in a range; reopened is not tracked yet. |
| `diagnostics` | Deep/reactive/admin planned shares, estimate versus actual, block-based plan survival, raw interruption counts, and follow-up latency. |
| `day_plan` | One day's blocks with their planned tasks, the active tasks not in a block, and template slots for an unopened day. |

Report ranges may span at most **366 inclusive dates**. `waiting_report.items`
and `project_health.projects` cap at 500 and set `truncated: true` when more
exist; the waiting aggregates still count every waiting task.

Write tools: `create_task` captures a task from text; `update_task` edits
title, notes, dates, priority, project, section, and repeat rule; `complete_task`,
`drop_task`, `accept_task`, `start_task`, and `resume_task` perform the
corresponding task actions; `plan_task` puts a task into a block (by
`block_id`, or by `date` and the block's `start`, which creates an unopened
day's template blocks first) and `unplan_task` takes it out. Omitted update
fields are preserved; optional fields can be cleared with `null`. Writes are
undoable in Tally.

Recurring tasks: `create_task` and `update_task` accept `repeat` (rule text such
as `every 2 weeks on fri`, or `null` to clear) and `repeat_block`
(`{"start": "HH:MM", "kind": "admin"}`, or `null`). A bare `monthly` or
`weekly` takes its day from the task's due date (in `create_task`, the date in
`text`), or today when there is none. `get_task` and `list_tasks`
return `recurrence` with `rule` (the stored form, such as `d:3`,
`w:2:mon,thu`, or `m:15`), `label`, `anchor`, `series_id`, and `block`.
`complete_task` and `drop_task` return `next_id` and `next_due_on` for the
created copy. `list_tasks` hides upcoming copies unless `include_snoozed` is
true.

`day_plan` (read-only) returns one day's blocks with the tasks planned into
each, the active tasks no block holds yet (hiding future snoozes and upcoming
copies, as Tally's planner does), and, for a today-or-later day
without blocks, its template slots.

Each call reads the vault independently. A report is **not** a transaction
snapshot across separate queries: a write between two calls can change the
second result, and `generated_at` tells you when each was taken.

### Vault access

- The vault is opened with `SQLITE_OPEN_READ_ONLY`; the key is applied and the
  linked build is confirmed as SQLCipher. The key is verified by reading
  `sqlite_master`; a wrong key is an error, never a fresh empty vault. Only
  after that verification is `PRAGMA query_only = ON` set for the report
  queries.
- Read tools never migrate or modify the vault. Write tools take the exclusive
  lock before opening it and refuse to run while the app holds that lock.
  Neither path creates a missing vault or a key. Unknown arguments are rejected.
- No network I/O: the process uses stdin/stdout and the local files it opens.

### Privacy and the audit log

The MCP client is a separate program and may forward whatever it reads to a
model provider. Tally cannot control that, so the default surface withholds
free text:

- `list_tasks` and `search_tasks` never return `notes`. Search matches titles
  and notes, like the app's search, so a client can learn that a note contains
  a term it searched for, but the note text itself is never returned.
- `get_task` omits `notes` unless the call explicitly sets `include_notes:
  true`. That is the only route by which notes leave the vault.
- Task titles and person names are returned by the list and waiting tools by
  design; they are metadata, not notes, and the client may forward them.
- Titles, notes, and person names are never written to the audit log.

Every dispatched `tools/call` appends one JSON line to
`~/Library/Application Support/Tally/mcp-audit.log`, including calls that fail.
A `tools/call` missing its tool name, or whose `params` is not an object, is
rejected as invalid params before dispatch and is not audited.

```json
{"at":"2026-12-01T09:15:00Z","tool":"list_tasks","filters":{"state":"waiting","limit":100},"rows":3}
```

The line contains the timestamp, tool name, validated filters, and the number
of rows returned. `search_tasks` logs `query_length`, not the query text.
Errors log `rows: 0`; unknown tool names are logged as `unknown_tool`. The log
is plain text, append-only, and separate from the encrypted vault. It is
created `0600` inside the `0700` support folder, and it is not rotated: its
size grows by one line per call, so delete or rotate it yourself if it becomes
large. If tightening permissions fails, the server writes a warning to stderr
and keeps the successful result. Delete the log to clear the trail; the next
call recreates it. If a successful read cannot be audited, the call becomes a
tool error rather than returning unaudited data.

### Keychain access and ad-hoc builds

The server reads the same `dev.tally` / `db-key` generic password as the app and
never creates or rotates it. macOS ties Keychain access to the binary's code
signature. A `cargo build` produces an ad-hoc signature that changes on every
rebuild, so an ad-hoc build can ask for permission again after each rebuild;
choose **Always Allow** for that build. A signed release build has a stable
identity and should prompt once. The app and `tally-mcp` are separate programs,
so each may prompt separately for the same item.

If access is denied, the server exits with a Keychain error. Unlock the login
keychain and retry; do not delete the item to silence a prompt. If the item is
genuinely missing, restore it from a backup as described above.

### Why the MCP process reads the vault directly

The design proposed the app hosting a Unix socket and the MCP shim forwarding
read-only requests, so the app would remain the only key holder. v4 ships a
stand-alone reader instead: `tally-mcp` opens the same encrypted file read-only
and fetches the same Keychain item. This removes the socket lifecycle, the
"app is not running" state, and a private protocol between two of our own
processes, and it works with Tally closed. The trade-offs are that a second
process holds the key while it runs and that ad-hoc builds may prompt for
Keychain access. Tool shapes and the JSON-RPC surface would not change if a
socket bridge replaced this later.

### Troubleshooting

Startup failures print one message and one recovery hint to stderr, then exit
with status 1. The client sees the server fail to start, not an empty vault.

| Symptom | What it means | What to do |
| --- | --- | --- |
| `Tally's database was not found at …` | The app has not created the vault, or `HOME` points elsewhere. | Launch Tally once, then restart the MCP client. |
| `The database exists, but its key is missing from the keychain.` | The `dev.tally` / `db-key` item is absent. The server never mints one. | Restore the item, or the whole login keychain, from a backup. |
| `The keychain key does not unlock the database.` | The stored key belongs to a different vault. | Restore the matching key. Without it the data cannot be read. |
| A Keychain access prompt, or a Keychain error | The binary's signature is not yet allowed, or the login keychain is locked. | Unlock the keychain and choose **Always Allow**; ad-hoc builds may prompt again after a rebuild. |
| `The database schema version N is older than this build supports (8).` | The app has not finished updating the vault. | Launch this Tally build once, let it migrate to schema 8, then restart the MCP client. |
| `The database was written by a newer Tally (schema N; this build supports 8).` | A newer Tally opened the vault. The reader refuses rather than migrating or downgrading. | Update Tally and `tally-mcp`, or restore an older backup. |
| `not a Tally vault (schema version 0)` | The file is empty or is not a Tally database. | Restore the real `tally.db`; the server leaves the file untouched. |
| `could not read …: Permission denied` | The database folder or its `-wal`/`-shm` sidecars are unreadable. | Make the folder readable. Open Tally once to recover the WAL; keep the sidecars with the database when copying. |
| `could not open the audit log at …` | The application-support folder is not writable. | Fix its permissions. The audit line is the only file the server writes. |
| Client shows no tools, or a request hangs | The command path is wrong, or a wrapper is buffering stdio. | Use the absolute binary path, no shell wrapper, and restart the client. |
| `-32601 Method not found` | The client called a method the server does not implement. | Use `tools/list`; only `initialize`, `notifications/initialized`, `ping`, `tools/list`, and `tools/call` exist. |
| `-32700 Parse error` | A line was not valid JSON, not UTF-8, or over 4 MB. | Normal clients do not send this; the server continues with the next line. |

A vault copied without its `-wal`/`-shm` files can be missing committed work or
fail to open. Keep the sidecars with the database; open Tally once if a WAL is
present and needs recovering. The MCP server does not checkpoint or repair a
vault.

## Using Tally

### Capture from anywhere

Press **⌥Space** (`Option`+`Space`). A borderless panel opens over the current
app, focused, with one field:

- **Enter** files the task into the inbox (P4, admin, unless a token says
  otherwise) and closes the panel.
- **Esc** cancels without filing.
- **⌘V** pastes plain text, folding line breaks into spaces.
- When the panel closes, focus returns to the app you were in.

The field understands a small deterministic token grammar. Recognized tokens
are removed from the title; anything else stays in the title, word for word.

| Token | Meaning |
| --- | --- |
| `!p1` … `!p4` | priority |
| `/deep`, `/reactive`, `/admin` | kind of work |
| `/to:priya` | assignee, matched by person name in one token |
| `@work`, `@deep work` | project, matched by name (spaces allowed) |
| `#ops`, `#next week` | section, matched by name (spaces allowed) |
| `~today`, `~tomorrow`, `~fri`, `~2026-12-01` | due date |
| `^today`, `^tomorrow`, `^fri`, `^2026-12-01` | deadline |
| `*every day`, `*every 2 weeks on fri`, `*monthly on the 1st` | repeat rule (see [Recurring tasks](#recurring-tasks)) |

Examples:

```text
Reply to Priya !p2 ~tomorrow
Draft the migration plan /deep ^2026-12-04 @work #planning
Book the dentist ~fri
```

Project and section names match case-insensitively using Unicode
`to_lowercase` (not full Unicode case folding), and a `#section` is resolved
within the `@project` token when one is present. Project and section names may
contain spaces: after `@` or `#`, capture takes the longest run of plain words
(up to the next token such as `!p1`) that names a project or section, so with a
project called Deep work, `@deep work outline the talk` files “outline the talk”
there. When a longer run names nothing it falls back to a shorter one (with both
Deep and Deep work, `@deep reading` files “reading” in Deep); when a longer run is
ambiguous, the token stays in the title. Person records may contain spaces, but `/to:` is a
single token, so only a name without spaces can be addressed from capture. A
`/to:` token followed by a plain word is rejected and stays in the title, so
`/to:Priya Sharma` never silently becomes Priya plus a leftover “Sharma”; use
triage to delegate a person whose name has spaces. The last token of each kind
wins. Tally never creates a project, section, or person from capture. A name
that matches nothing, matches more than one entity, or belongs to an archived
project stays in the title word for word, so the task is still filed with its
text intact and no entity is guessed. A `#section` with no project works only
when its name is unique across all active projects; the task takes the
section's owning project.

A `*every …` token takes the longest run of words that parses as a repeat rule,
as `@project` does; a run that does not parse stays in the title. Markdown
`*emphasis*` is never a rule. A captured repeating task stays in the inbox, and
capture cannot set a preferred block.

Titles are trimmed and limited to 500 Unicode grapheme clusters. A rejected
or failed save leaves the exact draft in the field; Tally closes the panel
only after a successful save or when you cancel. After a save the panel shows
"Added to Inbox" for about 0.6 s with an empty field and then closes; text you
type during that moment keeps the panel open as a new draft.

Capture still files when the task-list window is closed. Use **Tally →
Show List** (**⌘1**) or reopen from the Dock to see your tasks again. Use
**Tally → Capture…** (**⌘⇧N**) to capture from Tally without the global shortcut.

### Projects, sections, and people

The sidebar lists **Today**, **Inbox**, **All**, **Day**, **Focus**, **Waiting**,
then every active project with its open-task count. Selecting a row filters the list for real.
**+** creates a project; **People** opens the people list. Both open the same
small management panel: type a name and press `Enter`, or `Esc` to close.
The panel has one segmented control, Folders, Projects and People, and
`⌃Tab` / `⌃⇧Tab` cycle those three. Sections is a sub-state of Projects: use
**Sections ›** on the Projects view (or **+ Section** on a project row), and
**‹ Projects** to come back. Each project row shows its colour, its folder as a
labelled control (**Life ▾**) and **+ Section**. Deleting a folder, person or
section asks first, and only the Delete button confirms; `Enter` cancels.

The **Waiting** row counts every delegated task, with a second badge for chases
that are due today or earlier. Selecting it (or `⌘4`) opens the grouped Waiting
screen. The fixed rows read Today, Inbox, All, Day, Focus, Waiting; Today, Day,
Focus and Waiting carry their `⌘` digit at the right (`⌘1` to `⌘4`), while Inbox
and All have none. Every project row carries an overdue count in red (only
above zero, as text) next to its open count; its waiting count is in the tooltip.
Projects keep the order you drag them into (see
[Folders, icons, and shortcuts](#folders-icons-and-shortcuts)).

- A project selected in the sidebar shows **Add section** and **Archive** in the
  list header. Sections are created inside that project and keep creation order.
- Names are trimmed, 1–100 Unicode grapheme clusters, and compared using
  Unicode `to_lowercase`, which is not full Unicode case folding. Any name may
  contain spaces; in project and section names each run of inner whitespace is
  collapsed to one space, so capture can match them word by word. Project and
  person names are unique across the vault; section names are unique only
  within their project. A duplicate, empty, or too-long name leaves the panel
  open with the typed text and an inline message.
- **Archive, never delete.** Archiving asks for confirmation. The project
  disappears from the sidebar, its existing tasks remain visible under **All**,
  and the name becomes available again for a new project. There is no
  unarchive. Capture and assignment refuse an archived project's name.
- People are records with optional handles and notes; capture and triage can
  delegate a task to one. A person is never an account and Tally never messages
  them; see [Waiting on people](#waiting-on-people).

### The list

| Key | Action |
| --- | --- |
| `j` / `↓`, `k` / `↑` | move the selection |
| `Enter` | complete the selected task |
| `Space` | start the selected task |
| `s` | snooze the selected task until tomorrow at 09:00 local time |
| `x` | drop the selected task |
| `d` | delegate the selected task to a person |
| `t` / `⇧T` | set the selected task's due date / hard due date (see [Quick dates](#quick-dates)) |
| `+` / `−` | raise / lower the WIP cap |
| `?` | the keyboard reference, on every screen, with the current screen's keys first |
| `Tab` | open the triage screen |
| `⌘2` | open the day plan |
| `⌘3` | open focus for the current project filter |
| `⌘4` | open the Waiting screen grouped by person |
| `⌘1` | return to the list from any other screen |
| `⌘Z` | undo the most recent change |
| `⇧⌘Z` | redo the most recently undone change |
| `⇧⌘B` | back up the vault (also **Tally → Back Up Vault**) |
| `⌘K` | focus the search field |
| `⌘↵` / `Esc` | save and close the task details modal (right-click → **Open details…**) |
| `Esc` | clear the search and return focus to the list |

### Quick dates

`t` on the selected task in the list, or on the card in triage, opens a small
date picker for its due date; `⇧T` opens it for the hard due date. Type a date
the way capture reads one (`fri`, `next week`, `in 3 days`, `dec 18`,
`2026-12-18`) and the line under the field shows the date it understood; or pick
**Today**, **Tomorrow**, **Next week** or **No date**, or click a day in the
month grid. With nothing typed, the arrow keys walk the grid (`←`/`→` a day,
`↑`/`↓` a week). `Enter` applies, `Esc` cancels; typing `none` and `Enter`
clears the date. Today is the starting choice, so `t` `Enter` sets the task due
today. A due date after the hard due date is refused; a hard due date before
the due date clears the due date. Both are one `⌘Z` away.

Search is a case-insensitive substring match over titles and notes, evaluated
against the in-memory index. Every view shows open tasks (inbox, active,
waiting); **Inbox** narrows to untriaged tasks, **Today** to tasks due today or
earlier (undated tasks are excluded), **Waiting** to delegated work ordered by
chase (due first, then the oldest chase, then title), **All** to every open task,
and a project row to that project. Future snoozes are hidden everywhere (the
header says "· N snoozed"; click it, or press `⇧⌘S`, to list them), and
with an empty search each sidebar badge counts exactly the rows its filter
shows. An open list refreshes at expiry and at local midnight without clearing
its search or moving a still-visible selection. Completed tasks stay in the
database and event log but leave the open list. Held `Enter`, `s`, `Space`, or
`x` does not intentionally issue repeated commands; held navigation still moves
the selection.

The header's **WIP** meter shows `started / cap`. Only tasks that are both
**active** and **started** count; waiting, unstarted, and finished tasks do not.
The default cap is **8**; the `-` and `+` keys (or the right-click menu) move it
one step between **1 and 32**, on the list and on Day, and the value is persisted as a setting across restarts. Pressing
`Space` at the cap is refused with a notice and changes nothing. Completing or
dropping a started task lowers the count immediately. A started task cannot be
snoozed: `s` reports that it must be completed or dropped first, so `x` is its
exit from the list.

If the hotkey cannot be registered — usually because another app already owns
`⌥Space` — Tally prints
`tally: capture hotkey unavailable (…); ⇧⌘N still opens capture` to stderr and
the list stays fully usable, including local **Capture…**. Free the shortcut in
the other app and relaunch to restore the global hotkey; there is no
hotkey-remapping UI. The Carbon hotkey does not require Accessibility
permission.

#### Drag to file

Drag a task row onto a project or **Inbox** in the sidebar to file it. Rows are
draggable on the list, the Day (planned, unplanned, held rows and held
previews), Focus (next items and section tasks), and Waiting. Only sidebar
**Project** and **Inbox** rows accept a drop and highlight while a task is over
them; Today, Waiting, All, folders and headings do not. A pill with the
task's title follows the pointer. Dropping on a project sets the task's
project; dropping on **Inbox** removes the project but does **not** send the
task back to triage, so its status is unchanged; an active task leaves the
project view without appearing in Inbox, and a notice ("Removed from <project>;
still open under All") says where it went. Changing the project clears
the task's section, and one undo (`⌘Z`) restores both. Dropping a task on its
current project does nothing. A refused drop, such as onto an archived
project, shows a notice and changes nothing. A click on a list row still
selects it; dragging never fires a click.

### Task details

Right-click a task and choose **Open details…** (the first menu item) to edit it
in an in-window modal, 560 px wide over a dimmed backdrop. The modal saves when
it closes: **Esc**, a click on the backdrop and **⌘↵** all save the draft, and
there are no Save or Cancel buttons. A draft that has not changed closes
without writing anything.

| Field | Behavior |
| --- | --- |
| Title | Opens focused with everything selected. Up to 500 graphemes. |
| Notes | Multiline, five lines tall, wrapping, scrolling to the caret. **Enter** starts a new paragraph; **Home** / **End** jump to the start / end of the whole note; **⌘A**, **⌘C**, **⌘X**, **⌘V** and input-method composition work. Up to 10,000 graphemes. Whitespace-only notes are saved as no notes. |
| Due (`due…`), Deadline (`by…`) | Type a date or open the calendar dropdown. Dates display in the macOS regional format. Accepts `today`, `tomorrow`, `day after tomorrow`, `in 2 weeks`, English weekdays, `next Friday`, `Dec 18`, `18 December 2027`, and `YYYY-MM-DD`. A yearless month and day means the next occurrence; `next Friday` means Friday in the next Monday-starting week. Empty means no date. Invalid dates and a due date after the deadline are refused inline. |
| Repeat | Type a rule such as `every 3 days`; a preview line shows the rule and the next few dates ("Every 3 days · next …, then …"). Invalid text is refused inline. See [Recurring tasks](#recurring-tasks). |
| Block | Appears once Repeat parses. Picks the preferred block (from your weekday templates, limited to blocks the task's kind can use) the task is planned into. |
| Project, Section | Pickers with **No project** and **No section** rows. Changing the project clears the section. |
| Person | Inbox and active tasks open a picker; choosing someone saves the draft and delegates with the default chase date as one undo step. Waiting tasks show the assignee read-only. |
| Priority | **P1**–**P4** chips. |

**Tab** / **Shift-Tab** cycle Title, Notes, Due, Deadline, Repeat. **⌘↵** and **Esc**
both save and close. If the draft is invalid (a bad date, or a due date after
the deadline), the first **Esc** or **⌘↵** keeps the modal open and shows the
error inline; a second **Esc** discards the draft and shows a "Changes
discarded" notice. In a picker, type to filter, use **↑** / **↓** and **Enter**
to choose, and **Backspace** to edit the filter; **Esc** closes only the
picker, and the next **Esc** saves and closes the modal. Undo and redo are
disabled while the modal is open.

Closing the modal is one undoable edit, so one **⌘Z** restores the task as it
was. Closing without changes writes nothing. As with a
priority change, setting P1 or a deadline within a day can place the task in the
held lane, still as a single undo step.

### Recurring tasks

A task can repeat. Give it a rule in Details (**Repeat**) or with `*every …` in
capture. Rules are typed in English or pt-BR, whatever the app language, and
shown in the app language:

| Shape | Examples | pt-BR |
| --- | --- | --- |
| Every N days (1–365) | `every day`, `daily`, `every 3 days` | `todo dia`, `todos os dias`, `a cada 3 dias` |
| Every N weeks (1–52) on weekdays | `every week`, `weekly`, `every mon thu`, `every 2 weeks on fri` | `toda semana`, `toda seg qui`, `toda semana: sáb e dom`, `a cada 2 semanas na sex` |
| Monthly on day 1–31 | `monthly`, `monthly on the 1st`, `every month on 15` | `mensal`, `todo mês no dia 1`, `todo mês dia 15` |

pt-BR rules ignore accents (`mes`, `sab`) and accept full weekday names
(`segunda`, `segunda-feira`, `domingos`), so every label Tally shows, such as
`a cada 2 semanas: sex`, can be edited and saved as typed.

A month with fewer days uses its last day, so day 31 falls on the 30th in
April and the 28th or 29th in February.

Setting a rule moves the due date to the first date on the rule's grid on or
after it (or today, when there is none); that date becomes the anchor. Changing
only the due date later moves just that copy and keeps the grid; the anchor
resets only when the rule changes. A repeating task must keep a due date:
clearing it, whether in Details, with `t` set to none, or through a deadline
edit that would clear it, is refused with "A repeating task needs a due date.
Clear Repeat first." Clearing Repeat and the due date together is allowed. A
snapped due date that falls after the deadline is refused.

Completing or dropping a repeating task (`↵` or `x`) creates the next copy in
the same undo step, so one `⌘Z` removes the copy and restores the original. The
next due date is the first grid date strictly after the later of the old due
date and today, so finishing late skips dates that have already passed. The
copy is active (it skips the inbox), unstarted and undelegated, and keeps the
title, notes, priority, kind, project, section, estimate, rule and preferred
block; a deadline keeps its offset from the due date. The notice reads
"Completed “…” · next on …", with "(skipped dates already passed)" when dates
were skipped. A repeating task in the inbox or Waiting is never hidden.

An upcoming copy (active, due after today) is hidden like a future snooze and
never enters the held lane, even at P1, until it falls due. On its due date
(at launch or at local midnight) an unplanned, unsnoozed copy that is P1 or
has a deadline today or tomorrow enters the held lane, as a new urgent task
would; a copy its preferred block already took is not held. Each copy is
checked once (on the first launch or midnight that finds it due on a day with
blocks, or by the command that held it), so a dismissed copy does not come
back after a relaunch or the next midnight. Moving its due date to another day
makes it due afresh, checked again on that day. It
appears in **Show Snoozed** (`⇧⌘S`) as "next on <date>", plus the preferred
block when there is one ("· 15:00 Admin"). Rows on List, Day, Focus, and
Waiting show a repeat icon and the rule label.

A preferred block (Details → **Block**) plans the copy automatically. It is
offered on the copy's due date when that day's blocks are created, when the copy
is created and its day already has blocks, and, for an overdue copy, on today at
launch and at midnight. Each copy is offered at most once per day, and
unplanning it by hand is not undone. A block that has already ended today is
never a target. When the block cannot take the copy, the task stays in Not
planned with the reason, naming the day shown: "no 15:00 Admin block today",
"the 15:00 block tomorrow is Deep, not Admin", "its 15:00 Admin block today
does not take Deep tasks" (a committed block of the right kind), "its 15:00
Admin block is full on Fri", or "its 15:00 Admin block already ended".

### Markdown in titles and notes

Titles and notes are stored as typed and rendered as markdown for display.
Titles show **bold**, *italic*, ~~strikethrough~~, and `inline code` on every
screen (list, triage, Day, Focus, Waiting, and the context menu); triage keeps
its serif title. Links in titles appear as plain labels, and a title that looks
like a block (a heading, list item, or rule) is shown literally.

In the details modal, an unfocused Title or Notes field is shown rendered and a
focused one is raw text; **Tab** or a click swaps between them. Notes support
headings, lists, task lists, block quotes, code blocks, tables, and rules. Task
list checkboxes are read-only, and code is not syntax-highlighted. Very deep
nesting (past about 30 levels) flattens. Only `http`, `https`, and
`mailto` links in notes are clickable: clicking one opens it and leaves the
modal rendered, and other links are shown as plain text. Bare URLs in notes
are not clickable; only `<https://…>` and `[text](url)` links are.

In capture, a token starting with `~~` is strikethrough, never a due date, so
`~~buy milk~~ ~tomorrow` files the title `~~buy milk~~` due tomorrow. A single
tilde such as `~x~` also renders as strikethrough in titles, but capture still
reads a leading `~` as a due date and flags `~x~` as not a date, so use `~~x~~`
for strikethrough.

### Undo and redo

**⌘Z** undoes the most recent change and **⇧⌘Z** redoes it. The **Tally** menu
carries the same **Undo** and **Redo** items; each is greyed out when its side
of the journal is empty. A successful command shows a neutral notice, `Undid: <label>` or
`Redid: <label>`, for example `Undid: complete task`, floating over the content
on every screen, including focus. It fades after about three seconds and never
moves the layout; refusals use the danger style instead and stay until the next
key. Held or
repeated presses do not repeat the command.

Undo covers task state, priority, due date, and project/section assignment;
triage accept; capture; plan and block accept; block create, move, kind,
flexibility, and delete; per-task unplan; held resolution; delegation, resume,
and chase pushes; and the WIP cap. A legacy journal entry written before schema
v5 that restores a waiting task without delegation fields is normalized to
active, exactly like the migration, so it undoes and redoes without a corrupt
row. Archiving a project is undoable (**⌘Z** restores it; if the list is filtered on
a project that a redo archives again, the list returns to **All**). So are
renaming and deleting a person (deleting is refused while the person still has
waiting tasks) and renaming, moving and deleting a section (deleting moves its
tasks to **No section**). Creating projects, sections, or people writes no
journal entry. Automatic held expiry and the rollover's
unplanning also write no journal entry, so **⌘Z** skips them and undoes the
previous undoable command instead. Automatic template materialisation at
startup, when the Day view opens, and after a midnight rollover writes no
journal entry either: it does not enable undo, evict history, or clear a
persisted redo side. The blocks it creates are still normal stored blocks and
still log their `BlockCreated` events. Defer repair and the re-flow that
follows a defer or swap are folded into the single `resolve held item` entry,
so one action is one undo. After every undo or redo the rollover and held-expiry
rules run again (unjournaled): a restored plan for a past date is cleared and a
restored held row whose expiry has passed is resolved, rather than left stale.

The journal is strictly LIFO and keeps the newest **50** entries across
restarts. Undoing takes the newest entry and moves it to the redo side; redo
takes the most recently undone entry first. Any successful command clears the
redo side, including a project, section, or person creation, which writes no journal
entry of its own. Undo and redo are atomic: if any row cannot
be restored, nothing changes and the notice reports the error. Every successful
undo or redo refreshes the list, sidebar, triage queue, and Day timeline, and a
local-date change dismisses any undo/redo notice left from the previous day. If
a command commits but its journal append fails, the command stays applied and
the store tries to clear the redo side in a best-effort second write. When that
cleanup succeeds, a restart cannot replay stale redo; if both writes fail, the
old redo rows survive and a restart can still offer them.

The capture overlay enables **Undo** and **Redo** only while its draft is empty
and no input-method composition is active; while you are typing, `⌘Z` is a no-op in the overlay rather than a journal undo (the draft field has no text undo). The overlay does not paint the undo/redo banner itself; the
notice appears on whichever Tally screen is behind the overlay.

### The day

`⌘2` (or the sidebar's **Day** row) opens today's plan. The screen shows today's
blocks on the left, the work each block proposes or already holds, and a **Not
planned** column with the candidates that did not fit. `⌘1`, `Esc`, or the list
row returns to the task list.

Under the title sits the **week strip**: seven cells, Monday to Sunday, each
with the weekday, the day number, a thin bar of committed time and the number of
tasks due. The day Day is showing has the selection fill, and today carries the
word **Today** under its date. `←` / `→` load the previous or next day at once,
`⌥←` / `⌥→` page by a week, and clicking a cell opens it. The week's totals sit
at the right in hours. In a narrow window the totals drop below the cells, then
the cells drop their due counts; the strip never scrolls sideways. In the
sidebar, a project row with overdue work shows that count in red beside its open
count.

The Day view is date-parametric. Opening a date from the week strip sets the
screen to that date and materialises that weekday's template once when the date
has no blocks. Opening today follows the clock across midnight; opening another
date pins the view there until the next open. Plans for a future date are real
stored blocks and can be accepted normally. Past dates cannot be planned or
edited: they never materialise a template, show only blocks that already exist,
and refuse every mutating key with a notice and no write. Rollover and held
expiry still act on **today only**, so opening tomorrow never changes today's
plan.

A block has a half-open time range, a kind (Deep, Reactive, or Admin), and a
flexibility. A **Committed** block accepts only tasks of its own kind; a
**Flexible** block accepts any kind. A task's minutes are its estimate, or the
kind's default estimate when the estimate is absent. The planner never puts more
minutes into a block than its length, and a task too large for every block stays
in **Not planned**.

The built-in weekday template is four blocks, Monday through Friday:

| Time | Kind | Flexibility |
| --- | --- | --- |
| 09:00–11:00 | Deep | Committed |
| 11:00–12:00 | Reactive | Flexible |
| 13:00–15:00 | Deep | Committed |
| 15:00–17:00 | Admin | Flexible |

Weekends have an empty template. Tally seeds the default template when the store
has none, loads all seven weekdays at startup, and applies the current day's
template whenever a date has no blocks: on launch, when the Day screen opens,
and on any midnight wake, in every screen mode. The guard is the
**empty date**, not a one-time marker: a day with blocks is never duplicated,
while an emptied day gets the template back the next time it is opened or
re-entered. Each created block is one `BlockCreated` event. If a block fails to
write partway through, the blocks already created stay and the Day view shows a
notice; the next open sees blocks and does not retry. Creating the four blocks
costs four fsyncs on the first launch for a date, reported separately as
`template_ms` in the `TALLY_TRACE=1` line.

Nothing is scheduled until you accept. The planner ranks candidates
deterministically by priority, deadlines and due dates, task age, and a
recent-snooze penalty, fills each block in that order while it fits, and explains
each row with its strongest reasons. The core also carries project-focus and
idle-project-starvation terms, but v2a has no UI for attaching a project to a
block, so those terms stay dormant until block project editing arrives in v2b.
The proposal is only a proposal: tasks keep `block_id` and `planned_order` only
after an accept.

At startup and on every detected local-date change, any task planned into a
block on another date is unplanned before the new day's template is applied, so
yesterday's plan never appears in today's proposal.

The selected block also has a task cursor over its **planned** work (proposal
rows are not planned yet and do not take the cursor). `j` and `k` move that
cursor; `u` removes only the highlighted task from the plan and leaves the
block, its other tasks, and its times unchanged. The cursor clamps at both ends,
follows the row that moves into an unplanned task's place, and disappears when
the block has no planned work.

| Key | Action |
| --- | --- |
| `a` | accept the whole day's proposal |
| `Enter` | accept the selected block's proposal |
| `[` / `]`, `↑` / `↓` | move the block selection |
| `j` / `k` | move the task cursor through the selected block's planned work |
| `u` | unplan the highlighted task; never in the held panel |
| `t` | cycle the selected block's kind: Deep → Reactive → Admin |
| `c` | toggle the selected block between Committed and Flexible |
| `n` | add a 60-minute Admin/Flexible block at the first free 07:00–21:00 slot |
| `d` | delete the selected block; refused while it holds planned tasks |
| `e` / double-click | edit the selected block: times, kind, Committed/Flexible |
| `⌥↑` / `⌥↓` | move the selected block 15 minutes earlier / later (hold to repeat) |
| `⇧⌥↑` / `⇧⌥↓` | end the selected block 15 minutes earlier / later |
| `h` | open or close the held lane |
| `Esc` | cancel a held preview, close the held lane, then return to the list |

Changing a block's kind immediately changes which work a Committed block can
accept, and `c` flips flexibility both ways. Marking a block Committed while it
already holds planned work is allowed: the work stays planned, and re-flow then
leaves the block where it is. Changing the kind is refused when the new kind
would exclude work already planned into a Committed block; the block and its
tasks stay unchanged and the notice says why. The change writes one
`BlockChanged` event with the block's before and after state. `t`, `u`, and `c`
are normal Day keys only; while the held lane owns the keys, `j`/`k` still move
the held selection, `u` does nothing, and `k` never cycles a block's kind.

**Retiming blocks.** `⌥↑` / `⌥↓` move the selected block a quarter-hour at a
time and `⇧⌥↑` / `⇧⌥↓` move only its end; a move that would overlap another
block, or squeeze the work planned in it, is refused with a notice. For bigger
changes press `e` (or double-click the block) to open the block editor: type
the times the way you would say them (`9–11:30`, `13:00 to 14:30`, `1-3pm`),
see the range and length it understood, pick the kind and Committed or
Flexible, and press `Enter`. The edit is one write and one `⌘Z`.

**Your own template.** Arrange a day the way you like it, then use **Save as
template** above the blocks: **For every Monday** (the shown day's weekday) or
**For every weekday (Monday to Friday)**. Days that already have blocks keep
them; the new template applies to every day that has none yet, from the next
time it is opened. Saving is one `⌘Z` away. An empty day cannot be saved as a
template.

**Planning a task into a block.** Press `b` on a task in the list or in triage
to open the block picker: one day's blocks at a time (`←` / `→` walk the days,
from today on), each saying whether it can take the task and, when it cannot,
why (full, or committed to another kind of work). `↵` plans it; a planned task
also gets **Not planned**. From triage this accepts the task too, so the queue
moves on. A planned row in the list leads its second line with its block
(`● Today 09:00`, the dot in the block's kind colour). On the Day screen, drag
any task onto a block card to plan it there, or onto the Not planned lane to
take it out. The lane lists every active task not yet in a block, including
the ones the planner only suggests ("Suggested for 09:00"). Each change is one
`⌘Z`.

Accepting is atomic: one accept either writes every assignment it proposes plus
one `PlanAccepted` event, or writes nothing. If the plan changed underneath the
proposal so an item no longer fits, the accept is refused and nothing moves.
Accepting does not start work or touch the WIP meter; planned tasks remain open
and still count in list badges.

After you complete a planned task, the plan and proposal are recomputed and the
day re-flows. Re-flow visits flexible blocks in start order and moves each into
the earliest free 07:00–21:00 gap of its length; a block already there stays put.
Committed blocks never move, and moving a block never moves its planned tasks:
they keep their `block_id` and order. If no gap exists the block stays where it
is and a notice says so. Flexible blocks also re-flow after a held item is
deferred or swapped; dismissing an item never re-flows the day.

#### Held lane

An interruption is held when it is not finished, has no block, and is urgent:
priority **P1**, or a deadline today or tomorrow. Urgent work that arrives by
capture, triage accept, or a priority change enters the lane automatically when
today already has at least one block; otherwise the task simply stays unplanned.
The lane holds at most **5** live items, at most one per task. A sixth urgent
arrival still captures successfully but is not held, and holding a task that is
already held returns the existing item instead of duplicating it. Held tasks are
excluded from proposals and from **accept all**.

`h` opens the lane and gives it the keys; `h` again closes it. `j`/`↓` and
`k`/`↑` move the held selection.

| Key | Action |
| --- | --- |
| `s` | preview the selected swap; press `s` again to confirm |
| `f` | defer the selected item to its next fitting block |
| `x` | dismiss the selected item without changing the plan |
| `Esc` | cancel the preview, close the lane, or leave the Day view |
| `j` / `↓`, `k` / `↑` | move the held selection |

`f` is the only defer key. While the held lane owns the keys, `d` is unbound; it
deletes a block only in the normal Day view. The footer switches to the held
legend, so the visible hints match the active mode.

The swap preview names the target block and one of three costs: **fits without
displacing**, **displaces N min**, or, when no block can ever take the task,
`no swap fits today; defer instead` and no preview. A displacing swap lists each
task that would leave, its minutes, and the next block that could take it, or
**no fit**. Displaced tasks are chosen cheapest first until the incoming task
fits; swaps are atomic and a preview is invalidated by any refresh. Confirming a
swap unplans the displaced tasks, plans the incoming one, and re-flows flexible
blocks. Dismiss removes only the held item and leaves the plan untouched.

Defer plans the task into the next block **today** that has free compatible
minutes and ends after the current local minute; a block that has already ended
is never a defer target. When no block today fits, defer repairs tomorrow's
stored weekday template — creating only the template intervals the day is
missing — and plans the task from the start of tomorrow. If tomorrow's template
is empty, or no block there can take the task, the item leaves the lane with the
task still unplanned and a notice says no compatible block was found. In that
case the repaired template blocks stay in place, so a later defer or Day view
does not repeat the work. The whole defer, including template materialisation,
is one undo unit.

A held item expires at the end of the block containing the current local minute,
or at 23:59 local when no block contains it. Expiry is swept at startup and on
wake ticks; an expired item is resolved by **defer**, so urgent work is not
silently dropped. If no block still fits, the task stays open and unplanned. A
held item whose task was finished elsewhere is removed on the next sweep.

### Focus

`⌘3` shows one project's focus. Focus starts from the list's current project
filter. With no filter it remembers the project last chosen in Focus, so leaving
and reopening does not drop it; only a view with no remembered choice shows the
choose-a-project prompt instead of guessing. The screen shows the block
containing now (or the next block today), the next three proposal items for that
project with the planner's explanation, and today's already-planned work grouped
by section position. Only the focused project's tasks appear; other projects
never leak into the list or section groups.

| Key | Action |
| --- | --- |
| `p` | open the project picker (type to filter) |
| `Enter` | open today's Day view without changing the list filter; or confirm the picker |
| `↑` / `↓` | move the picker highlight while it is open |
| `Esc` | close the picker, or return to the list when it is closed |
| typing, `Backspace` | filter the project picker; `j` and `k` are ordinary filter text |

The picker lists every non-archived project by name. A Focus choice survives
`Esc` and `⌘3` while the list has no project filter; selecting a sidebar project
replaces it. Archiving or removing that project clears the choice on the next
refresh and shows the prompt again. Focus refreshes at block start and end
boundaries as well as on entry, date changes, expiries, capture, and undo/redo,
so the current/next block does not go stale.

The Day, Focus and Waiting screens rebuild their rows on entry, after undo or redo, and on a wake
that changes the date or expiries. Focus also rebuilds at each block start and
end, so its current/next block stays current without a per-frame scan. Rendering
reads only the cached rows; it does not scan the controller per frame.

### Triage

`Tab` opens the triage screen; `Tab` again returns to the list. Triage shows one
inbox task at a time, oldest first, and hides future snoozes. The header counts
what remains. Decisions are durable before the next task appears.

| Key | Action |
| --- | --- |
| `Enter` | accept: move the task from inbox to active, without starting it |
| `1` … `4` | set priority P1 … P4 |
| `t` / `⇧T` | set the due date / hard due date (`t` `Enter` is due today; see [Quick dates](#quick-dates)) |
| `p` | open the project picker |
| `g` | open the section picker for the task's project |
| `d` | delegate to a person (`↑`/`↓`, type to filter, `Enter`) |
| `s` | snooze until tomorrow at 09:00 local time |
| `x` | drop the task |
| `Esc` | close an open picker, or leave triage when none is open |
| `↑` / `↓` | move the picker highlight |
| typing, `Backspace` | filter the open picker |

The project picker lists active projects. The section picker lists the current
task's project's sections and asks you to pick a project first when the task has
none. The person picker lists every person by name. While a picker is open,
printable characters edit its filter first —
including `p`, `g`, `d`, `s`, `t`, `x`, and `1`–`4`, which are triage shortcuts
only when no picker is open. `Enter` confirms the highlighted match, `↑`/`↓`
move the highlight, and `Esc` closes the picker. Accepting keeps every other
field as-is, including P4, and does not count against WIP. Dropping, accepting,
snoozing, or delegating removes the task from the queue and shows the next one.
With no people yet, `d` does not open an empty picker; it says to add someone in
People.

## Waiting on people

Delegation moves a task to **waiting**: it leaves the active list, gets a person,
and carries a chase date. Nothing is sent to that person — no email, no
notification, no network. A person is only a record you keep for yourself, so
Tally is a reminder and an audit trail, not a messaging tool.

Delegate in three ways:

- **List:** select an Inbox or Active task and press `d`; choose a person with
  the same picker. The task leaves the list's active work and the WIP meter drops
  immediately if it was started. Waiting and finished tasks are refused.
- **Triage:** press `d` on the current task. Choose a person from the picker
  (`↑`/`↓`, type to filter, `Enter`), or `Esc` to cancel. The default chase is
  **two working days** from today (Mon–Fri; Friday becomes Tuesday). The picker
  title shows the date that `Enter` will use.
- **Capture:** add `/to:name`, for example `Draft the deck /to:Priya`. The name
  is matched case-insensitively against existing people. `/to:` is one token, so
  a name with spaces must be delegated from triage, and a token followed by a
  plain word is rejected rather than splitting the name. An unknown or ambiguous
  name stays in the title and the task is filed unassigned; capture never
  invents a person.

Delegating from Inbox or Active is allowed. A waiting task cannot be started
with `Space` or snoozed with `s`: both are refused with a notice, and `s` says
**waiting tasks keep their chase date** so the task stays in the chase lane.
Resume it first. Delegation keeps any existing `started_at`, but a waiting task
never counts against the WIP cap, even if it was started before it was
delegated.

### The Waiting screen

`⌘4` (or the sidebar's **Waiting** row) opens the Waiting screen. Waiting tasks are grouped by person, and the groups are ordered by each
person's earliest chase, so the most overdue relationship is first. Rows show
the title, how many whole local days the task has been waiting, and its chase
date. An overdue chase is highlighted; a chase due today is marked separately.
A legacy row without a chase date shows **no chase date** and is counted in the
person's total but not as due.

| Key | Action |
| --- | --- |
| `j` / `↓`, `k` / `↑` | move the selection, clamped at both ends |
| `r` | resume the selected task as active work |
| `p` | push the chase out two working days from today |
| `Esc` | return to the list |

**Resume** moves the task back to active and clears its assignee, delegation
instant, and chase. The person remains in the audit event. If the task had
already been started and the WIP cap is full, resume is refused with a notice
and the task stays waiting with its delegation intact. **Push chase** requires a
waiting task, sets `chase_on` to today's default (+2 working days), and logs an
event; the row stays selected and moves in the group order. Resume and push are
undoable like any other command, and every undo or redo refreshes the screen.

### Chase semantics

A chase is **derived, not a task**. A waiting task with `chase_on <= today` is
due; it appears in the Waiting screen's due count and in the sidebar badge. There
is no separate chase task, no link between tasks, and no duplicate to reconcile.
Resolving a due chase means either pushing it out (still waiting) or resuming
the task (you are doing it again). Nothing notifies the person; the due state
exists only inside Tally.

Chase dates are local civil dates. The default and every push skip weekends.
An explicit chase date before today is refused. Completing or dropping a waiting
task clears its assignee, delegation instant, and chase in the same transition.

The list marks waiting rows with `→ Name`; a chase due today reads
`chase today` and an overdue one `chase overdue`. These strings are built with
the row cache on refresh, not scanned from the controller every frame.

## Known limitations

- **The <200 ms launch-to-interactive target is not met by the SwiftUI app.**
  The SwiftUI spike measured about 370 ms (p50) on this Mac, where even a bare
  AppKit window takes about 256 ms; the SwiftUI app has not been measured
  externally. See [startup cost](#startup-cost-and-acceptance).
- **Backup is local and manual.** Each **Back Up Vault** writes one timestamped
  file under Application Support; there is no schedule, retention policy,
  rotation, or in-app restore, and the backup never includes the Keychain key.
  A concurrent reader or writer can make the truncating checkpoint busy, in
  which case Tally refuses the backup and you retry once it has finished. See
  [Backing up and restoring](#backing-up-and-restoring).
- **No skip.** Triage and day decisions are immediate and durable. Undo and redo
  are available as described above; the held lane is not an undo stack, and
  there is still no skip command.
- **The week strip is read-only.** It shows the week and opens a date, but
  there is no drag-and-drop and no week planner. Blocks are created, retimed, or
  deleted in the Day view, or moved by flexible re-flow.
- **Past dates cannot be planned or edited.** Opening a past date shows only
  blocks that already exist. Accepting, unplanning, creating, changing, or
  deleting there is refused with a notice and writes nothing; only today and
  future dates accept planning and block edits.
- **Block editing covers kind, flexibility, and delete.** `n` always creates a
  60-minute Admin/Flexible block at the first free hour, `t` cycles its kind,
  `c` toggles Committed/Flexible, and `d` deletes an empty block. `[`/`]` select
  blocks rather than moving them; retiming happens only through re-flow or by
  deleting and recreating the block. There is still no form for start/end,
  project, section, or note, and no drag scheduling.
- **Held work is automatic.** The lane fills from urgent capture, triage accept,
  and priority changes. There is no key to push an ordinary task into the lane
  without changing its priority or deadline.
- **Focus has no kind filter yet.** The screen follows the project filter and
  groups planned work by section; the design's per-kind filter remains future
  work. Focus lists the next three proposal items in day order (blocks first,
  then the unplanned ranking) rather than a separate cross-block score.
- **The management panel creates and archives; it does not edit.** From the UI
  there is no project rename, colour picker, section reorder, person rename, or
  unarchive. Those values exist in storage and core but are not exposed yet.
- **Chase dates use the default in the UI.** Triage, capture, and `p` all use
  +2 working days; there is no date picker for an arbitrary chase date yet.
- **`/to:` is a single token.** Person names with spaces can be delegated from
  triage, not from capture.
- **Focus restore is best-effort.** Tally asks the previous app to activate
  after closing the overlay; a slow or unresponsive app may take a moment.
- **Snooze has one target:** tomorrow at 09:00 local. There is no snooze menu
  or custom wake time in v2c.
- **The MCP surface is metadata-first.** Writes require Tally to be closed;
  planning and delegation are not exposed. Notes require `include_notes: true`; ranges are
  limited to 366 dates and waiting/project collections to 500 rows. See
  [Reading Tally with an AI client](#reading-tally-with-an-ai-client-mcp).

## Startup cost and acceptance

The launch-to-interactive release target is **<200 ms** (revised from 100 ms on
2026-11-30). The SwiftUI app does not meet it. The SwiftUI spike
([results](docs/superpowers/handover/2026-12-04-swiftui-spike-results.md))
measured launch-to-interactive at about 370 ms (p50) with 200 to 5,000 tasks and
about 640 ms with 50,000 on this Mac (Mac14,2), where a bare AppKit window
already takes about 256 ms by the same method. The previous Rust-drawn interface
reached its first task-list render 134–136 ms after `main` (an in-process
proxy, not launch-to-interactive). Native controls were chosen over that gap
on 2026-12-04.

The SwiftUI app itself has not been measured externally. The [external launch
procedure](docs/qa/v0-checklist.md#1-launch-to-interactive-release-acceptance)
remains the release acceptance method and has not been run for this build.

## Tests, lints, and benchmarks

The single verification entry point is:

```sh
./scripts/check.sh
```

It runs, in order, and stops at the first failure:

1. Rust: `cargo fmt --all --check`,
   `cargo clippy --locked --workspace --all-targets -- -D warnings`,
   `cargo nextest run --locked --workspace --no-tests=fail`, and
   `cargo deny --locked check`. The workspace includes `tally-mcp`; its
   transport, tool, report, audit, and snapshot tests run in the same gate.
2. The bridge: `scripts/build-ffi.sh` (the release static library and its
   Swift bindings).
3. Swift: `swift build` and `swift test` in `apps/macos/TallyUI` (key routing,
   snapshot handling, screen models on their mocks), then `swift build` in
   `apps/macos/App`.

It must exit 0 before a release. The i18n catalog test in `tally-viewmodel`
scans the Swift sources too: every `L`, `LF` and `LN` literal needs a pt-BR
entry, and every entry must still be used.

The index benchmark is deliberately **not** part of `check.sh` (it is a
measurement, not a correctness gate). Run it on the machine whose cold start
you care about:

```sh
cargo bench -p tally-core index_build
```

`index_build` builds 50,000 tasks with `Task::new` inside the bench (no fixture
data is committed) and reports the time for `TaskIndex::new` alone. The v0
microbenchmark target is under 60 ms; it excludes store open, task reads and
decoding, view-model refresh, and UI. The [50k encrypted fixture check](docs/qa/v1-checklist.md#2-v0-startup-and-latency-gates)
is separate; its detailed procedure is in the v0 checklist.

### Startup phase diagnostic

Every launch writes the vault-opening phases to stderr:

```text
tally: startup: vault Nms · key Nms · open Nms · index Nms · template Nms · view model Nms
```

`vault` covers vault path preparation and locking; `key` the Keychain read (or
the dev key); `open` SQLCipher, key verification, and migrations; `index` task
loading/decoding and controller/index construction; `template` materialising
today's template blocks; `view model` building the first view models. These are
in-process phases from inside `main`; they exclude pre-main work, window
presentation, and input, so do not treat them as an acceptance measurement.
`TALLY_TRACE=1` adds a line confirming the bundled fonts resolved.

The app loads the key, store, and index synchronously on the main thread
before the first window; it runs no async runtime.

The manual acceptance pass for a release starts with
[`docs/qa/v5-checklist.md`](docs/qa/v5-checklist.md) for encrypted backups,
restore rehearsal, and the final release gate, then
[`docs/qa/v4-checklist.md`](docs/qa/v4-checklist.md) for the read-only MCP
server, then
[`docs/qa/v3-checklist.md`](docs/qa/v3-checklist.md) for delegation, chase, and
the Waiting screen. It keeps the v2c week-strip, focus, and sidebar-health pass in
[`docs/qa/v2c-checklist.md`](docs/qa/v2c-checklist.md), sends the v2b undo and
migration checks to [`docs/qa/v2b-checklist.md`](docs/qa/v2b-checklist.md),
reuses [`docs/qa/v2a-checklist.md`](docs/qa/v2a-checklist.md) for the
day-planning checks that still apply, [`docs/qa/v1-checklist.md`](docs/qa/v1-checklist.md)
for the v1 checks, and [`docs/qa/v0-checklist.md`](docs/qa/v0-checklist.md) for
the historical v0 procedures that carry forward.

## Scope and release status

v5 adds the encrypted **Back Up Vault** action and the restore documentation.
It needs no schema change and does not alter task, planning, delegation, or MCP
behavior. The broader v5 ideas in the design document — a command palette,
user-editable keybindings, launch at login, and OS notifications — are not in
this release.

Deliberately **not** in Tally:

- Cloud sync or any hosted service; mobile or web clients.
- Accounts, teams, sharing, or per-person collaboration. A person is a local
  record, not a user.
- Any notification to a delegate — no email, push, OS reminder, or network
  message. Chase dates exist only inside Tally.
- Undo of entity creation. Creating projects, sections, or people writes no
  undo entry; task, plan, held, delegation, archive, person and section
  rename/delete commands do.
- Drag-and-drop on the week strip or week planning beyond opening a date; past
  dates stay read-only and cannot be planned.
- Focus's per-kind filter and a section-level focus target.
- Drag reordering or drag scheduling. Drag *filing* (dropping a task on a
  sidebar project or Inbox) is supported.
- An app-hosted Unix socket for writes while Tally is running, and in-app
  diagnostics screens.

**Release status.** The automated gate is `./scripts/check.sh` (Rust format,
clippy, nextest, deny; the bridge; Swift build and test); it must exit 0 before
a release. The last recorded local run was on 2026-12-05, after the SwiftUI
rewrite: exit 0, **1,063 Rust tests passed (2 skipped) and 272 Swift tests
passed (0 skipped)**, and it has not been independently reproduced. The **v5
manual QA checklist has not been run for this build**; the per-screen parity
checklists in `docs/superpowers/parity/` record what was verified against the
SwiftUI app. The v5 checklist is the current acceptance
pass; the v0–v4 checklists remain the records for their slices, and the external
<200 ms launch acceptance remains unrun (see
[Startup cost and acceptance](#startup-cost-and-acceptance)). See the
[release notes](docs/release-notes.md) for the slice summary, known limitations,
and the full keymap.

Capture resolves `@project` and `#section` (multi-word names included) and a
single-token `/to:person`. A
`/to:` token followed by a plain word is left in the title so a multi-word name
is never silently split; delegate those names from triage.

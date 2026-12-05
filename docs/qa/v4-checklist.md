# Tally v4 — manual QA checklist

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

This is the acceptance pass for **v4 read-only MCP diagnostics**: the
`tally-mcp` stdio server, its eight read-only tools, the JSONL audit log, and
the read-only vault open. It is a document, not a test suite: every item is done
once, by a person, on a real Mac, against a release build. In-process tests
cover the protocol, tool shapes, report arithmetic, audit redaction, and
read-only store behavior. This pass is about the seams a test cannot reach: a
real MCP client's handshake, the login Keychain, a live `-wal`, the audit file
as it exists on disk, and what actually leaves the vault.

The [v3 checklist](v3-checklist.md) remains the record for delegation, chase,
the Waiting screen, schema v5, and the WIP interaction. The v2c, v2b, v2a, v1,
and v0 checklists remain the record for the calendar, focus, overview,
undo/redo, the day plan, triage, and launch acceptance. This pass repeats the
earlier checks v4 can disturb; the app itself is unchanged.

Record the machine and build first:

- macOS version and model:
- Display / refresh rate:
- Date, time zone, and whether DST is in effect:
- v3 commit / build used for the schema-v5 starting vault (`git rev-parse HEAD`):
- v4 commit / build (`git rev-parse HEAD`):
- App build command and binary path:
- MCP build command and binary path:
- MCP client and version:
- Absolute path used in the client configuration:
- Seed note file and expected counts:

## Safety and setup

- [ ] Use a **disposable macOS account or VM**, synthetic data only, with a
      separate login Keychain containing no real entries. This is mandatory for
      MCP because the server can read the whole vault and its audit log records
      query metadata. Never point this pass at a real vault or Keychain.
- [ ] Never change the host clock or host system settings to create a date,
      age, or schema condition. Use a per-process `TZ`, a naturally occurring
      date, a disposable copy, or the fixed-clock automated tests. If the
      required condition is unavailable, mark the item **blocked** instead of
      bending the host.
- [ ] Build both release binaries and run the app from Terminal so stderr is
      visible:

      ```sh
      cargo build --locked --release -p tally-app -p tally-mcp
      ```

      The MCP binary is `target/release/tally-mcp`. It does not need the Metal
      toolchain.
- [ ] Confirm the list contains only throwaway tasks and that the `dev.tally` /
      `db-key` item belongs to the disposable account/VM.
- [ ] **Reset between numbered items.** Each numbered item starts from a fresh
      disposable vault unless it says otherwise. To reset, quit Tally and the
      MCP client, move the whole `~/Library/Application Support/Tally`
      directory aside, delete the disposable `dev.tally` / `db-key` item, then
      relaunch Tally to create a new vault. Never do this outside the
      disposable account.
- [ ] Keep a `seed-notes.md` outside the vault with the expected counts and
      canary strings. You will compare every report against it.

### Seed the synthetic vault

Create this baseline through the app, then record the exact counts. The
canaries make audit redaction easy to check; they are deliberately not realistic
names.

- [ ] Two active projects: **Work** and **Home**. Archive **Home** only when a
      later item asks for it.
- [ ] One section in **Work**, for example **Phase 1**.
- [ ] Two people: **PERSON-CANARY-PRIYA** and **Sam**.
- [ ] Tasks:

      | Seed | State / placement | Details |
      | --- | --- | --- |
      | `TITLE-CANARY-V4` | Inbox | Deep, P2, due today, estimate 60, note `NOTE-CANARY-V4 do not leak this` |
      | `[INBOX-1]` | Inbox | No project, P3 |
      | `[ACTIVE-1]` | Active, started | Work/Phase 1, deep, estimate 60 |
      | `[ACTIVE-2]` | Active, unstarted | Work, reactive, no estimate |
      | `[OVERDUE-1]` | Active, unstarted | Work, due yesterday, P2 |
      | `[WAIT-DUE]` | Waiting | PRIYA, chase today, delegated 3 days ago |
      | `[WAIT-OVERDUE]` | Waiting | Sam, chase 2 days ago, delegated 5 days ago |
      | `[WAIT-FUTURE]` | Waiting | PRIYA, chase +2 working days |
      | `[WAIT-DONE]` | Waiting, then completed | Sam, delegated then completed; produces a follow-up latency |
      | `[DONE-1]` | Done today | Home, deep, estimate 90, started before completion |
      | `[DROPPED-1]` | Dropped today | Work, admin |
      | `[SNOOZED-1]` | Snoozed to tomorrow | Home, reactive |
      | `[ADMIN-1]` | Active, unstarted | Work, admin, P4, no due date |
      | `[HELD-1]`–`[HELD-3]` | Urgent P1 | Three items for the held lane |

      If P1 capture or a priority change puts a held item in the lane before you
      record the baseline, that is expected; resolve the three items with defer,
      swap, and dismiss during the held-lane seed.

- [ ] Plan today with blocks: 60 deep Work, 90 deep Home, 30 reactive Work,
      30 admin Home. Accept at least one proposal; move at least one block.
- [ ] Put the three `[HELD-*]` items through the held lane and resolve one each
      with defer, swap, and dismiss.
- [ ] Record the baseline: waiting total, due-today count, overdue count,
      planned minutes by kind and project, completed/dropped/snoozed/held
      counts, started-task WIP, and the list totals.
- [ ] Open Preferences/Keychain Access and confirm the disposable Keychain holds
      exactly one `dev.tally` / `db-key` item for this vault.

Some seed conditions are date-dependent: an overdue chase, several days of
`days_waiting`, and a task older than 14 days cannot all be created on a fresh
vault without waiting or changing the clock. Use a disposable copy of a v3 vault
created on an earlier date when one is available; otherwise record those
specific observations as **blocked** and rely on the fixed-clock automated tests
listed in section 10. Never change the host clock.

### Configure a real client

- [ ] Add this stdio server to the client's MCP configuration, using the
      absolute binary path and no shell wrapper:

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

      The surrounding file name and client-specific keys vary; `command` and
      `args` are the fields that matter.
- [ ] Restart the client fully. Confirm it lists **tally** as a connected MCP
      server and that `pgrep -fl 'target/release/tally-mcp'` shows one process
      per client connection.
- [ ] On the first connection, macOS may ask for access to the `db-key` item.
      Choose **Always Allow** for this build and record whether the prompt
      appeared. An ad-hoc `cargo build` changes its signature on every rebuild,
      so the prompt may return after a rebuild; a signed release build should
      prompt once.
- [ ] Quit and reopen the client. The server starts again without a new prompt
      (same binary) and without an error in the client's MCP log.

## 1. Initialize, protocol, and tool discovery

### 1.1 Handshake from the real client

- [ ] The client reports a successful `initialize` and does not show a
      transport error. In the client's MCP log or inspector, `serverInfo.name`
      is `tally-mcp`, `serverInfo.version` is `0.1.0`, the protocol version is
      `2024-11-05`, and `capabilities.tools` is present.
- [ ] After `notifications/initialized`, `ping` returns an empty result object.
      A notification produces no response line.
- [ ] The client can call `tools/list` and sees all eight tools; no additional
      or write-capable tool is advertised.
- [ ] Throwing an unknown method, malformed JSON, or a malformed request does
      not kill the process. `ping` still succeeds afterwards; an unknown method
      is `-32601`, bad JSON is `-32700`, and a request object without a method
      is `-32600`. Non-UTF-8 and over-4 MB lines are covered by the automated
      transport tests and also answer `-32700` without ending the loop.

A raw smoke test, with Tally quit, proves the same transport without the
client's log formatting:

```sh
printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}' \
  '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
  '{"jsonrpc":"2.0","id":2,"method":"ping"}' \
  '{"jsonrpc":"2.0","id":3,"method":"tools/list"}' \
  '{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"waiting_report","arguments":{}}}' \
  | ./target/release/tally-mcp
```

- [ ] The output has one JSON object per request (`initialize`, `ping`,
      `tools/list`, `tools/call`), no line for the notification, and no
      non-JSON chatter on stdout. Startup errors, if any, are on stderr.
- [ ] Closing stdin ends the process. The exit status is 0 when the client
      closes normally, and no `tally-mcp` process remains.

### 1.2 Tool schemas

- [ ] `tools/list` returns exactly these names, in any order:
      `list_tasks`, `get_task`, `search_tasks`, `day_report`,
      `waiting_report`, `project_health`, `completion_history`, `diagnostics`.
- [ ] Every tool has an object `inputSchema` and
      `"annotations": { "readOnlyHint": true }`.
- [ ] `get_task` requires `id`; `search_tasks` requires a non-empty `query`;
      `day_report`, `completion_history`, and `diagnostics` require both
      `from` and `to`. `waiting_report` and `project_health` take no arguments.
- [ ] `list_tasks` advertises `limit` 1–500 with default 100 and
      `offset` minimum 0; date filters are `from`/`to`.
- [ ] Every schema says `"additionalProperties": false`.
- [ ] There is no `complete`, `plan`, `delegate`, `update`, `delete`, or other
      mutating tool, and no method outside
      `initialize`/`notifications/initialized`/`ping`/`tools/list`/`tools/call`.

## 2. List, get, and search

`tools/call` returns MCP content with one `text` part; parse that text as the
JSON payload described below. A tool error has `isError: true` and a message in
that text instead of a payload.

- [ ] `list_tasks` with no arguments returns every task (up to the default
      100); `total` equals the app's list total, `count` equals the returned
      page, and `offset`/`limit` match the request.
- [ ] No task in `tasks` has a `notes` key. `TITLE-CANARY-V4` is present with
      its title but its note text is absent.
- [ ] `state` filters return exactly the matching state. `project_id` and
      `person_id` filters return only that project's or person's tasks.
      `priority` 1 and 4 work; `kind` deep/reactive/admin work.
- [ ] `from`/`to` filter on either `due_on` or `deadline_on` and use inclusive
      dates: a task due on the upper bound is included, one due the next day is
      not. Missing due/deadline values do not match a bounded range.
- [ ] `limit: 1` returns one row and a `total` larger than one.
      `offset` past the end returns an empty page with the same `total`.
      `limit: 0`, `limit: 501`, a negative offset, or a non-integer limit is a
      tool error (`isError: true`), not a crash.
- [ ] `get_task` by the `TITLE-CANARY-V4` id returns the full task and **no**
      `notes` key when `include_notes` is omitted or `false`.
- [ ] `get_task` with `include_notes: true` returns exactly
      `NOTE-CANARY-V4 do not leak this` in `notes`.
- [ ] `get_task` with a valid but absent ULID is a tool error saying the task
      was not found; a malformed id is a tool error naming the id; neither
      stops the next call.
- [ ] `search_tasks` for `title-canary` matches `TITLE-CANARY-V4`
      case-insensitively. Each match has only `id`, `title`, `state`, and
      `project_id`; no `notes`.
- [ ] `search_tasks` for `NOTE-CANARY` returns no matches. Note text is not
      searched. A query for a note-only word does not leak the task.
- [ ] `search_tasks` with `limit: 1` returns at most one match; an empty or
      whitespace query is a tool error.
- [ ] Every successful response carries `generated_at` and a `filters` object.
      `list_tasks.filters` has all ten filter names (null when unused), including
      `include_snoozed: false` by default;
      `search_tasks.filters` echoes `query` and `limit`.
- [ ] Calling any of these tools leaves the app's task list unchanged. Make a
      note of the first row, run all three, and confirm the app's list and
      counts are identical.

## 3. Reports on the seeded vault

Compare every number with `seed-notes.md` and the app screen, not with a guess.
Ranges are inclusive local dates. If the seed spans more than one day, query a
range that covers it; otherwise query today.

### 3.1 `day_report`

- [ ] `planned_minutes.total`, `by_kind`, and `by_project` equal the sum of the
      block durations whose dates are in range. They are based on block rows,
      not on the task's current `block_id`.
- [ ] Complete `[ACTIVE-1]` after it was planned. Re-query the same range: the
      planned minutes for that block are unchanged. Completing clears the task's
      live block placement but must not erase history.
- [ ] Roll a planned task forward to tomorrow. Re-query the old date: its
      minutes are still reported. Query tomorrow: the block appears there.
- [ ] `counts.completed` and `counts.dropped` count current rows by
      `completed_at`/`dropped_at` local date, so an undone completion
      disappears. `counts.snoozed` and `counts.held_resolved` count events in
      range. Completing a task outside the range does not appear inside it.
- [ ] `wip_peak` is the highest number of simultaneously active work intervals
      in range, built from Started/Resumed/Delegated/Completed/Dropped events.
      Start one task and query: at least 1. Start a second: at least 2. Delegate
      one and leave it waiting: it does not count in the waiting gap. Resume it:
      only the new active interval counts, never the gap.
- [ ] `carryover` counts tasks planned before `from` that are still open as of
      `to`. Plan a task today, then query a range starting tomorrow while it is
      unfinished: carryover includes it. Complete or drop it by `to`: excluded.
      Complete it after `to`: the earlier report still counts it. Delegate it by
      `to`: waiting work is excluded. Delegate then resume it by `to`: it counts
      again. A held-lane accepted plan also carries over. Undo a completion: the
      earlier range counts it again. Undo a capture (row deleted): it does not.
- [ ] An empty range (for example a future week with no data) returns zeroed
      planned minutes, zeroed counts, `wip_peak` 0, and `carryover` 0, not an
      error.

### 3.2 `waiting_report`

- [ ] `by_person` has one row per person with waiting work; `count` matches the
      Waiting screen's group count, and the sum of counts matches the header
      total and the sidebar count.
- [ ] For each person, `due_count` equals `due_today + overdue`. `[WAIT-DUE]`
      is in `due_today`; `[WAIT-OVERDUE]` is in `overdue`; `[WAIT-FUTURE]` is
      in neither. `oldest_chase` is the earliest chase in the group.
- [ ] `items` contains every waiting task with `chase_on`, `person_id`,
      `person_name`, and `days_waiting`. `days_waiting` is counted from
      `delegated_at` to today, matching the Waiting screen.
- [ ] Items sort by chase date, then task id; groups sort by person name.
      `[WAIT-OVERDUE]` precedes `[WAIT-DUE]`; both precede `[WAIT-FUTURE]`.
- [ ] Resume `[WAIT-DUE]` in the app and re-query: its row and count disappear.
      Push `[WAIT-FUTURE]` by two working days and re-query: its chase and group
      order update. Delegate a new task and re-query: the new person/group
      appears.
- [ ] `truncated` is `false` on this small vault.

### 3.3 `project_health`

- [ ] Only non-archived projects appear. Archive **Home**, re-query, and
      confirm it is gone; its tasks do not create a phantom project row.
- [ ] `open` counts inbox and active tasks in the project. `waiting` counts
      waiting tasks. Completing or dropping a task lowers `open` immediately.
- [ ] `overdue` counts non-terminal tasks whose `due_on` or `deadline_on` is
      before today, not tasks due today. Check `[OVERDUE-1]` and any other
      past-due seed against the app.
- [ ] `days_since_block` is the whole days from the latest block on or before
      today; a project with no block ever reports `null`. Future-only blocks do
      not count.
- [ ] `stale_active` counts active, unstarted tasks whose activation (or
      creation) is more than 14 days old. If the seed has no such task, record
      **blocked** rather than changing the clock; the automated test covers the
      threshold.
- [ ] `truncated` is `false` on this small vault.

### 3.4 `completion_history`

- [ ] `dates` has one entry for every date in the range, including days with no
      activity, and the dates are in ascending order.
- [ ] `created` counts tasks by local creation date; `completed` and `dropped`
      count current rows by their final timestamps, so an undone completion
      disappears. Compare today's row and the `totals` with the seed.
- [ ] There is no `reopened` field, and the tool description says reopened is
      not tracked. Do not accept a fabricated zero as evidence.
- [ ] A one-day range returns exactly one date. An empty range returns zeroes.

### 3.5 `diagnostics`

- [ ] `planned` totals and shares match `day_report` for the same range.
      `deep_share + reactive_share + admin_share` is 1.0 (within floating-point
      rounding) when `total_min` is nonzero. Every share is `null` when the
      range has no planned minutes; it is not 0.
- [ ] `estimate_vs_actual.tasks` counts started→completed tasks in range.
      `estimate_min` is their estimates, `actual_min` is measured minutes, and
      `variance_min` is actual minus estimate. Compare with the seed's started
      and completed tasks.
- [ ] `plan_survival.blocks` counts block rows dated in range;
      `blocks_moved` counts distinct in-range block ids named by `BlockMoved`
      events, including automatic reflow. Deleted or out-of-range block ids are
      ignored. `survival` is `1 - moved / blocks`, or `null` when there are no
      blocks. Match the move actions recorded while seeding.
- [ ] `interruptions` counts held arrivals and resolutions and splits
      `defer`/`swap`/`dismiss` as raw counts; there is no rate.
- [ ] `follow_up.median_days` and `follow_up.tasks` reflect delegation→completion
      latency. If the seed has no completed delegated task, `tasks` is 0 and
      `median_days` is `null`, not a fabricated number.
- [ ] A range with no data returns zeroed counts and `null` ratios, not an
      error or a division panic.

### 3.6 Range and truncation limits

- [ ] `day_report`, `completion_history`, and `diagnostics` accept a 366-date
      inclusive range. For example, `2026-01-01` through `2027-01-01` is
      accepted (2026 is not a leap year).
- [ ] The next day, `2026-01-01` through `2027-01-02`, is rejected with
      `isError: true` and the message
      `date range must be at most 366 days, inclusive`. The server continues to
      answer the next request, and the audit line for the failure has
      `"rows": 0`.
- [ ] A reversed range (`from` after `to`) is rejected with
      `from must not be after to`; a missing `from` or `to` is rejected; a
      non-date string is rejected.
- [ ] `waiting_report` and `project_health` include a boolean `truncated`.
      On this vault it is `false`.
- [ ] Cap evidence: seed more than 500 waiting tasks and more than 500
      non-archived projects in a throwaway copy, or use the automated cap tests
      as evidence. When over the cap, `items`/`projects` has exactly 500 rows,
      `truncated` is `true`, and `waiting_report.by_person.count` still sees
      every waiting task.

## 4. Privacy and the audit log

- [ ] After the first tool call,
      `~/Library/Application Support/Tally/mcp-audit.log` exists and each tool
      call appended exactly one line, including failed calls.
- [ ] Every line is one JSON object with exactly `at`, `tool`, `filters`, and
      `rows`. `at` is a timestamp, `tool` is a known tool name (or
      `unknown_tool`), and `rows` is the number of rows returned (`0` for an
      error).
- [ ] Run `list_tasks`, `get_task` without notes, `search_tasks` for
      `TITLE-CANARY`, every report, and a deliberately malformed call. Then:

      ```sh
      AUDIT="$HOME/Library/Application Support/Tally/mcp-audit.log"
      grep -nE 'TITLE-CANARY|NOTE-CANARY|PERSON-CANARY' "$AUDIT"
      ```

      The command prints nothing. Titles, notes, and person names never enter
      the log.
- [ ] The `search_tasks` line contains `query_length` and `limit`; it does not
      contain the query text. A search for the canary title is indistinguishable
      from any other query of the same length in the log.
- [ ] `get_task` with `include_notes: true` returns the note in its response but
      the audit line still contains no note text; `filters` records
      `include_notes: true`.
- [ ] An unknown tool call logs `"tool":"unknown_tool"` and `"rows":0`.
      A malformed-argument call also appends a line and does not stop the loop.
- [ ] `list_tasks` audit `filters` contains only validated values (state, kind,
      ids, priority, dates, limit, offset); it does not contain free text.
- [ ] Delete the audit log, make one call, and confirm it is recreated with one
      line. This is the documented way to clear the trail.
- [ ] Make the audit log unwritable (`chmod 444`) and make a successful read.
      The call becomes `isError: true` with a message naming the audit log,
      rather than returning unaudited data. Restore the permissions. A
      malformed call under the same condition still returns its original
      argument error.
- [ ] The log is plain text, outside the encrypted vault, and append-only. It
      does not contain the database key or any query result payload.

## 5. Read-only enforcement

- [ ] With Tally quit, record the vault hash and lock state:

      ```sh
      DB="$HOME/Library/Application Support/Tally/tally.db"
      shasum -a 256 "$DB"
      ls -l "$HOME/Library/Application Support/Tally/tally.db.lock" 2>/dev/null || true
      ```

- [ ] Run every tool, including all reports and a failed call. Recompute the
      hash. `tally.db` is unchanged byte-for-byte. No `tally.db.lock` was
      created by the MCP process.
- [ ] With Tally running, the app still has its lock and the MCP server starts
      and answers without an "already running" or lock error. Completing a task
      in the app is visible to the next MCP call; the app remains responsive
      while a report runs.
- [ ] `tools/list` has no mutating tool. A client cannot complete, plan,
      delegate, update, or delete through this server.
- [ ] Call `list_tasks` with an extra argument such as
      `"complete": true` or `"notes": "x"`. It is rejected as an unknown
      argument (`isError: true`); it is not silently ignored.
- [ ] Call a fake method `tasks/complete` or `tasks/write`. The response is
      `-32601 Method not found`; the vault is unchanged.
- [ ] The automated evidence for `PRAGMA query_only` and read-only flags is
      `read_only_store_refuses_writes_and_takes_no_lock`. The manual client has
      no route to a write.
- [ ] The audit line is the only file the server writes. `README.md` and the
      tool list are accurate about that.

## 6. Failure modes

Use a fresh disposable vault for each item; reset afterwards. Do not modify a
real Keychain or vault.

### 6.1 Missing and wrong key

- [ ] Quit Tally. Delete only the disposable item:
      `security delete-generic-password -s dev.tally -a db-key`. Run
      `tally-mcp`. It prints
      `The database exists, but its key is missing from the keychain.` and a
      hint naming `dev.tally` / `db-key`, exits 1, and does not create a key or
      a new vault. `security find-generic-password -s dev.tally -a db-key`
      still fails. Reset the whole disposable vault/key afterwards.
- [ ] Create a fresh disposable vault, quit Tally, delete the key, and add a
      deliberately wrong 32-byte key:
      `security add-generic-password -s dev.tally -a db-key -w "$(openssl rand -hex 16)"`.
      Run `tally-mcp`: it reports that the key does not unlock the database,
      exits 1, and does not rewrite or replace the vault. Reset.
- [ ] Deny the Keychain prompt (or lock the login keychain) and start the
      server. It exits with an actionable Keychain error and never falls back
      to plaintext or an empty vault. Unlock/allow and retry.

### 6.2 Empty, older, and newer schemas

- [ ] Quit Tally, move the support directory aside, and create an empty
      placeholder, then run `tally-mcp`:

      ```sh
      SUPPORT="$HOME/Library/Application Support/Tally"
      mkdir -p "$SUPPORT"
      : > "$SUPPORT/tally.db"
      ./target/release/tally-mcp
      ```

      It says the file is not a Tally vault (schema version 0), exits 1, and
      leaves the file at 0 bytes. Restore the real vault.
- [ ] **Older schema.** In the disposable account, use the v2c build recorded in
      the v3 checklist (schema 4) to create a vault with one task, then quit.
      Run this v4 `tally-mcp`. It refuses with
      `The database schema version 4 is older than this build supports (5).`
      and a hint to launch Tally once. The vault is not migrated by the MCP
      process. Launch this v4 Tally, let it migrate to schema 5, quit, and run
      `tally-mcp` again: it starts and lists the task.
- [ ] **Newer schema.** The manual message check needs a SQLCipher-capable
      shell and the raw disposable vault key, which Tally does not export; use
      the automated
      `read_only_open_refuses_a_newer_schema_without_migrating` as the
      acceptance evidence unless you already have such a harness. In that
      harness, set `PRAGMA user_version = 999` on a throwaway copy and run
      `tally-mcp`: it reports a newer Tally (schema 999; this build supports 5),
      exits 1, and does not migrate or downgrade. Confirm by reopening the copy:
      `user_version` is still 999.
- [ ] An older schema never silently runs tools against a partially migrated
      vault, and a newer schema never has its version lowered.

### 6.3 WAL, `-shm`, and permissions

- [ ] With Tally running, confirm `tally.db-wal` and `tally.db-shm` exist and
      the MCP server reads the latest committed task. `waiting_report` and
      `list_tasks` work while the WAL is live.
- [ ] Quit Tally and confirm the MCP server still starts if the database was
      checkpointed cleanly. It does not need the app to be running.
- [ ] Make the Tally folder unreadable to the user (`chmod 000` on the
      disposable directory) and run `tally-mcp` by absolute path. It reports a
      permission error and a hint about a readable folder and the
      `-wal`/`-shm` sidecars, then exits 1. Restore `chmod 755` immediately.
- [ ] Copy the vault and its sidecars as a set for any backup/rehearsal. A copy
      of `tally.db` alone is not accepted as a valid recovery test. The MCP
      server does not checkpoint, repair, or recover a WAL.

## 7. No network

- [ ] With the server connected, find its PID and inspect its sockets:

      ```sh
      PID=$(pgrep -n -f 'target/release/tally-mcp')
      lsof -nP -a -p "$PID" -i
      ```

      The command prints no network sockets. The process has only its stdio
      pipes, the database, and the audit log open.
- [ ] No `tally.sock` or other Unix socket appears in the Tally support
      directory. The v4 reader is stand-alone; it does not contact the app.
- [ ] Disable network access for the disposable account (or turn off Wi-Fi) and
      run every tool. All eight still work; the audit log and vault are local.
      This proves the server's own path is offline. The MCP client may still
      send results to its model provider; that is outside Tally's control and
      is covered by the privacy statement.

## 8. Transport and shutdown

- [ ] Quitting the MCP client closes the server cleanly; no orphan
      `tally-mcp` process remains, and the next client start reconnects.
- [ ] A request with no `id` that is a notification stays silent. A request
      object with no method is `-32600 Invalid Request` (with `id: null` when
      absent, or the request id when present). `tools/call` with missing
      `params` or missing `name` is `-32602`.
- [ ] Malformed tool arguments (wrong type, unknown key, out-of-range limit,
      missing range) return an MCP tool result with `isError: true`, not a
      JSON-RPC transport crash. The next tool call works.
- [ ] stdout contains only JSON-RPC response lines. Startup errors and the
      Keychain/permission advice go to stderr, so a client that reads stdout as
      JSON is not confused.

## 9. v3 checks that still apply

Run the full [v3 checklist](v3-checklist.md). These are the items v4 is most
likely to disturb; repeat them even if the rest of the v3 pass is carried
forward.

- [ ] Delegation from triage and capture, the Waiting screen groups and chase
      actions, resume/push, WIP interaction, and undo/redo still behave as
      documented. The app's behavior is unchanged by v4.
- [ ] Schema v5 is still the current schema. The v4 MCP server does not migrate,
      add tables, or change `user_version`; a v3 vault opens and reports
      normally.
- [ ] Starting Tally with an MCP client already running, and starting the MCP
      client with Tally running, both work. Neither process blocks or corrupts
      the other; the app remains the only writer.
- [ ] The Keychain prompt for an ad-hoc MCP build does not replace the key or
      break the app's next launch. The app and MCP use the same `dev.tally` /
      `db-key` item.
- [ ] Tally's startup, capture hotkey, list, Day, Calendar, Focus, Overview,
      triage, and Waiting screens are unchanged while an MCP client is
      connected. The app still launches under 200 ms on the acceptance machine;
      the MCP process does not run in the app.
- [ ] The v2c calendar/focus/overview, v2b undo/held/rollover, v2a day-plan,
      v1, and v0 checks still pass where they are carried forward.
- [ ] No new network I/O appears in either process. The MCP server is local
      stdio only.

## 10. Automated evidence

Run `./scripts/check.sh` for the full gate, or
`cargo nextest run --workspace` for the tests alone. The v4 evidence includes:

MCP transport (`tally-mcp`):

- `initialize_answers_with_protocol_identity_and_notifications_stay_silent`
- `malformed_json_returns_parse_error_and_the_loop_continues`
- `unknown_methods_are_method_not_found`
- `tools_list_names_every_tool_with_a_schema_and_tools_call_runs_one`
- `malformed_tool_arguments_are_a_tool_error_and_the_loop_continues`
- `a_tool_call_without_a_name_is_invalid_params`
- `an_invalid_request_object_without_an_id_is_answered`
- `invalid_utf8_is_a_parse_error_and_the_loop_continues`
- `an_over_long_line_is_refused_and_the_loop_continues`

MCP tools and reports (`tally-mcp`):

- `list_tasks_filters_and_paginates_without_notes`
- `list_tasks_hides_future_snoozes_unless_asked`
- `get_task_withholds_notes_unless_asked`
- `search_matches_titles_only_and_returns_a_small_shape`
- `day_report_aggregates_blocks_events_and_carryover`
- `historical_minutes_survive_completion_and_rollover`
- `carryover_is_reconstructed_from_plan_events`
- `carryover_includes_held_resolved_assignments`
- `carryover_excludes_delegated_work`
- `carryover_counts_a_resumed_task_again`
- `carryover_revives_an_undone_completion`
- `carryover_drops_a_deleted_capture`
- `carryover_excludes_a_completion_before_to`
- `wip_peak_uses_events_and_ends_at_delegation`
- `wip_peak_does_not_count_the_waiting_gap_after_resume`
- `wip_peak_keeps_an_undone_task_open`
- `wip_peak_ignores_a_resume_that_never_started`
- `an_undone_completion_disappears_from_terminal_counts`
- `follow_up_skips_a_pair_with_a_resume_between`
- `waiting_report_groups_people_and_ages_chases`
- `project_health_counts_and_block_recency`
- `completion_history_reports_each_date_in_the_range`
- `diagnostics_reports_shares_survival_interruptions_and_latency`
- `survival_ignores_moved_blocks_outside_the_range`
- `range_cap_counts_inclusive_dates`
- `waiting_report_caps_items_and_flags_truncation`
- `project_health_caps_the_project_list`
- `report_dates_use_the_local_zone_across_midnight`
- `start_of_day_uses_the_first_valid_instant_in_a_dst_gap`
- `audit_files_and_folders_are_owner_only`
- `malformed_arguments_are_tool_errors_and_do_not_crash`
- `audit_lines_record_metadata_but_never_task_text`
- `payload_shapes_are_snapshotted`

MCP startup and paths (`tally-mcp`):

- `database_path_is_inside_application_support`
- `audit_path_is_inside_application_support`
- `a_missing_key_is_actionable_and_never_creates_one`
- `a_missing_database_is_actionable_and_is_not_created`
- `an_empty_file_is_not_a_vault_and_is_left_untouched`

Read-only store (`tally-store`):

- `read_only_store_refuses_writes_and_takes_no_lock`
- `read_only_open_reports_a_wrong_key`
- `read_only_open_refuses_a_newer_schema_without_migrating`
- `read_only_open_refuses_a_non_vault_file_and_leaves_it_untouched`
- `read_only_open_refuses_an_older_schema_without_migrating`

These names are the current evidence; if a test is renamed, update this list and
the item that cites it rather than dropping the check.

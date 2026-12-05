# Tally v5 — manual QA checklist

This is the acceptance pass for **v5 encrypted backups and release polish**: the
**Tally → Back Up Vault** action, its **⇧⌘B** shortcut, the backup folder and
file permissions, the atomic encrypted copy, restore on a disposable vault, and
key-loss behavior. It is a document, not a test suite: every item is done once,
by a person, on a real Mac, against a release build. In-process tests cover the
store's checkpoint, integrity check, copy, rename, cleanup, canary absence, and
read-only refusal. This pass is about the seams a test cannot reach: a live
vault and `-wal`, the login Keychain, real filesystem modes, the notice banner
on each screen, and a full restore rehearsal.

The [v4 checklist](v4-checklist.md) remains the record for the read-only MCP
server. The [v3 checklist](v3-checklist.md) remains the record for delegation,
chase, the Waiting screen, schema v5, and the WIP interaction. The v2c, v2b,
v2a, v1, and v0 checklists remain the records for the calendar, focus,
overview, undo/redo, the day plan, triage, and launch acceptance. v5 adds one
menu action and does not change task, planning, delegation, or MCP behavior; it
also adds no schema version. Repeat only the earlier checks that v5 can disturb,
as listed in section 9.

Record the machine and build first:

- macOS version and model:
- Display / refresh rate:
- Date, time zone, and whether DST is in effect:
- v4 commit / build used for the starting vault (`git rev-parse HEAD`):
- v5 commit / build (`git rev-parse HEAD`):
- App build command and binary path:
- Backup folder path:
- Disposable macOS account or VM:
- Seed note file and expected counts:

## Safety and setup

- [ ] Use a **disposable macOS account or VM**, synthetic data only, with a
      separate login Keychain containing no real entries. This is mandatory for
      destructive restore, key-loss, and permission checks. A scratch `HOME`
      does not isolate the Keychain. Never point this pass at a real vault,
      backup, or Keychain.
- [ ] Never change the host clock or host system settings. Use a naturally
      occurring time, a per-process `TZ`, a disposable copy, or the fixed-clock
      automated tests. If a required condition is unavailable, mark the item
      **blocked** instead of bending the host.
- [ ] Build the app bundle and run its binary from Terminal so stderr is
      visible (only inside the disposable account: without
      `TALLY_DEV_VAULT_DIR`, a release build opens the account's real vault):

      ```sh
      scripts/package.sh
      "build/Tally.app/Contents/MacOS/Tally"
      ```

- [ ] Confirm the list contains only throwaway tasks and that the `dev.tally` /
      `db-key` item belongs to the disposable account/VM.
- [ ] **Reset between numbered items.** Each numbered item starts from a fresh
      disposable vault unless it says otherwise. To reset, quit Tally, quit any
      MCP client, confirm `pgrep -fl 'target/release/tally-mcp'` prints nothing,
      move the whole `~/Library/Application Support/Tally` directory aside,
      delete the disposable `dev.tally` / `db-key` item, then relaunch Tally to
      create a new vault. Never do this outside the disposable account.
- [ ] Keep a `seed-notes.md` outside the vault with the expected counts. You
      will compare a restored vault against it.

### Seed the synthetic vault

Create this baseline through the app, then record the exact counts and states:

- [ ] One project, **Work**, with one section, **Phase 1**, and one person,
      **PERSON-CANARY-V5**.
- [ ] `TITLE-CANARY-V5` in the inbox, with note
      `NOTE-CANARY-V5 do not leak this`.
- [ ] `[ACTIVE-V5]` active and started, in Work/Phase 1, with an estimate.
- [ ] `[INBOX-V5]` in the inbox.
- [ ] `[WAIT-V5]` waiting on PERSON-CANARY-V5 with a future chase.
- [ ] `[DONE-V5]` completed today.
- [ ] Plan today with at least one accepted block so the undo journal,
      `blocks`, and `tasks.block_id` are nonempty.
- [ ] Change the WIP cap once so a non-default setting is stored.
- [ ] Run one command that can be undone, then leave it applied, so the undo
      journal is nonempty.
- [ ] Record the list totals, task states, plan rows, WIP cap, and whether the
      `tally.db-wal` and `tally.db-shm` sidecars exist while Tally is running:

      ```sh
      SUPPORT="$HOME/Library/Application Support/Tally"
      ls -l "$SUPPORT"/tally.db*
      ```

- [ ] Save a copy of the disposable `dev.tally` / `db-key` item now for the
      key-loss rehearsal. Use Keychain Access export or a disposable Keychain
      backup; do not print the secret to the terminal or store it with the
      vault. This copy is test equipment, not a release artifact.

## 1. Back up while the vault is open

- [ ] Quit any MCP client and confirm `pgrep -fl 'target/release/tally-mcp'`
      prints nothing before any manual copy or replacement of the vault or its
      sidecars. The in-app backup can still run with a reader present; a busy
      checkpoint is refused, not forced.
- [ ] With Tally running and the seeded vault open, choose
      **Tally → Back Up Vault** (or press **⇧⌘B**).
- [ ] The notice reads `backed up to <path>` and names exactly one file under
      `~/Library/Application Support/Tally/Backups/`. No file dialog opens. The
      latest notice wins: it replaces an earlier undo/redo notice rather than
      stacking.
- [ ] The file name matches `tally-YYYYMMDD-HHMMSS.db` using local wall-clock
      time, not UTC. Compare the timestamp with the clock.
- [ ] The backup folder exists and is mode `0700`; the backup file is mode
      `0600`:

      ```sh
      BACKUPS="$HOME/Library/Application Support/Tally/Backups"
      stat -f '%Lp %N' "$BACKUPS" "$BACKUPS"/tally-*.db
      ```

- [ ] If a reader or writer keeps the checkpoint busy, Tally posts
      `could not back up: <error>` and leaves no final or temp file. Retry after
      it finishes; a refusal is not a partial backup.
- [ ] Tally stays responsive and no list row, selection, plan, or WIP value
      changes because of the backup.
- [ ] Press **⇧⌘B** again. A second file is written; an existing backup is
      never overwritten. If both actions land in the same second, the second
      file ends in `-1.db`; if they land in different seconds, record both
      timestamps. If a third lands in the same second, it becomes `-2.db`.
- [ ] Take one backup while a `-wal` file is present. The notice still succeeds,
      the app remains usable, and the `-wal` is checkpointed. Do not require
      the `-wal` to stay absent afterwards; the running app may create it
      again.
- [ ] From the list, Day, Calendar, Focus, Overview, Triage, and Waiting
      screens in their normal state, press **⇧⌘B**. Each press writes exactly
      one file and posts the same notice; no screen swallows the shortcut.
      Return to the list with `⌘1`.
- [ ] Create a stale temp and an unrelated file in the backup folder, then take
      another backup:

      ```sh
      touch "$BACKUPS/tally-20000101-000000.db.tmp" "$BACKUPS/keep-me.txt"
      ```

      The stale `tally-*.db.tmp` is removed, `keep-me.txt` remains, and the new
      backup is written. Delete `keep-me.txt` afterwards.

## 2. Reopen the backup

The app always opens the standard vault path, so a direct reopen is a swap in
the disposable account. Section 7 repeats this as a full restore rehearsal with
post-backup changes.

- [ ] Note the current rows and hashes.
- [ ] Quit Tally, quit any MCP client, and confirm
      `pgrep -fl 'target/release/tally-mcp'` prints nothing before touching the
      vault or its sidecars.
- [ ] Move the live database and any sidecars aside, without deleting them:

      ```sh
      SUPPORT="$HOME/Library/Application Support/Tally"
      HOLD="$HOME/Desktop/v5-live-hold"
      mkdir -p "$HOLD"
      mv "$SUPPORT"/tally.db* "$HOLD"/
      ```

- [ ] Copy the chosen backup into place as `tally.db`; do not copy a `-wal` or
      `-shm` next to it:

      ```sh
      cp "$SUPPORT/Backups/tally-YYYYMMDD-HHMMSS.db" "$SUPPORT/tally.db"
      ls -l "$SUPPORT"/tally.db*
      ```

- [ ] Relaunch Tally. The backup opens with the **same** Keychain key; there is
      no new-key prompt, no missing-key error, and no schema migration message.
- [ ] The task list, waiting task, project/section, completed task, plan
      blocks, WIP cap, and undo journal match the state when the backup was
      taken. Compare with `seed-notes.md`.
- [ ] A backup taken while Tally was open is consistent: no task is duplicated,
      missing, or left in a half-written state.
- [ ] Restore the held live vault afterwards, or reset the disposable account.
      Do not leave the reopened backup as the only copy of the test vault.

## 3. Secrecy: canary scan

- [ ] With `TITLE-CANARY-V5` and `NOTE-CANARY-V5` in the vault, take a fresh
      backup.
- [ ] Scan the backup bytes and every temp for both canaries:

      ```sh
      BACKUPS="$HOME/Library/Application Support/Tally/Backups"
      LC_ALL=C grep -a -l -e 'TITLE-CANARY-V5' -e 'NOTE-CANARY-V5' \
        "$BACKUPS"/tally-*.db "$BACKUPS"/tally-*.db.tmp 2>/dev/null
      ```

      The command prints nothing and exits nonzero. The backup is encrypted; it
      is not a plaintext export.
- [ ] Scan the whole backup folder and the terminal output for the canaries.
      Neither the notice nor stderr contains task text, notes, or person names.
- [ ] The backup folder contains no `tally-*.db.tmp` after a successful backup:

      ```sh
      find "$BACKUPS" -name 'tally-*.db.tmp' -print
      ```

      It prints nothing.
- [ ] Confirm the backup never appears under the live vault name. The checkpoint
      may fold committed WAL frames into `tally.db` and truncate
      `tally.db-wal`; that is expected and is not a plaintext export. The
      backup action writes only the new timestamped file in `Backups/` and does
      not rename or delete the live database, its sidecars, or the lock.

## 4. Read-only refusal

- [ ] Confirm the app has no route to a read-only store: the backup item is
      present only in a read/write session, and `tally-mcp` exposes no backup
      tool. There is no manual menu path that opens read-only and then backs
      up.
- [ ] Run the store test that proves a read-only store refuses and writes
      nothing:

      ```sh
      cargo nextest run --locked -p tally-store \
        -E 'test(read_only_store_refuses_backup)'
      ```

      Record pass. The expected result is `StoreError::NoBackupSource` and no
      file at the requested destination.
- [ ] If a local harness is available, call `backup_to` on a store opened with
      `open_readonly` and confirm the same refusal. Do not add test-only code to
      the release binary, and do not point the harness at a real vault.
- [ ] Record whether this item is **pass by automated evidence** or **blocked**
      for lack of a manual route. Do not mark a missing UI path as a failed
      backup.

## 5. Live target, sidecars, and `..` refusal

The app chooses the backup folder and file name itself, so a person cannot type
a live path through the UI. These guards are in `TaskStore::backup_to` and are
covered by named tests; run them and inspect the expected refusals.

- [ ] Run the live-target test:

      ```sh
      cargo nextest run --locked -p tally-store \
        -E 'test(backup_refuses_the_live_database_sidecars_and_the_lock)'
      ```

      It must refuse the exact live database, a symlink alias, a
      `nested/../tally.db` spelling, `tally.db-wal`, `tally.db-shm`, and
      `tally.db.lock`. The live bytes must be unchanged and no temp file may
      remain.
- [ ] Run the unresolvable-target test:

      ```sh
      cargo nextest run --locked -p tally-store \
        -E 'test(an_unresolvable_destination_is_refused_before_a_copy)'
      ```

      A directory target, an empty path, and any destination that cannot be
      resolved fail closed with `BackupInvalidTarget`; nothing is copied.
- [ ] Inspect the fixed destination: **Back Up Vault** always writes under
      `~/Library/Application Support/Tally/Backups/`, never into the support
      folder's live names and never to a user-entered path.
- [ ] With a backup present, confirm the UI does not offer to choose a
      destination or overwrite an existing file. Collisions get `-1`, `-2`, …
      suffixes instead.
- [ ] Record these as **pass by automated evidence** unless a harness was used;
      there is no supported manual way to enter `..` or a live path.

## 6. Failed-copy cleanup

A real disk-full or I/O failure is destructive to the host, so use the
fault-injection evidence rather than filling the disk.

- [ ] Run the read-only-parent test:

      ```sh
      cargo nextest run --locked -p tally-store \
        -E 'test(a_failed_backup_copy_leaves_no_final_or_temp_file)'
      ```

      The copy fails with an I/O error, no final `tally-YYYYMMDD-HHMMSS.db`
      exists, and no `.db.tmp` sibling remains.
- [ ] Run the injected post-temp failure test:

      ```sh
      cargo nextest run --locked -p tally-store \
        -E 'test(a_failure_after_the_temp_copy_removes_it_and_writes_no_backup)'
      ```

      The failure flows through the rename cleanup branch; neither the final
      file nor the temp file remains.
- [ ] If a natural failure occurs during this QA pass (permission, disk, or
      rename), inspect the backup folder before retrying: there must be no
      final-name partial file and no `tally-*.db.tmp`. The notice must say
      `could not back up: <error>` exactly once. Do not deliberately fill the
      disk or break a real volume to create this condition.
- [ ] A subsequent successful backup still works after a failure.

## 7. Restore rehearsal on a disposable vault

This is the destructive test. Use only the disposable account/VM and a copy of
the backup.

- [ ] Quit any MCP client and confirm
      `pgrep -fl 'target/release/tally-mcp'` prints nothing before touching the
      vault or its sidecars.
- [ ] Take backup **B1** while Tally is open, then record the exact state
      (tasks, counts, plan rows, WIP cap, undo journal side).
- [ ] Make visible changes **after** B1:
      - add `[AFTER-B1]`;
      - complete a previously open task;
      - move a task to another project or section;
      - delegate a task or push a chase;
      - change one block's kind or plan one task;
      - change the WIP cap.
- [ ] Quit Tally and confirm the post-backup changes are present. Note that
      `tally.db-wal` and `tally.db-shm` exist.
- [ ] Restore B1 exactly as documented:
      1. quit Tally and any MCP client;
      2. confirm `pgrep -fl 'target/release/tally-mcp'` prints nothing;
      3. delete `tally.db-wal` and `tally.db-shm`;
      4. copy B1 over `tally.db`;
      5. relaunch.
- [ ] The app opens without a key or migration error. `[AFTER-B1]` is absent;
      the completed task is open again; the project/section move, delegation,
      plan change, and WIP change are back to the B1 state.
- [ ] The restored vault contains the B1 state exactly, not the post-backup
      state. The restore is a point-in-time rollback, not a merge.
- [ ] The backup file B1 is unchanged and still present; a new backup can be
      taken after the restore.
- [ ] Repeat the restore **without** deleting the sidecars, on another
      disposable copy, and record what happens. A stale `-wal`/`-shm` belongs to
      the replaced database and must not be used as evidence that the restore
      worked. The documented procedure is to remove both before replacing
      `tally.db`; do not skip that step.
- [ ] Restore the pre-rehearsal vault or reset the disposable account. Do not
      leave the rehearsal state as the daily test vault.

## 8. Key-loss behavior and another Mac

Use the saved copy of the disposable `dev.tally` / `db-key` item from setup.
Never delete or alter a real key.

- [ ] With a restored backup working, quit Tally and delete only the disposable
      key:

      ```sh
      security delete-generic-password -s dev.tally -a db-key
      ```

- [ ] Relaunch Tally. It reports that the task database exists but its key is
      missing, and does not create a new key, a new vault, or a plaintext
      fallback. The database file is unchanged. The backup is present but
      cannot be read.
- [ ] Confirm no key was recreated:

      ```sh
      security find-generic-password -s dev.tally -a db-key
      ```

      It fails. Do not proceed by deleting the database; the data is what the
      backup is for, and the key is the other half.
- [ ] Add a deliberately wrong 32-byte key for the disposable item, launch,
      and confirm Tally says the key does not unlock the task database:

      ```sh
      security add-generic-password -s dev.tally -a db-key \
        -w "$(openssl rand -hex 16)"
      ```

      The vault is not rewritten, migrated, or replaced. Delete the wrong item.
- [ ] Restore the saved key item with Keychain Access or the disposable
      Keychain backup, relaunch, and confirm the restored data opens. This
      shows the backup and key are a pair.
- [ ] **Another Mac/account:** copy only the backup to
      `~/Library/Application Support/Tally/tally.db` in a second disposable
      account (create the folder if needed), create no key, and launch. It
      reports the missing key; the backup is not usable alone. Then import the
      matching `dev.tally` / `db-key` item and launch again: the same data
      opens. If the second account is unavailable, mark this item **blocked**;
      do not copy a real Keychain item.
- [ ] Record the exact messages and whether any prompt appeared. A backup
      without its key is unrecoverable; Tally has no key export or re-entry
      screen.

## 9. Prior checklists as records

v5 changes one menu action, one shortcut, and documentation. It does not change
the task, planning, delegation, MCP, or schema behavior.

- [ ] The [v4 checklist](v4-checklist.md) remains the record for the read-only
      MCP server; v5 adds no MCP tool and no write path.
- [ ] The [v3 checklist](v3-checklist.md) remains the record for delegation,
      chase, the Waiting screen, schema v5, and the WIP interaction.
- [ ] The [v2c](v2c-checklist.md), [v2b](v2b-checklist.md),
      [v2a](v2a-checklist.md), [v1](v1-checklist.md), and
      [v0](v0-checklist.md) checklists remain the records for the calendar,
      focus, overview, undo/redo, the day plan, triage, and launch acceptance.
- [ ] Schema version is still 5; v5 adds no migration and no table. A v4 vault
      opens in v5 without an upgrade step and a v5 backup reports schema 5.
- [ ] Re-run the earlier checks v5 can disturb: the menu action is present,
      `⇧⌘B` works from every main screen, holding or auto-repeating the shortcut
      writes only one file, the latest notice wins (a backup notice replaces an
      earlier undo/redo notice and vice versa), and capture/triage/list keyboard
      routing is unchanged.
- [ ] Tally startup, capture, the list, Day, Calendar, Focus, Overview, triage,
      and Waiting screens behave as before while backups exist. A backup file
      in `Backups/` is not loaded as the live vault.

## 10. Automated evidence

Run the full gate or the focused tests:

```sh
./scripts/check.sh
cargo nextest run --locked --workspace -E 'test(/backup|back_up|unresolvable_destination/)'
```

The v5 evidence includes:

Backup store and integration (`tally-store`):

- `backup_round_trips_tasks_and_events_with_the_same_key`
- `backup_holds_no_plaintext_canary_and_leaves_no_temp_file`
- `read_only_store_refuses_backup`
- `backup_refuses_the_live_database_sidecars_and_the_lock`
- `a_failed_backup_copy_leaves_no_final_or_temp_file`
- `a_failure_after_the_temp_copy_removes_it_and_writes_no_backup`
- `an_unresolvable_destination_is_refused_before_a_copy`

App orchestration and platform (`tally-shell`, `tally-platform`):

- `backup_writes_a_private_timestamped_copy_and_suffixes_collisions`
- `backup_sweeps_only_its_own_stale_temps`
- `back_up_vault_posts_the_path_then_a_single_failure_prefix_and_ignores_repeats`
- `backups_live_beside_the_vault`

These names are the current evidence; if a test is renamed, update this list and
the item that cites it rather than dropping the check.

## Final gate

- [ ] `./scripts/check.sh` exits 0.
- [ ] Every backup test in section 10 passes.
- [ ] Every item above is marked **pass**, **blocked** with a reason, or
      **not applicable** with a reason. Never count a blocked or missing item as
      a pass.
- [ ] The disposable account's vault and Keychain item were used throughout;
      no real data, key, or backup was touched.
- [ ] The restore rehearsal was performed on a disposable vault, and the
      post-rehearsal state was either restored or reset.
- [ ] The v5 manual status is recorded below and carried into the release
      notes or task report.

## Summary

| Item | Pass | Evidence / notes |
| --- | --- | --- |
| 1. Backup while open, naming, modes, collisions, all screens | | |
| 2. Reopen the backup with the same key | | |
| 3. Canary scan and no temp/final partial | | |
| 4. Read-only refusal | | Automated `read_only_store_refuses_backup`; no UI route |
| 5. Live target, sidecars, `..`, invalid target refusal | | Automated store tests |
| 6. Failed-copy cleanup and stale-temp sweep | | Automated injection and read-only parent |
| 7. Restore rehearsal, sidecar removal, point-in-time state | | |
| 8. Key loss, wrong key, another Mac without the key | | |
| 9. Prior checklists retained; no schema or behavior drift | | |
| 10. Automated evidence and final gate | | |

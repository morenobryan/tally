# Tally v5 — Backups and Release Polish Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans.

**Goal:** Make the vault recoverable and the product shippable: a one-action encrypted backup, restore instructions, and the final release QA.

**Architecture:** `TaskStore` gains its path and an atomic `backup_to` (WAL checkpoint → temp copy → fsync → rename). The app adds a menu action that writes a timestamped encrypted copy under Application Support. Docs and a v5 checklist close the release.

**Spec:** `docs/superpowers/specs/2026-11-25-tally-design.md` (v5 polish; backup/recovery).

## Global Constraints

- macOS only; SQLCipher; no network; lints at deny with no suppressions.
- A backup is a byte copy of the encrypted database with the same key; it must never contain plaintext.
- Backups are consistent: checkpoint the WAL before copying and copy only after the checkpoint succeeds.
- No new schema version.
- The app remains the only writer; backup runs on the UI thread between commands.

## Decisions

1. **Menu-driven backup, no file dialog.** `Tally → Back Up Vault…` writes `~/Library/Application Support/Tally/Backups/tally-YYYYMMDD-HHMMSS.db`, creating the folder with `0700`. A notice shows the path or the error.
2. **Atomic file write.** Copy to `<dest>.tmp`, fsync, rename to the final name; never leave a partial backup under the real name.
3. **Integrity check first.** Run `PRAGMA integrity_check` and refuse the backup unless it returns `ok`.
4. **Restore is manual and documented:** quit Tally, remove `tally.db-wal`/`-shm`, replace `tally.db` with the backup, relaunch; the Keychain key is unchanged. A backup without the key is unrecoverable and the docs say so.
5. **No notifications, cloud sync, mobile, or recurrence in v5.** These stay explicitly out of scope; the README lists them.

## Review Focus

- **Consistency:** a backup taken while the store is open reopens cleanly with the same key and matches the current rows.
- **Secrecy:** the backup file and its temp contain no plaintext canary.
- **Atomicity:** a failed copy/rename leaves no final-name partial file.
- **Read-only safety:** a read-only store refuses backup.
- **Docs:** restore steps and the key dependency are correct and complete.

---

### Task 1: Encrypted backup

**Files:** `crates/tally-store/src/{task_repo.rs,db.rs,error.rs}`, `crates/tally-app/src/{app.rs,ui/task_list.rs}`, tests.

- `TaskStore` records `db_path: Option<PathBuf>` (Some for write opens, None for read-only).
- `pub fn backup_to(&self, dest: &Path) -> Result<(), StoreError>`:
  - error if no path; create dest parent; run `PRAGMA wal_checkpoint(TRUNCATE)` and `PRAGMA integrity_check`, requiring `ok`;
  - copy `db_path` to `dest.tmp`, sync the file, rename to `dest`;
  - remove the temp on failure.
- `DomainError`/app error mapping for backup failures.
- App: menu item, `Cmd+Shift+B`, backup folder `0700`, timestamped name with collision suffix, notice on success/failure; no dialog.
- Tests: open store with rows/events, backup, reopen backup with the same key and compare; canary scan of backup and tmp; read-only backup refused; failed rename leaves no final file (use an unwritable parent).

### Task 2: Restore docs, QA, release notes

**Files:** `README.md`, `docs/qa/v5-checklist.md`, `docs/release-notes.md`.

- README: Backup section (menu, path, key dependency), restore steps (quit, remove sidecars, replace, relaunch), what is not included (cloud, mobile, notifications, recurrence, team accounts), and the final keymap/screen table.
- Checklist: backup while open, reopen backup, canary, read-only refusal, failed copy, restore rehearsal on a disposable vault, key loss behavior, and the prior checklists as records.
- Release notes: features by slice (v0–v5), known limitations, manual QA status.
- Run `./scripts/check.sh`; commit.

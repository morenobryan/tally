# Triage parity checklist

Spec: `crates/tally-app/src/ui/triage.rs` (rendering),
`crates/tally-viewmodel/src/view_model.rs` (`TriageViewModel`, `TriageKey`,
`TriageInput`, `route_triage_key`, `TriageAction`, `Picker`,
`filtered_projects/sections/persons`), key handling in
`crates/tally-app/src/ui/task_list.rs` (`on_triage_key`, `edit_picker`,
`apply_triage`, `toggle_triage`, `snooze`), mode changes in
`crates/tally-app/src/app.rs` (`toggle_triage`, `leave_triage`,
`refresh_triage`) and the tests in both crates.

SwiftUI: `apps/macos/TallyUI/Sources/TallyUI/Screens/Triage/`.
Legend: `[x]` observed working, `[ ]` not yet, with the reason.
"gallery" = seen in `TALLY_GALLERY=triage swift run TallyGallery` screenshots
(light and dark), "keys" = driven there with synthetic `CGEvent`s posted to
the gallery process, "test" = `swift test` (`TriageTests`). Everything was
observed against `MockTriageBackend`; wave 3 re-verifies against Rust.

## Wave 3: verified on Rust backend

Run as `TALLY_DEV_VAULT_DIR=$(mktemp -d) TALLY_DEV_SEED=300
TALLY_DEV_SCREEN=triage .build/debug/Tally` (apps/macos/App) with synthetic
`CGEvent`s posted to the process, screenshots in light and dark; plus the
Rust tests in `crates/tally-shell/src/screens/triage_tests.rs` ("shell
test") and `crates/tally-ffi/src/screens/triage_tests.rs` ("bridge test").
Every item below is **verified on Rust backend** unless it says otherwise.

- [x] Entering shows the oldest inbox task, "NO PROJECT", "P4", "no date", "23 tasks remaining" (seed 300). (run, light + dark, bridge test)
- [x] `3` sets P3 and the dot colour changes; the task stays. (run)
- [x] `d` opens the person picker: "Person:  · chase 08.12.26" (`default_chase_date` formatted by `numeric_date`), people by name, first highlighted. (run, bridge test)
- [x] Typing filters ("sa" → "No matches."), shortcut letters go to the filter; backspace deletes a grapheme. (run, shell test, bridge test)
- [x] Escape closes the picker without leaving; `p` then Enter assigns the first project and the context line becomes "CONFERENCE-TALK"; the task stays. (run, bridge test)
- [x] `d` Enter delegates with the default chase and advances (23 → 22); the Waiting cache is rebuilt by `Shell::apply_triage`. (run, shell test, bridge test)
- [x] `n` snoozes through `Shell::snooze_from_triage` and advances (22 → 21). (run, shell test, bridge test)
- [x] `x` drops (21 → 20), Enter accepts (20 → 19). (run)
- [x] `s` without a project shows "pick a project first" in the danger banner. (run, shell test)
- [x] A refused snooze shows exactly "waiting tasks keep their chase date" for a waiting task, else "could not snooze the task: {reason}". (shell test, bridge test; unreachable from the inbox queue by keys)
- [x] Picker moves (↑/↓) do not rescan the Waiting cache. (shell test)
- [x] Every key drops the app notice (`clear_notice`). (shell test)
- [x] Escape leaves through `leave_triage` (the dev host then shows the list placeholder); the list is rebuilt. (run, shell test, bridge test)
- [x] Tab leaves triage, and Tab again re-enters through `shell_toggle_triage` with a fresh queue and no stale refusal. (run)
- [x] The summary goes through `LN` with Rust plurals: "{} task remaining" / "{} tasks remaining" (pt-BR "{} tarefa(s) para triar"). **Changed:** English used to read "{} remaining"; it now names tasks, like pt-BR.
- [x] Titles render through the shared `InlineMarkdownText` (serif 34, centred, wrapping). (run)
- [ ] Undo while a picker is open: Shell (App agent) reads `shell.app_text_editor_open`.
- [ ] Capture or a wake while triage shows: the host bumps `revision` whenever the shell snapshot changes, so the screen re-reads; not driven (needs the App root's capture panel).
- [ ] "Tally is quitting" placeholder: Shell; the bridge returns "the Rust session stopped" as the notice.

## Layout

- [x] Full-window screen, no sidebar, `TITLE_STRIP` (36pt) top padding, window background. (gallery)
- [x] Header: uppercase label "ONE AT A TIME" over the 38pt medium serif "Triage" title; right-aligned meta summary. (gallery)
- [x] Summary: `0` → "Inbox empty"; otherwise "{} remaining". (gallery) pt-BR's plural form ("{} task(s) remaining" via `tn`) is **not** reproduced: `L`/`LF` have no plural helper; see the report.
- [x] Notice banner (danger text on danger background, 12pt, gutter padding) between header and card when there is a refusal. (gallery: due-after-deadline refusal)
- [x] Card centred: uppercase context line, 34pt serif title max 680pt wide and centred, then priority dot + label (P1–P4 colour) and the date line. (gallery) The title is plain text until the List agent's shared inline-markdown view lands (`triageWaitingTitle` is the one swap point).
- [x] Context line: "project · section", "project", or "No project". (gallery: "HOME · ADMIN", "WORK", "NO PROJECT")
- [x] Date line: "due {} · by {}", "due {}", "by {}", or "no date" (locale short format). (gallery: "due …", "by …", "no date"; the both-dates form by code reading)
- [x] Picker panel above the footer: top border, panel background, title line ("Project: {query}", "Section: {query}", "Person: {query} · chase {default chase date}"), up to 8 rows windowed around the highlight, highlighted row on `selected`, "No matches." when empty. (gallery + test for the window; "No matches." by code reading) Note: in light mode `selected` (#E9E2D2) on `panel` (#E9E1D4) is nearly invisible; this is inherited from the Rust theme, not introduced here.
- [x] Footer hints: "↵ accept", "x drop", "n snooze", "t due today", "1–4 priority", "p project", "s section", "d delegate", "↑↓ move", "esc back", "tab list" (11pt faint, top border, wraps). (gallery)
- [x] Empty state: "Inbox empty" (25pt medium serif) and "Nothing left to triage. Press tab to return to the list." (gallery, `TALLY_GALLERY_TRIAGE=empty`)
- [x] Light and dark appearance use PaperInk. (gallery)

## Queue

- [x] The current task is the oldest visible inbox task; future snoozes are hidden. (test; mock mirrors `inbox_queue`)
- [x] `remaining` counts the current task. (gallery, test)
- [x] A refresh that moves to a different task closes an open picker. (mock code + test via delegation)
- [x] Entering triage starts from a fresh queue: the screen calls `refresh()` on appear. (gallery)

## Keys (picker closed)

- [x] Enter accepts the task and advances. (test)
- [x] `x` drops the task and advances. (keys, test)
- [x] `n` snoozes until tomorrow 09:00 through `snoozeTomorrow(id:)` and advances. (keys, test)
- [x] `t` sets due today; the task stays. (test; refusal path seen in keys)
- [x] `1`–`4` set the priority; the dot colour and label update. (keys: P2 → P3)
- [x] `p` opens the project picker. (keys)
- [x] `s` opens the section picker; without a project it refuses with "pick a project first". (keys for the picker, test for the refusal)
- [x] `d` opens the person picker; with no people it refuses with "add someone in People". (keys, test)
- [x] Escape leaves triage (calls `backend.leave()` then `onExit`). (test)
- [x] Up/Down do nothing without a picker. (test)
- [x] Other printable keys do nothing (and are left unhandled). (test)
- [x] Command keys that auto-repeat are ignored. (keys: two repeat-flagged Returns did not accept while two plain Returns accepted two tasks; test)
- [x] ⌘-chords are not handled by the screen (menus own them). (test)

## Pickers own the keyboard

- [x] Printable characters go to the filter, including the shortcut letters. (keys: `d` then `s` filtered to "Sam"; test with "personal")
- [x] Typing resets the highlight to the first match. (test)
- [x] Backspace deletes the last grapheme and resets the highlight. (test)
- [x] Filtering folds Unicode case (`éq` finds "Équipe"). (test)
- [x] Down/Up move the highlight, clamped at the last/first match. (keys: down ×3, up → "Work"; test)
- [x] Enter on the project picker assigns the project, closes the picker, and stays on the task. (keys: context became "WORK")
- [x] Enter on the section picker assigns a section of the task's project only. (test; keys showed only Work's sections)
- [x] Enter on the person picker delegates with the default chase (two working days) and advances. (keys, test)
- [x] Escape closes the picker without assigning; a second Escape leaves triage. (test)
- [x] Project picker omits archived projects and sorts by name; sections sort by position; people by name. (test, gallery)
- [x] Enter with no matches does nothing. (mock code)
- [x] Filter typing accepts key repeat. (test)

## Refusals and notices

- [x] A refused accept/drop/due/priority keeps the task and shows "could not … : {reason}". (keys: due-after-deadline; test)
- [x] A refused picker assign keeps the picker open with its highlight and shows "could not assign the project: {reason}". (test)
- [x] A refused snooze shows "could not snooze the task: {reason}", or exactly "waiting tasks keep their chase date". (test for the first; the second by mock code, unreachable from an inbox task)
- [x] Any new key clears the previous refusal. (test)
- [x] The app-wide notice wins over the screen's notice (`appNotice ?? notice`). (code; the Shell passes `appNotice`)

## Owned elsewhere

- [x] Tab toggles triage from the list and back (verified end to end, wave 4 QA). Tab toggles triage from any mode. Shell: the screen deliberately leaves Tab unhandled (test) so it bubbles up. Within the triage host, Tab is handled (`shell_toggle_triage`), verified on Rust backend.
- [x] Leaving triage rebuilds the list (`Shell::leave_triage`; shell test). Verified on Rust backend.
- [x] A delegation from triage refreshes the Waiting cache (`Shell::apply_triage`; shell + bridge tests). Verified on Rust backend.
- [ ] Capture or a wake while triage is visible refreshes the queue (bridge calls `refresh`, then the Shell calls `TriageScreenModel.reload()`).
- [ ] Undo is ignored while a picker has text focus (Shell reads `TriageSnapshot.pickerOpen`).
- [ ] "Tally is quitting" placeholder when the controller is gone (Shell).

## Wave 4 QA: verified end to end (2026-12-04)

The whole app (`apps/macos/App`, debug build, Rust release library) on seeded dev
vaults, driven in process by `TALLY_DEV_DRIVE` (`Core/DevDriver.swift`: queued
CGEvent keys posted to the app's own pid, in-process clicks, menu items,
screenshots). Report: `docs/superpowers/handover/2026-12-04-swiftui-qa.md`.

- [x] Tab from the list enters Triage, Tab again returns; Tab while search
  has the caret also toggles (as in GPUI). Fixed: Tab in the composer
  switched to Triage; GPUI's composer kept it, and so does ours now.
- [ ] Not driven: undo while a picker is open, capture or wake while Triage shows.

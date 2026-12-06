# Critique Round 2 Fixes: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development. Steps use checkbox (`- [ ]`) syntax.

**Goal:** Fix all 88 findings from the round-2 whole-app critique (26/40), plus the three items parked by the final review of round 1.

**Architecture:** As in round 1. Rust core and view model first, then the UniFFI bridge (`scripts/build-ffi.sh`), then SwiftUI/AppKit in `apps/macos/TallyUI`. Shared pieces live in `S/Shared/`: Notice, ScreenHeader, TaskRing, DestructiveConfirm, KeyFooter, PlanningChrome.

**Spec:** The round-1 design (`docs/superpowers/specs/2026-12-05-app-critique-pass-design.md`) stays binding for its anti-goals and constraints. The findings table `docs/superpowers/critique/2026-12-06-whole-app-r2.md` is the requirement list for this round. Each task lists its finding IDs. The table's Fix column is the default answer; a task may choose a better fix that meets the finding.

## Global Constraints
- `S/` means `apps/macos/TallyUI/Sources/TallyUI/`.
- Gate: `scripts/check.sh` must end with `==> check passed`.
- Never commit, stage or stash. The user signs commits.
- Every string in en and pt-BR. Notices and errors are sentences.
- `PaperInkContrastTests` (text at least 4.5:1, indicators at least 3:1, both appearances) and `TypeScaleTests` (11 pt floor) stay green. Add any new pairs to them.
- No colour-only meaning. Red (`danger`) is reserved for danger, errors and overdue only.
- The List must not regress, and the 16 ms budget holds (no per-frame queries).
- Footers: at most 6 hints, with drop ranks, and "? keys" pinned. Picker footers are exempt from "? keys".
- Key changes are limited to what a finding asks for. Every new key appears in its footer (with a drop rank) or in the `?` sheet.
- Gallery: use `TALLY_GALLERY_QUIET=1` so captures never take focus.

## Lead rulings for feature-like findings (keep each small)
- **L11:** Capture shows a one-line parsed preview, for example "P2 · due Fri · Work", built from the existing capture parser. Tokens that aren't recognised stay in the title and are not previewed.
- **PL-18:** Focus gets a j/k task cursor, ↵ opens that task's Details, and the footer states it. Opening Day moves to a key named "d day".
- **T-13:** Waiting `⇧p` chases in one week. `p` stays at two working days.
- **T-21:** Triage shows the first notes line (muted, one line), and `e` opens Details.
- **M14:** Management Projects gets ↑↓ row selection with `f` folder chooser, `s` add section and `r` rename. M4 and M12 use `r` and ⌥↑↓ on the selected row.
- **PL28 (carried from round 1):** a Not planned row gets `↵ place`, which puts the task into the first block it fits (reusing the planner's next-fit). Add a minimal core command if none exists. It is undoable.
- **L13 / PL-11 / T-05, the WIP wording:** "2 started · limit 3", with a tooltip explaining the limit. Neutral emphasis at the limit, danger only above it.
- **L6:** remove the red hue from the project colour palette (rename or replace that swatch) so project colours never read as danger.

---

### Task 1: Key moments (harden)
Findings: L1, L2, T-04, T-08, T-09, T-11, T-14, T-15, T-16, M1.
- [ ] **Step 1:** Write the failing tests:
  - the startup error's default action is Try Again in the lock case;
  - the shortcut sheet frame fits the window minimum;
  - Details at 560 pt shows Priority and Person without scrolling, or shows a scroll cue;
  - the Details footer swaps after an error, and the error names accepted date forms;
  - the folder-delete confirm names the folder;
  - the Details date placeholder is muted at 4.5:1 or more.
- [ ] **Step 2:** Run the tests and record RED.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `scripts/check.sh` and take light and dark screenshots of the startup error, the sheet at 760×560, the Details states and the folder delete.

### Task 2: Keys and footers (distill)
Findings: T-01, T-02, T-07 (hint), T-13, T-21, PL-05, PL-06, PL-07, PL-18, L15, L17, L23, M3, M4, M12, M13, M14, M15.
- [ ] **Step 1:** Write the failing tests:
  - each screen's footer, at each state, contains its core keys within 6 and keeps the drop order;
  - the new keys route: Triage `e`, Waiting `⇧p`, Day `t` today and ⌥←→ week hints, Focus j/k and ↵, Management ↑↓ / f / s / r / ⌥↑↓;
  - the past-day footer is read-only;
  - tabs are disabled during a rename.
- [ ] **Step 2:** Run the tests and record RED.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `scripts/check.sh` and take footer screenshots.

### Task 3: Colour has one job (colorize) and the WIP wording
Findings: L5, L6, L8, L13, L16, PL-03, PL-04, PL-11, PL-17, PL-20, PL-22, T-05, M21.
- [ ] **Step 1:** Write the failing tests:
  - priority levels carry a non-colour cue;
  - the proposed-row cue is not colour-only;
  - the kind stripe colours differ from the priority colours, or the stripe is removed;
  - the project palette has no danger-adjacent hue;
  - the WIP label wording, and neutral at the limit;
  - the new contrast pairs (selected meta, dark selection, disabled Create).
- [ ] **Step 2:** Run the tests and record RED.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `scripts/check.sh` and take screenshots.

### Task 4: Day and Focus structure (layout)
Findings: PL-01, PL-02, PL-08, PL-09, PL-10, PL-12, PL-13, PL-14, PL-15, PL-16, PL-19, PL-21, PL-23, plus PL28 place.
- [ ] **Step 1:** Write the failing tests:
  - the date-aware empty copy;
  - totals scope and reconciled counts;
  - one lane width;
  - one time formatter;
  - the place action is undoable and fills the first fitting block.
- [ ] **Step 2:** Run the tests and record RED.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `scripts/check.sh` and take light and dark screenshots of Day (default, empty, held, preview, past) and Focus.

### Task 5: List, sidebar, capture and Management structure (layout)
Findings: L3, L4, L7, L9, L10, L11, L12, L14, L18, L19, L20, L21, L22, M2, M5, M6, M7, M8, M9, M10, M11, M16, M17, M18, M19, M20.
- [ ] **Step 1:** Write the failing tests:
  - meta drops the redundant project and section segments;
  - the folder row rolls up overdue;
  - the sort tooltip;
  - the capture preview line;
  - per-filter empty copy;
  - Management Create disabled while the error is unchanged;
  - newProject passes the folder;
  - the rename row is selected.
- [ ] **Step 2:** Run the tests and record RED.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `scripts/check.sh` and take screenshots.

### Task 6: Copy, the remaining items, and the parked ones
Findings: T-03, T-06, T-10, T-12, T-17, T-18, T-19, T-20. Parked items:
- the Inbox drop notice must carry its info kind across screen switches (no prefix sniffing for it);
- the README sidebar order and the "every fixed row has a digit" line;
- `docs/qa/v3-checklist.md` still names the removed screens.

Then retake the full light and dark screenshot set into `shots/final-r2/`.
- [ ] **Step 1:** Write the failing tests:
  - one verb per action (keep/keep, resume/resume or take back/take back);
  - Waiting empty meta is blank;
  - the actionable cap refusal;
  - named dates in the Triage person-picker title;
  - the drop notice is info after a screen switch.
- [ ] **Step 2:** Run the tests and record RED.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `scripts/check.sh` and take the full screenshot set.

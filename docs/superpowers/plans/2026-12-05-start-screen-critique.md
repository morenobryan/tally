# Start screen critique fixes — plan

Source: Impeccable critique of the start screen, 2026-12-05 (29/40), snapshot in
the main checkout at `.impeccable/critique/2026-12-05T17-56-58Z__tallyui-screens-list-tasklistscreen-swift-20cbc6b4.md`.
User picks: work state in rows first, open on Today, all 11 findings.

Worktree: `/Users/bryan/Developer/tally/.claude/worktrees/start-screen`, branch
`feat/start-screen-critique` off `main` 4738f72. Nobody commits: commits are
GPG-signed with a YubiKey and the user runs them. Leave changes uncommitted.

Gate for every task: `scripts/check.sh` from the worktree root (fmt, clippy -D
warnings, nextest, deny, FFI bindings, TallyUI build + tests, app build).

## Findings → tasks

| ID | Finding | Task |
|----|---------|------|
| F1 | No row shows which tasks are started | A (data, pin to top), C (glyph) |
| F2 | Overdue dates look like future ones; numeric DD/MM | A (relative label + tone), C (colour) |
| —  | Open on Today instead of All | A |
| F7a | Sidebar "All" vs title "All tasks" | A (Rust sidebar label) |
| F3 | Sidebar rows: projects 13.5 vs folders 12.5 | B |
| F7b | Day row shows ⌘2 where siblings show counts; People among + actions | B |
| F5 | `faint` 2.31:1 used for text and strokes | B |
| F9 | Hover wash 1.02:1 in light | B |
| F4 | Colour-only priority dot on every row | C |
| F6 | Duplicate "+ New task" header button | C |
| F8 | WIP stepper in the header | C |
| F10 | Date eyebrow on All | C |
| F11 | Footer hints clip; ⌘K duplicated | C |

## Decisions already made (do not re-litigate)

- Project names stay in the **regular** weight (user request, commit fa10826).
- Priority shape: P1 = filled 7pt circle, P2 = hollow 7pt ring (1.5pt stroke),
  P3/P4 = no mark. Colours stay `PaperInk.priority`.
- Started glyph: the checkbox ring drawn in `accent` with its left half filled.
- Due label wording (en): `due yesterday`, `due today`, `due tomorrow`, `due Fri`
  (2–6 days ahead), otherwise `due 12 Dec` (`short_date`); past beyond
  yesterday: `due 2 Dec`, still overdue. pt-BR: `vence ontem`, `vence hoje`,
  `vence amanhã`, `vence sex`, `vence 12 dez`.
- Overdue = due before today → `danger`. Due today → `text`. Otherwise `muted`.
- WIP becomes status text `2 of 3 in progress` (`danger` when started ≥ cap);
  the cap moves to a right-click menu on that text (Raise / Lower the WIP cap).

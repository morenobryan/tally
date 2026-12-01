# v7 QA checklist

Use the real HOME so the login keychain is available.

## Open
1. Right-click a task: **Open details…** is the first item and opens a 560 px
   modal over a dimmed backdrop. Title is focused with all text selected.
2. Clicking the backdrop does nothing.

## Title and notes
3. Edit the title and notes; Save (**⌘↵**). Both show on reopening.
4. One **⌘Z** restores both title and notes; **⇧⌘Z** reapplies them.
5. Undo/redo do nothing while the modal is open.
6. Notes: Enter makes a new paragraph; Home/End go to the start/end of the whole
   note; ⌘A/⌘C/⌘X/⌘V work; there is no drag-selection (expected).
7. Long notes wrap, the field stays five lines tall, and it scrolls to follow the
   caret.
8. Input-method composition (for example Japanese or Chinese) works in Title and
   Notes.
9. Tab / Shift-Tab cycle Title, Notes, Due, Deadline.

## Limits and unchanged save
10. Unicode: a title of 500 graphemes (including emoji and combining marks) saves;
    501 is refused. Notes: 10,000 saves; 10,001 is refused.
11. Whitespace-only notes save as no notes.
12. Save without changing anything writes nothing (no new undo step).

## Dates
13. Set due `tomorrow` and deadline `fri`; save; reopen and confirm the ISO dates.
    `today`, other weekdays, and `YYYY-MM-DD` also parse; empty clears the date.
14. Type `not-a-date`; Save shows an inline error and writes nothing.
15. Set due after deadline; Save refuses inline.

## Project, section, priority
16. Set project and section; save; both show on the row and in the sidebar counts.
17. Change the project; the section resets.
18. Choose **No project**; the section clears too. **No section** works alone.
19. Change priority with the P1–P4 chips; save; the row reflects it.
20. Editing to P1, or to a deadline within a day, enters the held lane as
    SetPriority does, and one **⌘Z** undoes the whole edit.

## Delegation
21. With a new title typed, choose a person: the modal closes, the task is in
    Waiting with the new title and the default chase date.
22. Two **⌘Z** steps exist: the first undoes the delegation, the second the edit.
23. Delegate with an invalid date: nothing is delegated, the modal stays open, and
    the date error shows.
24. A waiting task shows its assignee read-only.

## Pickers and Esc
25. Typing in an open picker filters it and does not edit the text field behind
    it. ↑/↓, Enter, and Backspace work.
26. Esc closes only the picker; a second Esc closes the modal and discards edits.
27. **Cancel** discards edits.

## Persistence
28. Save a change, quit with ⌘Q, relaunch: all saved fields persist.

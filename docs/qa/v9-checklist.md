# v9 QA checklist

Use the real HOME so the login keychain is available. Create a few projects
(one with sections), a task in a section, a task in the inbox, and a task with a
very long markdown title such as ``**bold** *italic* `code` ...`` (100+ characters).

## Dragging from each screen
1. List: drag a task onto a project; it moves there. Drag one onto Inbox.
2. Day: repeat for a planned row, an unplanned row, a held row, and a held
   preview.
3. Focus: repeat for a next item and a section task.
4. Waiting: repeat for a delegated task.
5. Dropping on Inbox removes the project; the task is not sent back to triage
   and its status is unchanged.

## Drop targets
6. While dragging, only Project and Inbox sidebar rows highlight.
7. Today, Waiting, All, folder, and heading rows never highlight and ignore a
   drop.
8. Dropping onto the task's current project does nothing (no undo entry).

## Sections and undo
9. Drop a sectioned task on another project: it loses its section.
10. One undo (`⌘Z`) restores both the project and the section.

## Refusals
11. Drop onto a stale archived project (archive it while the sidebar still
    shows it, or from another window): the notice shows the refusal and the
    task is unchanged.
12. On Day, drop onto a stale archived project: the notice appears.
13. Drop an active filed task on Inbox: the 'Removed from …' notice appears.

## Pointer behaviour
14. List: a click selects. Day/Focus/Waiting: a click does nothing and doesn't start a drag.
15. A click with no pointer movement selects the row and starts no drag. A
    wiggle past about 2pt starts a drag, and releasing on the same row selects
    it, with no project change and no notice.
16. With a modal (task details, icon picker) or a menu open, no drag starts.

## Preview
17. The pill under the pointer shows the title with markdown styling and
    truncates a long title to one line.

# Tally visual redesign — Paper & Ink

Date: 2026-12-01
Status: approved direction (A / A / icon 1 / blended title bar)
Supersedes: the fixed dark palette in `ui/theme.rs`

## Problem

Tally's features are finished but its interface reads as a prototype: a single
hard-coded dark palette, one type size for everything, a white AppKit title bar
above a dark window, and rows with no visual rhythm. It does not meet the bar
set for this project: Things 3 / Todoist craft, Apple HIG, and a window that
looks deliberate rather than assembled.

## Direction

**Paper & Ink.** A warm paper canvas with ink serif titles, sans-serif content,
hairline structure, and a single sage accent. Colour is punctuation: priority
dots, the selection rule, errors. Nothing is coloured without a job.

This is the quiet end of the three proposals. It trades density for calm and
relies on whitespace, type weight, and a two-pixel rule instead of boxes.

## Non-negotiables

- Serif (Iowan Old Style) for screen titles, project names, and large numbers.
  Sans (system UI) for rows, labels, metadata, and controls.
- Light and dark are designed separately, not inverted.
- Body and secondary text pass WCAG AA (4.5:1) on their own canvas.
- The title bar is not a bar: sidebar and content run to the window's top edge
  and the traffic lights float on the sidebar.
- 16 ms interaction budget and 200 ms startup are unchanged.
- Every existing keyboard action, screen, and modal keeps working identically.

## Design tokens

### Interface

| Role | Light — Paper | Dark — Lamp |
| --- | --- | --- |
| Canvas | `#F7F3EC` | `#171614` |
| Chrome (sidebar) | `#F1EBDF` | `#1C1B18` |
| Surface (cards, inputs) | `#FBF8F1` | `#221F1C` |
| Hairline | `#E2DACA` | `#2E2A24` |
| Primary text | `#1D1B18` | `#EFEAE2` |
| Secondary text | `#6E6A63` | `#A39B8F` |
| Faint (rules, dots) | `#A39C90` | `#6E675C` |
| Hover wash | `#F0EADE` | `#221F1B` |
| Selection | `#E9E2D2` | `#2E2B24` |
| Selection text | `#26311F` | `#F4EFE6` |
| Accent (sage) | `#6F8F72` | `#9CBB9C` |
| Danger text | `#A9483A` | `#E2907E` |
| Danger wash | `#F4E4DF` | `#382320` |
| P1 / P2 / P3 / P4 | `#A9483A` `#8C611F` `#42647F` `#9A948B` | `#E2907E` `#D9AE68` `#8FB2CE` `#6E675C` |

Accent is a fill/rule colour, never body text. In the dark scheme it brightens
so it stays visible on `#171614` without glowing.

### Type

| Role | Family | Size | Weight |
| --- | --- | --- | --- |
| Screen title | New York | 30 | 600 |
| Project title | New York | 17 | 600 |
| Hero number (triage, overview) | New York | 24 | 600 |
| Row / body | System UI | 13 | 400 |
| Metadata | System UI | 12 | 400 |
| Label (uppercase) | System UI | 10 | 600 |

Line height follows the default (1.3–1.4). Uppercase labels are used for
kickers, sidebar section headings, and table headers only.

### Space

- Window default 1040 × 720, minimum 760 × 560.
- Sidebar 208 pt; content gutter 24 pt; row height 44 pt.
- Vertical rhythm: 4 / 8 / 12 / 18 / 24 / 36.
- The title block starts at 36 pt; the sidebar's mark at 40 pt; the top 36 pt is
  the window drag strip.

### Selection and feedback

- Selected row: `selection` wash, a 2 pt accent rule at the leading window edge,
  16 pt of padding between the rule and the checkbox. The row itself keeps its
  44 pt height and 12 pt internal gap — this is the "breathing room" fix.
- Selected sidebar row: same wash, no border, 2 pt rule inset from the left.
- Hover is a wash with no border on both.
- Focus ring: 1 pt accent border on inputs only.

## Title bar

`TitlebarOptions { appears_transparent: true, traffic_light_position: Some(point(px(16), px(14))) }`
already makes the window a full-size content view in GPUI 0.2.2. The root is a
flex row that fills the window; the sidebar paints to the top edge and the
content column starts at 36 pt. A transparent, absolutely positioned 36 pt strip
carries `WindowControlArea::Drag`, so the top of the window drags like a title
bar without looking like one. The OS title stays set for Mission Control.

## Component inventory

- Window shell + drag strip
- Sidebar: mark, mode row, filters, projects, counts, add/people actions
- List header: kicker, serif title, summary, WIP stepper, project actions
- Search line
- Task row: check, priority dot, title, meta
- Notice banner, empty state, footer hints
- Delegate picker
- Triage card and pickers
- Day: header, block cards, unplanned and held lanes
- Calendar: seven columns, block bars
- Focus: current block, next priorities, section cards
- Overview: summary strip, project table
- Waiting: person groups and rows
- Management modal: tabs, input, name list, actions
- Capture overlay
- Startup error window

## Out of scope

New features, new keyboard actions, changes to persistence, MCP, backups, or
sync. The only new app state is the appearance preference (System / Light /
Dark), stored beside the database as a one-word file.

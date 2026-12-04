# Tally redesign — proposals

> **Chosen and shipped:** interface **A**, palette **A**, icon **1**, blended
> title bar. The implementation lives on `main`; this folder stays as the
> proposal record.

Open `board.html` in a browser. It is the visual proposal: three interface
directions rendered as real layout, six colour schemes, six icon marks, and the
blended title-bar treatment.

```sh
open docs/design/board.html
```

## What is being decided

| Axis | Options |
| --- | --- |
| Interface | **A** Paper & Ink · **B** Studio · **C** Ledger |
| Colour | **A** Paper & Ink · **B** Porcelain & Graphite · **C** Parchment & Midnight (light + dark each) |
| Icon family | **1** Four and a slash · **2** Serif T · **3** Stack and check (stable + dev each) |
| Title bar | Blended, Zed-style (one recommended approach) |

Layouts and palettes are independent; the icons and title bar are independent of
both. Any combination works.

## Non-negotiables applied to all three

- Serif for titles and project names; sans for everything else.
- Colour, size, and weight each carry meaning; nothing is decorated without a job.
- Light and dark are designed separately — dark is not an inversion.
- Every text/background pair is checked against WCAG AA at body size.
- The title bar is not a bar: both columns run to the top edge of the window.
- 16 ms interaction budget and 200 ms startup are unchanged.

## Recommended

**B · Studio** layout, **B · Porcelain & Graphite** palette, **icon 1**
(four strokes and a slash), blended title bar. It scans fastest at 40+ tasks,
the accent passes AA on text, and icon 1 reads as "tally" without needing the
letter T.

## What happens after a choice

1. Spec: design tokens, type scale, component inventory, states, motion.
2. Plan: the implementation slices (theme module → shell/title bar → each
   screen → icons → install).
3. Build in a fresh worktree; the current `main` (da23d10, 846 tests) stays
   green throughout.
4. Install to `/Applications`, verify launch, then merge.

## Build notes for the title bar (GPUI 0.2.2)

_Historical: the GPUI interface was replaced by SwiftUI on 2026-12-04. The
SwiftUI window uses `.windowStyle(.hiddenTitleBar)` (apps/macos/App
`TallyApp.swift`)._

`TitlebarOptions { appears_transparent: true, traffic_light_position }` already
sets `NSFullSizeContentViewWindowMask` and hides the system title. The reserved
top strip is a plain `div().window_control_area(WindowControlArea::Drag)`. No
AppKit bridging.

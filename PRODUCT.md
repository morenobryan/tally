# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

> The app is native macOS (SwiftUI/AppKit over a Rust core). Impeccable's platform field has no macOS value, so `web` stands in. Design work must follow macOS conventions: menus, windows, keyboard and system behaviour. It is not a web page in a window.

## Users

One person: the developer who builds Tally. They use it at a Mac through the whole working day, keyboard-first, juggling work across several projects, people they've delegated to, and a day of time blocks. Tally doesn't need to sell itself or onboard strangers. It needs to be fast and trustworthy for someone who already knows it.

## Product Purpose

A personal task system that turns a pile of commitments into a finished day. Success is finishing work rather than starting it: a small number of things in progress, a day planned in realistic blocks, an inbox that gets processed to zero, and delegated work that gets chased instead of forgotten.

## Positioning

Four ideas that work as one system, none of them an add-on:
- **Capture and triage:** global ⌥Space capture into an Inbox, processed one task at a time (keep, snooze, drop, project, delegate).
- **A WIP cap:** only N tasks can be started at once ("2 started · limit 3").
- **A day plan in blocks:** Deep, Reactive or Admin, each Committed or Flexible, filled by a planner from your tasks, with a week strip for moving between days.
- **Delegation with chase dates:** tasks waiting on people, with a chase date for each.

A redesign must make the whole loop legible: capture, then triage, then plan, then work under the cap, then finish or chase.

## Operating Context

- Screens: List (Today, Inbox, All, projects), Day (blocks, week strip, Not planned and Held lanes), Focus (one project's next work), Waiting (delegated tasks), Triage, Details (a task editor), Management (folders, projects, sections, people, icons) and Capture (a floating panel).
- Single-key actions apply to the selected row. ⌘1–⌘4 switch screens. `?` (⌘/ in text fields) opens the shortcut reference. Every footer shows the keys you can use right now. ⌘Z undoes everything, including archive and delete.
- Data lives in a local encrypted vault (SQLite, with the key in the Keychain). A Rust core owns the rules and every string; Swift draws.

## Capabilities and Constraints

- Rust core first: rules, sorting, labels and dates are computed in Rust and cross a UniFFI bridge, and SwiftUI/AppKit draws them.
- 16 ms interaction budget: no per-frame queries.
- Every string exists in English and Brazilian Portuguese.
- Accessibility: text contrast at least 4.5:1, indicators at least 3:1, an 11 pt type floor, and no meaning carried by colour alone. Tests enforce these today.
- Undo is a core promise: every mutating command records one journal entry.

## Brand Commitments

- The name **Tally**, and the **tally-mark icon** (four strokes and a slash) must survive any redesign.
- The **keyboard-first model** is binding: single-key actions, ⌘ digits, `?` help and footers with key hints.
- It must have a **native macOS feel**.
- It ships in **English and pt-BR**.

## Evidence on Hand

- The working app and its mock gallery (TallyGallery), with light and dark screenshots of every screen and state.
- Two critique records: 23/40, then 26/40 (`docs/superpowers/critique/`).
- There are no users besides the developer. Never invent testimonials, metrics or customers.

## Product Principles

1. **Finish over start.** The WIP cap, triage and chase dates all exist to close loops, so design should reward closing.
2. **The keyboard is the interface.** Every action has a key, and the key is always discoverable on screen.
3. **Trust is earned by undo.** Nothing is lost silently, and every change is reversible.
4. **One system, not features.** Capture, triage, plan, work and chase read as one loop.
5. **Native, quiet, fast.** A Mac tool used all day: calm under long use, never decorative at the cost of speed.

## Accessibility & Inclusion

The AA contrast pairs, the 11 pt floor and the no-colour-only rule are enforced by tests (`PaperInkContrastTests`, `TypeScaleTests`). A redesign must keep them.

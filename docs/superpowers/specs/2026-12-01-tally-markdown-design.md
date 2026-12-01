# Tally markdown titles and notes — design

Status: approved in conversation, 2026-12-01.
Queue position: item 3 of the post-v6 queue (after task details, PR #17).

## Intent

Tally stores task titles and notes as plain text and shows them raw. People
already type markdown habits into them, like `code`, **bold**, and lists in
notes, and the raw asterisks and backticks make rows harder to scan and notes
harder to read. This slice renders that markdown, the way GitHub or a notes app
would, without changing what is stored.

## Goals

- Titles render inline markdown everywhere a task title is drawn: `code`,
  **bold**, *italic*, and ~~strikethrough~~.
- Notes render full markdown (CommonMark plus GitHub's strikethrough, tables,
  and task lists) inside the task details modal.
- In the modal, the title and the notes each show rendered text when they are
  not being edited, and raw text while they are. Editing stays exactly as it is
  today.
- Stored data is unchanged: raw markdown text in `Task.title` and `Task.notes`.

## Non-goals

- Editing in rendered form (WYSIWYG) or formatting toolbars and shortcuts.
- Rendering notes anywhere outside the details modal, such as a row preview.
  This can come later on top of this slice.
- Editing titles inline in the list rows.
- Toggling task-list checkboxes by clicking them in rendered notes. They render
  read-only.
- Images. An image renders as its alt text.
- Raw HTML. It renders as literal text and is never interpreted.
- Syntax highlighting inside code blocks.
- Translation of any new strings (queue item 5).

## Anti-goals

These would make the slice a failure even if it technically works:

- A stored title or note that differs from what the person typed. Rendering is
  display-only.
- List scrolling or selection getting slower. The 16 ms interaction budget and
  200 ms startup budget hold with 40+ markdown rows.
- A title row growing taller or wrapping because of markdown. Titles stay one
  line and truncate as today.
- A click on rendered text opening something other than an `http`, `https`, or
  `mailto` link.

## Constraints

- GPUI `=0.2.2`, macOS 13 or later.
- One new dependency is allowed: `pulldown-cmark`, with default features off
  apart from what parsing needs (no `html` rendering feature). It must pass
  `cargo deny`. No other new dependencies.
- `tally-core` stays IO-free. Markdown parsing is display logic and lives in
  `tally-app`, not in core.
- No schema migration.
- `./scripts/check.sh` must pass. `clippy::pedantic`, `nursery`,
  `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, and `todo` stay
  denied outside tests.

## Approaches considered

1. **`pulldown-cmark` plus GPUI styled text (chosen).** The standard Rust
   CommonMark parser, with GitHub extensions. Titles become styled text runs;
   notes become a tree of GPUI elements built from the parser's events. It
   costs Tally's first new dependency since v1, but it is small, pure Rust, and
   MIT licensed.
2. **A ready-made GPUI markdown view, such as Zed's.** Rendering would be almost
   free, but those crates track Zed's own GPUI, not the `0.2.2` Tally pins.
   Vendoring one means maintaining a large fork. Rejected.
3. **A hand-written parser.** Fine for four inline styles, but "everything
   markdown in notes" makes it a parser project of its own. Rejected.

## Decisions

### Titles

- Parse titles as **inline markdown only**. Block syntax at the start of a
  title, like `# `, `1. `, `- `, `> `, or a fenced or indented code block,
  renders literally, so a title such as `1. call mom` or `# 5 bolts` looks
  exactly as typed.
- Supported inline styles: `code` (mono font, tinted background), **bold**,
  *italic*, ~~strikethrough~~, and combinations. Any other inline markdown
  (links, autolinks, images, HTML) renders as its plain text: a link shows its
  label, an image its alt text, HTML literally. Title links are not clickable,
  so clicking a row still selects it.
- Backslash escapes work (`\*not italic\*`).
- Titles render this way on every screen that draws a task title: the list,
  triage, Day, Focus, and Waiting, plus the task context menu header. Done and
  dropped rows keep their existing muted or struck look on top of the markdown
  styles.
- Search and sorting use the raw stored title, so `**ship**` matches `ship`
  and `**`. Copying a title copies the raw text.
- The parsed title is cached with the row's view model and rebuilt only when
  the rows refresh, never during paint or scroll.

### Notes

- Render CommonMark plus GitHub's strikethrough, tables, and task lists:
  paragraphs, headings (levels 1–6, sized down from the modal's type scale),
  bold, italic, strikethrough, inline code, fenced and indented code blocks
  (mono font, tinted background, no wrapping inside, scrolling horizontally if
  wider than the box), block quotes, ordered and unordered lists (nested),
  task-list items (read-only checkbox glyphs), tables, horizontal rules, links,
  and autolinks. Line breaks follow CommonMark: a single newline is a soft
  break, a blank line starts a new paragraph.
- Links render in the accent colour. Clicking one opens it with the system
  handler only when the scheme is `http`, `https`, or `mailto`. Any other
  scheme renders as plain text and is not clickable.
- Images render as their alt text. Raw HTML renders as literal text.

### Modal behaviour

- The title and notes each have two looks: **rendered** when the field is not
  focused, and the existing **raw editor** while it is.
- The modal still opens with the title focused, in raw form, with all text
  selected, so typing replaces it. The notes start rendered.
- Tab and Shift-Tab still cycle Title → Notes → Due → Deadline. Entering a
  field shows its raw editor; leaving it shows it rendered again, reflecting
  the unsaved draft, not the stored task.
- Clicking rendered title or notes focuses that field in raw form and places
  the caret at the end. Clicking a link in rendered notes opens the link
  instead and does not enter editing.
- Rendered notes use the same fixed height as the editor, five text lines, and
  scroll vertically when longer, so the modal does not jump in size when
  switching.
- Empty notes show the existing "Notes" placeholder in both looks.
- Save, Esc, ⌘↵, undo gating, and validation are unchanged.

### Capture

- Capture's `~` due-date sigil must not swallow strikethrough. A token that
  starts with `~~` is not a due-date token: it stays in the title and is not
  reported in `CaptureParse::rejected`. The same goes for `^`, which markdown
  does not use, so it stays as it is. `@`, `#`, `/`, and `!` tokens are
  unaffected; markdown never needs them at the start of a token in a title.
- Markdown characters elsewhere in captured text pass through untouched.

## What is left to the builder

- Exact sizes, spacing, and colours for headings, code, quotes, tables, and
  links, within the Paper & Ink tokens.
- How the parsed title is represented (a span list, `StyledText` runs, or
  similar) and where the cache lives in the row view models.
- How notes events map to GPUI elements, and whether parsing happens on each
  render of the modal or only when the draft changes (notes are capped at
  10,000 graphemes, so either is acceptable if it stays within budget).
- How inline-only parsing is achieved: escaping a leading block marker before
  parsing, or parsing as a paragraph and rendering leading markers literally.
- How the mono font is chosen, as long as it is a macOS system font.

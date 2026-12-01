# v8 QA checklist

Use the real HOME so the login keychain is available. Create tasks with titles
such as `**bold** *italic* ~~gone~~ `code` [link](https://example.com)`.

## Styled titles on every screen
1. List: bold, italic, strikethrough, and inline code render; links show as
   plain labels.
2. Triage: the title is styled and keeps its serif face.
3. Day, Focus, and Waiting rows show the same styling.
4. The right-click context menu shows the styled title.
5. A very long styled title truncates with an ellipsis and does not wrap.
6. Done and dropped rows keep their muted/struck look, with styling still legible.
7. Titles that look like blocks (`# x`, `- x`, `1. x`, `> x`, `---`, ```` ``` ````)
   show literally, as one line.
8. An emoji next to bold text (`😀**bold**`) lays out cleanly.
9. Inline code on a selected list row is still visible.
10. Scroll a list with 40+ markdown rows: scrolling stays smooth.

## Details modal
11. Title and Notes show rendered when unfocused and raw when focused.
12. **Tab** and a click each swap between rendered and raw.
13. Headings, bullet and numbered lists, task lists (read-only), quotes, code
    blocks, tables, and rules all render in Notes.
14. Long notes scroll inside the rendered box and the modal does not change size.
15. Click a link in rendered notes: the browser opens and the modal stays in
    rendered mode (it does not enter editing).
16. `javascript:` and relative links are inert (plain text, nothing opens).
17. Deeply nested lists or quotes (70+ levels) do not hang or crash; deep content
    flattens.

## Capture
18. Capture `~~buy milk~~ ~tomorrow`: the title is `~~buy milk~~`, due tomorrow,
    and nothing is reported as rejected.

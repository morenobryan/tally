# Tally Markdown Titles and Notes Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Render inline markdown in task titles on every screen, and full markdown in notes inside the task details modal, without changing stored text.

**Architecture:** A pure `tally-app/src/markdown.rs` turns raw text into a small display model (`InlineSpan`s for titles, a `Block` tree for notes) using `pulldown-cmark`. A new `ui/markdown.rs` turns that model into GPUI `TextRun`s and elements. Row view models cache title spans at refresh time. The details modal shows rendered title/notes whenever that field is not focused.

**Tech Stack:** Rust 2024, GPUI 0.2.2 (`StyledText::with_runs`, `InteractiveText`, `App::open_url`), `pulldown-cmark` 0.13, cargo-nextest.

**Spec:** `docs/superpowers/specs/2026-12-01-tally-markdown-design.md`

## Global Constraints

- GPUI `=0.2.2`, macOS 13 or later.
- Exactly one new dependency: `pulldown-cmark = { version = "0.13", default-features = false }` in `crates/tally-app/Cargo.toml` only. Parser options: `ENABLE_STRIKETHROUGH | ENABLE_TABLES | ENABLE_TASKLISTS`, nothing else. It must pass `cargo deny` (MIT is already allowed in `deny.toml`).
- `tally-core` stays IO-free and gets no markdown code; only the capture `~~` fix touches core.
- No schema migration. Stored `Task.title` / `Task.notes` are never rewritten by rendering.
- Titles stay one line and keep their existing `.truncate()` behaviour.
- Only `http`, `https`, and `mailto` links are clickable; images render as alt text; raw HTML renders literally.
- The 16 ms interaction and 200 ms startup budgets hold; title parsing happens at row refresh, never in paint.
- Every new `pub(crate)` item has a doc comment. `clippy::pedantic`, `nursery`, `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `todo` are denied outside tests.
- `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, and `./scripts/check.sh` must pass.
- Prefix cargo commands with `CARGO_TARGET_DIR=/Users/bryan/Developer/tally/target`. Never run the app against the real vault while the installed app is running.

## Review Focus

- Unclosed or stray markers (`**bold`, `` `code ``, `~~x`, a lone `*`): rendered as literal text, never dropped, never a panic. Test in Task 1.
- Titles that look like block markdown (`1. call mom`, `- milk`, `# 5 bolts`, `> note`, `***`, `` ```x``` ``, `<b>x</b>`): shown exactly as typed. Test in Task 1.
- Multi-byte text (emoji, accents, CJK) next to styled spans: every `TextRun.len` lands on a char boundary and the lengths sum to the text's byte length, or GPUI panics in paint. Test in Task 3.
- Hostile or odd links in notes (`javascript:`, `file:`, relative paths, empty URL): rendered as plain text, not clickable. Test in Task 2.
- Pathological notes (10,000 graphemes, quotes nested 200 deep, a 50-column table): parse completes without stack overflow or panic. Test in Task 2.

---

### Task 1: Title inline parser

**Files:**
- Modify: `crates/tally-app/Cargo.toml` (add `pulldown-cmark`)
- Create: `crates/tally-app/src/markdown.rs`
- Modify: `crates/tally-app/src/main.rs` (add `mod markdown;`)
- Test: `crates/tally-app/src/markdown.rs`

**Interfaces:**
- Produces:
  ```rust
  /// Inline styles a span carries. Combinations are allowed.
  #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
  pub(crate) struct InlineStyle { pub(crate) bold: bool, pub(crate) italic: bool, pub(crate) strike: bool, pub(crate) code: bool }

  /// One run of text with one style; `link` is set only by the notes parser.
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub(crate) struct InlineSpan { pub(crate) text: String, pub(crate) style: InlineStyle, pub(crate) link: Option<String> }

  /// Parses a title as inline-only markdown.
  pub(crate) fn parse_title(raw: &str) -> Vec<InlineSpan>
  ```
- Adjacent spans with the same style and link are merged. Empty input returns an empty `Vec`.

- [ ] **Step 1: Write the failing tests** (helper `plain(t)`, `styled(t, |s| s.bold = true)` etc. as you like)

```rust
#[test] fn title_renders_the_four_inline_styles()
// parse_title("**ship** the *new* ~~old~~ `api`") ==
// [bold "ship", plain " the ", italic "new", plain " ", strike "old", plain " ", code "api"]

#[test] fn title_styles_combine()
// parse_title("***both***") == [bold+italic "both"]; parse_title("**~~x~~**") == [bold+strike "x"]

#[test] fn title_block_syntax_renders_literally()
// for t in ["1. call mom", "- milk", "+ eggs", "# 5 bolts", "> note", "***", "---", "```x```", "<b>x</b>"]:
//   parse_title(t) == [plain t]

#[test] fn title_unclosed_markers_stay_literal()
// for t in ["**bold", "`code", "~~x", "a * b", "_"]: concatenated span text == t

#[test] fn title_links_images_and_html_flatten_to_text()
// parse_title("see [docs](https://x.y)") == [plain "see docs"]  (link None)
// parse_title("![logo](a.png) ok") == [plain "logo ok"]
// parse_title("a <i>b</i>") text == "a <i>b</i>"

#[test] fn title_backslash_escapes_work()
// parse_title(r"\*not italic\*") == [plain "*not italic*"]

#[test] fn title_code_at_the_start_still_works()
// parse_title("`npm run build` fails") == [code "npm run build", plain " fails"]
```

- [ ] **Step 2: Run to confirm failure**

Run: `CARGO_TARGET_DIR=/Users/bryan/Developer/tally/target cargo nextest run -p tally-app title_`
Expected: FAIL (module/function missing).

- [ ] **Step 3: Implement `parse_title`**

Use `pulldown_cmark::Parser::new_ext` with the options in Global Constraints. To keep block syntax literal, make the parser see the title as a single paragraph. One way is to backslash-escape a leading block marker (`#`, `>`, `-`, `+`, `*`, `` ` ``×3, `<`, digits followed by `.`/`)`) before parsing. Another is to fall back to one plain span whenever the first event is not `Start(Tag::Paragraph)`. Either is fine as long as the tests pass. Fold `Text`, `Code`, `SoftBreak` (as a space), `Html`/`InlineHtml` (literal), and link/image inner text into spans. Ignore link URLs.

- [ ] **Step 4: Run tests** — same command, expected PASS. Also run `cargo clippy -p tally-app --all-targets -- -D warnings` and `cargo deny check` (expect ok).

- [ ] **Step 5: Commit**

```bash
git add crates/tally-app/Cargo.toml Cargo.lock crates/tally-app/src/markdown.rs crates/tally-app/src/main.rs
git commit -m "feat(app): inline markdown parser for titles"
```

---

### Task 2: Notes block parser

**Files:**
- Modify: `crates/tally-app/src/markdown.rs`
- Test: `crates/tally-app/src/markdown.rs`

**Interfaces:**
- Consumes: `InlineSpan`, `InlineStyle` (Task 1).
- Produces:
  ```rust
  /// A rendered block of notes.
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub(crate) enum Block {
      Paragraph(Vec<InlineSpan>),
      Heading { level: u8, spans: Vec<InlineSpan> },     // level 1..=6
      CodeBlock(String),                                  // fenced or indented, trailing newline trimmed
      Quote(Vec<Block>),
      List { start: Option<u64>, items: Vec<ListItem> }, // start = Some(n) for ordered lists
      Table { header: Vec<Vec<InlineSpan>>, rows: Vec<Vec<Vec<InlineSpan>>> },
      Rule,
  }
  /// One list item; `checked` is `Some` for task-list items.
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub(crate) struct ListItem { pub(crate) checked: Option<bool>, pub(crate) blocks: Vec<Block> }

  /// Parses notes as CommonMark plus strikethrough, tables, and task lists.
  pub(crate) fn parse_notes(raw: &str) -> Vec<Block>

  /// Returns `url` when its scheme is http, https, or mailto (case-insensitive); otherwise None.
  pub(crate) fn safe_link(url: &str) -> Option<String>
  ```
- Inline rules: same as titles, except links set `InlineSpan.link = safe_link(dest)`, so unsafe links become plain text with `link: None`. A soft break is a space and a hard break is `"\n"` inside the span text. Autolinks are links. Tight-list item text becomes a `Paragraph` inside the item.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn notes_parse_headings_paragraphs_and_rules()
// "# Plan\n\nfirst line\nsame para\n\n---" ==
// [Heading{level:1, [plain "Plan"]}, Paragraph([plain "first line same para"]), Rule]

#[test] fn notes_parse_nested_and_task_lists()
// "- a\n  - b\n- [x] done\n- [ ] todo" → List{start:None, items: [
//   {checked:None, blocks:[Paragraph(a), List{None,[{None,[Paragraph(b)]}]}]},
//   {checked:Some(true), [Paragraph(done)]}, {checked:Some(false), [Paragraph(todo)]} ]}
// "3. x\n4. y" → List{start:Some(3), 2 items}

#[test] fn notes_parse_code_quotes_and_tables()
// "```\nnpm run build\n```" == [CodeBlock("npm run build")]
// "> quoted *x*" == [Quote([Paragraph([plain "quoted ", italic "x"])])]
// "| a | b |\n|---|---|\n| 1 | 2 |" == [Table{header:[[a],[b]], rows:[[[1],[2]]]}]

#[test] fn notes_links_keep_only_safe_schemes()
// "[ok](https://x.y) [bad](javascript:alert(1)) <mailto:a@b.c> [rel](foo/bar)"
// → the "ok" span has link Some("https://x.y"), "mailto:a@b.c" span has Some(..),
//   "bad" and "rel" spans have link None

#[test] fn safe_link_accepts_only_http_https_mailto()
// Some for "https://a", "HTTP://a", "mailto:x@y"; None for "javascript:x", "file:///etc", "foo/bar", "", "ftp://a"

#[test] fn notes_render_html_and_images_as_text()
// "<b>x</b>" → its text appears literally in a Paragraph; "![alt](a.png)" → Paragraph([plain "alt"])

#[test] fn notes_survive_pathological_input()
// parse_notes(&"> ".repeat(200).add("deep")) does not panic and returns 1 block
// parse_notes(&"word ".repeat(2_000)) returns 1 Paragraph
// a 50-column table header+separator+row parses to a Table with 50 header cells
```

- [ ] **Step 2: Run to confirm failure** — `cargo nextest run -p tally-app notes_ safe_link` → FAIL.

- [ ] **Step 3: Implement** with a stack of open containers driven by the pulldown-cmark event stream. Avoid recursion over events, so deep nesting cannot overflow the stack. Reuse Task 1's inline-folding helper for span accumulation.

- [ ] **Step 4: Run tests** — expected PASS; clippy clean.

- [ ] **Step 5: Commit** — `git commit -m "feat(app): notes markdown block parser"`

---

### Task 3: Capture leaves strikethrough alone

**Files:**
- Modify: `crates/tally-core/src/capture.rs` (`~` arm near line 194; `is_marker_token` near line 290; module doc table)
- Test: `crates/tally-core/src/capture.rs`

**Interfaces:**
- Produces: no new items. `parse_capture` behaviour change only: a token starting with `~~` is never a due-date token and is never reported in `CaptureParse::rejected`.

- [ ] **Step 1: Write the failing test** (follow the module's existing test helpers)

```rust
#[test]
fn strikethrough_tokens_are_not_due_dates() {
    // "~~buy milk~~ ~tomorrow" → title "~~buy milk~~", due_on = tomorrow, rejected empty
    // "~~done~~" → title "~~done~~", due_on None, rejected empty
    // "~notaday" still → rejected ["~notaday"] (unchanged)
}
```

- [ ] **Step 2: Run** `cargo nextest run -p tally-core strikethrough_tokens` → FAIL.
- [ ] **Step 3: Implement**: skip the `~` arm when the token starts with `~~`, and make `is_marker_token` return false for tokens starting with `~~`. Add a sentence to the module doc saying so.
- [ ] **Step 4: Run** `cargo nextest run -p tally-core` → all PASS.
- [ ] **Step 5: Commit** — `git commit -m "fix(core): capture keeps ~~strikethrough~~ out of the due-date sigil"`

---

### Task 4: Styled titles on every screen

**Files:**
- Create: `crates/tally-app/src/ui/markdown.rs` (+ `pub(crate) mod markdown;` in `ui/mod.rs`)
- Modify: `crates/tally-app/src/ui/theme.rs` (add `pub(crate) const MONO: &str = "Menlo";` beside `SANS`/`SERIF`)
- Modify: `crates/tally-app/src/view_model.rs`: add `pub(crate) title_spans: Vec<InlineSpan>` to `TaskListRow`, `FocusItem`, `WaitingRow`, `DayItemRow`, `HeldRow`, `HeldPreviewRow`, filled with `parse_title(&task.title)` wherever `title` is set.
- Modify: `ui/task_list.rs`, `ui/day.rs`, `ui/focus.rs`, `ui/waiting.rs`, `ui/triage.rs`: every `.child(<x>.title.clone())` that draws a task title, plus the task context-menu header (`task_list.rs` around line 3129). Screens that hold a bare `Task` (triage, the focus current task, the menu) call `parse_title` at render; that's one title each.
- Test: `crates/tally-app/src/ui/markdown.rs`, `crates/tally-app/src/view_model.rs`

**Interfaces:**
- Consumes: `InlineSpan`, `parse_title` (Task 1).
- Produces:
  ```rust
  /// How a run of title or paragraph text should look before markdown styles apply.
  #[derive(Debug, Clone, Copy)]
  pub(crate) struct TextLook {
      pub(crate) color: Hsla,
      pub(crate) code_background: Hsla,
      pub(crate) link: Hsla,
      /// Strike every run (done/dropped rows keep their existing look).
      pub(crate) struck: bool,
  }
  /// Builds one TextRun per span: SANS family (MONO for code), FontWeight::BOLD for bold,
  /// FontStyle::Italic for italic, a strikethrough when strike || look.struck,
  /// `code_background` for code, `link` colour plus underline when `span.link` is Some.
  pub(crate) fn inline_runs(spans: &[InlineSpan], look: TextLook) -> (SharedString, Vec<TextRun>)
  /// `StyledText::new(text).with_runs(runs)` from `inline_runs`.
  pub(crate) fn styled_inline(spans: &[InlineSpan], look: TextLook) -> StyledText
  ```
- An empty span list yields `("", vec![])`. Callers keep their existing `.truncate()` container.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn inline_runs_cover_the_text_on_char_boundaries()
// spans from parse_title("café **🎉 done** 日本 `x`"); (text, runs) = inline_runs(..)
// assert runs.iter().map(|r| r.len).sum::<usize>() == text.len()
// assert each cumulative offset is text.is_char_boundary(offset)

#[test] fn inline_runs_style_bold_code_and_strike()
// parse_title("**a** `b` ~~c~~"): run for "a" has font.weight == FontWeight::BOLD;
// run for "b" has font.family == MONO and background_color == Some(look.code_background);
// run for "c" has strikethrough.is_some()

#[test] fn struck_look_strikes_every_run()
// look.struck = true → every run has strikethrough.is_some()

// view_model.rs
#[test] fn rows_cache_title_spans_at_refresh()
// a task titled "**ship**" → its TaskListRow.title == "**ship**" and title_spans == parse_title("**ship**")
```

- [ ] **Step 2: Run** `cargo nextest run -p tally-app inline_runs struck_look rows_cache_title_spans` → FAIL.
- [ ] **Step 3: Implement `inline_runs` / `styled_inline`**, add the `title_spans` fields, and swap every task-title child to `styled_inline(&row.title_spans, look)`. Use each site's current text colour for `look.color`. Use `theme.hover` (or the closest existing tint) for `code_background`, and `theme.accent` for `link`. Set `struck` exactly where the row currently draws a line-through for done/dropped tasks, if any; if no screen strikes done rows today, leave it false. Search and sorting keep using raw `title`.
- [ ] **Step 4: Run** the full `cargo nextest run -p tally-app` → PASS; clippy clean.
- [ ] **Step 5: Commit** — `git commit -m "feat(app): render inline markdown in task titles"`

---

### Task 5: Rendered title and notes in the details modal

**Files:**
- Modify: `crates/tally-app/src/ui/markdown.rs` (notes view)
- Modify: `crates/tally-app/src/ui/details.rs` (rendered/raw swap, `focus_field`)
- Modify: `crates/tally-app/src/ui/task_list.rs` (click handler `focus_details_field`)
- Test: `crates/tally-app/src/ui/details.rs`

**Interfaces:**
- Consumes: `parse_title`, `parse_notes`, `Block`, `ListItem` (Tasks 1–2); `styled_inline`, `inline_runs`, `TextLook`, `MONO` (Task 4).
- Produces:
  ```rust
  // ui/markdown.rs
  /// Renders parsed notes. Link spans are clickable through InteractiveText; a click
  /// calls `cx.open_url(url)` and stops propagation, so the enclosing box's
  /// click-to-edit does not also fire.
  pub(crate) fn notes_view(id: &'static str, blocks: &[Block], theme: Theme) -> AnyElement

  // ui/details.rs, on DetailsEditor
  /// Focuses `field` with the caret at the end of its text and no selection.
  pub(crate) fn focus_field(&mut self, field: DetailsField)

  // ui/task_list.rs, on TaskListView
  /// Click handler for a rendered title/notes box: focuses that field raw.
  pub(crate) fn focus_details_field(&mut self, field: DetailsField, cx: &mut Context<'_, Self>)
  ```
- Block rendering: headings are bold and sized down from the modal's type scale (h1 largest, h4–h6 the body size). Code blocks use MONO on a tinted panel, no wrapping, `overflow_x_scroll`. Quotes get a left border in `theme.border` plus muted text. List items are indented per level with `•`, `1.` (counting from `start`), or `☐`/`☑` for tasks. Tables are a bordered grid with a bold header row. A rule is a hairline. Exact spacing is the builder's call within Paper & Ink tokens.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn focus_field_moves_the_caret_to_the_end_without_selection()
// editor from a task with notes "abc"; editor.focus_field(DetailsField::Notes)
// → editor.focus == Notes, notes.selection == 3..3

#[test] fn rendered_views_follow_the_unsaved_draft()
// editor from task "old"; type into title via editor.title.replace_committed(None, "**new**")
// → parse_title(&editor.title_state().text) == [bold "new"]   (render reads the draft, not the task)
```

- [ ] **Step 2: Run** `cargo nextest run -p tally-app focus_field rendered_views` → FAIL.
- [ ] **Step 3: Implement**:
  - In `details_modal`, when `editor.focus != DetailsField::Title`, replace the title `TextField` with a clickable `field_box` containing `styled_inline(&parse_title(&editor.title_state().text), look)`, or the "Task title" placeholder in `theme.muted` when empty. Its `on_click` calls `focus_details_field(Title)`.
  - When `editor.focus != DetailsField::Notes`, replace the `TextArea` with a `field_box` of the same height (`line_height * 5.0`), id `"details-notes-rendered"`, `overflow_y_scroll`, containing `notes_view(...)` of `parse_notes(&editor.notes_state().text)`, or the "Notes" placeholder when empty. Its `on_click` calls `focus_details_field(Notes)`.
  - `focus_details_field` calls `editor.focus_field(field)`, clears the inline error, and notifies. Opening the modal still focuses the raw title with everything selected; Tab and Shift-Tab are unchanged.
- [ ] **Step 4: Run** the full `cargo nextest run -p tally-app` → PASS; clippy + fmt clean.
- [ ] **Step 5: Commit** — `git commit -m "feat(app): rendered markdown title and notes in task details"`

---

### Task 6: Documentation, QA, and ship

**Files:**
- Modify: `README.md` (task-details subsection: markdown support; capture section: `~~` note)
- Modify: `docs/release-notes.md` (v8 slice summary. Remove "no markdown rendering yet" from the v7 limitations. Add new limitations: checkboxes are read-only, no syntax highlighting, notes render only in the modal.)
- Create: `docs/qa/v8-checklist.md`
- Modify: spec status line → "implemented on feature/markdown"

- [ ] **Step 1: Docs.** Update README and release notes as above, in their existing tone.
- [ ] **Step 2: QA checklist** covering:
  - every screen's styled titles: list, triage, Day, Focus, Waiting, context menu
  - truncation of long styled titles
  - done/dropped row look
  - literal block-looking titles
  - modal rendered/raw swap via Tab and click
  - link click opens the browser and does not enter editing
  - unsafe links are inert
  - headings, lists, tasks, quotes, code, tables, rules
  - long notes scroll in the rendered box without the modal changing size
  - emoji next to bold
  - capture of `~~buy milk~~ ~tomorrow`
  - list scrolling stays smooth with 40+ markdown rows
- [ ] **Step 3: Gate.** `CARGO_TARGET_DIR=/Users/bryan/Developer/tally/target ./scripts/check.sh` → exit 0; report the test count.
- [ ] **Step 4: Package.** Check `pgrep -fl Tally`; if the app is running, stop and report. Otherwise run `scripts/package.sh --install`. The script reads `./target/release`, so create a temporary `target` symlink to the shared target dir and remove it afterwards. Launch `/Applications/Tally.app` once and confirm it stays up for about 15 s.
- [ ] **Step 5: Commit and PR.**

```bash
git add README.md docs
git commit -m "docs: markdown titles and notes"
git push -u origin feature/markdown
gh pr create --base main --title "feat: markdown titles and notes"
```

PR body: summary, commit list, test counts, a pointer to `docs/qa/v8-checklist.md`, and on-screen checks pending the user. End with the Claude Code line. Do not merge until the user says so.

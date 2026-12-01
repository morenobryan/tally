//! Inline markdown parsing for task titles and notes.

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// Inline styles a span carries. Combinations are allowed.
#[allow(clippy::struct_excessive_bools, reason = "independent style flags")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct InlineStyle {
    /// Strong emphasis (`**x**`).
    pub(crate) bold: bool,
    /// Emphasis (`*x*`).
    pub(crate) italic: bool,
    /// Strikethrough (`~~x~~`).
    pub(crate) strike: bool,
    /// Inline code (`` `x` ``).
    pub(crate) code: bool,
}

/// One run of text with one style; `link` is set only by the notes parser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InlineSpan {
    /// The visible text.
    pub(crate) text: String,
    /// The style applied to the whole run.
    pub(crate) style: InlineStyle,
    /// Link target, if the run is a link.
    pub(crate) link: Option<String>,
}

/// Appends text, merging into the previous span when style and link match.
fn push_span(spans: &mut Vec<InlineSpan>, text: &str, style: InlineStyle, link: Option<&String>) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.style == style
        && last.link.as_ref() == link
    {
        last.text.push_str(text);
        return;
    }
    spans.push(InlineSpan {
        text: text.to_owned(),
        style,
        link: link.cloned(),
    });
}

/// Whether `s` is three or more of `ch` (a thematic break or fence marker).
fn is_run_of(s: &str, ch: char) -> bool {
    s.chars().count() >= 3 && s.chars().all(|c| c == ch)
}

/// Backslash-escapes a leading block marker so the title parses as one paragraph.
fn escape_block_start(raw: &str) -> String {
    let Some(first) = raw.chars().next() else {
        return String::new();
    };
    let trimmed = raw.trim_end();
    let digits = raw.chars().take_while(char::is_ascii_digit).count();
    let escape_at = if matches!(first, '#' | '>' | '-' | '+' | '<')
        || (first == '*' && (raw.starts_with("* ") || is_run_of(trimmed, '*')))
        || (first == '_' && is_run_of(trimmed, '_'))
        || (first == '`' && raw.starts_with("```"))
        || (first == '~' && raw.starts_with("~~~"))
    {
        Some(0)
    } else if digits > 0 && matches!(raw.chars().nth(digits), Some('.' | ')')) {
        Some(digits)
    } else {
        None
    };
    escape_at
        .and_then(|at| raw.split_at_checked(at))
        .map_or_else(|| raw.to_owned(), |(head, tail)| format!("{head}\\{tail}"))
}

/// Parser extensions shared by titles and notes.
fn parser_options() -> Options {
    Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS
}

/// Folds inline events into merged spans, tracking style and link state.
struct InlineFolder {
    spans: Vec<InlineSpan>,
    style: InlineStyle,
    /// Open links, innermost last; `None` for links that render as plain text.
    links: Vec<Option<String>>,
    /// Notes keep safe links and hard breaks; titles flatten both.
    notes: bool,
}

impl InlineFolder {
    fn new(notes: bool) -> Self {
        Self {
            spans: Vec::new(),
            style: InlineStyle::default(),
            links: Vec::new(),
            notes,
        }
    }

    fn push(&mut self, text: &str, style: InlineStyle) {
        let link = self.links.last().and_then(Option::as_ref);
        push_span(&mut self.spans, text, style, link);
    }

    /// Folds one inline event; events that are not inline are ignored.
    fn feed(&mut self, event: Event<'_>) {
        match event {
            Event::Start(Tag::Strong) => self.style.bold = true,
            Event::End(TagEnd::Strong) => self.style.bold = false,
            Event::Start(Tag::Emphasis) => self.style.italic = true,
            Event::End(TagEnd::Emphasis) => self.style.italic = false,
            Event::Start(Tag::Strikethrough) => self.style.strike = true,
            Event::End(TagEnd::Strikethrough) => self.style.strike = false,
            Event::Start(Tag::Link { dest_url, .. }) => {
                let link = if self.notes {
                    safe_link(&dest_url)
                } else {
                    None
                };
                self.links.push(link);
            }
            Event::End(TagEnd::Link) => {
                self.links.pop();
            }
            Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => self.push(&t, self.style),
            Event::Code(t) => {
                let code = InlineStyle {
                    code: true,
                    ..self.style
                };
                self.push(&t, code);
            }
            Event::SoftBreak => self.push(" ", self.style),
            Event::HardBreak => self.push(if self.notes { "\n" } else { " " }, self.style),
            _ => {}
        }
    }

    /// Drops trailing newlines (raw HTML events end each line with one).
    fn trim_trailing_newlines(&mut self) {
        while let Some(last) = self.spans.last_mut() {
            let kept = last.text.trim_end_matches('\n').len();
            last.text.truncate(kept);
            if last.text.is_empty() {
                self.spans.pop();
            } else {
                break;
            }
        }
    }

    /// Takes the accumulated spans, leaving the folder ready for the next run.
    fn take(&mut self) -> Vec<InlineSpan> {
        std::mem::take(&mut self.spans)
    }
}

/// Parses a title as inline-only markdown.
///
/// Block syntax (lists, headings, quotes, rules, fences, raw HTML) renders
/// literally; links and images flatten to their text. Adjacent spans with the
/// same style are merged.
pub(crate) fn parse_title(raw: &str) -> Vec<InlineSpan> {
    let escaped = escape_block_start(raw);
    let mut events = Parser::new_ext(&escaped, parser_options()).peekable();
    let mut folder = InlineFolder::new(false);
    if !matches!(events.peek(), Some(Event::Start(Tag::Paragraph))) {
        push_span(&mut folder.spans, raw, InlineStyle::default(), None);
        return folder.take();
    }
    for event in events {
        folder.feed(event);
    }
    folder.take()
}

/// Returns `url` when its scheme is http, https, or mailto (case-insensitive).
pub(crate) fn safe_link(url: &str) -> Option<String> {
    ["http://", "https://", "mailto:"]
        .iter()
        .any(|scheme| {
            url.get(..scheme.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
        })
        .then(|| url.to_owned())
}

/// A rendered block of notes.
#[allow(
    clippy::enum_variant_names,
    clippy::use_self,
    reason = "variant names are the specified interface"
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Block {
    /// A run of inline text.
    Paragraph(Vec<InlineSpan>),
    /// A heading; `level` is 1 to 6.
    Heading { level: u8, spans: Vec<InlineSpan> },
    /// Fenced or indented code, trailing newline trimmed.
    CodeBlock(String),
    /// A block quote.
    Quote(Vec<Block>),
    /// A list; `start` is `Some(n)` for ordered lists.
    List {
        start: Option<u64>,
        items: Vec<ListItem>,
    },
    /// A table of inline cells.
    Table {
        header: Vec<Vec<InlineSpan>>,
        rows: Vec<Vec<Vec<InlineSpan>>>,
    },
    /// A thematic break.
    Rule,
}

/// One list item; `checked` is `Some` for task-list items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ListItem {
    /// Task-list state, if the item is a task.
    pub(crate) checked: Option<bool>,
    /// The item's content.
    pub(crate) blocks: Vec<Block>,
}

/// An open block container.
enum Frame {
    Root(Vec<Block>),
    Quote(Vec<Block>),
    List {
        start: Option<u64>,
        items: Vec<ListItem>,
    },
    Item {
        checked: Option<bool>,
        blocks: Vec<Block>,
    },
}

/// A table being collected.
#[derive(Default)]
struct TableState {
    header: Vec<Vec<InlineSpan>>,
    rows: Vec<Vec<Vec<InlineSpan>>>,
    row: Vec<Vec<InlineSpan>>,
}

/// Deepest container nesting kept; deeper containers merge into their parent.
const MAX_DEPTH: usize = 64;

/// Builds blocks from the event stream with an explicit container stack.
struct NotesBuilder {
    stack: Vec<Frame>,
    inline: InlineFolder,
    heading: u8,
    code: Option<String>,
    table: Option<TableState>,
    /// Containers skipped for exceeding `MAX_DEPTH`, still awaiting their end.
    overflow: usize,
}

const fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

impl NotesBuilder {
    fn new() -> Self {
        Self {
            stack: vec![Frame::Root(Vec::new())],
            inline: InlineFolder::new(true),
            heading: 0,
            code: None,
            table: None,
            overflow: 0,
        }
    }

    fn push_block(&mut self, block: Block) {
        // A list frame holds only items, so content that lands directly in one
        // (an overflowed item's text) goes to the nearest enclosing container.
        if let Some(Frame::Root(blocks) | Frame::Quote(blocks) | Frame::Item { blocks, .. }) = self
            .stack
            .iter_mut()
            .rev()
            .find(|frame| !matches!(frame, Frame::List { .. }))
        {
            blocks.push(block);
        }
    }

    /// Emits pending inline text (a paragraph, or a tight list item's text).
    fn flush(&mut self) {
        let spans = self.inline.take();
        if !spans.is_empty() {
            self.push_block(Block::Paragraph(spans));
        }
    }

    fn event(&mut self, event: Event<'_>) {
        if let Some(code) = &mut self.code {
            match event {
                Event::Text(t) => code.push_str(&t),
                Event::End(TagEnd::CodeBlock) => {
                    let text = self.code.take().unwrap_or_default();
                    self.push_block(Block::CodeBlock(text.trim_end_matches('\n').to_owned()));
                }
                _ => {}
            }
            return;
        }
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                self.flush();
                self.heading = heading_level(level);
            }
            Event::End(TagEnd::Heading(_)) => {
                let spans = self.inline.take();
                let level = self.heading;
                self.push_block(Block::Heading { level, spans });
            }
            Event::Start(Tag::CodeBlock(_)) => {
                self.flush();
                self.code = Some(String::new());
            }
            Event::Start(Tag::BlockQuote(_) | Tag::List(_) | Tag::Item)
            | Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item)
            | Event::TaskListMarker(_) => self.container_event(&event),
            Event::Rule => {
                self.flush();
                self.push_block(Block::Rule);
            }
            Event::Start(Tag::Table(_)) => {
                self.flush();
                self.table = Some(TableState::default());
            }
            Event::End(TagEnd::TableCell) => {
                let cell = self.inline.take();
                if let Some(table) = &mut self.table {
                    table.row.push(cell);
                }
            }
            Event::End(TagEnd::TableHead) => {
                if let Some(table) = &mut self.table {
                    table.header = std::mem::take(&mut table.row);
                }
            }
            Event::End(TagEnd::TableRow) => {
                if let Some(table) = &mut self.table {
                    let row = std::mem::take(&mut table.row);
                    table.rows.push(row);
                }
            }
            Event::End(TagEnd::Table) => {
                if let Some(TableState { header, rows, .. }) = self.table.take() {
                    self.push_block(Block::Table { header, rows });
                }
            }
            Event::End(TagEnd::HtmlBlock) => {
                self.inline.trim_trailing_newlines();
                self.flush();
            }
            Event::Start(Tag::HtmlBlock) | Event::End(TagEnd::Paragraph) => self.flush(),
            other => self.inline.feed(other),
        }
    }

    /// Opens and closes quotes, lists, and items, capping nesting depth.
    fn container_event(&mut self, event: &Event<'_>) {
        let opens = matches!(
            event,
            Event::Start(Tag::BlockQuote(_) | Tag::List(_) | Tag::Item)
        );
        let closes = matches!(
            event,
            Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item)
        );
        if opens && (self.overflow > 0 || self.stack.len() >= MAX_DEPTH) {
            self.flush();
            self.overflow += 1;
            return;
        }
        if closes && self.overflow > 0 {
            self.flush();
            self.overflow -= 1;
            return;
        }
        match event {
            Event::Start(Tag::BlockQuote(_)) => {
                self.flush();
                self.stack.push(Frame::Quote(Vec::new()));
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                self.flush();
                if let Some(Frame::Quote(blocks)) = self.stack.pop() {
                    self.push_block(Block::Quote(blocks));
                }
            }
            Event::Start(Tag::List(start)) => {
                self.flush();
                self.stack.push(Frame::List {
                    start: *start,
                    items: Vec::new(),
                });
            }
            Event::End(TagEnd::List(_)) => {
                if let Some(Frame::List { start, items }) = self.stack.pop() {
                    self.push_block(Block::List { start, items });
                }
            }
            Event::Start(Tag::Item) => {
                self.flush();
                self.stack.push(Frame::Item {
                    checked: None,
                    blocks: Vec::new(),
                });
            }
            Event::End(TagEnd::Item) => {
                self.flush();
                if let Some(Frame::Item { checked, blocks }) = self.stack.pop()
                    && let Some(Frame::List { items, .. }) = self.stack.last_mut()
                {
                    items.push(ListItem { checked, blocks });
                }
            }
            Event::TaskListMarker(done) if self.overflow == 0 => {
                if let Some(Frame::Item { checked, .. }) = self.stack.last_mut() {
                    *checked = Some(*done);
                }
            }
            _ => {}
        }
    }

    fn finish(mut self) -> Vec<Block> {
        self.flush();
        match self.stack.into_iter().next() {
            Some(Frame::Root(blocks)) => blocks,
            _ => Vec::new(),
        }
    }
}

/// Parses notes as `CommonMark` plus strikethrough, tables, and task lists.
///
/// Raw HTML and images render as text; only http, https, and mailto links
/// keep their target. Containers are tracked on an explicit stack, so deep
/// nesting does not recurse while parsing.
pub(crate) fn parse_notes(raw: &str) -> Vec<Block> {
    let mut builder = NotesBuilder::new();
    for event in Parser::new_ext(raw, parser_options()) {
        builder.event(event);
    }
    builder.finish()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test code")]
mod tests {
    use super::*;

    fn span(t: &str, f: impl FnOnce(&mut InlineStyle)) -> InlineSpan {
        let mut style = InlineStyle::default();
        f(&mut style);
        InlineSpan {
            text: t.to_owned(),
            style,
            link: None,
        }
    }

    fn plain(t: &str) -> InlineSpan {
        span(t, |_| {})
    }

    fn text_of(spans: &[InlineSpan]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn title_renders_the_four_inline_styles() {
        assert_eq!(
            parse_title("**ship** the *new* ~~old~~ `api`"),
            vec![
                span("ship", |s| s.bold = true),
                plain(" the "),
                span("new", |s| s.italic = true),
                plain(" "),
                span("old", |s| s.strike = true),
                plain(" "),
                span("api", |s| s.code = true),
            ]
        );
    }

    #[test]
    fn title_styles_combine() {
        assert_eq!(
            parse_title("***both***"),
            vec![span("both", |s| {
                s.bold = true;
                s.italic = true;
            })]
        );
        assert_eq!(
            parse_title("**~~x~~**"),
            vec![span("x", |s| {
                s.bold = true;
                s.strike = true;
            })]
        );
    }

    #[test]
    fn title_block_syntax_renders_literally() {
        for t in [
            "1. call mom",
            "- milk",
            "+ eggs",
            "# 5 bolts",
            "> note",
            "***",
            "---",
            "```x```",
            "<b>x</b>",
        ] {
            assert_eq!(parse_title(t), vec![plain(t)], "{t}");
        }
    }

    #[test]
    fn title_unclosed_markers_stay_literal() {
        for t in ["**bold", "`code", "~~x", "a * b", "_"] {
            assert_eq!(text_of(&parse_title(t)), t, "{t}");
        }
    }

    #[test]
    fn title_links_images_and_html_flatten_to_text() {
        assert_eq!(
            parse_title("see [docs](https://x.y)"),
            vec![plain("see docs")]
        );
        assert_eq!(parse_title("![logo](a.png) ok"), vec![plain("logo ok")]);
        assert_eq!(text_of(&parse_title("a <i>b</i>")), "a <i>b</i>");
    }

    #[test]
    fn title_backslash_escapes_work() {
        assert_eq!(parse_title(r"\*not italic\*"), vec![plain("*not italic*")]);
    }

    #[test]
    fn title_code_at_the_start_still_works() {
        assert_eq!(
            parse_title("`npm run build` fails"),
            vec![span("npm run build", |s| s.code = true), plain(" fails")]
        );
    }

    fn linked(t: &str, url: &str) -> InlineSpan {
        InlineSpan {
            link: Some(url.to_owned()),
            ..plain(t)
        }
    }

    fn para(t: &str) -> Block {
        Block::Paragraph(vec![plain(t)])
    }

    fn item(checked: Option<bool>, blocks: Vec<Block>) -> ListItem {
        ListItem { checked, blocks }
    }

    #[test]
    fn notes_parse_headings_paragraphs_and_rules() {
        assert_eq!(
            parse_notes("# Plan\n\nfirst line\nsame para\n\n---"),
            vec![
                Block::Heading {
                    level: 1,
                    spans: vec![plain("Plan")]
                },
                para("first line same para"),
                Block::Rule,
            ]
        );
    }

    #[test]
    fn notes_parse_nested_and_task_lists() {
        assert_eq!(
            parse_notes("- a\n  - b\n- [x] done\n- [ ] todo"),
            vec![Block::List {
                start: None,
                items: vec![
                    item(
                        None,
                        vec![
                            para("a"),
                            Block::List {
                                start: None,
                                items: vec![item(None, vec![para("b")])],
                            },
                        ]
                    ),
                    item(Some(true), vec![para("done")]),
                    item(Some(false), vec![para("todo")]),
                ],
            }]
        );
        assert_eq!(
            parse_notes("3. x\n4. y"),
            vec![Block::List {
                start: Some(3),
                items: vec![item(None, vec![para("x")]), item(None, vec![para("y")])],
            }]
        );
    }

    #[test]
    fn notes_parse_code_quotes_and_tables() {
        assert_eq!(
            parse_notes("```\nnpm run build\n```"),
            vec![Block::CodeBlock("npm run build".to_owned())]
        );
        assert_eq!(
            parse_notes("> quoted *x*"),
            vec![Block::Quote(vec![Block::Paragraph(vec![
                plain("quoted "),
                span("x", |s| s.italic = true),
            ])])]
        );
        assert_eq!(
            parse_notes("| a | b |\n|---|---|\n| 1 | 2 |"),
            vec![Block::Table {
                header: vec![vec![plain("a")], vec![plain("b")]],
                rows: vec![vec![vec![plain("1")], vec![plain("2")]]],
            }]
        );
    }

    #[test]
    fn notes_links_keep_only_safe_schemes() {
        let blocks = parse_notes(
            "[ok](https://x.y) [bad](javascript:alert(1)) <mailto:a@b.c> [rel](foo/bar)",
        );
        let [Block::Paragraph(spans)] = blocks.as_slice() else {
            panic!("expected one paragraph: {blocks:?}");
        };
        let link_of = |text: &str| {
            spans
                .iter()
                .find(|s| s.text.contains(text))
                .unwrap_or_else(|| panic!("no span {text:?} in {spans:?}"))
                .link
                .clone()
        };
        assert_eq!(link_of("ok"), Some("https://x.y".to_owned()));
        assert_eq!(link_of("mailto:a@b.c"), Some("mailto:a@b.c".to_owned()));
        assert_eq!(link_of("bad"), None);
        assert_eq!(link_of("rel"), None);
        assert_eq!(spans[0], linked("ok", "https://x.y"));
    }

    #[test]
    fn safe_link_accepts_only_http_https_mailto() {
        for ok in ["https://a", "HTTP://a", "mailto:x@y"] {
            assert_eq!(safe_link(ok).as_deref(), Some(ok), "{ok}");
        }
        for bad in [
            "javascript:x",
            "file:///etc",
            "foo/bar",
            "",
            "ftp://a",
            "héllo://x",
            "é",
        ] {
            assert_eq!(safe_link(bad), None, "{bad}");
        }
    }

    #[test]
    fn notes_render_html_and_images_as_text() {
        let blocks = parse_notes("<b>x</b>");
        let [Block::Paragraph(spans)] = blocks.as_slice() else {
            panic!("expected one paragraph: {blocks:?}");
        };
        assert_eq!(text_of(spans), "<b>x</b>");
        assert_eq!(parse_notes("![alt](a.png)"), vec![para("alt")]);
    }

    #[test]
    fn notes_html_block_has_no_trailing_newlines() {
        assert_eq!(
            parse_notes("<div>\nx\n</div>\n"),
            vec![para("<div>\nx\n</div>")]
        );
        assert_eq!(parse_notes("<br>\n"), vec![para("<br>")]);
    }

    #[test]
    fn notes_hard_break_is_a_newline() {
        assert_eq!(parse_notes("a  \nb"), vec![para("a\nb")]);
    }

    #[test]
    fn notes_survive_pathological_input() {
        let quotes = format!("{}deep", "> ".repeat(200));
        assert_eq!(parse_notes(&quotes).len(), 1);
        let words = "word ".repeat(2_000);
        assert!(matches!(
            parse_notes(&words).as_slice(),
            [Block::Paragraph(_)]
        ));
        let cols = 50;
        let row = |c: &str| format!("|{}|\n", vec![c; cols].join("|"));
        let table = format!("{}{}{}", row("h"), row("---"), row("x"));
        let blocks = parse_notes(&table);
        let [Block::Table { header, rows }] = blocks.as_slice() else {
            panic!("expected one table: {blocks:?}");
        };
        assert_eq!(header.len(), cols);
        assert_eq!(rows.len(), 1);
    }

    #[test]
    fn notes_cap_nesting_depth() {
        let quotes = format!("{}deep", "> ".repeat(100_000));
        let blocks = parse_notes(&quotes);
        assert_eq!(blocks.len(), 1);
        let lists = format!("{}deep", "- ".repeat(100_000));
        assert_eq!(parse_notes(&lists).len(), 1);
    }

    fn paragraph_texts(blocks: &[Block], out: &mut Vec<String>) {
        for block in blocks {
            match block {
                Block::Paragraph(spans) => out.push(text_of(spans)),
                Block::Quote(inner) => paragraph_texts(inner, out),
                Block::List { items, .. } => {
                    for item in items {
                        paragraph_texts(&item.blocks, out);
                    }
                }
                _ => {}
            }
        }
    }

    #[test]
    fn overflowed_list_items_stay_separate_paragraphs() {
        let lines: Vec<String> = (0..40)
            .map(|depth| format!("{}- x{}", "  ".repeat(depth), depth + 1))
            .collect();
        let md = lines.join("\n");
        let mut out = Vec::new();
        paragraph_texts(&parse_notes(&md), &mut out);
        assert!(out.contains(&"x39".to_owned()), "{out:?}");
        assert!(out.contains(&"x40".to_owned()), "{out:?}");
    }
}

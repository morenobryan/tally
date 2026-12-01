//! Inline markdown parsing for task titles and notes.

#![allow(
    dead_code,
    reason = "consumed by the title and notes renderers in later tasks"
)]

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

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

/// Parses a title as inline-only markdown.
///
/// Block syntax (lists, headings, quotes, rules, fences, raw HTML) renders
/// literally; links and images flatten to their text. Adjacent spans with the
/// same style are merged.
pub(crate) fn parse_title(raw: &str) -> Vec<InlineSpan> {
    let mut spans = Vec::new();
    let escaped = escape_block_start(raw);
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    let mut events = Parser::new_ext(&escaped, options).peekable();
    if !matches!(events.peek(), Some(Event::Start(Tag::Paragraph))) {
        push_span(&mut spans, raw, InlineStyle::default(), None);
        return spans;
    }
    let mut style = InlineStyle::default();
    for event in events {
        match event {
            Event::Start(Tag::Strong) => style.bold = true,
            Event::End(TagEnd::Strong) => style.bold = false,
            Event::Start(Tag::Emphasis) => style.italic = true,
            Event::End(TagEnd::Emphasis) => style.italic = false,
            Event::Start(Tag::Strikethrough) => style.strike = true,
            Event::End(TagEnd::Strikethrough) => style.strike = false,
            Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => {
                push_span(&mut spans, &t, style, None);
            }
            Event::Code(t) => {
                let code = InlineStyle {
                    code: true,
                    ..style
                };
                push_span(&mut spans, &t, code, None);
            }
            Event::SoftBreak | Event::HardBreak => push_span(&mut spans, " ", style, None),
            _ => {}
        }
    }
    spans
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
}

//! Styled inline markdown for task titles.

use std::cell::Cell;

use gpui::{
    AnyElement, FontStyle, FontWeight, Hsla, InteractiveText, Rgba, SharedString,
    StrikethroughStyle, StyledText, TextRun, UnderlineStyle, div, font, prelude::*, px,
};

use crate::{
    markdown::{Block, InlineSpan, ListItem, safe_link},
    ui::theme::{MONO, SANS, Theme},
};

/// How a run of title or paragraph text should look before markdown styles apply.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TextLook {
    /// Colour of ordinary text.
    pub(crate) color: Hsla,
    /// Background behind inline code.
    pub(crate) code_background: Hsla,
    /// Colour of links.
    pub(crate) link: Hsla,
    /// Font family of non-code runs.
    pub(crate) family: &'static str,
    /// Strike every run (done/dropped rows keep their existing look).
    pub(crate) struck: bool,
}

impl TextLook {
    /// A look for task titles in `color`, with the theme's code and link tints.
    pub(crate) fn title(theme: Theme, color: Rgba) -> Self {
        Self {
            color: color.into(),
            code_background: theme.hover.into(),
            link: theme.accent.into(),
            family: SANS,
            struck: false,
        }
    }
}

/// Builds one [`TextRun`] per span: look family (MONO for code), bold weight
/// for bold, italic style for italic, a strikethrough when the span or the
/// look is struck, the code background for code, and the link colour plus an
/// underline for links. An empty span list yields `("", vec![])`.
pub(crate) fn inline_runs(spans: &[InlineSpan], look: TextLook) -> (SharedString, Vec<TextRun>) {
    let mut text = String::new();
    let mut runs = Vec::with_capacity(spans.len());
    for span in spans {
        text.push_str(&span.text);
        let mut run_font = font(if span.style.code { MONO } else { look.family });
        if span.style.bold {
            run_font.weight = FontWeight::BOLD;
        }
        if span.style.italic {
            run_font.style = FontStyle::Italic;
        }
        let color = if span.link.is_some() {
            look.link
        } else {
            look.color
        };
        runs.push(TextRun {
            len: span.text.len(),
            font: run_font,
            color,
            background_color: span.style.code.then_some(look.code_background),
            underline: span.link.is_some().then_some(UnderlineStyle {
                color: Some(color),
                thickness: px(1.0),
                wavy: false,
            }),
            strikethrough: (span.style.strike || look.struck).then_some(StrikethroughStyle {
                thickness: px(1.0),
                color: Some(color),
            }),
        });
    }
    (SharedString::from(text), runs)
}

/// `StyledText::new(text).with_runs(runs)` from [`inline_runs`].
pub(crate) fn styled_inline(spans: &[InlineSpan], look: TextLook) -> StyledText {
    let (text, runs) = inline_runs(spans, look);
    StyledText::new(text).with_runs(runs)
}

/// Renders parsed notes. Link spans are clickable through [`InteractiveText`];
/// a click calls `cx.open_url(url)` and stops propagation, so the enclosing
/// box's click-to-edit does not also fire. `id` namespaces the element ids.
pub(crate) fn notes_view(id: &'static str, blocks: &[Block], theme: Theme) -> AnyElement {
    let renderer = NotesRenderer {
        id,
        theme,
        next: Cell::new(0),
    };
    renderer.blocks(blocks, theme.text.into())
}

/// Heading sizes for levels 1 to 3; deeper levels keep the body size.
const HEADING_SIZES: [f32; 3] = [20.0, 18.0, 16.5];

struct NotesRenderer {
    id: &'static str,
    theme: Theme,
    next: Cell<usize>,
}

impl NotesRenderer {
    /// A fresh element id, unique within this render.
    fn next_id(&self) -> (&'static str, usize) {
        let index = self.next.get();
        self.next.set(index + 1);
        (self.id, index)
    }

    fn look(&self, color: Hsla) -> TextLook {
        TextLook {
            color,
            ..TextLook::title(self.theme, self.theme.text)
        }
    }

    fn blocks(&self, blocks: &[Block], color: Hsla) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(blocks.iter().map(|block| self.block(block, color)))
            .into_any_element()
    }

    fn block(&self, block: &Block, color: Hsla) -> AnyElement {
        let theme = self.theme;
        match block {
            Block::Paragraph(spans) => self.inline(spans, color),
            Block::Heading { level, spans } => {
                let bold: Vec<InlineSpan> = spans
                    .iter()
                    .map(|span| {
                        let mut span = span.clone();
                        span.style.bold = true;
                        span
                    })
                    .collect();
                let size = HEADING_SIZES.get(usize::from(*level) - 1).copied();
                div()
                    .when_some(size, |this, size| this.text_size(px(size)))
                    .child(self.inline(&bold, color))
                    .into_any_element()
            }
            Block::CodeBlock(code) => div()
                .id(self.next_id())
                .overflow_x_scroll()
                .rounded(px(4.0))
                .bg(theme.hover)
                .px(px(8.0))
                .py(px(6.0))
                .font_family(MONO)
                .text_size(px(12.5))
                .text_color(color)
                .whitespace_nowrap()
                .child(code.clone())
                .into_any_element(),
            Block::Quote(inner) => div()
                .border_l_2()
                .border_color(theme.border)
                .pl(px(10.0))
                .child(self.blocks(inner, theme.muted.into()))
                .into_any_element(),
            Block::List { start, items } => div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .children(
                    items
                        .iter()
                        .enumerate()
                        .map(|(index, item)| self.list_item(*start, index, item, color)),
                )
                .into_any_element(),
            Block::Table { header, rows } => div()
                .flex()
                .flex_col()
                .rounded(px(4.0))
                .border_1()
                .border_color(theme.border)
                .child(self.table_row(header, true, color))
                .children(rows.iter().map(|row| self.table_row(row, false, color)))
                .into_any_element(),
            Block::Rule => div()
                .h(px(1.0))
                .my(px(4.0))
                .bg(theme.border)
                .into_any_element(),
        }
    }

    fn list_item(
        &self,
        start: Option<u64>,
        index: usize,
        item: &ListItem,
        color: Hsla,
    ) -> AnyElement {
        let marker = match (item.checked, start) {
            (Some(true), _) => "\u{2611}".to_owned(),
            (Some(false), _) => "\u{2610}".to_owned(),
            (None, Some(start)) => format!("{}.", start.saturating_add(index as u64)),
            (None, None) => "\u{2022}".to_owned(),
        };
        div()
            .flex()
            .flex_row()
            .gap(px(6.0))
            .pl(px(6.0))
            .child(
                div()
                    .flex_shrink_0()
                    .min_w(px(16.0))
                    .text_color(self.theme.muted)
                    .child(marker),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.blocks(&item.blocks, color)),
            )
            .into_any_element()
    }

    fn table_row(&self, cells: &[Vec<InlineSpan>], header: bool, color: Hsla) -> AnyElement {
        div()
            .flex()
            .flex_row()
            .when(header, |this| {
                this.bg(self.theme.hover)
                    .border_b_1()
                    .border_color(self.theme.border)
            })
            .children(cells.iter().enumerate().map(|(index, cell)| {
                let spans: Vec<InlineSpan> = cell
                    .iter()
                    .map(|span| {
                        let mut span = span.clone();
                        span.style.bold |= header;
                        span
                    })
                    .collect();
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(8.0))
                    .py(px(4.0))
                    .when(index > 0, |this| {
                        this.border_l_1().border_color(self.theme.border)
                    })
                    .child(self.inline(&spans, color))
            }))
            .into_any_element()
    }

    /// Styled text, clickable over its link spans.
    fn inline(&self, spans: &[InlineSpan], color: Hsla) -> AnyElement {
        let (ranges, urls) = link_targets(spans);
        let styled = styled_inline(spans, self.look(color));
        if urls.is_empty() {
            return styled.into_any_element();
        }
        InteractiveText::new(self.next_id(), styled)
            .on_click(ranges, move |index, _, cx| {
                if let Some(url) = urls.get(index).and_then(|url| safe_link(url)) {
                    cx.open_url(&url);
                    cx.stop_propagation();
                }
            })
            .into_any_element()
    }
}

/// Byte ranges (into the text [`inline_runs`] builds) and targets of the link spans.
fn link_targets(spans: &[InlineSpan]) -> (Vec<std::ops::Range<usize>>, Vec<String>) {
    let mut offset = 0;
    let mut ranges = Vec::new();
    let mut urls = Vec::new();
    for span in spans {
        let end = offset + span.text.len();
        if let Some(url) = &span.link {
            ranges.push(offset..end);
            urls.push(url.clone());
        }
        offset = end;
    }
    (ranges, urls)
}

#[cfg(test)]
mod tests {
    use gpui::{FontWeight, hsla};

    use super::{TextLook, inline_runs};
    use crate::{
        markdown::parse_title,
        ui::theme::{MONO, SANS, SERIF},
    };

    fn look(struck: bool) -> TextLook {
        TextLook {
            color: hsla(0.0, 0.0, 0.1, 1.0),
            code_background: hsla(0.5, 0.2, 0.9, 1.0),
            link: hsla(0.6, 0.8, 0.5, 1.0),
            family: SANS,
            struck,
        }
    }

    #[test]
    fn inline_runs_cover_the_text_on_char_boundaries() {
        let spans = parse_title("café **🎉 done** 日本 `x`");
        let (text, runs) = inline_runs(&spans, look(false));
        assert_eq!(runs.iter().map(|run| run.len).sum::<usize>(), text.len());
        let mut offset = 0;
        for run in &runs {
            offset += run.len;
            assert!(text.is_char_boundary(offset), "offset {offset}");
        }
    }

    #[test]
    fn inline_runs_style_bold_code_and_strike() {
        let look = look(false);
        let spans = parse_title("**a** `b` ~~c~~");
        let (text, runs) = inline_runs(&spans, look);
        let run_for = |needle: &str| {
            let mut offset = 0;
            for run in &runs {
                if text[offset..offset + run.len].contains(needle) {
                    return run.clone();
                }
                offset += run.len;
            }
            panic!("no run for {needle}");
        };
        assert_eq!(run_for("a").font.weight, FontWeight::BOLD);
        let code = run_for("b");
        assert_eq!(code.font.family.as_ref(), MONO);
        assert_eq!(code.background_color, Some(look.code_background));
        assert!(run_for("c").strikethrough.is_some());
        assert!(run_for("a").strikethrough.is_none());
    }

    #[test]
    fn inline_runs_use_the_look_family() {
        let spans = parse_title("plain `code`");
        let (_, runs) = inline_runs(
            &spans,
            TextLook {
                family: SERIF,
                ..look(false)
            },
        );
        assert_eq!(runs[0].font.family.as_ref(), SERIF);
        assert_eq!(runs[1].font.family.as_ref(), MONO);
    }

    #[test]
    fn struck_look_strikes_every_run() {
        let spans = parse_title("plain **bold** `code`");
        let (_, runs) = inline_runs(&spans, look(true));
        assert_eq!(runs.len(), 4);
        assert!(runs.iter().all(|run| run.strikethrough.is_some()));
    }

    #[test]
    fn link_targets_follow_the_run_offsets() {
        let spans = crate::markdown::parse_notes("ab [é](https://x.test) cd [f](mailto:a@b.c)");
        let [crate::markdown::Block::Paragraph(spans)] = spans.as_slice() else {
            panic!("one paragraph");
        };
        let (text, _) = inline_runs(spans, look(false));
        let (ranges, urls) = super::link_targets(spans);
        assert_eq!(urls, ["https://x.test", "mailto:a@b.c"]);
        assert_eq!(&text[ranges[0].clone()], "é");
        assert_eq!(&text[ranges[1].clone()], "f");
    }

    #[test]
    fn empty_spans_yield_nothing() {
        let (text, runs) = inline_runs(&[], look(false));
        assert!(text.is_empty() && runs.is_empty());
    }
}

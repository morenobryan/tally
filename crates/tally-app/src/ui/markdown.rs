//! Styled inline markdown for task titles.

use gpui::{
    FontStyle, FontWeight, Hsla, Rgba, SharedString, StrikethroughStyle, StyledText, TextRun,
    UnderlineStyle, font, px,
};

use crate::{
    markdown::InlineSpan,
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
    fn empty_spans_yield_nothing() {
        let (text, runs) = inline_runs(&[], look(false));
        assert!(text.is_empty() && runs.is_empty());
    }
}

//! The pill drawn under the pointer while a task is dragged.

use gpui::{Context, IntoElement, ParentElement, Render, Styled, Window, div, px};

use crate::markdown::InlineSpan;
use crate::ui::markdown::{TextLook, styled_inline};
use crate::ui::theme::Theme;

/// A one-line, truncated copy of the dragged task's title.
pub(crate) struct DragPreview {
    /// The dragged task's title, pre-parsed.
    pub(crate) title_spans: Vec<InlineSpan>,
    /// Palette for the pill.
    pub(crate) theme: Theme,
}

impl Render for DragPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        let theme = self.theme;
        div()
            .max_w(px(320.0))
            .px(px(12.0))
            .py(px(6.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .text_size(px(13.0))
            .text_color(theme.text)
            .truncate()
            .child(styled_inline(
                &self.title_spans,
                TextLook::title(theme, theme.text),
            ))
    }
}

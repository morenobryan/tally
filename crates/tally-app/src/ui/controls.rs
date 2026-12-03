//! Small shared button controls used by the management and details modals.

use gpui::{App, ClickEvent, IntoElement, Window, div, prelude::*, px};

use crate::ui::theme::Theme;

/// A quiet, borderless text button.
pub(crate) fn quiet_button(
    theme: Theme,
    id: &'static str,
    label: &'static str,
    action: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(5.0))
        .text_size(px(12.0))
        .text_color(theme.muted)
        .cursor_pointer()
        .hover(move |this| this.bg(theme.hover).text_color(theme.text))
        .active(move |this| this.bg(theme.pressed))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| action(cx))
        .child(label)
}

/// The primary, filled text button.
pub(crate) fn primary_button(
    theme: Theme,
    id: &'static str,
    label: &'static str,
    action: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(12.0))
        .py(px(5.0))
        .rounded(px(5.0))
        .text_size(px(12.0))
        .text_color(theme.background)
        .bg(theme.text)
        .shadow(theme.raised_shadow())
        .cursor_pointer()
        .opacity(0.94)
        .hover(move |this| this.opacity(1.0))
        .active(move |this| this.opacity(0.85))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| action(cx))
        .child(label)
}

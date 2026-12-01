//! Placeholder focus screen. Task 3 replaces this with the real view.

use gpui::{IntoElement, ParentElement, Styled, div, prelude::*};

use crate::ui::theme::Theme;
use crate::view_model::FocusViewModel;

/// Renders the focus placeholder.
pub(crate) fn focus_screen(theme: Theme, _focus: &FocusViewModel) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .size_full()
        .items_center()
        .justify_center()
        .gap_2()
        .child(div().text_xl().child("Focus"))
        .child(div().text_sm().text_color(theme.muted).child("esc list"))
}

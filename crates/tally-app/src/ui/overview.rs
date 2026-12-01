//! Placeholder overview screen. Task 4 replaces this with the real view.

use gpui::{IntoElement, ParentElement, Styled, div, prelude::*};

use crate::ui::theme::Theme;
use crate::view_model::OverviewViewModel;

/// Renders the overview placeholder.
pub(crate) fn overview_screen(theme: Theme, _overview: &OverviewViewModel) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .size_full()
        .items_center()
        .justify_center()
        .gap_2()
        .child(div().text_xl().child("Overview"))
        .child(div().text_sm().text_color(theme.muted).child("esc list"))
}

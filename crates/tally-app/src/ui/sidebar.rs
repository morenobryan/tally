//! The sidebar: fixed views and live projects, each with an open-task count.
//!
//! Only project rows narrow the list in v1; Inbox and Today report their
//! counts and return to the unfiltered list. The rows are small and rebuilt
//! from the view model's cache on refresh, never during a frame.

use gpui::{App, ClickEvent, Entity, ParentElement, Stateful, Styled, Window, div, prelude::*, px};
use tally_core::ProjectId;

use super::task_list::TaskListView;
use super::theme::Theme;
use crate::view_model::{SidebarItem, SidebarKind};

/// Width of the sidebar, in points.
const SIDEBAR_WIDTH: f32 = 190.0;
/// Height of every sidebar row, in points.
const ROW_HEIGHT: f32 = 28.0;

/// Renders the sidebar from the cached rows.
pub(crate) fn sidebar(
    theme: Theme,
    items: &[SidebarItem],
    selected: Option<ProjectId>,
    entity: &Entity<TaskListView>,
) -> Stateful<gpui::Div> {
    let rows: Vec<_> = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let active = match item.kind {
                SidebarKind::Project(id) => selected == Some(id),
                SidebarKind::All => selected.is_none(),
                SidebarKind::Inbox | SidebarKind::Today => false,
            };
            sidebar_row(theme, item, index, active, entity)
        })
        .collect();
    div()
        .id("tally-sidebar")
        .flex()
        .flex_col()
        .w(px(SIDEBAR_WIDTH))
        .h_full()
        .flex_shrink_0()
        .border_r_1()
        .border_color(theme.border)
        .bg(theme.panel)
        .py_2()
        .overflow_y_scroll()
        .children(rows)
}

/// Renders one sidebar row. Clicking it changes the project filter.
fn sidebar_row(
    theme: Theme,
    item: &SidebarItem,
    index: usize,
    active: bool,
    entity: &Entity<TaskListView>,
) -> Stateful<gpui::Div> {
    let kind = item.kind;
    let label = item.label.clone();
    let count = item.count;
    let entity = entity.clone();
    div()
        .id(("sidebar-row", index))
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .h(px(ROW_HEIGHT))
        .mx_2()
        .px_3()
        .cursor_pointer()
        .when(active, |this| this.bg(theme.selected))
        .when(!active, |this| this.hover(move |this| this.bg(theme.hover)))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            entity.update(cx, |this, cx| this.select_sidebar(kind, cx));
        })
        .child(div().text_sm().truncate().child(label))
        .child(
            div()
                .text_sm()
                .text_color(theme.muted)
                .child(count.to_string()),
        )
}

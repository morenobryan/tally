//! The sidebar: fixed views and live projects, each with an open-task count.
//!
//! Every row chooses a [`ViewFilter`], so Inbox, Today, All, and each project
//! all narrow the list for real. Rows are small and rebuilt from the view
//! model's cache on refresh, never during a frame.
//!
//! The sidebar paints to the window's top edge; its first 40 points are empty
//! so the traffic lights land on paper rather than on a control.

use gpui::{
    App, ClickEvent, Entity, FontWeight, ParentElement, Stateful, Styled, Window, div, prelude::*,
    px,
};

use super::task_list::TaskListView;
use super::theme::{SIDEBAR_TOP, SIDEBAR_WIDTH, Theme};
use crate::app::AppMode;
use crate::view_model::{SidebarItem, SidebarKind, ViewFilter};

/// Height of every sidebar row, in points.
const ROW_HEIGHT: f32 = 30.0;

/// Renders the sidebar from the cached rows.
pub(crate) fn sidebar(
    theme: Theme,
    items: &[SidebarItem],
    filter: ViewFilter,
    mode: AppMode,
    entity: &Entity<TaskListView>,
) -> Stateful<gpui::Div> {
    let mut fixed_rows = Vec::new();
    let mut project_rows = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let active = (mode == AppMode::List && item.kind.filter() == Some(filter))
            || (mode == AppMode::Waiting && item.kind == SidebarKind::Waiting);
        let row = sidebar_row(theme, item, index, active, entity);
        if matches!(item.kind, SidebarKind::Project(_)) {
            project_rows.push(row);
        } else {
            fixed_rows.push(row);
        }
    }
    div()
        .id("tally-sidebar")
        .flex()
        .flex_col()
        .w(px(SIDEBAR_WIDTH))
        .h_full()
        .flex_shrink_0()
        .bg(theme.panel)
        .pt(px(SIDEBAR_TOP))
        .pb(px(12.0))
        .overflow_y_scroll()
        .child(
            div()
                .font_family(super::theme::SERIF)
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.muted)
                .px(px(18.0))
                .pb(px(14.0))
                .child("Tally"),
        )
        .child(day_row(theme, mode, entity))
        .children(fixed_rows)
        .child(projects_heading(theme, entity, mode))
        .children(project_rows)
}

/// The fixed Day row above the list filters. Clicking it opens `⌘2`.
fn day_row(theme: Theme, mode: AppMode, entity: &Entity<TaskListView>) -> Stateful<gpui::Div> {
    let active = mode == AppMode::Day;
    let entity = entity.clone();
    div()
        .id("sidebar-day")
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .h(px(ROW_HEIGHT))
        .mx(px(8.0))
        .pl(px(8.0))
        .pr(px(10.0))
        .rounded(px(5.0))
        .cursor_pointer()
        .when(active, |this| this.bg(theme.selected))
        .when(!active, |this| this.hover(move |this| this.bg(theme.hover)))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            entity.update(cx, TaskListView::open_day);
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .w(px(2.0))
                        .h(px(14.0))
                        .rounded_full()
                        .when(active, |this| this.bg(theme.accent)),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(if active {
                            theme.selected_text
                        } else {
                            theme.text
                        })
                        .child("Day"),
                ),
        )
        .child(
            div()
                .text_size(px(10.5))
                .text_color(theme.faint)
                .child("⌘2"),
        )
}

/// The heading above the project rows, with create and people entry points.
///
/// The management modal only renders in list mode, so its entry points are
/// hidden in Day and Triage rather than opening a panel nobody can see.
fn projects_heading(
    theme: Theme,
    entity: &Entity<TaskListView>,
    mode: AppMode,
) -> impl IntoElement {
    let mut heading = div()
        .flex()
        .items_center()
        .justify_between()
        .px(px(18.0))
        .pt(px(22.0))
        .pb(px(6.0))
        .child(
            div()
                .text_size(px(9.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.faint)
                .child("PROJECTS"),
        );
    if mode == AppMode::List {
        let projects_entity = entity.clone();
        let people_entity = entity.clone();
        heading = heading.child(
            div()
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(sidebar_action(
                    theme,
                    "sidebar-add-project",
                    "+",
                    move |cx| {
                        projects_entity.update(cx, TaskListView::open_projects);
                    },
                ))
                .child(sidebar_action(
                    theme,
                    "sidebar-people",
                    "People",
                    move |cx| {
                        people_entity.update(cx, TaskListView::open_people);
                    },
                )),
        );
    }
    heading
}

fn sidebar_action(
    theme: Theme,
    id: &'static str,
    label: &'static str,
    action: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(5.0))
        .py(px(1.0))
        .rounded(px(4.0))
        .text_size(px(10.0))
        .text_color(theme.muted)
        .cursor_pointer()
        .hover(move |this| this.bg(theme.hover).text_color(theme.text))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| action(cx))
        .child(label)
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
    let due = item.due;
    let entity = entity.clone();
    div()
        .id(("sidebar-row", index))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .h(px(ROW_HEIGHT))
        .mx(px(8.0))
        .pl(px(8.0))
        .pr(px(10.0))
        .rounded(px(5.0))
        .cursor_pointer()
        .when(active, |this| this.bg(theme.selected))
        .when(!active, |this| this.hover(move |this| this.bg(theme.hover)))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            entity.update(cx, |this, cx| this.select_sidebar(kind, cx));
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .min_w_0()
                .child(
                    div()
                        .w(px(2.0))
                        .h(px(14.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .when(active, |this| this.bg(theme.accent)),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(if active {
                            theme.selected_text
                        } else {
                            theme.text
                        })
                        .child(label),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .flex_shrink_0()
                .when(due > 0, |this| {
                    this.child(
                        div()
                            .text_size(px(10.0))
                            .text_color(theme.danger)
                            .child(format!("{due} due")),
                    )
                })
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(if active {
                            theme.selected_text
                        } else {
                            theme.faint
                        })
                        .child(count.to_string()),
                ),
        )
}

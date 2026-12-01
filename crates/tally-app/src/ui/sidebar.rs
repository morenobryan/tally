//! The sidebar: fixed views and live projects, each with an open-task count.
//!
//! Every row chooses a [`ViewFilter`], so Inbox, Today, All, and each project
//! all narrow the list for real. Rows are small and rebuilt from the view
//! model's cache on refresh, never during a frame.

use super::task_list::TaskListView;
use super::theme::Theme;
use crate::app::AppMode;
use crate::view_model::{SidebarItem, SidebarKind, ViewFilter};
use gpui::{App, ClickEvent, Entity, ParentElement, Stateful, Styled, Window, div, prelude::*, px};

/// Width of the sidebar, in points.
const SIDEBAR_WIDTH: f32 = 190.0;
/// Height of every sidebar row, in points.
const ROW_HEIGHT: f32 = 28.0;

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
        let active = (mode == AppMode::List && item.kind.filter() == filter)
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
        .border_r_1()
        .border_color(theme.border)
        .bg(theme.panel)
        .py_2()
        .overflow_y_scroll()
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
        .gap_2()
        .h(px(ROW_HEIGHT))
        .mx_2()
        .px_3()
        .cursor_pointer()
        .when(active, |this| this.bg(theme.selected))
        .when(!active, |this| this.hover(move |this| this.bg(theme.hover)))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            entity.update(cx, TaskListView::open_day);
        })
        .child(div().text_sm().child("Day"))
        .child(div().text_sm().text_color(theme.muted).child("⌘2"))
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
        .px_3()
        .pt_2()
        .pb_1()
        .child(div().text_sm().text_color(theme.muted).child("Projects"));
    if mode == AppMode::List {
        let projects_entity = entity.clone();
        let people_entity = entity.clone();
        heading = heading.child(
            div()
                .flex()
                .items_center()
                .gap_1()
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
        .px_1()
        .py_1()
        .text_sm()
        .rounded_sm()
        .cursor_pointer()
        .hover(move |this| this.bg(theme.hover))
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
                .flex()
                .items_center()
                .gap_1()
                .when(item.due > 0, |this| {
                    this.child(
                        div()
                            .text_xs()
                            .px_1()
                            .rounded_sm()
                            .bg(theme.danger_background)
                            .text_color(theme.danger)
                            .child(format!("{} due", item.due)),
                    )
                })
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted)
                        .child(count.to_string()),
                ),
        )
}

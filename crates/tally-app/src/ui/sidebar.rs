//! The sidebar: folders, projects, fixed views, and their counts.
//!
//! Rows come from the view model's cache; the UI only turns them into widgets.
//! The wordmark sits in the 36 pt title strip beside the traffic lights, and
//! the folder tree runs beneath it.

use gpui::{
    App, ClickEvent, Entity, FontWeight, MouseButton, ParentElement, Stateful, Styled, Window, div,
    prelude::*, px,
};

use super::icons::icon;
use super::task_list::TaskListView;
use super::theme::{TITLE_STRIP, Theme};
use crate::app::AppMode;
use crate::drag::{DraggedTask, drop_target};
use crate::i18n::{t, tf};
use crate::view_model::{SidebarItem, SidebarKind, ViewFilter};

/// Height of every sidebar row, in points.
const ROW_HEIGHT: f32 = 30.0;
/// Extra indent per tree level, in points.
const INDENT: f32 = 14.0;

/// Renders the sidebar from the cached rows.
pub(crate) fn sidebar(
    theme: Theme,
    items: &[SidebarItem],
    filter: ViewFilter,
    mode: AppMode,
    width: f32,
    dragging: bool,
    entity: &Entity<TaskListView>,
) -> Stateful<gpui::Div> {
    let mut tree = Vec::new();
    let fixed = items
        .iter()
        .take_while(|item| {
            matches!(
                item.kind,
                SidebarKind::Inbox | SidebarKind::Today | SidebarKind::Waiting | SidebarKind::All
            )
        })
        .count();
    for (index, item) in items.iter().enumerate() {
        if index == fixed {
            tree.push(
                div()
                    .h(px(1.0))
                    .mx(px(16.0))
                    .mt(px(8.0))
                    .mb(px(10.0))
                    .bg(theme.border)
                    .when(dragging, |this| this.opacity(0.35))
                    .into_any_element(),
            );
        }
        let active = mode == AppMode::List && item.kind.filter() == Some(filter);
        let waiting = mode == AppMode::Waiting && item.kind == SidebarKind::Waiting;
        tree.push(
            sidebar_row(theme, item, index, active || waiting, dragging, entity).into_any_element(),
        );
    }
    div()
        .id("tally-sidebar")
        .flex()
        .flex_col()
        .w(px(width))
        .max_w(gpui::relative(0.55))
        .h_full()
        .flex_shrink_0()
        .bg(if dragging {
            theme.panel.blend(gpui::rgba(0x00_00_00_66))
        } else {
            theme.panel
        })
        .border_r_1()
        .border_color(theme.border)
        .shadow(theme.sidebar_shadow())
        .pb(px(12.0))
        .overflow_y_scroll()
        .child(
            div().relative().h(px(TITLE_STRIP)).flex_shrink_0().child(
                div()
                    .absolute()
                    .when(dragging, |this| this.opacity(0.35))
                    .top(px(14.0))
                    .left(px(88.0))
                    .h(px(12.0))
                    .flex()
                    .items_center()
                    .font_family(super::theme::WORDMARK)
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text)
                    .child("Tally"),
            ),
        )
        .child(day_row(theme, mode, dragging, entity))
        .children(tree)
        .child(
            div()
                .when(dragging, |this| this.opacity(0.35))
                .child(actions(theme, entity)),
        )
}

/// The Day screen row, above the list filters.
fn day_row(
    theme: Theme,
    mode: AppMode,
    dragging: bool,
    entity: &Entity<TaskListView>,
) -> Stateful<gpui::Div> {
    let active = mode == AppMode::Day;
    let entity = entity.clone();
    div()
        .id("sidebar-day")
        .when(dragging, |this| this.opacity(0.35))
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
        .when(!active, |this| {
            this.hover(move |this| this.bg(theme.hover))
                .active(move |this| this.bg(theme.pressed))
        })
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            entity.update(cx, TaskListView::open_day);
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(7.0))
                .child(
                    div()
                        .w(px(2.0))
                        .h(px(14.0))
                        .rounded_full()
                        .when(active, |this| this.bg(theme.accent)),
                )
                .when_some(Some("tabler:calendar".to_owned()), |this, stored| {
                    this.child(icon(
                        &stored,
                        14.0,
                        if active {
                            theme.selected_text
                        } else {
                            theme.muted
                        },
                    ))
                })
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(if active {
                            theme.selected_text
                        } else {
                            theme.text
                        })
                        .child(t("Day")),
                ),
        )
        .child(
            div()
                .text_size(px(10.5))
                .text_color(theme.faint)
                .child("⌘2"),
        )
}

/// The permanent creation row, so the management panel is always reachable.
fn actions(theme: Theme, entity: &Entity<TaskListView>) -> impl IntoElement {
    let projects = entity.clone();
    let folders = entity.clone();
    let people = entity.clone();
    div()
        .flex()
        .items_center()
        .gap(px(2.0))
        .px(px(8.0))
        .pt(px(14.0))
        .child(action(
            theme,
            "sidebar-add-project",
            t("+ Project"),
            move |cx| projects.update(cx, TaskListView::open_projects),
        ))
        .child(action(
            theme,
            "sidebar-add-folder",
            t("+ Folder"),
            move |cx| {
                folders.update(cx, TaskListView::open_folders);
            },
        ))
        .child(action(theme, "sidebar-people", t("People"), move |cx| {
            people.update(cx, TaskListView::open_people);
        }))
}

fn action(
    theme: Theme,
    id: &'static str,
    label: &'static str,
    action: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(6.0))
        .py(px(3.0))
        .rounded(px(4.0))
        .text_size(px(10.5))
        .text_color(theme.muted)
        .cursor_pointer()
        .hover(move |this| this.bg(theme.hover).text_color(theme.text))
        .active(move |this| this.bg(theme.pressed))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| action(cx))
        .child(label)
}

/// Renders one row: a folder heading, a project, or a fixed view.
#[allow(
    clippy::too_many_lines,
    reason = "one row builder keeps folder, heading, and project styles visibly aligned"
)]
fn sidebar_row(
    theme: Theme,
    item: &SidebarItem,
    index: usize,
    active: bool,
    dragging: bool,
    entity: &Entity<TaskListView>,
) -> Stateful<gpui::Div> {
    if item.kind == SidebarKind::Heading {
        return div()
            .id(("sidebar-heading", index))
            .when(dragging, |this| this.opacity(0.35))
            .px(px(18.0))
            .pt(px(18.0))
            .pb(px(5.0))
            .text_size(px(9.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.faint)
            .child(item.label.to_uppercase());
    }

    let kind = item.kind;
    let label = item.label.clone();
    let count = item.count;
    let due = item.due;
    let icon_ref = item.icon.clone();
    let depth = item.depth;
    let folder = matches!(kind, SidebarKind::Folder(_));
    let collapsed = item.collapsed;
    let entity = entity.clone();
    let text_color = if active {
        theme.selected_text
    } else {
        theme.text
    };
    let glyph_color = if active {
        theme.selected_text
    } else {
        theme.muted
    };
    let tint = item
        .color
        .as_deref()
        .and_then(super::theme::parse_hex)
        .unwrap_or(glyph_color);
    let dot = item
        .color
        .as_deref()
        .and_then(super::theme::parse_hex)
        .filter(|_| item.icon.is_none());

    div()
        .id(("sidebar-row", index))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .h(px(ROW_HEIGHT))
        .mx(px(8.0))
        .pl(px(f32::from(depth).mul_add(INDENT, 8.0)))
        .pr(px(10.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(gpui::transparent_black())
        .when(dragging && drop_target(kind).is_none(), |this| {
            this.opacity(0.35)
        })
        .when(dragging && drop_target(kind).is_some(), |this| {
            this.bg(if active { theme.selected } else { theme.panel })
                .border_color(theme.border)
        })
        .cursor_pointer()
        .when(active, |this| this.bg(theme.selected))
        .when(!active, |this| {
            this.hover(move |this| this.bg(theme.hover))
                .active(move |this| this.bg(theme.pressed))
        })
        .on_click({
            let click_entity = entity.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                click_entity.update(cx, |this, cx| this.select_sidebar(kind, cx));
            }
        })
        .when_some(drop_target(kind), |this, target| {
            let drop_entity = entity.clone();
            this.drag_over::<DraggedTask>(move |style, _, _, _| {
                style.bg(theme.selected).border_color(theme.accent)
            })
            .on_drop::<DraggedTask>(move |dragged, _: &mut Window, cx: &mut App| {
                drop_entity.update(cx, |this, cx| this.drop_task(dragged, target, cx));
            })
        })
        .when(matches!(kind, SidebarKind::Project(_)), |this| {
            let menu_entity = entity.clone();
            this.on_mouse_down(
                MouseButton::Right,
                move |event: &gpui::MouseDownEvent, _: &mut Window, cx: &mut App| {
                    if let SidebarKind::Project(project) = kind {
                        menu_entity.update(cx, |this, cx| {
                            this.open_project_menu(project, event.position, cx);
                        });
                    }
                },
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(7.0))
                .min_w_0()
                .child(
                    div()
                        .w(px(2.0))
                        .h(px(14.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .when(active, |this| this.bg(theme.accent)),
                )
                .when(folder, |this| {
                    this.child(
                        div()
                            .w(px(10.0))
                            .flex_shrink_0()
                            .text_size(px(9.0))
                            .text_color(theme.faint)
                            .child(if collapsed { "▸" } else { "▾" }),
                    )
                })
                .when_some(icon_ref, |this, stored| {
                    this.child(icon(&stored, 14.0, tint))
                })
                .when_some(dot, |this, color| {
                    this.child(div().size(px(6.0)).rounded_full().bg(color))
                })
                .child(
                    div()
                        .truncate()
                        .text_size(if matches!(kind, SidebarKind::Project(_)) {
                            px(13.5)
                        } else {
                            px(12.5)
                        })
                        .when(matches!(kind, SidebarKind::Project(_)), |this| {
                            this.font_weight(FontWeight::SEMIBOLD)
                        })
                        .text_color(text_color)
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
                            .child(tf("{} due", &[&due])),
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

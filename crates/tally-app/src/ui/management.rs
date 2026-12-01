//! The project, section, and people modal.
//!
//! The panel is deliberately small: one input, two tabs, and a project
//! confirmation. All decisions live in
//! [`ManagementViewModel`](crate::view_model::ManagementViewModel); this file
//! only turns them into widgets.

use gpui::{
    AnyElement, App, ClickEvent, Entity, IntoElement, ParentElement, Styled, Window, div,
    prelude::*, px, rgba,
};
use tally_core::{Controller, ProjectId, TaskSink};

use crate::ui::task_list::TaskListView;
use crate::ui::theme::{Theme, label, section_title};
use crate::view_model::{ManagementMode, ManagementViewModel};

/// Renders the modal over the list, or an archive confirmation.
pub(crate) fn management_modal<S: TaskSink>(
    theme: Theme,
    management: &ManagementViewModel,
    controller: &Controller<S>,
    entity: &Entity<TaskListView>,
) -> impl IntoElement {
    let body = management.confirm.map_or_else(
        || create_body(theme, management, controller, entity).into_any_element(),
        |confirm| {
            confirm_body(
                theme,
                confirm.project,
                controller,
                entity,
                management.error(),
            )
            .into_any_element()
        },
    );
    div()
        .id("management-overlay")
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x00_00_00_aa))
        .child(
            div()
                .w(px(440.0))
                .max_h(px(600.0))
                .flex()
                .flex_col()
                .gap(px(18.0))
                .p(px(24.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(theme.border)
                .bg(theme.surface)
                .text_color(theme.text)
                .child(body),
        )
}

fn create_body<S: TaskSink>(
    theme: Theme,
    management: &ManagementViewModel,
    controller: &Controller<S>,
    entity: &Entity<TaskListView>,
) -> impl IntoElement {
    let target = management.target();
    let title = match management.mode {
        ManagementMode::People => "New person".to_owned(),
        ManagementMode::Projects => target
            .and_then(|id| project_name(controller, id))
            .map_or_else(
                || "New project".to_owned(),
                |name| format!("New section in {name}"),
            ),
        ManagementMode::Closed => "Closed".to_owned(),
    };
    let input = if management.input.is_empty() {
        div()
            .text_size(px(13.0))
            .text_color(theme.faint)
            .child("Type a name, then press ↵")
            .into_any_element()
    } else {
        div()
            .text_size(px(13.0))
            .child(format!("{}▌", management.input))
            .into_any_element()
    };
    let (list_title, list) = name_list(management.mode, target, controller);

    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(tabs(theme, management.mode, entity))
        .child(section_title(theme, title))
        .child(
            div()
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(theme.accent)
                .bg(theme.background)
                .child(input),
        );
    if let Some(message) = management.error() {
        body = body.child(error_banner(theme, message));
    }
    // Only the name list scrolls. The tabs, input, error, and action row stay
    // outside this bounded region so they remain reachable at any list length.
    body.child(
        div()
            .id("management-name-list")
            .flex()
            .flex_col()
            .gap(px(2.0))
            .min_h_0()
            .max_h(px(260.0))
            .overflow_y_scroll()
            .child(label(theme, list_title))
            .children(name_rows(theme, &list)),
    )
    .child(create_actions(theme, entity))
}

fn tabs(theme: Theme, mode: ManagementMode, entity: &Entity<TaskListView>) -> impl IntoElement {
    let projects_entity = entity.clone();
    let people_entity = entity.clone();
    let projects_active = mode == ManagementMode::Projects;
    div()
        .flex()
        .items_center()
        .gap(px(14.0))
        .child(tab(
            theme,
            "management-tab-projects",
            "Projects",
            projects_active,
            move |cx| projects_entity.update(cx, TaskListView::open_projects),
        ))
        .child(tab(
            theme,
            "management-tab-people",
            "People",
            !projects_active,
            move |cx| people_entity.update(cx, TaskListView::open_people),
        ))
}

fn name_list<S: TaskSink>(
    mode: ManagementMode,
    target: Option<ProjectId>,
    controller: &Controller<S>,
) -> (&'static str, Vec<String>) {
    match mode {
        ManagementMode::People => (
            "People",
            controller
                .persons()
                .into_iter()
                .map(|person| {
                    person.handle.as_ref().map_or_else(
                        || person.name.clone(),
                        |handle| format!("{} ({handle})", person.name),
                    )
                })
                .collect(),
        ),
        ManagementMode::Projects => target.map_or_else(
            || {
                (
                    "Projects",
                    controller
                        .projects()
                        .into_iter()
                        .filter(|project| !project.is_archived())
                        .map(|project| project.name.clone())
                        .collect(),
                )
            },
            |project| {
                (
                    "Sections",
                    controller
                        .sections()
                        .into_iter()
                        .filter(|section| section.project_id == project)
                        .map(|section| section.name.clone())
                        .collect(),
                )
            },
        ),
        ManagementMode::Closed => ("Closed", Vec::new()),
    }
}

fn name_rows(theme: Theme, list: &[String]) -> Vec<AnyElement> {
    let mut rows: Vec<AnyElement> = list
        .iter()
        .map(|label| {
            div()
                .px(px(8.0))
                .py(px(5.0))
                .text_size(px(12.5))
                .text_color(theme.muted)
                .child(label.clone())
                .into_any_element()
        })
        .collect();
    if rows.is_empty() {
        rows.push(
            div()
                .px(px(8.0))
                .py(px(5.0))
                .text_size(px(12.5))
                .text_color(theme.faint)
                .child("None yet.")
                .into_any_element(),
        );
    }
    rows
}

fn create_actions(theme: Theme, entity: &Entity<TaskListView>) -> impl IntoElement {
    let submit_entity = entity.clone();
    let cancel_entity = entity.clone();
    div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(11.0))
                .text_color(theme.faint)
                .child("↵ create · esc close"),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(quiet_button(
                    theme,
                    "management-cancel",
                    "Cancel",
                    move |cx| cancel_entity.update(cx, TaskListView::cancel_management),
                ))
                .child(primary_button(
                    theme,
                    "management-create",
                    "Create",
                    move |cx| submit_entity.update(cx, TaskListView::submit_management),
                )),
        )
}

fn confirm_body<S: TaskSink>(
    theme: Theme,
    project: ProjectId,
    controller: &Controller<S>,
    entity: &Entity<TaskListView>,
    error: Option<&str>,
) -> impl IntoElement {
    let name = project_name(controller, project).unwrap_or_else(|| "this project".to_owned());
    let archive_entity = entity.clone();
    let cancel_entity = entity.clone();
    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(section_title(theme, format!("Archive {name}?")))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme.muted)
                .child("Its tasks stay visible under All. You cannot unarchive it."),
        );
    if let Some(message) = error {
        body = body.child(error_banner(theme, message));
    }
    body.child(
        div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(quiet_button(theme, "archive-cancel", "Cancel", move |cx| {
                cancel_entity.update(cx, TaskListView::cancel_management);
            }))
            .child(primary_button(
                theme,
                "archive-confirm",
                "Archive",
                move |cx| {
                    archive_entity.update(cx, TaskListView::confirm_management_archive);
                },
            )),
    )
}

fn error_banner(theme: Theme, message: &str) -> impl IntoElement {
    div()
        .px(px(8.0))
        .py(px(5.0))
        .rounded(px(4.0))
        .text_size(px(11.5))
        .bg(theme.danger_background)
        .text_color(theme.danger)
        .child(message.to_owned())
}

fn project_name<S: TaskSink>(controller: &Controller<S>, id: ProjectId) -> Option<String> {
    controller
        .projects()
        .into_iter()
        .find(|project| project.id == id)
        .map(|project| project.name.clone())
}

fn tab(
    theme: Theme,
    id: &'static str,
    label: &'static str,
    active: bool,
    action: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .pb(px(4.0))
        .text_size(px(11.0))
        .text_color(if active { theme.text } else { theme.muted })
        .border_b_1()
        .border_color(if active { theme.text } else { theme.border })
        .cursor_pointer()
        .when(!active, |this| {
            this.hover(move |this| this.text_color(theme.text))
        })
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| action(cx))
        .child(label)
}

/// A quiet action: text, no box, a wash on hover.
fn quiet_button(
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
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| action(cx))
        .child(label)
}

/// The primary action: ink fill, paper text — no coloured button.
fn primary_button(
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
        .cursor_pointer()
        .opacity(0.94)
        .hover(move |this| this.opacity(1.0))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| action(cx))
        .child(label)
}

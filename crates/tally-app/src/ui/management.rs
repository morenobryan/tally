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
use crate::ui::theme::Theme;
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
                .w(px(420.0))
                .max_h(px(560.0))
                .flex()
                .flex_col()
                .gap_3()
                .p_4()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.panel)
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
            .text_sm()
            .text_color(theme.muted)
            .child("Type a name, then press ↵")
            .into_any_element()
    } else {
        div()
            .text_sm()
            .child(format!("{}▌", management.input))
            .into_any_element()
    };
    let (list_title, list) = name_list(management.mode, target, controller);

    let mut body = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(tabs(theme, management.mode, entity))
        .child(div().text_lg().child(title))
        .child(
            div()
                .px_2()
                .py_1()
                .border_1()
                .border_color(theme.border)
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
            .gap_2()
            .min_h_0()
            .max_h(px(260.0))
            .overflow_y_scroll()
            .child(div().text_sm().text_color(theme.muted).child(list_title))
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
        .gap_4()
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
                .px_2()
                .py_1()
                .text_sm()
                .text_color(theme.muted)
                .child(label.clone())
                .into_any_element()
        })
        .collect();
    if rows.is_empty() {
        rows.push(
            div()
                .px_2()
                .py_1()
                .text_sm()
                .text_color(theme.muted)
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
                .text_sm()
                .text_color(theme.muted)
                .child("↵ create · esc close"),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(text_button(
                    theme,
                    "management-cancel",
                    "Cancel",
                    move |cx| cancel_entity.update(cx, TaskListView::cancel_management),
                ))
                .child(text_button(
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
        .gap_3()
        .child(div().text_lg().child(format!("Archive {name}?")))
        .child(
            div()
                .text_sm()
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
            .gap_2()
            .child(text_button(theme, "archive-cancel", "Cancel", move |cx| {
                cancel_entity.update(cx, TaskListView::cancel_management);
            }))
            .child(text_button(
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
        .px_2()
        .py_1()
        .text_sm()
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
        .px_2()
        .py_1()
        .text_sm()
        .cursor_pointer()
        .border_b_1()
        .border_color(if active { theme.accent } else { theme.border })
        .text_color(if active { theme.text } else { theme.muted })
        .when(!active, |this| this.hover(move |this| this.bg(theme.hover)))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| action(cx))
        .child(label)
}

fn text_button(
    theme: Theme,
    id: &'static str,
    label: &'static str,
    action: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px_2()
        .py_1()
        .text_sm()
        .rounded_sm()
        .border_1()
        .border_color(theme.border)
        .cursor_pointer()
        .hover(move |this| this.bg(theme.hover))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| action(cx))
        .child(label)
}

//! The folder, project, section, and people panel, plus the icon picker.
//!
//! All decisions live in the view model; this file turns its state into
//! widgets and forwards clicks to `TaskListView`, which dispatches commands
//! and refreshes the cached screens.

use gpui::{
    AnyElement, App, ClickEvent, Entity, IntoElement, ParentElement, Styled, Window, div,
    prelude::*, px, relative, rgba,
};
use tally_core::{Controller, Folder, IconTarget, Project, ProjectId, TaskSink};

use crate::i18n::{t, tf};
use crate::ui::controls::{primary_button, quiet_button};
use crate::ui::icons;
use crate::ui::task_list::{ManagementEdit, TaskListView};
use crate::ui::text_field::TextField;
use crate::ui::theme::{SERIF, Theme, label, meta, section_title};
use crate::view_model::{IconPicker, ManagementMode, ManagementViewModel};

/// How many icons the picker shows at once.
const ICON_LIMIT: usize = icons::PICKER_LIMIT;

/// Renders the panel, or the icon picker when one is open.
pub(crate) fn management_modal<S: TaskSink>(
    theme: Theme,
    management: &ManagementViewModel,
    controller: &Controller<S>,
    entity: &Entity<TaskListView>,
) -> impl IntoElement {
    if let Some(picker) = management.icon_picker.as_ref() {
        return icon_picker_modal(theme, picker, management, entity).into_any_element();
    }
    if let Some(confirm) = management.confirm {
        return confirm_modal(theme, confirm.project, controller, entity);
    }
    let body = match management.mode {
        ManagementMode::Folders => folders_body(theme, management, controller, entity),
        ManagementMode::Projects => projects_body(theme, management, controller, entity),
        ManagementMode::Sections => sections_body(theme, management, controller, entity),
        ManagementMode::People => people_body(theme, management, controller, entity),
        ManagementMode::Closed => div().into_any_element(),
    };
    overlay()
        .child(
            div()
                .id("management-modal")
                .w(px(520.0))
                .max_w(relative(0.95))
                .max_h(relative(0.95))
                .overflow_y_scroll()
                .shadow(theme.floating_shadow())
                .flex()
                .flex_col()
                .gap(px(16.0))
                .p(px(22.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(theme.border)
                .bg(theme.surface)
                .text_color(theme.text)
                .child(tabs(theme, management.mode, entity))
                .child(body),
        )
        .into_any_element()
}

fn confirm_modal<S: TaskSink>(
    theme: Theme,
    project: ProjectId,
    controller: &Controller<S>,
    entity: &Entity<TaskListView>,
) -> AnyElement {
    let name = controller
        .projects()
        .into_iter()
        .find(|known| known.id == project)
        .map_or_else(|| t("this project").to_owned(), |known| known.name.clone());
    let archive = entity.clone();
    let cancel = entity.clone();
    overlay()
        .child(
            div()
                .id("confirm-modal")
                .w(px(440.0))
                .max_w(relative(0.95))
                .max_h(relative(0.95))
                .overflow_y_scroll()
                .shadow(theme.floating_shadow())
                .flex()
                .flex_col()
                .gap(px(16.0))
                .p(px(22.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(theme.border)
                .bg(theme.surface)
                .text_color(theme.text)
                .child(section_title(theme, tf("Archive {}?", &[&name])))
                .child(meta(
                    theme,
                    t("Its tasks stay visible under All. You cannot unarchive it."),
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(8.0))
                        .child(quiet_button(
                            theme,
                            "archive-cancel",
                            t("Cancel"),
                            move |cx| {
                                cancel.update(cx, TaskListView::cancel_management);
                            },
                        ))
                        .child(primary_button(
                            theme,
                            "archive-confirm",
                            t("Archive"),
                            move |cx| {
                                archive.update(cx, TaskListView::confirm_management_archive);
                            },
                        )),
                ),
        )
        .into_any_element()
}

fn overlay() -> gpui::Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x00_00_00_aa))
}

fn tabs(theme: Theme, mode: ManagementMode, entity: &Entity<TaskListView>) -> impl IntoElement {
    let mut row = div().flex().items_center().gap(px(14.0));
    for (index, (label, target, active)) in [
        (
            t("Folders"),
            ManagementMode::Folders,
            matches!(mode, ManagementMode::Folders),
        ),
        (
            t("Projects"),
            ManagementMode::Projects,
            matches!(mode, ManagementMode::Projects | ManagementMode::Sections),
        ),
        (
            t("Sections"),
            ManagementMode::Sections,
            matches!(mode, ManagementMode::Sections),
        ),
        (
            t("People"),
            ManagementMode::People,
            matches!(mode, ManagementMode::People),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let entity = entity.clone();
        row = row.child(
            div()
                .id(("management-tab", index))
                .pb(px(4.0))
                .text_size(px(11.0))
                .text_color(if active { theme.text } else { theme.muted })
                .border_b_1()
                .border_color(if active { theme.text } else { theme.border })
                .cursor_pointer()
                .when(!active, |this| {
                    this.hover(move |this| this.text_color(theme.text))
                        .active(move |this| this.bg(theme.pressed))
                })
                .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    entity.update(cx, |this, cx| {
                        this.edit_management(cx, |panel| match target {
                            ManagementMode::Folders => panel.open_folders(),
                            ManagementMode::Sections => panel.open_sections(),
                            ManagementMode::People => panel.open_people(),
                            ManagementMode::Projects | ManagementMode::Closed => {
                                panel.open_projects();
                            }
                        });
                    });
                })
                .child(label),
        );
    }
    row
}

fn folders_body<S: TaskSink>(
    theme: Theme,
    management: &ManagementViewModel,
    controller: &Controller<S>,
    entity: &Entity<TaskListView>,
) -> AnyElement {
    let folders = controller.folders();
    let mut body = div().flex().flex_col().gap(px(12.0));
    body = body
        .child(section_title(
            theme,
            if management.renaming.is_some() {
                t("Rename folder")
            } else {
                t("Folders")
            },
        ))
        .child(input_row(theme, entity, t("New folder name")));
    if let Some(message) = management.error.as_deref() {
        body = body.child(error_banner(theme, message));
    }
    body = body.child(
        div()
            .id("management-folder-list")
            .flex()
            .flex_col()
            .gap(px(2.0))
            .max_h(px(280.0))
            .overflow_y_scroll()
            .children(folder_rows(theme, folders, entity)),
    );
    if let Some(pending) = management.folder_confirm {
        let delete = entity.clone();
        let cancel = entity.clone();
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .p(px(10.0))
                .rounded(px(6.0))
                .bg(theme.danger_background)
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(theme.danger)
                        .child(t("Delete this folder? Its projects move to unfiled.")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(8.0))
                        .child(quiet_button(
                            theme,
                            "folder-delete-cancel",
                            t("Cancel"),
                            move |cx| {
                                cancel.update(cx, |this, cx| {
                                    this.edit_management(cx, |panel| {
                                        panel.folder_confirm = None;
                                    });
                                });
                            },
                        ))
                        .child(primary_button(
                            theme,
                            "folder-delete",
                            t("Delete"),
                            move |cx| {
                                delete.update(cx, |this, cx| {
                                    this.edit_management(cx, |panel| panel.folder_confirm = None);
                                    this.manage_edit(ManagementEdit::DeleteFolder(pending), cx);
                                });
                            },
                        )),
                ),
        );
    }
    body.child(actions(theme, management, entity, t("Create")))
        .into_any_element()
}

fn folder_rows(theme: Theme, folders: &[Folder], entity: &Entity<TaskListView>) -> Vec<AnyElement> {
    if folders.is_empty() {
        return vec![
            div()
                .px(px(8.0))
                .py(px(8.0))
                .text_size(px(12.0))
                .text_color(theme.faint)
                .child(t("No folders yet. Type a name above."))
                .into_any_element(),
        ];
    }
    let mut rows = Vec::with_capacity(folders.len());
    for (index, folder) in folders.iter().enumerate() {
        let id = folder.id;
        let folder_name = folder.name.clone();
        let rename_entity = entity.clone();
        let up = entity.clone();
        let down = entity.clone();
        let delete = entity.clone();
        let position = u32::try_from(index).unwrap_or(u32::MAX);
        rows.push(
            div()
                .id(("management-folder", index))
                .flex()
                .items_center()
                .gap(px(8.0))
                .px(px(6.0))
                .py(px(5.0))
                .rounded(px(5.0))
                .hover(move |this| this.bg(theme.hover))
                .child(icon_button(
                    theme,
                    IconTarget::Folder(id),
                    folder.icon.as_deref(),
                    entity,
                ))
                .child(
                    div()
                        .id(("folder-name", index))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .cursor_pointer()
                        .text_size(px(12.5))
                        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                            rename_entity.update(cx, |this, cx| {
                                this.edit_management(cx, |panel| {
                                    panel.start_rename(id, &folder_name.clone());
                                });
                            });
                        })
                        .child(folder.name.clone()),
                )
                .child(row_action(theme, ("folder-up", index), "↑", move |cx| {
                    up.update(cx, |this, cx| {
                        this.manage_edit(
                            ManagementEdit::MoveFolder {
                                id,
                                position: position.saturating_sub(1),
                            },
                            cx,
                        );
                    });
                }))
                .child(row_action(theme, ("folder-down", index), "↓", move |cx| {
                    down.update(cx, |this, cx| {
                        this.manage_edit(
                            ManagementEdit::MoveFolder {
                                id,
                                position: position.saturating_add(1),
                            },
                            cx,
                        );
                    });
                }))
                .child(row_action(
                    theme,
                    ("folder-delete", index),
                    "✕",
                    move |cx| {
                        delete.update(cx, |this, cx| {
                            this.edit_management(cx, |panel| panel.folder_confirm = Some(id));
                        });
                    },
                ))
                .into_any_element(),
        );
    }
    rows
}

fn projects_body<S: TaskSink>(
    theme: Theme,
    management: &ManagementViewModel,
    controller: &Controller<S>,
    entity: &Entity<TaskListView>,
) -> AnyElement {
    let mut projects: Vec<&Project> = controller
        .projects()
        .into_iter()
        .filter(|project| !project.is_archived())
        .collect();
    projects.sort_by_key(|project| project.name.to_lowercase());
    let mut body = div().flex().flex_col().gap(px(12.0));
    body = body
        .child(section_title(
            theme,
            if management.renaming_project.is_some() {
                t("Rename project")
            } else {
                t("Projects")
            },
        ))
        .child(input_row(
            theme,
            entity,
            if management.renaming_project.is_some() {
                t("Project name")
            } else {
                t("New project name")
            },
        ));
    if let Some(message) = management.error.as_deref() {
        body = body.child(error_banner(theme, message));
    }
    let mut rows = Vec::with_capacity(projects.len());
    for (index, project) in projects.into_iter().enumerate() {
        rows.push(project_row(
            theme, management, controller, project, index, entity,
        ));
    }
    body = body.child(
        div()
            .id("management-project-list")
            .flex()
            .flex_col()
            .gap(px(2.0))
            .max_h(px(240.0))
            .overflow_y_scroll()
            .children(rows),
    );
    if let Some(project) = management.folder_picker {
        body = body.child(folder_chooser(theme, controller, project, entity));
    }
    body.child(actions(theme, management, entity, t("Create")))
        .into_any_element()
}

fn project_row(
    theme: Theme,
    management: &ManagementViewModel,
    controller: &Controller<impl TaskSink>,
    project: &Project,
    index: usize,
    entity: &Entity<TaskListView>,
) -> AnyElement {
    let id = project.id;
    let folder = controller.project_folder(id);
    let folder_name = folder
        .and_then(|wanted| controller.folders().iter().find(|f| f.id == wanted))
        .map_or_else(|| t("No folder").to_owned(), |folder| folder.name.clone());
    let picker = entity.clone();
    let section = entity.clone();
    let rename_entity = entity.clone();
    let project_name = project.name.clone();
    let selected = management.folder_picker == Some(id);
    div()
        .id(("management-project", index))
        .flex()
        .items_center()
        .gap(px(8.0))
        .px(px(6.0))
        .py(px(5.0))
        .rounded(px(5.0))
        .when(selected, |this| this.bg(theme.selected))
        .when(!selected, |this| {
            this.hover(move |this| this.bg(theme.hover))
        })
        .child(icon_button(
            theme,
            IconTarget::Project(id),
            controller.project_icon(id),
            entity,
        ))
        .child(
            div()
                .id(("project-name", index))
                .flex_1()
                .min_w_0()
                .truncate()
                .cursor_pointer()
                .text_size(px(12.5))
                .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    rename_entity.update(cx, |this, cx| {
                        this.edit_management(cx, |panel| {
                            panel.open_project_rename(id, &project_name.clone());
                        });
                    });
                })
                .child(project.name.clone()),
        )
        .child(icon_row_action(
            theme,
            ("project-folder", index),
            "tabler:folder",
            move |cx| {
                picker.update(cx, |this, cx| {
                    this.edit_management(cx, |panel| panel.open_folder_picker(id));
                });
            },
        ))
        .child(meta(theme, folder_name))
        .child(icon_row_action(
            theme,
            ("project-section", index),
            "tabler:plus",
            move |cx| {
                section.update(cx, |this, cx| this.open_section(id, cx));
            },
        ))
        .into_any_element()
}

fn folder_chooser<S: TaskSink>(
    theme: Theme,
    controller: &Controller<S>,
    project: ProjectId,
    entity: &Entity<TaskListView>,
) -> impl IntoElement {
    let mut list = div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .p(px(8.0))
        .rounded(px(6.0))
        .bg(theme.background)
        .child(label(theme, t("File under")));
    let none_entity = entity.clone();
    list = list.child(chooser_row(theme, t("No folder"), 0, move |cx| {
        none_entity.update(cx, |this, cx| {
            this.edit_management(cx, ManagementViewModel::close_folder_picker);
            this.manage_edit(
                ManagementEdit::FileProject {
                    project,
                    folder: None,
                },
                cx,
            );
        });
    }));
    for (index, folder) in controller.folders().iter().enumerate() {
        let id = folder.id;
        let name = folder.name.clone();
        let entity = entity.clone();
        list = list.child(chooser_row(theme, &name, index + 1, move |cx| {
            entity.update(cx, |this, cx| {
                this.edit_management(cx, ManagementViewModel::close_folder_picker);
                this.manage_edit(
                    ManagementEdit::FileProject {
                        project,
                        folder: Some(id),
                    },
                    cx,
                );
            });
        }));
    }
    list
}

fn chooser_row(
    theme: Theme,
    name: &str,
    index: usize,
    action: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(("chooser", index))
        .px(px(8.0))
        .py(px(4.0))
        .rounded(px(4.0))
        .text_size(px(12.0))
        .cursor_pointer()
        .hover(move |this| this.bg(theme.hover))
        .active(move |this| this.bg(theme.pressed))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| action(cx))
        .child(name.to_owned())
}

fn sections_body<S: TaskSink>(
    theme: Theme,
    management: &ManagementViewModel,
    controller: &Controller<S>,
    entity: &Entity<TaskListView>,
) -> AnyElement {
    let mut body = div().flex().flex_col().gap(px(14.0));
    body = body.child(section_title(theme, t("Sections")));
    if let Some(message) = management.error.as_deref() {
        body = body.child(error_banner(theme, message));
    }
    let mut groups = Vec::new();
    let mut projects: Vec<&Project> = controller
        .projects()
        .into_iter()
        .filter(|project| !project.is_archived())
        .collect();
    projects.sort_by_key(|project| project.name.to_lowercase());
    for (project_index, project) in projects.into_iter().enumerate() {
        let sections = controller
            .sections()
            .into_iter()
            .filter(|section| section.project_id == project.id);
        let add = entity.clone();
        let project_id = project.id;
        let card = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(10.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.muted)
                            .child(project.name.to_uppercase()),
                    )
                    .child(row_action(
                        theme,
                        ("section-add", project_index),
                        t("+ Section"),
                        move |cx| {
                            add.update(cx, |this, cx| this.open_section(project_id, cx));
                        },
                    )),
            )
            .children(sections.enumerate().map(|(section_index, section)| {
                let icon = icon_button(
                    theme,
                    IconTarget::Section(section.id),
                    controller.section_icon(section.id),
                    entity,
                );
                div()
                    .id(("section-row", section_index))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(6.0))
                    .py(px(3.0))
                    .child(icon)
                    .child(div().text_size(px(12.5)).child(section.name.clone()))
                    .into_any_element()
            }));
        groups.push(card.into_any_element());
    }
    body.child(
        div()
            .id("management-section-list")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .max_h(px(320.0))
            .overflow_y_scroll()
            .children(groups),
    )
    .into_any_element()
}

fn people_body<S: TaskSink>(
    theme: Theme,
    management: &ManagementViewModel,
    controller: &Controller<S>,
    entity: &Entity<TaskListView>,
) -> AnyElement {
    let mut body = div().flex().flex_col().gap(px(12.0));
    body = body
        .child(section_title(theme, t("People")))
        .child(input_row(theme, entity, t("New person name")));
    if let Some(message) = management.error.as_deref() {
        body = body.child(error_banner(theme, message));
    }
    let rows: Vec<AnyElement> = controller
        .persons()
        .iter()
        .map(|person| {
            let handle = person
                .handle
                .as_ref()
                .map_or_else(String::new, |handle| format!(" · {handle}"));
            div()
                .px(px(8.0))
                .py(px(4.0))
                .text_size(px(12.0))
                .text_color(theme.muted)
                .child(format!("{}{handle}", person.name))
                .into_any_element()
        })
        .collect();
    body.child(
        div()
            .id("management-people-list")
            .flex()
            .flex_col()
            .gap(px(2.0))
            .max_h(px(240.0))
            .overflow_y_scroll()
            .children(rows),
    )
    .child(actions(theme, management, entity, t("Create")))
    .into_any_element()
}

fn input_row(theme: Theme, entity: &Entity<TaskListView>, placeholder: &str) -> impl IntoElement {
    div()
        .px(px(10.0))
        .py(px(7.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(theme.accent)
        .bg(theme.background)
        .child(TextField {
            view: entity.clone(),
            placeholder: placeholder.to_owned().into(),
            theme,
            state: TaskListView::management_state,
            active: true,
        })
}

fn actions(
    theme: Theme,
    management: &ManagementViewModel,
    entity: &Entity<TaskListView>,
    label: &'static str,
) -> impl IntoElement {
    let submit = entity.clone();
    let cancel = entity.clone();
    let renaming = management.renaming.is_some() || management.renaming_project.is_some();
    div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(11.0))
                .text_color(theme.faint)
                .child(if renaming {
                    t("↵ rename · esc cancel").to_owned()
                } else {
                    t("↵ create · esc close").to_owned()
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(quiet_button(
                    theme,
                    "management-cancel",
                    t("Cancel"),
                    move |cx| {
                        cancel.update(cx, TaskListView::cancel_management);
                    },
                ))
                .child(primary_button(
                    theme,
                    "management-create",
                    if renaming { t("Rename") } else { label },
                    move |cx| submit.update(cx, TaskListView::submit_management),
                )),
        )
}

#[allow(
    clippy::too_many_lines,
    reason = "the picker is one self-contained surface; splitting it would scatter its state"
)]
fn icon_picker_modal(
    theme: Theme,
    picker: &IconPicker,
    _management: &ManagementViewModel,
    entity: &Entity<TaskListView>,
) -> impl IntoElement {
    let results = icons::search(&picker.query, picker.category.as_deref(), ICON_LIMIT);
    let selected = picker.selected.min(results.len().saturating_sub(1));
    let mut grid = div().flex().flex_wrap().gap(px(2.0));
    for (index, icon) in results.iter().enumerate() {
        let name = icon.name;
        let entity = entity.clone();
        let target = picker.target;
        let slug = format!("tabler:{name}");
        let cell_slug = slug.clone();
        grid = grid.child(
            div()
                .id(("icon-cell", index))
                .flex()
                .items_center()
                .justify_center()
                .w(px(34.0))
                .h(px(34.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(if index == selected {
                    theme.accent
                } else {
                    theme.border
                })
                .when(index == selected, |this| this.bg(theme.selected))
                .cursor_pointer()
                .hover(move |this| this.bg(theme.hover))
                .active(move |this| this.bg(theme.pressed))
                .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    assign_icon(entity.clone(), target, Some(cell_slug.clone()), cx);
                })
                .child(icons::icon(&slug, 18.0, theme.text))
                .into_any_element(),
        );
    }
    if results.is_empty() {
        grid = grid.child(
            div()
                .p(px(12.0))
                .text_size(px(12.0))
                .text_color(theme.muted)
                .child(t("No icons match.")),
        );
    }

    let mut chips = div().flex().flex_wrap().items_center().gap(px(4.0));
    let all_entity = entity.clone();
    chips = chips.child(chip(
        theme,
        t("All"),
        picker.category.is_none(),
        move |cx| {
            all_entity.update(cx, |this, cx| {
                this.edit_management(cx, |panel| panel.set_icon_category(None));
            });
        },
    ));
    for category in icons::categories().iter().take(14) {
        let name = *category;
        let entity = entity.clone();
        chips = chips.child(chip(
            theme,
            category_caption_in(crate::i18n::lang(), name),
            picker.category.as_deref() == Some(name),
            move |cx| {
                entity.update(cx, |this, cx| {
                    this.edit_management(cx, |panel| panel.set_icon_category(Some(name)));
                });
            },
        ));
    }

    let clear_entity = entity.clone();
    let close_entity = entity.clone();
    overlay().child(
        div()
            .id("icon-modal")
            .w(px(620.0))
            .max_w(relative(0.95))
            .max_h(relative(0.95))
            .overflow_y_scroll()
            .shadow(theme.floating_shadow())
            .flex()
            .flex_col()
            .gap(px(12.0))
            .p(px(22.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .text_color(theme.text)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .child(
                        div()
                            .font_family(SERIF)
                            .text_size(px(25.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(t("Choose an icon")),
                    )
                    .child(meta(theme, tf("{} icons", &[&icons::all().len()]))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(theme.accent)
                            .bg(theme.background)
                            .text_size(px(13.0))
                            .text_color(if picker.query.is_empty() {
                                theme.faint
                            } else {
                                theme.text
                            })
                            .child(if picker.query.is_empty() {
                                t("Search icons…").to_owned()
                            } else {
                                format!("{}▌", picker.query)
                            }),
                    )
                    .child(quiet_button(theme, "icon-clear", t("No icon"), move |cx| {
                        let entity = clear_entity.clone();
                        entity.update(cx, |this, cx| {
                            if let Some(target) = this.icon_target(cx) {
                                this.edit_management(cx, ManagementViewModel::close_icon_picker);
                                this.manage_edit(
                                    ManagementEdit::SetIcon { target, icon: None },
                                    cx,
                                );
                            }
                        });
                    })),
            )
            .child(chips)
            .child(
                div()
                    .id("icon-grid")
                    .flex()
                    .flex_col()
                    .max_h(px(380.0))
                    .overflow_y_scroll()
                    .child(grid),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(theme.faint)
                            .child(t("type to filter · arrows move · ↵ assign · esc close")),
                    )
                    .child(quiet_button(theme, "icon-close", t("Close"), move |cx| {
                        close_entity.update(cx, |this, cx| {
                            this.edit_management(cx, ManagementViewModel::close_icon_picker);
                        });
                    })),
            ),
    )
}

fn category_caption_in(language: crate::i18n::Lang, category: &'static str) -> &'static str {
    match category {
        "Animals" => crate::i18n::t_in(language, "Animals"),
        "Arrows" => crate::i18n::t_in(language, "Arrows"),
        "Badges" => crate::i18n::t_in(language, "Badges"),
        "Brand" => crate::i18n::t_in(language, "Brand"),
        "Buildings" => crate::i18n::t_in(language, "Buildings"),
        "Charts" => crate::i18n::t_in(language, "Charts"),
        "Communication" => crate::i18n::t_in(language, "Communication"),
        "Computers" => crate::i18n::t_in(language, "Computers"),
        "Currencies" => crate::i18n::t_in(language, "Currencies"),
        "Database" => crate::i18n::t_in(language, "Database"),
        "Design" => crate::i18n::t_in(language, "Design"),
        "Development" => crate::i18n::t_in(language, "Development"),
        "Devices" => crate::i18n::t_in(language, "Devices"),
        "Document" => crate::i18n::t_in(language, "Document"),
        _ => category,
    }
}

/// Assigns `icon` and remembers it in the recents row.
#[allow(
    clippy::needless_pass_by_value,
    reason = "the entity is cloned into the callback; taking it by value reads better at the call site"
)]
fn assign_icon(
    entity: Entity<TaskListView>,
    target: IconTarget,
    icon: Option<String>,
    cx: &mut App,
) {
    entity.update(cx, |this, cx| {
        if let Some(icon) = icon.as_deref() {
            this.edit_management(cx, |panel| panel.remember_icon(icon));
        }
        this.edit_management(cx, ManagementViewModel::close_icon_picker);
        this.manage_edit(ManagementEdit::SetIcon { target, icon }, cx);
    });
}

fn chip(
    theme: Theme,
    name: &str,
    active: bool,
    action: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(gpui::SharedString::from(format!("icon-chip-{name}")))
        .px(px(7.0))
        .py(px(2.0))
        .rounded(px(999.0))
        .border_1()
        .border_color(if active { theme.accent } else { theme.border })
        .when(active, |this| this.bg(theme.selected))
        .text_size(px(10.0))
        .text_color(if active { theme.text } else { theme.muted })
        .cursor_pointer()
        .hover(move |this| this.bg(theme.hover))
        .active(move |this| this.bg(theme.pressed))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| action(cx))
        .child(name.to_owned())
}

fn icon_button(
    theme: Theme,
    target: IconTarget,
    stored: Option<&str>,
    entity: &Entity<TaskListView>,
) -> impl IntoElement {
    let entity = entity.clone();
    div()
        .id(gpui::SharedString::from(format!("icon-button-{target:?}")))
        .flex()
        .items_center()
        .justify_center()
        .w(px(24.0))
        .h(px(24.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface)
        .shadow(theme.raised_shadow())
        .cursor_pointer()
        .hover(move |this| this.bg(theme.hover))
        .active(move |this| this.bg(theme.pressed))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            entity.update(cx, |this, cx| {
                this.edit_management(cx, |panel| panel.open_icon_picker(target));
            });
        })
        .child(stored.map_or_else(
            || {
                div()
                    .text_size(px(12.0))
                    .text_color(theme.faint)
                    .child("◇")
                    .into_any_element()
            },
            |stored| icons::icon(stored, 14.0, theme.muted),
        ))
}

fn icon_row_action(
    theme: Theme,
    id: (&'static str, usize),
    icon_name: &'static str,
    action: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .w(px(22.0))
        .h(px(22.0))
        .rounded(px(4.0))
        .bg(theme.surface)
        .shadow(theme.raised_shadow())
        .cursor_pointer()
        .hover(move |this| this.bg(theme.hover))
        .active(move |this| this.bg(theme.pressed))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| action(cx))
        .child(icons::icon(icon_name, 14.0, theme.muted))
}

fn row_action(
    theme: Theme,
    id: (&'static str, usize),
    label: &'static str,
    action: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(5.0))
        .py(px(1.0))
        .rounded(px(4.0))
        .text_size(px(10.5))
        .text_color(theme.muted)
        .cursor_pointer()
        .hover(move |this| this.bg(theme.hover).text_color(theme.text))
        .active(move |this| this.bg(theme.pressed))
        .on_click(move |_: &ClickEvent, _: &mut Window, cx: &mut App| action(cx))
        .child(label)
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

#[cfg(test)]
mod category_tests {
    use crate::i18n::Lang;
    #[test]
    fn picker_categories_have_translated_captions_and_original_filter_keys() {
        use crate::ui::icons;
        for &category in icons::categories().iter().take(14) {
            assert_ne!(
                super::category_caption_in(Lang::PtBr, category),
                category,
                "{category}"
            );
            assert_eq!(super::category_caption_in(Lang::En, category), category);
            let results = icons::search("", Some(category), 5);
            assert!(!results.is_empty(), "{category}");
            assert!(results.iter().all(|icon| icon.category == category));
        }
    }
}

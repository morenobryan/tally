//! The keyboard triage screen: one inbox task at a time.
//!
//! Rendering reads the cached queue position and one task from the
//! controller, so a frame never rebuilds the full list. All decisions live in
//! [`TriageViewModel`](crate::view_model::TriageViewModel).

use crate::i18n::{Lang, lang, t, tf, tn};
use crate::ui::markdown::{TextLook, styled_inline};
use gpui::{IntoElement, ParentElement, Styled, div, prelude::*, px};
use tally_core::{Controller, Task, TaskSink, default_chase_date};

use crate::ui::theme::{GUTTER, SERIF, Theme, label, meta, screen_title, section_title};
use crate::view_model::{Picker, TriageViewModel, priority_label};

/// Renders the whole triage screen: the current task, the remaining count,
/// an open picker, and any error notice.
pub(crate) fn triage_screen<S: TaskSink>(
    theme: Theme,
    triage: &TriageViewModel,
    controller: &Controller<S>,
    notice: Option<&str>,
) -> impl IntoElement {
    let card = triage.current_task(controller).map_or_else(
        || empty_state(theme).into_any_element(),
        |task| task_card(theme, &task, controller).into_any_element(),
    );
    let picker = triage
        .picker
        .as_ref()
        .map(|picker| picker_panel(theme, picker, triage, controller).into_any_element());

    let mut screen = div()
        .flex()
        .flex_col()
        .size_full()
        .child(header(theme, triage.remaining));
    if let Some(message) = notice {
        screen = screen.child(notice_banner(theme, message));
    }
    screen = screen.child(card);
    if let Some(picker) = picker {
        screen = screen.child(picker);
    }
    screen.child(footer(theme))
}

fn header(theme: Theme, remaining: u32) -> impl IntoElement {
    let summary = match remaining {
        0 => t("Inbox empty").to_owned(),
        count if lang() == Lang::PtBr => {
            tn(count.into(), "{} task remaining", "{} tasks remaining")
        }
        count => tf("{} remaining", &[&count]),
    };
    div()
        .flex()
        .items_end()
        .justify_between()
        .gap(px(24.0))
        .px(px(GUTTER))
        .pt(px(4.0))
        .pb(px(14.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(label(theme, t("One at a time")))
                .child(screen_title(theme, t("Triage"))),
        )
        .child(meta(theme, summary))
}

fn task_card<S: TaskSink>(
    theme: Theme,
    task: &Task,
    controller: &Controller<S>,
) -> impl IntoElement {
    let priority = priority_label(task.priority);
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(18.0))
        .px(px(48.0))
        .pb(px(48.0))
        .child(label(theme, context_line(task, controller)))
        .child(
            div()
                .font_family(SERIF)
                .text_size(px(34.0))
                .text_color(theme.text)
                .text_center()
                .max_w(px(680.0))
                .child(styled_inline(
                    &crate::markdown::parse_title(&task.title),
                    TextLook {
                        family: SERIF,
                        ..TextLook::title(theme, theme.text)
                    },
                )),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(18.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .size(px(6.0))
                                .rounded_full()
                                .bg(theme.priority(priority)),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(theme.muted)
                                .child(priority),
                        ),
                )
                .child(meta(theme, date_line(task))),
        )
}

/// Builds the `project · section` line, or `No project` when unassigned.
fn context_line<S: TaskSink>(task: &Task, controller: &Controller<S>) -> String {
    let project = task.project_id.and_then(|id| {
        controller
            .projects()
            .into_iter()
            .find(|project| project.id == id)
            .map(|project| project.name.clone())
    });
    let section = task.section_id.and_then(|id| {
        controller
            .sections()
            .into_iter()
            .find(|section| section.id == id)
            .map(|section| section.name.clone())
    });
    match (project, section) {
        (Some(project), Some(section)) => format!("{project} · {section}"),
        (Some(project), None) => project,
        (None, _) => t("No project").to_owned(),
    }
}

fn date_line(task: &Task) -> String {
    match (
        task.due_on.map(crate::i18n::numeric_date),
        task.deadline_on.map(crate::i18n::numeric_date),
    ) {
        (Some(due), Some(deadline)) => tf("due {} · by {}", &[&due, &deadline]),
        (Some(due), None) => tf("due {}", &[&due]),
        (None, Some(deadline)) => tf("by {}", &[&deadline]),
        (None, None) => t("no date").to_owned(),
    }
}

fn picker_panel<S: TaskSink>(
    theme: Theme,
    picker: &Picker,
    triage: &TriageViewModel,
    controller: &Controller<S>,
) -> impl IntoElement {
    let labels: Vec<String> = match picker {
        Picker::Project { .. } => triage
            .project_matches(controller)
            .into_iter()
            .map(|project| project.name.clone())
            .collect(),
        Picker::Section { .. } => triage
            .section_matches(controller)
            .into_iter()
            .map(|section| section.name.clone())
            .collect(),
        Picker::Person { .. } => triage
            .person_matches(controller)
            .into_iter()
            .map(|person| person.name.clone())
            .collect(),
    };
    let selected = picker.selected();
    let title = match picker {
        Picker::Person { .. } => {
            let chase_on = crate::i18n::numeric_date(default_chase_date(controller.today()));
            tf("Person: {} · chase {}", &[&picker.query(), &chase_on])
        }
        Picker::Project { .. } => tf("Project: {}", &[&picker.query()]),
        Picker::Section { .. } => tf("Section: {}", &[&picker.query()]),
    };
    let window_start = selected
        .saturating_sub(4)
        .min(labels.len().saturating_sub(8));
    let mut rows: Vec<gpui::AnyElement> = labels
        .iter()
        .enumerate()
        .skip(window_start)
        .take(8)
        .map(|(index, label)| picker_row(theme, label, index, index == selected).into_any_element())
        .collect();
    if rows.is_empty() {
        rows.push(
            div()
                .px(px(GUTTER))
                .py(px(6.0))
                .text_size(px(12.0))
                .text_color(theme.muted)
                .child(t("No matches."))
                .into_any_element(),
        );
    }
    div()
        .border_t_1()
        .border_color(theme.border)
        .bg(theme.panel)
        .py(px(8.0))
        .child(
            div()
                .px(px(GUTTER))
                .py(px(4.0))
                .text_size(px(11.0))
                .text_color(theme.muted)
                .child(title),
        )
        .children(rows)
}

fn picker_row(theme: Theme, label: &str, index: usize, selected: bool) -> impl IntoElement {
    div()
        .id(("picker-row", index))
        .mx(px(8.0))
        .px(px(12.0))
        .py(px(5.0))
        .rounded(px(5.0))
        .text_size(px(12.5))
        .when(selected, |this| this.bg(theme.selected))
        .child(label.to_owned())
}

fn empty_state(theme: Theme) -> impl IntoElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .pb(px(48.0))
        .child(section_title(theme, t("Inbox empty")))
        .child(div().text_size(px(12.0)).text_color(theme.muted).child(t(
            "Nothing left to triage. Press tab to return to the list.",
        )))
}

fn notice_banner(theme: Theme, message: &str) -> impl IntoElement {
    div()
        .px(px(GUTTER))
        .py(px(9.0))
        .bg(theme.danger_background)
        .text_size(px(12.0))
        .text_color(theme.danger)
        .child(message.to_owned())
}

fn footer(theme: Theme) -> impl IntoElement {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(18.0))
        .px(px(GUTTER))
        .py(px(10.0))
        .border_t_1()
        .border_color(theme.border)
        .text_size(px(11.0))
        .text_color(theme.faint)
        .child(t("↵ accept"))
        .child(t("x drop"))
        .child(t("n snooze"))
        .child(t("t due today"))
        .child(t("1–4 priority"))
        .child(t("p project"))
        .child(t("s section"))
        .child(t("d delegate"))
        .child(t("↑↓ move"))
        .child(t("esc back"))
        .child(t("tab list"))
}

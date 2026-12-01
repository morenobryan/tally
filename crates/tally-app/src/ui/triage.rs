//! The keyboard triage screen: one inbox task at a time.
//!
//! Rendering reads the cached queue position and one task from the
//! controller, so a frame never rebuilds the full list. All decisions live in
//! [`TriageViewModel`](crate::view_model::TriageViewModel).

use gpui::{IntoElement, ParentElement, Styled, div, prelude::*};
use tally_core::{Controller, Task, TaskSink, default_chase_date};

use crate::ui::theme::Theme;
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
        0 => "Inbox empty".to_owned(),
        1 => "1 remaining".to_owned(),
        count => format!("{count} remaining"),
    };
    div()
        .flex()
        .items_center()
        .justify_between()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(theme.border)
        .child(div().text_xl().child("Triage"))
        .child(div().text_sm().text_color(theme.muted).child(summary))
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
        .gap_4()
        .p_8()
        .child(
            div()
                .text_sm()
                .text_color(theme.muted)
                .child(context_line(task, controller)),
        )
        .child(div().text_3xl().text_center().child(task.title.clone()))
        .child(
            div()
                .flex()
                .items_center()
                .gap_4()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.priority(priority))
                        .child(priority),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted)
                        .child(date_line(task)),
                ),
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
        (None, _) => "No project".to_owned(),
    }
}

fn date_line(task: &Task) -> String {
    match (task.due_on, task.deadline_on) {
        (Some(due), Some(deadline)) => format!("due {due} · by {deadline}"),
        (Some(due), None) => format!("due {due}"),
        (None, Some(deadline)) => format!("by {deadline}"),
        (None, None) => "no date".to_owned(),
    }
}

fn picker_panel<S: TaskSink>(
    theme: Theme,
    picker: &Picker,
    triage: &TriageViewModel,
    controller: &Controller<S>,
) -> impl IntoElement {
    let (kind, labels): (&str, Vec<String>) = match picker {
        Picker::Project { .. } => (
            "Project",
            triage
                .project_matches(controller)
                .into_iter()
                .map(|project| project.name.clone())
                .collect(),
        ),
        Picker::Section { .. } => (
            "Section",
            triage
                .section_matches(controller)
                .into_iter()
                .map(|section| section.name.clone())
                .collect(),
        ),
        Picker::Person { .. } => (
            "Person",
            triage
                .person_matches(controller)
                .into_iter()
                .map(|person| person.name.clone())
                .collect(),
        ),
    };
    let selected = picker.selected();
    let title = match picker {
        Picker::Person { .. } => {
            let matches = triage.person_matches(controller);
            let index = selected.min(matches.len().saturating_sub(1));
            let chase_on = default_chase_date(controller.today());
            matches.get(index).map_or_else(
                || format!("Delegate · chase {chase_on}"),
                |person| format!("Delegate to {} · chase {chase_on}", person.name),
            )
        }
        Picker::Project { .. } | Picker::Section { .. } => {
            format!("{kind}: {}", picker.query())
        }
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
                .px_4()
                .py_2()
                .text_sm()
                .text_color(theme.muted)
                .child("No matches.")
                .into_any_element(),
        );
    }
    div()
        .border_t_1()
        .border_color(theme.border)
        .bg(theme.panel)
        .py_2()
        .child(
            div()
                .px_4()
                .py_1()
                .text_sm()
                .text_color(theme.muted)
                .child(title),
        )
        .children(rows)
}

fn picker_row(theme: Theme, label: &str, index: usize, selected: bool) -> impl IntoElement {
    div()
        .id(("picker-row", index))
        .px_4()
        .py_2()
        .text_sm()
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
        .gap_2()
        .p_8()
        .child(div().text_xl().child("Inbox empty"))
        .child(
            div()
                .text_sm()
                .text_color(theme.muted)
                .child("Nothing left to triage. Press tab to return to the list."),
        )
}

fn notice_banner(theme: Theme, message: &str) -> impl IntoElement {
    div()
        .px_4()
        .py_2()
        .bg(theme.danger_background)
        .text_sm()
        .text_color(theme.danger)
        .child(message.to_owned())
}

fn footer(theme: Theme) -> impl IntoElement {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_4()
        .px_4()
        .py_2()
        .border_t_1()
        .border_color(theme.border)
        .text_sm()
        .text_color(theme.muted)
        .child("↵ accept")
        .child("x drop")
        .child("n snooze")
        .child("t due today")
        .child("1–4 priority")
        .child("p project")
        .child("s section")
        .child("d delegate")
        .child("↑↓ move")
        .child("esc back")
        .child("tab list")
}

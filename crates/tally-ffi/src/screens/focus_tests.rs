//! Focus exports over seeded temporary dev vaults.

use super::*;
use crate::screens::shell::BridgeAppMode;
use crate::session::tests::open_seeded;

#[test]
fn the_picker_filters_chooses_and_gates_undo() {
    let (_temp, session) = open_seeded(300);
    session.shell_capture("undoable".to_owned()).unwrap();
    session.shell_show(BridgeAppMode::Focus);
    let prompt = session.focus_snapshot();
    assert_eq!(prompt.project, None, "no list project, no last choice");
    assert!(prompt.next.is_empty() && prompt.sections.is_empty());

    assert!(!session.focus_type("x".to_owned()), "picker closed");
    assert_eq!(
        session.focus_send(FocusCommand::OpenPicker, false),
        FocusOutcome::Changed
    );
    let open = session.focus_snapshot();
    assert!(open.picker_filtering);
    assert!(open.picker_rows.len() > 1);
    assert!(session.shell_snapshot().app_text_editor_open);
    assert!(
        !session.shell_undo(false),
        "undo is ignored while filtering"
    );
    assert!(session.shell_snapshot().can_undo);

    assert_eq!(
        session.focus_send(FocusCommand::PickerDown, true),
        FocusOutcome::Changed,
        "picker arrows repeat"
    );
    assert_eq!(session.focus_snapshot().picker.unwrap().selected, 1);
    let target = open.picker_rows[1].clone();
    assert!(session.focus_type(target.name.clone()));
    let filtered = session.focus_snapshot();
    assert_eq!(filtered.picker.as_ref().unwrap().selected, 0);
    assert!(filtered.picker_rows.iter().any(|row| row.id == target.id));
    assert_eq!(
        session.focus_send(FocusCommand::Confirm, true),
        FocusOutcome::Ignored
    );
    // Narrow to exactly the target, then choose it.
    while session.focus_snapshot().picker_rows[0].id != target.id {
        session.focus_send(FocusCommand::PickerDown, false);
    }
    assert_eq!(
        session.focus_send(FocusCommand::Confirm, false),
        FocusOutcome::Changed
    );
    let chosen = session.focus_snapshot();
    assert_eq!(chosen.project.as_deref(), Some(target.id.as_str()));
    assert_eq!(chosen.project_name.as_deref(), Some(target.name.as_str()));
    assert!(!chosen.picker_filtering);
    assert!(session.shell_undo(false), "undo works again");

    // Focus never lists other projects' work.
    let project = target.id;
    let foreign = session
        .run(move |state| {
            let controller = state.shell.controller.as_ref().unwrap();
            let focus = &state.shell.focus;
            focus
                .next
                .iter()
                .chain(focus.sections.iter().flat_map(|section| &section.tasks))
                .filter(|item| {
                    controller
                        .get(item.task_id)
                        .and_then(|task| task.project_id)
                        .map(|id| id.to_string())
                        != Some(project.clone())
                })
                .count()
        })
        .unwrap();
    assert_eq!(foreign, 0);
    assert!(chosen.next.len() <= 3);
}

#[test]
fn navigation_goes_through_the_window() {
    let (_temp, session) = open_seeded(120);
    let project = session
        .run(|state| {
            state
                .shell
                .controller
                .as_ref()
                .unwrap()
                .projects()
                .first()
                .unwrap()
                .id
                .to_string()
        })
        .unwrap();
    session.focus_show_for(Some(project.clone()));
    assert_eq!(session.shell_snapshot().mode, BridgeAppMode::Focus);
    assert_eq!(session.focus_snapshot().project, Some(project.clone()));

    assert_eq!(
        session.focus_send(FocusCommand::Confirm, false),
        FocusOutcome::OpenDay
    );
    assert_eq!(session.shell_snapshot().mode, BridgeAppMode::Focus);
    session.focus_open_day();
    let shell = session.shell_snapshot();
    assert_eq!(shell.mode, BridgeAppMode::Day);
    assert_eq!(shell.active_sidebar_id.as_deref(), Some("all"));

    // ⌘4 keeps the last choice when the list has no project filter.
    session.shell_show(BridgeAppMode::Focus);
    assert_eq!(session.focus_snapshot().project, Some(project));
    assert_eq!(
        session.focus_send(FocusCommand::Escape, false),
        FocusOutcome::Leave
    );
    assert!(!session.focus_needs_refresh());

    session.focus_show_for(Some("not-a-ulid".to_owned()));
    assert_eq!(session.focus_snapshot().project, None);
}

#[test]
fn explanations_arrive_translated_and_empty_stays_empty() {
    let (_temp, session) = open_seeded(300);
    let projects = session
        .run(|state| {
            state
                .shell
                .controller
                .as_ref()
                .unwrap()
                .projects()
                .iter()
                .map(|project| project.id.to_string())
                .collect::<Vec<_>>()
        })
        .unwrap();
    let mut seen = 0;
    for project in projects {
        session.focus_show_for(Some(project));
        let raw: Vec<String> = session
            .run(|state| {
                state
                    .shell
                    .focus
                    .next
                    .iter()
                    .map(|item| item.explanation.clone())
                    .collect()
            })
            .unwrap();
        let sent = session.focus_snapshot();
        assert_eq!(sent.next.len(), raw.len());
        for (task, raw) in sent.next.iter().zip(raw) {
            // The tests run in English, where translation is the identity.
            assert_eq!(
                task.explanation,
                tally_viewmodel::explain::planning_explanation(&raw)
            );
            assert_eq!(task.explanation.is_empty(), raw.is_empty());
            seen += 1;
        }
    }
    assert!(seen > 0, "the seed proposes work for some project");
}

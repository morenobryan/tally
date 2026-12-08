//! Focus exports over seeded temporary dev vaults.

use super::*;
use crate::screens::shell::BridgeAppMode;
use crate::session::tests::open_seeded;
use tally_core::{Command, TaskId};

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

#[test]
fn focus_rows_carry_priority_started_and_due_labels() {
    let (_temp, session) = open_seeded(300);
    // The dev vault runs on the system clock, so today's weekday decides whether
    // the template gave today any blocks. With blocks, making a task P1 sends it
    // to the held lane, which the proposal (and so Focus) leaves out; with none
    // (a weekend) it stays listed. Clear today's blocks so the test sees the same
    // thing on every day of the week.
    session
        .run(|state| {
            let controller = state.shell.controller.as_mut().unwrap();
            let today = controller.today();
            let blocks: Vec<_> = controller.blocks(today).iter().map(|b| b.id).collect();
            for id in blocks {
                controller.dispatch(Command::DeleteBlock(id)).unwrap();
            }
            assert_eq!(controller.blocks(today).len(), 0);
        })
        .unwrap();
    let project = session
        .run(|state| {
            let controller = state.shell.controller.as_ref().unwrap();
            controller
                .projects()
                .iter()
                .max_by_key(|project| {
                    controller
                        .tasks(&tally_core::Query::new(controller.now()))
                        .iter()
                        .filter(|task| task.project_id == Some(project.id))
                        .count()
                })
                .unwrap()
                .id
                .to_string()
        })
        .unwrap();
    session.focus_show_for(Some(project));
    let first = session.focus_snapshot();
    let candidates: Vec<String> = first.next.iter().map(|row| row.id.clone()).collect();
    assert_ne!(candidates.len(), 0, "the project has proposed work");
    // Make one row urgent, started and due today so every field is non-default
    // (R17 clears a due date behind an earlier deadline, so try each row).
    let target = session
        .run(move |state| {
            let controller = state.shell.controller.as_mut().unwrap();
            for candidate in candidates {
                let id: TaskId = candidate.parse().unwrap();
                controller
                    .dispatch(Command::SetPriority {
                        id,
                        priority: tally_core::Priority::P1,
                    })
                    .unwrap();
                if controller.get(id).unwrap().started_at.is_none() {
                    controller.dispatch(Command::Start(id)).unwrap();
                }
                if controller.get(id).unwrap().due_on != Some(controller.today()) {
                    controller.dispatch(Command::SetDueToday(id)).unwrap();
                }
                if controller.get(id).unwrap().due_on == Some(controller.today()) {
                    return Some(candidate);
                }
            }
            None
        })
        .unwrap()
        .expect("one proposed task can be due today");
    let snap = session.focus_refresh();
    let rows: Vec<FocusTask> = snap
        .next
        .iter()
        .chain(snap.sections.iter().flat_map(|section| &section.tasks))
        .cloned()
        .collect();
    let row = rows
        .iter()
        .find(|row| row.id == target)
        .expect("still listed");
    assert_eq!(row.priority, 1);
    assert!(row.started);
    assert_eq!(row.due_label, "due today");
    assert!(rows.iter().any(|row| row.priority == 4 && !row.started));
    let all_match = session
        .run(move |state| {
            let controller = state.shell.controller.as_ref().unwrap();
            rows.iter().all(|row| {
                let task = controller.get(row.id.parse().unwrap()).unwrap();
                let started = task.state == tally_core::State::Active && task.started_at.is_some();
                row.priority == task.priority as u8
                    && row.started == started
                    && row.due_label.is_empty() == task.due_on.is_none()
            })
        })
        .unwrap();
    assert!(all_match);
}

#[test]
fn focus_rows_carry_the_repeat_label() {
    let (_temp, session) = open_seeded(300);
    // As above: no blocks today, so the proposal is the same on every weekday.
    session
        .run(|state| {
            let controller = state.shell.controller.as_mut().unwrap();
            let today = controller.today();
            let blocks: Vec<_> = controller.blocks(today).iter().map(|b| b.id).collect();
            for id in blocks {
                controller.dispatch(Command::DeleteBlock(id)).unwrap();
            }
        })
        .unwrap();
    let project = session
        .run(|state| {
            let controller = state.shell.controller.as_ref().unwrap();
            controller
                .projects()
                .iter()
                .max_by_key(|project| {
                    controller
                        .tasks(&tally_core::Query::new(controller.now()))
                        .iter()
                        .filter(|task| task.project_id == Some(project.id))
                        .count()
                })
                .unwrap()
                .id
                .to_string()
        })
        .unwrap();
    session.focus_show_for(Some(project));
    let first = session.focus_snapshot();
    assert_ne!(first.next.len(), 0, "the project has proposed work");
    assert!(
        first.next.iter().all(|row| row.repeat_label.is_empty()),
        "seeded work does not repeat"
    );
    // A seeded deadline before the rule's first date refuses it; try each row.
    let candidates: Vec<String> = first.next.iter().map(|row| row.id.clone()).collect();
    let target = session
        .run(move |state| {
            let controller = state.shell.controller.as_mut().unwrap();
            let rule = tally_core::recurrence::parse_rule("every 3 days", controller.today());
            candidates.into_iter().find(|candidate| {
                let id: TaskId = candidate.parse().unwrap();
                controller
                    .dispatch(Command::SetRecurrence {
                        id,
                        rule,
                        block: None,
                    })
                    .is_ok()
            })
        })
        .unwrap()
        .expect("a row takes the rule");
    session.focus_refresh();
    let snap = session.focus_snapshot();
    let rows: Vec<&FocusTask> = snap
        .next
        .iter()
        .chain(
            snap.sections
                .iter()
                .flat_map(|section| section.tasks.iter()),
        )
        .collect();
    let row = rows
        .iter()
        .find(|row| row.id == target)
        .expect("still listed");
    assert_eq!(row.repeat_label, "every 3 days");
    assert!(
        rows.iter()
            .filter(|row| row.id != target)
            .all(|row| row.repeat_label.is_empty())
    );
}

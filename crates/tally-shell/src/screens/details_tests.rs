//! The details modal's save and delegate paths, ported from the former Rust UI's editor
//! tests (`person_choice_*` in the former Rust UI's `details.rs`) and the
//! behaviour of `TaskListView::save_details` / `delegate_details`.

#![allow(clippy::unwrap_used, reason = "tests")]

use super::*;
use crate::test_support::{stored_controller_with, waiting_sidebar_count};
use tally_core::test_support::{date, ts};
use tally_core::{Priority, State};
use tally_viewmodel::i18n::numeric_date;

const TODAY: LocalDate = date(2026, 11, 25);

/// A shell over one Active task, optionally with Priya in People.
fn shell_with(
    task: Task,
    with_person: bool,
) -> (Shell, tempfile::TempDir, TaskId, Option<PersonId>) {
    let dir = tempfile::tempdir().unwrap();
    let id = task.id;
    let mut controller = stored_controller_with(&dir, vec![task]);
    controller.dispatch(Command::Accept(id)).unwrap();
    let person = with_person.then(|| {
        controller
            .dispatch(Command::CreatePerson {
                name: "Priya".into(),
                handle: None,
            })
            .unwrap();
        controller.persons()[0].id
    });
    let mut shell = Shell::new(Some(controller), TODAY);
    shell.refresh_rows();
    shell.refresh_waiting();
    (shell, dir, id, person)
}

fn draft_of(shell: &Shell, id: TaskId) -> DetailsDraft {
    DetailsDraft::from_task(&shell.details_task(id).unwrap())
}

#[test]
fn person_choice_saves_the_draft_before_delegating() {
    let task = Task::new("draft", ts(1)).unwrap();
    let person = PersonId::new();
    let mut draft = DetailsDraft::from_task(&task);
    draft.title = "new".into();

    let commands = person_commands(&draft, person, TODAY, &task).unwrap();
    assert_eq!(commands.len(), 2);
    let Command::EditTask { title, .. } = &commands[0] else {
        panic!("the first command should save the draft");
    };
    assert_eq!(title, "new");
    assert_eq!(
        commands[1],
        Command::Delegate {
            id: task.id,
            person,
            chase_on: None,
        }
    );
}

#[test]
fn person_choice_skips_the_edit_when_the_draft_is_unchanged() {
    let task = Task::new("draft", ts(1)).unwrap();
    let person = PersonId::new();
    let draft = DetailsDraft::from_task(&task);
    assert_eq!(
        person_commands(&draft, person, TODAY, &task).unwrap(),
        vec![Command::Delegate {
            id: task.id,
            person,
            chase_on: None,
        }]
    );
}

#[test]
fn person_choice_stops_before_delegating_when_the_draft_is_invalid() {
    let task = Task::new("draft", ts(1)).unwrap();
    let mut draft = DetailsDraft::from_task(&task);
    draft.title = String::new();
    assert!(person_commands(&draft, PersonId::new(), TODAY, &task).is_err());
}

#[test]
fn opening_clears_the_app_notice_and_a_missing_task_opens_nothing() {
    let (mut shell, _dir, id, _) = shell_with(Task::new("draft", ts(1)).unwrap(), false);
    shell.notice = Some("Undid: something".into());
    assert_eq!(shell.open_details(id).unwrap().title, "draft");
    assert!(shell.notice.is_none());
    assert!(shell.open_details(TaskId::new()).is_none());
}

#[test]
fn the_person_picker_refuses_without_people() {
    let (shell, _dir, _, _) = shell_with(Task::new("draft", ts(1)).unwrap(), false);
    assert_eq!(
        shell.open_details_person_picker(),
        Err("There is no one to delegate to. Add someone in People first.".to_owned())
    );
    let (shell, _dir, _, _) = shell_with(Task::new("draft", ts(1)).unwrap(), true);
    assert_eq!(shell.open_details_person_picker(), Ok(()));
}

#[test]
fn an_unchanged_draft_dispatches_nothing() {
    let (mut shell, _dir, id, _) = shell_with(Task::new("draft", ts(1)).unwrap(), false);
    let undo_before = shell.can_undo();
    assert_eq!(
        shell.save_details(&draft_of(&shell, id)),
        DetailsSave::Unchanged
    );
    assert_eq!(shell.can_undo(), undo_before);
}

#[test]
fn a_save_dispatches_the_edit_and_rebuilds_the_rows() {
    let (mut shell, _dir, id, _) = shell_with(Task::new("draft", ts(1)).unwrap(), false);
    let mut draft = draft_of(&shell, id);
    draft.title = "  Renamed  ".into();
    draft.notes = "some notes".into();
    draft.due = "tomorrow".into();
    draft.priority = Priority::P1;
    assert_eq!(shell.save_details(&draft), DetailsSave::Saved);

    let task = shell.details_task(id).unwrap();
    assert_eq!(task.title, "Renamed");
    assert_eq!(task.notes.as_deref(), Some("some notes"));
    assert_eq!(task.due_on, Some(TODAY.tomorrow().unwrap()));
    assert_eq!(task.priority, Priority::P1);
    let row = shell
        .view_model
        .display_rows
        .iter()
        .find(|row| row.id == id)
        .unwrap();
    assert_eq!(row.title, "Renamed", "the rows are rebuilt after a save");
}

#[test]
fn refusals_come_back_localized_and_change_nothing() {
    let (mut shell, _dir, id, _) = shell_with(Task::new("draft", ts(1)).unwrap(), false);
    let mut draft = draft_of(&shell, id);
    draft.title = "  ".into();
    assert_eq!(
        shell.save_details(&draft),
        DetailsSave::Refused("Add a title, then try again.".into())
    );

    let mut draft = draft_of(&shell, id);
    draft.due = "someday".into();
    assert_eq!(
        shell.save_details(&draft),
        DetailsSave::Refused("“someday” is not a date".into())
    );

    let mut draft = draft_of(&shell, id);
    draft.due = numeric_date(date(2026, 12, 10));
    draft.deadline = numeric_date(date(2026, 12, 1));
    assert_eq!(
        shell.save_details(&draft),
        DetailsSave::Refused("The due date is after the hard due date.".into())
    );
    let task = shell.details_task(id).unwrap();
    assert_eq!(task.title, "draft");
    assert!(task.due_on.is_none() && task.deadline_on.is_none());
}

#[test]
fn a_vanished_task_refuses_the_save() {
    let (mut shell, _dir, _, _) = shell_with(Task::new("draft", ts(1)).unwrap(), false);
    let ghost = Task::new("ghost", ts(2)).unwrap();
    let ghost_draft = DetailsDraft::from_task(&ghost);
    assert!(matches!(
        shell.save_details(&ghost_draft),
        DetailsSave::Refused(_)
    ));
    assert!(
        shell
            .delegate_details(&ghost_draft, PersonId::new())
            .is_err()
    );
}

#[test]
fn delegating_an_unchanged_draft_moves_the_task_to_waiting() {
    let (mut shell, _dir, id, person) = shell_with(Task::new("draft", ts(1)).unwrap(), true);
    let person = person.unwrap();
    assert_eq!(waiting_sidebar_count(&shell).0, 0);
    shell
        .delegate_details(&draft_of(&shell, id), person)
        .unwrap();

    let task = shell.details_task(id).unwrap();
    assert_eq!(task.state, State::Waiting);
    assert_eq!(task.assignee_id, Some(person));
    assert_eq!(task.title, "draft");
    assert_eq!(waiting_sidebar_count(&shell).0, 1, "the sidebar is rebuilt");
    assert!(
        shell.waiting.rows.iter().any(|row| row.task_id == id),
        "the Waiting cache is rebuilt"
    );
}

#[test]
fn delegating_a_changed_draft_saves_it_first() {
    let (mut shell, _dir, id, person) = shell_with(Task::new("draft", ts(1)).unwrap(), true);
    let mut draft = draft_of(&shell, id);
    draft.title = "edited first".into();
    shell.delegate_details(&draft, person.unwrap()).unwrap();
    let task = shell.details_task(id).unwrap();
    assert_eq!(task.title, "edited first");
    assert_eq!(task.state, State::Waiting);
}

#[test]
fn an_invalid_draft_never_delegates() {
    let (mut shell, _dir, id, person) = shell_with(Task::new("draft", ts(1)).unwrap(), true);
    let mut draft = draft_of(&shell, id);
    draft.title = String::new();
    assert_eq!(
        shell.delegate_details(&draft, person.unwrap()),
        Err("Add a title, then try again.".into())
    );
    assert_eq!(shell.details_task(id).unwrap().state, State::Active);
}

#[test]
fn a_refused_delegation_is_localized() {
    let (mut shell, _dir, id, _) = shell_with(Task::new("draft", ts(1)).unwrap(), true);
    let error = shell
        .delegate_details(&draft_of(&shell, id), PersonId::new())
        .unwrap_err();
    assert_ne!(error, "");
    assert_eq!(shell.details_task(id).unwrap().state, State::Active);
}

#[test]
fn details_save_with_delegate_is_one_undo_entry() {
    let (mut shell, _dir, id, person) = shell_with(Task::new("draft", ts(1)).unwrap(), true);
    let before = shell.details_task(id).unwrap();
    let mut draft = draft_of(&shell, id);
    draft.title = "edited first".into();
    draft.notes = "some notes".into();
    shell.delegate_details(&draft, person.unwrap()).unwrap();
    assert_eq!(shell.details_task(id).unwrap().state, State::Waiting);

    assert!(shell.undo());

    assert_eq!(
        shell.details_task(id).unwrap(),
        before,
        "one undo restores the task row exactly"
    );
}

#[test]
fn a_partial_failure_keeps_the_edit_and_rebuilds_the_rows() {
    let (mut shell, _dir, id, _) = shell_with(Task::new("draft", ts(1)).unwrap(), true);
    let mut draft = draft_of(&shell, id);
    draft.title = "edited then refused".into();
    // An unknown person: the edit commits, the delegation is refused.
    assert!(shell.delegate_details(&draft, PersonId::new()).is_err());
    assert_eq!(shell.details_task(id).unwrap().title, "edited then refused");
    let row = shell
        .view_model
        .display_rows
        .iter()
        .find(|row| row.id == id)
        .unwrap();
    assert_eq!(
        row.title, "edited then refused",
        "the rows are rebuilt after a partial failure"
    );
    assert!(shell.undo());
    assert_eq!(shell.details_task(id).unwrap().title, "draft");
}

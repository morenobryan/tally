//! Tests for the list orchestration, over a real encrypted store in a
//! temporary directory, mirroring the former Rust UI's `TaskListView` behaviour.

use tally_core::test_support::date;
use tally_core::{Change, FolderId, IconTarget, Priority, State};
use tally_viewmodel::view_model::ViewFilter;

use super::*;
use crate::test_support::stored_controller;

/// A shell over an empty store, showing All, fixed on 2026-11-25.
fn shell() -> (Shell, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let controller = stored_controller(&dir);
    let mut shell = Shell::new(Some(controller), date(2026, 11, 25));
    shell.refresh_rows();
    (shell, dir)
}

fn run(shell: &mut Shell, command: Command) -> Change {
    let change = shell
        .controller
        .as_mut()
        .unwrap()
        .dispatch(command)
        .unwrap();
    shell.refresh_all_screens();
    change
}

fn capture(shell: &mut Shell, title: &str) -> TaskId {
    match run(shell, Command::Capture(title.to_owned())) {
        Change::Captured(id) => id,
        other => panic!("{other:?}"),
    }
}

fn project(shell: &mut Shell, name: &str) -> ProjectId {
    match run(
        shell,
        Command::CreateProject {
            name: name.to_owned(),
        },
    ) {
        Change::ProjectCreated(id) => id,
        other => panic!("{other:?}"),
    }
}

fn person(shell: &mut Shell, name: &str) -> PersonId {
    match run(
        shell,
        Command::CreatePerson {
            name: name.to_owned(),
            handle: None,
        },
    ) {
        Change::PersonCreated(id) => id,
        other => panic!("{other:?}"),
    }
}

fn state_of(shell: &Shell, id: TaskId) -> State {
    shell.controller.as_ref().unwrap().get(id).unwrap().state
}

fn visible(shell: &Shell, id: TaskId) -> bool {
    shell.view_model.rows.contains(&id)
}

#[test]
fn snooze_hides_the_task_and_uses_the_exact_waiting_wording() {
    let (mut shell, _dir) = shell();
    let id = capture(&mut shell, "write report");
    shell.notice = Some("Undid: capture".to_owned());
    assert_eq!(shell.list_snooze(id), None);
    assert_eq!(shell.notice, None, "snoozing clears the app notice");
    assert!(!visible(&shell, id), "the list was rebuilt");

    let priya = person(&mut shell, "Priya");
    let waiting = capture(&mut shell, "reply to Priya");
    run(
        &mut shell,
        Command::Delegate {
            id: waiting,
            person: priya,
            chase_on: None,
        },
    );
    assert_eq!(
        shell.list_snooze(waiting).as_deref(),
        Some("Waiting tasks keep their chase date. Change the chase date instead."),
        "R18: no generic prefix"
    );

    let gone = TaskId::new();
    let notice = shell.list_snooze(gone).unwrap();
    assert!(notice.starts_with("no task with id "), "{notice}");
}

#[test]
fn keys_refresh_after_complete_drop_and_clear_search_and_leave_snooze_to_the_caller() {
    let (mut shell, _dir) = shell();
    capture(&mut shell, "alpha invoice");
    capture(&mut shell, "beta");
    capture(&mut shell, "gamma");
    assert_eq!(shell.view_model.rows.len(), 3);

    assert_eq!(shell.list_handle_key(ViewKey::Down, false), None);
    let selected = shell.view_model.selected.unwrap();
    // Snooze is returned, not dispatched: the caller runs `list_snooze`.
    assert_eq!(
        shell.list_handle_key(ViewKey::Snooze, false),
        Some(ViewAction::Snooze(selected))
    );
    assert!(visible(&shell, selected));

    // Drop dispatches and rebuilds the rows.
    assert_eq!(
        shell.list_handle_key(ViewKey::Drop, false),
        Some(ViewAction::Drop(selected))
    );
    assert!(!visible(&shell, selected));
    assert_eq!(state_of(&shell, selected), State::Dropped);

    // Enter completes at once (the Reduce Motion path) and rebuilds.
    let next = shell.view_model.selected.unwrap();
    assert!(matches!(
        shell.list_handle_key(ViewKey::Enter, false),
        Some(ViewAction::Complete(_))
    ));
    assert!(!visible(&shell, next));
    assert_eq!(shell.view_model.rows.len(), 1);

    // Search: Enter returns focus without completing (R26); Escape clears
    // the query and rebuilds the rows.
    capture(&mut shell, "delta invoice");
    assert!(shell.list_set_query("invoice"));
    assert!(!shell.list_set_query("invoice"), "unchanged");
    let matching = shell.view_model.rows.len();
    assert_eq!(
        shell.list_handle_key(ViewKey::Enter, true),
        Some(ViewAction::FocusList)
    );
    assert_eq!(shell.view_model.rows.len(), matching);
    assert_eq!(
        shell.list_handle_key(ViewKey::Escape, true),
        Some(ViewAction::ClearSearch)
    );
    assert_eq!(shell.view_model.query, "");
    assert!(shell.view_model.rows.len() >= matching);
    assert_eq!(
        shell.list_handle_key(ViewKey::CmdK, false),
        Some(ViewAction::FocusSearch)
    );
}

const NEXT_ON: &str = "Completed “water the plants” · next on Saturday, 28 November";

#[test]
fn completing_a_recurring_copy_by_key_posts_the_next_on_notice() {
    let (mut shell, _dir) = shell();
    let id = capture(&mut shell, "water the plants *every 3 days");
    assert!(shell.list_select(id));
    assert!(matches!(
        shell.list_handle_key(ViewKey::Enter, false),
        Some(ViewAction::Complete(_))
    ));
    assert_eq!(shell.notice.as_deref(), Some(NEXT_ON));
    assert_eq!(shell.notice_kind, NoticeKind::Info);
    assert_eq!(shell.view_model.error(), None);
}

#[test]
fn dropping_a_recurring_copy_by_key_posts_the_next_on_notice() {
    let (mut shell, _dir) = shell();
    let id = capture(&mut shell, "water the plants *every 3 days");
    assert!(shell.list_select(id));
    assert_eq!(
        shell.list_handle_key(ViewKey::Drop, false),
        Some(ViewAction::Drop(id))
    );
    assert_eq!(
        shell.notice.as_deref(),
        Some("Dropped “water the plants” · next on Saturday, 28 November")
    );
    assert_eq!(shell.notice_kind, NoticeKind::Info);
}

#[test]
fn finishing_an_animated_recurring_completion_posts_the_next_on_notice() {
    let (mut shell, _dir) = shell();
    let id = capture(&mut shell, "water the plants *every 3 days");
    assert!(shell.begin_completion(id));
    assert_eq!(shell.finish_completion(id), None);
    assert_eq!(shell.notice.as_deref(), Some(NEXT_ON));
    assert_eq!(shell.notice_kind, NoticeKind::Info);
}

#[test]
fn completing_a_recurring_copy_from_the_menu_posts_the_next_on_notice() {
    let (mut shell, _dir) = shell();
    let id = capture(&mut shell, "water the plants *every 3 days");
    assert!(shell.list_act_on_task(Command::Complete(id)));
    assert_eq!(shell.notice.as_deref(), Some(NEXT_ON));
    assert_eq!(shell.notice_kind, NoticeKind::Info);
}

#[test]
fn completing_a_plain_task_posts_no_notice() {
    let (mut shell, _dir) = shell();
    let first = capture(&mut shell, "file the taxes");
    let second = capture(&mut shell, "call the bank");
    let third = capture(&mut shell, "book the dentist");
    assert!(shell.list_select(first));
    shell.list_handle_key(ViewKey::Enter, false);
    assert_eq!(shell.notice, None);
    assert!(shell.begin_completion(second));
    assert_eq!(shell.finish_completion(second), None);
    assert_eq!(shell.notice, None);
    assert!(shell.list_act_on_task(Command::Drop(third)));
    assert_eq!(shell.notice, None);
}

#[test]
fn a_refused_start_leaves_the_error_for_the_notice() {
    let (mut shell, _dir) = shell();
    let priya = person(&mut shell, "Priya");
    let id = capture(&mut shell, "chase invoice");
    run(
        &mut shell,
        Command::Delegate {
            id,
            person: priya,
            chase_on: None,
        },
    );
    shell.list_choose_sidebar(SidebarKind::Waiting);
    shell.list_handle_key(ViewKey::Down, false);
    assert_eq!(
        shell.list_handle_key(ViewKey::Start, false),
        None,
        "a refused start returns no action"
    );
    let error = shell.view_model.error().unwrap();
    assert!(error.starts_with("Could not start the task. "), "{error}");
}

#[test]
fn act_on_task_runs_menu_commands_and_ignores_refusals() {
    let (mut shell, _dir) = shell();
    let id = capture(&mut shell, "pay rent");
    assert!(shell.list_act_on_task(Command::SetPriority {
        id,
        priority: Priority::P1,
    }));
    assert!(
        shell.view_model.display_rows[0].priority == "P1",
        "the rows were rebuilt"
    );
    assert!(shell.list_act_on_task(Command::SetDueToday(id)));
    assert!(shell.list_act_on_task(Command::Complete(id)));
    assert!(!visible(&shell, id));
    assert!(
        !shell.list_act_on_task(Command::Complete(id)),
        "a refusal is silent"
    );
}

#[test]
fn drops_file_tasks_and_name_the_previous_project_on_inbox() {
    let (mut shell, _dir) = shell();
    let home = project(&mut shell, "Home");
    let work = project(&mut shell, "Work");
    let id = capture(&mut shell, "fix gate");

    assert_eq!(
        shell.list_drop_task(id, DropTarget::Project(home)),
        DropOutcome::Moved { notice: None }
    );
    assert_eq!(
        shell
            .controller
            .as_ref()
            .unwrap()
            .get(id)
            .unwrap()
            .project_id,
        Some(home)
    );
    assert_eq!(
        shell.list_drop_task(id, DropTarget::Project(home)),
        DropOutcome::Unchanged,
        "already there"
    );
    assert_eq!(
        shell.list_drop_task(id, DropTarget::Project(work)),
        DropOutcome::Moved { notice: None }
    );

    shell.notice = Some("Undid: capture".to_owned());
    let notice = "Removed from Work; still open under All".to_owned();
    assert_eq!(
        shell.list_drop_task(id, DropTarget::Inbox),
        DropOutcome::Moved {
            notice: Some(notice.clone())
        }
    );
    assert_eq!(shell.notice, Some(notice), "the drop notice is app-wide");
    assert_eq!(
        shell.list_drop_task(id, DropTarget::Inbox),
        DropOutcome::Unchanged
    );
    assert_eq!(shell.notice, None, "a no-op still clears the old notice");
    assert_eq!(
        shell.list_drop_task(TaskId::new(), DropTarget::Inbox),
        DropOutcome::Unchanged,
        "a task that is gone"
    );

    run(&mut shell, Command::ArchiveProject(home));
    let DropOutcome::Refused(message) = shell.list_drop_task(id, DropTarget::Project(home)) else {
        panic!("an archived project refuses");
    };
    assert_eq!(shell.notice.as_deref(), Some(message.as_str()));
}

#[test]
fn a_drop_rebuilds_the_sidebar_counts() {
    let (mut shell, _dir) = shell();
    let home = project(&mut shell, "Home");
    let id = capture(&mut shell, "fix gate");
    let count = |shell: &Shell| {
        shell
            .view_model
            .sidebar
            .iter()
            .find(|item| item.kind == SidebarKind::Project(home))
            .unwrap()
            .count
    };
    assert_eq!(count(&shell), 0);
    shell.list_drop_task(id, DropTarget::Project(home));
    assert_eq!(count(&shell), 1);
}

#[test]
fn the_composer_files_into_the_viewed_project() {
    let (mut shell, _dir) = shell();
    let home = project(&mut shell, "Home");
    assert!(shell.list_choose_sidebar(SidebarKind::Project(home)));
    assert!(
        !shell.list_choose_sidebar(SidebarKind::Project(home)),
        "the same filter changes nothing"
    );
    shell.capture_from_composer("fix gate").unwrap();
    assert_eq!(shell.view_model.rows.len(), 1);
    let id = shell.view_model.rows[0];
    assert_eq!(
        shell
            .controller
            .as_ref()
            .unwrap()
            .get(id)
            .unwrap()
            .project_id,
        Some(home)
    );
    let refusal = shell.capture_from_composer("   ").unwrap_err();
    assert!(refusal == "Add a title, then try again.", "{refusal}");
}

#[test]
fn choosing_a_sidebar_row_from_another_screen_returns_to_the_list() {
    let (mut shell, _dir) = shell();
    capture(&mut shell, "one");
    shell.show_waiting();
    assert!(shell.list_choose_sidebar(SidebarKind::All), "switched");
    assert_eq!(shell.mode, AppMode::List);
    assert_eq!(shell.view_model.view_filter, ViewFilter::All);
}

#[test]
fn selection_is_limited_to_visible_rows() {
    let (mut shell, _dir) = shell();
    let id = capture(&mut shell, "one");
    capture(&mut shell, "two");
    assert!(shell.list_select(id));
    assert_eq!(shell.view_model.selected, Some(id));
    assert!(!shell.list_select(TaskId::new()));
    assert_eq!(shell.view_model.selected, Some(id));
}

#[test]
fn the_project_colour_row_dispatches_and_reports_refusals() {
    let (mut shell, _dir) = shell();
    let home = project(&mut shell, "Home");
    shell
        .list_set_project_color(home, Some("#6F8F72".to_owned()))
        .unwrap();
    let colour = shell
        .view_model
        .sidebar
        .iter()
        .find(|item| item.kind == SidebarKind::Project(home))
        .unwrap()
        .color
        .clone();
    assert_eq!(
        colour.as_deref(),
        Some("#6F8F72"),
        "the sidebar was rebuilt"
    );
    let refusal = shell
        .list_set_project_color(home, Some("red".to_owned()))
        .unwrap_err();
    assert!(refusal.contains("red"), "{refusal}");
    assert_eq!(shell.management.error.as_deref(), Some(refusal.as_str()));
    shell.list_set_project_color(home, None).unwrap();
    assert_eq!(shell.management.error, None);
}

#[test]
fn the_wip_cap_steps_within_its_range() {
    let (mut shell, _dir) = shell();
    let cap = shell.view_model.wip.1;
    assert!(shell.list_adjust_wip_cap(1));
    assert_eq!(shell.view_model.wip.1, cap + 1);
    for _ in 0..40 {
        shell.list_adjust_wip_cap(-1);
    }
    assert_eq!(shell.view_model.wip.1, 1);
    assert!(!shell.list_adjust_wip_cap(-1), "no write at the floor");
    assert_eq!(shell.view_model.error(), None);
}

#[test]
fn the_delegate_picker_filters_confirms_and_refreshes_waiting() {
    let (mut shell, _dir) = shell();
    let id = capture(&mut shell, "chase invoice");
    shell.list_select(id);

    // No people yet: the picker refuses to open.
    assert_eq!(shell.list_handle_key(ViewKey::Delegate, false), None);
    assert_eq!(
        shell.view_model.error(),
        Some("There is no one to delegate to. Add someone in People first.")
    );
    assert_eq!(shell.list_delegate_picker(), None);

    person(&mut shell, "Priya");
    let sam = person(&mut shell, "Sam");
    shell.list_select(id);
    shell.list_handle_key(ViewKey::Delegate, false);
    let picker = shell.list_delegate_picker().unwrap();
    assert_eq!(picker.matches.len(), 2);
    assert_eq!(picker.selected, 0);
    assert_ne!(picker.chase_on.len(), 0);

    shell.list_delegate_picker_text("s\u{7}a");
    let picker = shell.list_delegate_picker().unwrap();
    assert_eq!(picker.query, "sa", "control characters are skipped");
    assert_eq!(picker.matches, vec![(sam, "Sam".to_owned())]);
    assert!(!shell.list_delegate_picker_key(DelegatePickerKey::Next));
    assert_eq!(shell.list_delegate_picker().unwrap().selected, 0, "clamped");

    assert!(shell.list_delegate_picker_key(DelegatePickerKey::Confirm));
    assert_eq!(shell.list_delegate_picker(), None, "closed");
    assert_eq!(state_of(&shell, id), State::Waiting);
    assert!(
        shell.waiting.rows.iter().any(|row| row.task_id == id),
        "Waiting was rebuilt"
    );

    // Waiting work cannot be delegated again.
    shell.list_choose_sidebar(SidebarKind::Waiting);
    shell.list_select(id);
    shell.list_handle_key(ViewKey::Delegate, false);
    assert_eq!(
        shell.view_model.error(),
        Some("That task is already waiting on someone. Pick another task.")
    );
    // Cancel closes an open picker.
    shell.view_model.delegate_picker = Some(tally_viewmodel::view_model::Picker::person());
    assert!(!shell.list_delegate_picker_key(DelegatePickerKey::Cancel));
    assert_eq!(shell.list_delegate_picker(), None);
}

#[test]
fn a_completion_refused_mid_animation_reports_the_notice() {
    let (mut shell, _dir) = shell();
    let id = capture(&mut shell, "one");
    capture(&mut shell, "two");
    assert!(shell.begin_completion(id));
    assert!(!shell.begin_completion(id), "already completing");
    // The task is dropped while its row animates.
    run(&mut shell, Command::Drop(id));
    let notice = shell.finish_completion(id).unwrap();
    assert!(
        notice.starts_with("Could not complete the task. "),
        "{notice}"
    );
    assert_eq!(shell.finish_completion(id), None, "nothing pending now");
}

#[test]
fn the_project_header_names_colour_icon_and_folder() {
    let (mut shell, _dir) = shell();
    assert_eq!(
        shell.list_project_header(),
        None,
        "All has no project header"
    );
    let home = project(&mut shell, "Home");
    let folder = match run(
        &mut shell,
        Command::CreateFolder {
            name: "Personal".to_owned(),
        },
    ) {
        Change::FolderCreated(id) => id,
        other => panic!("{other:?}"),
    };
    let _: FolderId = folder;
    run(
        &mut shell,
        Command::SetProjectFolder {
            project: home,
            folder: Some(folder),
        },
    );
    run(
        &mut shell,
        Command::SetIcon {
            target: IconTarget::Project(home),
            icon: Some("tabler:home".to_owned()),
        },
    );
    run(
        &mut shell,
        Command::SetProjectColor {
            id: home,
            color: Some("#42647F".to_owned()),
        },
    );
    shell.list_choose_sidebar(SidebarKind::Project(home));
    assert_eq!(
        shell.list_project_header(),
        Some(ProjectHeader {
            id: home,
            name: "Home".to_owned(),
            color: Some("#42647F".to_owned()),
            icon: Some("tabler:home".to_owned()),
            folder: Some("Personal".to_owned()),
        })
    );
    assert_ne!(shell.list_today_label().len(), 0);
}

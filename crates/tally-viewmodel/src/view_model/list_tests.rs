//! Tests for the list module.

use super::*;
use crate::view_model::shared::capture_preview;
use crate::view_model::test_support::{
    FIRST, MovableClock, SECOND, THIRD, UpdateFails, active_day_task, controller,
    controller_with_project, day_block, day_controller, fixture_task, now, waiting_controller,
};
use std::rc::Rc;
use tally_core::test_support::{
    FixedClock, MemSink, controller_with, date, started_task, ts, ts_within,
};
use tally_core::{
    BlockKind, Change, Command, Controller, ControllerSeed, DomainError, FolderId, Kind, LocalDate,
    PersonId, Priority, Project, ProjectId, Section, State, Task, TaskId, Timestamp, WipCap,
};

#[test]
fn sidebar_and_held_labels_have_portuguese_translations() {
    use crate::i18n::{Lang, t_in};

    assert_eq!(t_in(Lang::PtBr, "Projects"), "Projetos");
    assert_eq!(t_in(Lang::PtBr, "No section"), "Sem seção");
    assert_eq!(
        t_in(Lang::PtBr, "no swap fits — defer"),
        "nenhuma troca cabe — adie"
    );
}

fn badge(vm: &TaskListViewModel, kind: SidebarKind) -> u32 {
    vm.sidebar
        .iter()
        .find(|item| item.kind == kind)
        .map_or(0, |item| item.count)
}

#[test]
fn destructive_keys_ignore_repeat_but_navigation_does_not() {
    assert!(!ViewKey::Enter.accepts_repeat());
    assert!(!ViewKey::Snooze.accepts_repeat());
    assert!(!ViewKey::Start.accepts_repeat());
    assert!(!ViewKey::Drop.accepts_repeat());
    assert!(ViewKey::Down.accepts_repeat());
    assert!(ViewKey::Up.accepts_repeat());
}

#[test]
fn digit_keys_set_priority_and_keep_the_selection() {
    let tasks: Vec<Task> = (0..8)
        .map(|n| {
            let mut task = Task::new(&format!("task {n}"), ts(10 + n)).unwrap();
            task.priority = Priority::P4;
            task
        })
        .collect();
    let mut controller = controller_with(tasks, FixedClock::at(date(2026, 11, 25)));
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    let id = vm.rows[5];
    vm.selected = Some(id);

    assert!(!ViewKey::Priority(Priority::P1).accepts_repeat());
    let action = vm.handle_key(ViewKey::Priority(Priority::P1), &mut controller);

    assert_eq!(action, None);
    assert_eq!(controller.get(id).unwrap().priority, Priority::P1);
    assert_eq!(vm.selected, Some(id));
    assert_eq!(vm.rows[0], id, "the task re-sorts to the top");
    controller.undo().unwrap();
    assert_eq!(controller.get(id).unwrap().priority, Priority::P4);

    vm.selected = None;
    vm.handle_key(ViewKey::Priority(Priority::P2), &mut controller);
    assert!(vm.error().is_none());
}

#[test]
fn pressing_the_current_priority_again_writes_nothing() {
    let mut task = Task::new("only", ts(10)).unwrap();
    task.priority = Priority::P4;
    let mut controller = controller_with(vec![task], FixedClock::at(date(2026, 11, 25)));
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    let id = vm.rows[0];
    vm.selected = Some(id);

    vm.handle_key(ViewKey::Priority(Priority::P1), &mut controller);
    let events = controller.sink().events().len();
    vm.handle_key(ViewKey::Priority(Priority::P1), &mut controller);

    assert_eq!(controller.sink().events().len(), events, "no second event");
    controller.undo().unwrap();
    assert_eq!(controller.get(id).unwrap().priority, Priority::P4);
    assert!(!controller.can_undo(), "one press, one undo step");
}

#[test]
fn space_on_a_snoozed_row_starts_it_as_a_plain_started_row() {
    let mut controller = snoozed_controller();
    let mut vm = TaskListViewModel::on_all();
    vm.set_show_snoozed(true);
    vm.refresh(&controller, controller.now());
    let napping: TaskId = FIRST.parse().unwrap();
    vm.selected = Some(napping);

    let action = vm.handle_key(ViewKey::Start, &mut controller);

    assert_eq!(action, Some(ViewAction::Start(napping)));
    assert_eq!(controller.get(napping).unwrap().snooze_until, None);
    assert_eq!(vm.snoozed_count, 0);
    assert!(vm.display_rows.iter().all(|r| r.snoozed_label.is_empty()));
    let started: TaskId = THIRD.parse().unwrap();
    let awake: TaskId = SECOND.parse().unwrap();
    let position = |id| vm.rows.iter().position(|row| *row == id).unwrap();
    assert!(
        position(napping) < position(awake),
        "sorted with started rows"
    );
    assert!(position(started) < position(awake));
}

#[test]
fn query_backspace_removes_a_whole_grapheme() {
    let mut vm = TaskListViewModel::on_all();
    vm.query = "a👨‍👩‍👧‍👦".into();
    vm.backspace();
    assert_eq!(vm.query, "a");
}

fn three_row_list() -> (TaskListViewModel, [TaskId; 3]) {
    let tasks = [FIRST, SECOND, THIRD].map(|id| fixture_task(id, id));
    let ids = [tasks[0].id, tasks[1].id, tasks[2].id];
    let controller = controller_with(tasks.to_vec(), FixedClock::at(date(2026, 11, 25)));
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    assert_eq!(vm.rows, ids);
    (vm, ids)
}

#[test]
fn begin_complete_keeps_the_row_but_moves_the_cursor_to_the_next_open_row() {
    let (mut vm, [first, second, third]) = three_row_list();
    vm.selected = Some(first);

    assert!(vm.begin_complete(first));
    assert_eq!(vm.rows, [first, second, third], "the row stays to animate");
    assert!(vm.completing().contains(&first));
    assert_eq!(vm.selected, Some(second));

    assert!(vm.begin_complete(second));
    assert_eq!(vm.selected, Some(third));
    assert!(vm.begin_complete(third));
    assert_eq!(vm.selected, None, "every row is on its way out");
}

#[test]
fn begin_complete_on_the_last_row_steps_back_past_completing_rows() {
    let (mut vm, [first, second, third]) = three_row_list();
    assert!(vm.begin_complete(second));
    vm.selected = Some(third);
    assert!(vm.begin_complete(third));
    assert_eq!(vm.selected, Some(first));
}

#[test]
fn begin_complete_ignores_repeats_and_hidden_rows_and_leaves_other_selections() {
    let (mut vm, [first, second, _]) = three_row_list();
    vm.selected = Some(first);
    assert!(vm.begin_complete(second));
    assert_eq!(
        vm.selected,
        Some(first),
        "completing another row keeps the cursor"
    );
    assert!(!vm.begin_complete(second));
    assert!(!vm.begin_complete(TaskId::new()));
}

#[test]
fn pending_completions_drain_once_in_order() {
    let (mut vm, [first, second, third]) = three_row_list();
    vm.begin_complete(third);
    vm.begin_complete(first);
    vm.begin_complete(second);
    assert!(vm.take_completing(first));
    assert!(!vm.take_completing(first));
    assert_eq!(vm.take_all_completing(), [third, second]);
    assert_eq!(vm.take_all_completing(), []);
    assert!(!vm.completing().contains(&third));
}

#[test]
fn idle_wake_refreshes_at_the_deadline_without_losing_query_or_selection() {
    let day = date(2026, 11, 25);
    let until = ts_within(day, 10, 0);
    let mut waking = fixture_task(FIRST, "matching, hidden until ten");
    waking.snooze_until = Some(until);
    let selected = fixture_task(SECOND, "matching, always visible");
    let id = selected.id;
    let controller = controller_with(vec![waking, selected], FixedClock::at(day));
    let mut vm = TaskListViewModel::on_all();
    vm.query = "matching".into();
    vm.refresh(&controller, ts(100));
    let initial = Rc::clone(&vm.display_rows);

    assert!(!vm.refresh_for_time(&controller, ts_within(day, 9, 59)));
    assert!(Rc::ptr_eq(&vm.display_rows, &initial));
    assert_eq!(vm.rows, [id]);
    assert!(vm.refresh_for_time(&controller, until));
    assert_eq!(vm.rows, [FIRST.parse().unwrap(), id]);
    assert_eq!(vm.selected, Some(id));
    assert_eq!(vm.query, "matching");
    assert!(!vm.refresh_for_time(&controller, ts_within(day, 12, 0)));
}

#[test]
fn time_refresh_after_resume_catches_up_and_after_clock_rewind_hides_again() {
    let day = date(2026, 11, 25);
    let mut waking = fixture_task(FIRST, "wake later");
    waking.snooze_until = Some(ts_within(day, 10, 0));
    let controller = controller_with(vec![waking], FixedClock::at(day));
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    assert_eq!(vm.rows, [] as [TaskId; 0]);
    assert!(vm.refresh_for_time(&controller, ts_within(day, 18, 0)));
    assert_eq!(vm.rows, [FIRST.parse().unwrap()]);
    assert!(vm.refresh_for_time(&controller, now()));
    assert_eq!(vm.rows, [] as [TaskId; 0]);
}

fn vm_with_two_tasks() -> TaskListViewModel {
    let controller = controller();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    vm
}

fn vm_with_one_active_task() -> TaskListViewModel {
    let mut task = fixture_task(FIRST, "first");
    task.state = State::Active;
    let controller = controller_with(vec![task], FixedClock::at(date(2026, 11, 25)));
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    vm
}

fn controller_with_started(count: usize, cap: u8) -> Controller<MemSink> {
    Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: (0..count).map(|_| started_task()).collect(),
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::new(cap).unwrap(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    )
}

/// Three projects, one archived, with one open task in each live project and
/// one unassigned inbox task. The "Zed" project's task is its count.
fn controller_with_projects() -> (Controller<MemSink>, ProjectId, ProjectId, ProjectId) {
    let alpha = Project::new("Alpha", ts(1)).unwrap();
    let beta = Project::new("beta", ts(2)).unwrap();
    let mut archived = Project::new("Zed", ts(3)).unwrap();
    archived.archive(ts(4));

    let mut in_alpha = fixture_task(FIRST, "alpha task");
    in_alpha.project_id = Some(alpha.id);
    in_alpha.state = State::Active;
    let mut in_beta = fixture_task(SECOND, "beta task");
    in_beta.project_id = Some(beta.id);
    in_beta.state = State::Waiting;
    let mut in_archived = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAX", "old task");
    in_archived.project_id = Some(archived.id);
    in_archived.state = State::Active;
    let loose = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAY", "loose task");

    let alpha_id = alpha.id;
    let beta_id = beta.id;
    let archived_id = archived.id;
    let controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![in_alpha, in_beta, in_archived, loose],
            projects: vec![alpha, beta, archived],
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    );
    (controller, alpha_id, beta_id, archived_id)
}

/// Overdue, due today, later, undated, and a completed task due today.
fn controller_with_due_dates() -> Controller<MemSink> {
    let day = date(2026, 11, 25);
    let mut overdue = fixture_task(FIRST, "overdue");
    overdue.due_on = Some(date(2026, 11, 20));
    let mut today = fixture_task(SECOND, "today");
    today.due_on = Some(day);
    let mut later = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAX", "later");
    later.due_on = Some(date(2026, 12, 30));
    let undated = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAZ", "undated");
    let mut done = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAY", "done today");
    done.due_on = Some(day);
    done.complete(ts(20)).unwrap();
    controller_with(
        vec![overdue, today, later, undated, done],
        FixedClock::at(day),
    )
}

#[test]
fn space_starts_the_selected_task() {
    let mut vm = vm_with_one_active_task();
    let id = vm.rows.first().copied().unwrap();
    vm.selected = Some(id);
    let mut controller = controller();

    let action = vm.handle_key(ViewKey::Start, &mut controller);

    assert_eq!(action, Some(ViewAction::Start(id)));
    let task = controller.get(id).unwrap();
    assert_eq!(task.state, State::Active);
    assert!(task.started_at.is_some());
}

#[test]
fn space_refuses_to_start_waiting_work_and_keeps_its_delegation() {
    let mut task = fixture_task(FIRST, "waiting on priya");
    task.state = State::Waiting;
    let assignee = PersonId::new();
    task.assignee_id = Some(assignee);
    task.delegated_at = Some(ts(15));
    task.chase_on = Some(date(2026, 11, 27));
    let mut controller = controller_with(vec![task], FixedClock::at(date(2026, 11, 25)));
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    let id = vm.rows.first().copied().unwrap();
    vm.selected = Some(id);

    let action = vm.handle_key(ViewKey::Start, &mut controller);

    assert_eq!(action, None);
    let task = controller.get(id).unwrap();
    assert_eq!(task.state, State::Waiting);
    assert_eq!(task.assignee_id, Some(assignee));
    assert_eq!(task.chase_on, Some(date(2026, 11, 27)));
    assert_eq!(controller.wip().0, 0);
    let message = vm.error().unwrap();
    assert!(
        message.contains("Cannot start a task in the Waiting state"),
        "unexpected notice: {message}"
    );
}

#[test]
fn a_refused_start_keeps_the_task_unstarted_and_reports_the_cap() {
    let mut tasks = controller_with_started(8, 8);
    let Change::Captured(id) = tasks.dispatch(Command::Capture("ninth".into())).unwrap() else {
        unreachable!()
    };
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&tasks, now());
    // Started work leads the list, so the new capture is not first.
    vm.selected = Some(id);

    let action = vm.handle_key(ViewKey::Start, &mut tasks);

    assert_eq!(action, None);
    assert_eq!(tasks.get(id).unwrap().state, State::Inbox);
    assert!(tasks.get(id).unwrap().started_at.is_none());
    let message = vm.error().unwrap();
    assert!(message.contains("cap is 8"), "unexpected notice: {message}");
    assert_eq!(vm.wip, (8, 8));
}

#[test]
fn wip_meter_reflects_cap_and_count() {
    let controller = controller_with_started(3, 8);
    let mut vm = TaskListViewModel::on_all();

    vm.refresh(&controller, ts(100));

    assert_eq!(vm.wip, (3, 8));
}

#[test]
fn a_clamped_cap_change_clears_a_stale_error() {
    let mut controller = controller();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, controller.now());
    vm.error = Some("Could not change the WIP cap. old".to_owned());
    controller.dispatch(Command::SetWipCap(32)).unwrap();
    vm.refresh(&controller, controller.now());
    vm.error = Some("stale".to_owned());
    assert!(!vm.adjust_wip_cap(1, &mut controller), "clamped");
    assert_eq!(vm.error(), None);
}

#[test]
fn the_wip_meter_buttons_change_the_cap_within_bounds() {
    let mut controller = controller_with_started(0, 8);
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));

    assert!(vm.adjust_wip_cap(1, &mut controller));
    assert_eq!(vm.wip, (0, 9));
    for _ in 0..40 {
        vm.adjust_wip_cap(1, &mut controller);
    }
    assert_eq!(vm.wip, (0, 32), "the cap saturates at 32");
    for _ in 0..40 {
        vm.adjust_wip_cap(-1, &mut controller);
    }
    assert_eq!(vm.wip, (0, 1), "the cap saturates at 1");
}

#[test]
fn adjusting_the_cap_at_a_bound_changes_nothing() {
    let mut controller = controller_with_started(0, 32);
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));

    assert!(!vm.adjust_wip_cap(1, &mut controller));
    assert_eq!(vm.wip, (0, 32));
    assert!(vm.error().is_none());
}

#[test]
fn sidebar_lists_live_projects_by_name_with_counts_and_omits_archived_ones() {
    let (controller, alpha, beta, archived) = controller_with_projects();
    let mut vm = TaskListViewModel::on_all();

    vm.refresh(&controller, ts(100));

    let labels: Vec<&str> = vm.sidebar.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Today",
            "Inbox",
            "All tasks",
            "Waiting",
            "Projects",
            "Alpha",
            "beta"
        ]
    );
    assert_eq!(vm.sidebar[0].kind, SidebarKind::Today);
    assert_eq!(vm.sidebar[1].kind, SidebarKind::Inbox);
    assert_eq!(vm.sidebar[1].count, 1);
    assert_eq!(vm.sidebar[2].kind, SidebarKind::All);
    assert_eq!(vm.sidebar[2].count, 4, "every non-terminal task");
    assert_eq!(vm.sidebar[3].kind, SidebarKind::Waiting);
    assert_eq!(vm.sidebar[3].count, 1);
    assert_eq!(vm.sidebar[4].kind, SidebarKind::Heading);
    assert_eq!(vm.sidebar[5].kind, SidebarKind::Project(alpha));
    assert_eq!(vm.sidebar[5].count, 1);
    assert_eq!(vm.sidebar[6].kind, SidebarKind::Project(beta));
    assert_eq!(vm.sidebar[6].count, 1);
    assert!(
        !vm.sidebar
            .iter()
            .any(|item| item.kind == SidebarKind::Project(archived))
    );
    assert_eq!(vm.inbox_count, 1);
}

#[test]
fn inbox_count_covers_the_triage_queue() {
    let (controller, _, _, _) = controller_with_projects();
    let mut vm = TaskListViewModel::on_all();

    vm.refresh(&controller, ts(100));

    let inbox = vm
        .sidebar
        .iter()
        .find(|item| item.kind == SidebarKind::Inbox)
        .unwrap();
    assert_eq!(vm.inbox_count, 1);
    assert_eq!(inbox.count, 1);
}

#[test]
fn today_counts_tasks_due_today_or_earlier_and_still_open() {
    let controller = controller_with_due_dates();
    let mut vm = TaskListViewModel::on_all();

    vm.refresh(&controller, ts(100));

    let row = vm
        .sidebar
        .iter()
        .find(|item| item.kind == SidebarKind::Today)
        .unwrap();
    assert_eq!(row.count, 2);
}

#[test]
fn sidebar_badges_match_the_visible_rows_when_work_is_snoozed() {
    let day = date(2026, 11, 25);
    let alpha = Project::new("Alpha", ts(1)).unwrap();
    let alpha_id = alpha.id;
    let mut hidden = fixture_task(FIRST, "hidden today");
    hidden.project_id = Some(alpha_id);
    hidden.due_on = Some(day);
    hidden
        .snooze(ts(10), ts_within(date(2026, 11, 26), 9, 0))
        .unwrap();
    let mut visible = fixture_task(SECOND, "visible today");
    visible.project_id = Some(alpha_id);
    visible.due_on = Some(day);
    let controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![hidden, visible],
            projects: vec![alpha],
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(day)),
    );
    let mut vm = TaskListViewModel::on_all();

    vm.refresh(&controller, ts(100));

    let all = badge(&vm, SidebarKind::All);
    let today = badge(&vm, SidebarKind::Today);
    let project = badge(&vm, SidebarKind::Project(alpha_id));
    assert_eq!(all, 1, "the snoozed task is not visible under All");
    assert_eq!(today, 1, "the snoozed task is not visible under Today");
    assert_eq!(project, 1, "the snoozed task is not visible in its project");

    vm.handle_sidebar(SidebarKind::Today, &controller);
    assert_eq!(u32::try_from(vm.rows.len()).unwrap(), today);
    assert_eq!(vm.rows, [SECOND.parse().unwrap()]);

    vm.handle_sidebar(SidebarKind::Project(alpha_id), &controller);
    assert_eq!(u32::try_from(vm.rows.len()).unwrap(), project);
    assert_eq!(vm.rows, [SECOND.parse().unwrap()]);
}

#[test]
fn today_rolls_over_at_local_midnight() {
    let day = date(2026, 11, 25);
    let next = date(2026, 11, 26);
    let clock = MovableClock::at(day);
    let mut first = fixture_task(FIRST, "due first day");
    first.due_on = Some(day);
    let mut second = fixture_task(SECOND, "due second day");
    second.due_on = Some(next);
    let mut third = fixture_task(THIRD, "also due second day");
    third.due_on = Some(next);
    let controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![first, second, third],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(clock.clone()),
    );
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts_within(day, 9, 0));
    vm.handle_sidebar(SidebarKind::Today, &controller);
    assert_eq!(vm.rows, [FIRST.parse().unwrap()]);
    assert_eq!(badge(&vm, SidebarKind::Today), 1);
    assert!(
        !vm.refresh_for_time(&controller, ts_within(day, 12, 0)),
        "the same local day needs no rebuild"
    );

    clock.advance(ts_within(next, 9, 0), next);

    assert!(
        vm.refresh_for_time(&controller, ts_within(next, 9, 0)),
        "a new local date must rebuild the list"
    );
    assert_eq!(vm.view_filter, ViewFilter::Today);
    assert_eq!(
        vm.rows,
        [
            FIRST.parse().unwrap(),
            SECOND.parse().unwrap(),
            THIRD.parse().unwrap()
        ],
        "the first task is now overdue and the next day's tasks join Today"
    );
    assert_eq!(badge(&vm, SidebarKind::Today), 3);
    assert_eq!(badge(&vm, SidebarKind::All), 3);
}

#[test]
fn inbox_row_shows_only_tasks_waiting_to_be_triaged() {
    let (controller, _, _, _) = controller_with_projects();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    let loose: TaskId = "01ARZ3NDEKTSV4RRFFQ69G5FAY".parse().unwrap();
    let count = vm
        .sidebar
        .iter()
        .find(|item| item.kind == SidebarKind::Inbox)
        .unwrap()
        .count;

    let action = vm.handle_sidebar(SidebarKind::Inbox, &controller);

    assert_eq!(action, Some(ViewAction::Filter(ViewFilter::Inbox)));
    assert_eq!(vm.view_filter, ViewFilter::Inbox);
    assert_eq!(vm.rows, [loose]);
    assert_eq!(u32::try_from(vm.rows.len()).unwrap(), count);
}

#[test]
fn today_row_shows_overdue_and_due_today_but_not_later_or_undated() {
    let controller = controller_with_due_dates();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    let today_count = vm
        .sidebar
        .iter()
        .find(|item| item.kind == SidebarKind::Today)
        .unwrap()
        .count;

    let action = vm.handle_sidebar(SidebarKind::Today, &controller);

    assert_eq!(action, Some(ViewAction::Filter(ViewFilter::Today)));
    assert_eq!(vm.view_filter, ViewFilter::Today);
    assert_eq!(
        vm.rows,
        [FIRST.parse().unwrap(), SECOND.parse().unwrap()],
        "overdue first, then due today; later, undated, and done stay out"
    );
    assert_eq!(u32::try_from(vm.rows.len()).unwrap(), today_count);

    let action = vm.handle_sidebar(SidebarKind::All, &controller);

    assert_eq!(action, Some(ViewAction::Filter(ViewFilter::All)));
    assert_eq!(vm.view_filter, ViewFilter::All);
    assert_eq!(vm.rows.len(), 4, "the four non-terminal tasks");
}

#[test]
fn choosing_a_project_filters_the_rows_and_choosing_all_clears_it() {
    let (controller, alpha, _, _) = controller_with_projects();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    assert_eq!(vm.rows.len(), 4);

    let action = vm.handle_sidebar(SidebarKind::Project(alpha), &controller);

    assert_eq!(action, Some(ViewAction::Filter(ViewFilter::Project(alpha))));
    assert_eq!(vm.view_filter, ViewFilter::Project(alpha));
    assert_eq!(vm.rows, [FIRST.parse().unwrap()]);

    let action = vm.handle_sidebar(SidebarKind::All, &controller);

    assert_eq!(action, Some(ViewAction::Filter(ViewFilter::All)));
    assert_eq!(vm.view_filter, ViewFilter::All);
    assert_eq!(vm.rows.len(), 4);
    assert_eq!(
        vm.handle_sidebar(SidebarKind::All, &controller),
        None,
        "re-choosing the current view is a no-op"
    );
}

#[test]
fn switching_filters_clears_the_selection() {
    let (mut controller, alpha, beta, _) = controller_with_projects();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    vm.handle_sidebar(SidebarKind::Project(alpha), &controller);
    assert_eq!(vm.rows, [FIRST.parse().unwrap()]);

    // The old task is still in All, but a view change drops the cursor so a
    // stray Enter cannot act on something the person did not pick here.
    vm.handle_sidebar(SidebarKind::All, &controller);
    assert_eq!(vm.selected, None);

    vm.handle_sidebar(SidebarKind::Project(beta), &controller);
    assert_eq!(vm.rows, [SECOND.parse().unwrap()]);
    assert_eq!(vm.selected, None);

    // The next arrow re-establishes a selection inside the new view.
    vm.handle_key(ViewKey::Down, &mut controller);
    assert_eq!(vm.selected, Some(SECOND.parse().unwrap()));
}

#[test]
fn a_move_after_a_filter_change_lands_on_the_near_row_not_the_second_one() {
    let alpha = Project::new("Alpha", ts(1)).unwrap();
    let alpha_id = alpha.id;
    let mut first = fixture_task(FIRST, "first alpha");
    first.project_id = Some(alpha_id);
    let mut second = fixture_task(SECOND, "second alpha");
    second.project_id = Some(alpha_id);
    let mut loose = fixture_task(THIRD, "loose");
    loose.state = State::Waiting;
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![first, second, loose],
            projects: vec![alpha],
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    );
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    assert_eq!(vm.selected, Some(FIRST.parse().unwrap()));

    vm.handle_sidebar(SidebarKind::Project(alpha_id), &controller);
    assert_eq!(vm.selected, None);

    // Up from no selection lands on the last row. Down then applies a
    // delta from there, but neither may skip the near row on first press.
    vm.handle_key(ViewKey::Up, &mut controller);
    assert_eq!(vm.selected, Some(SECOND.parse().unwrap()));

    vm.selected = None;
    vm.handle_key(ViewKey::Down, &mut controller);
    assert_eq!(
        vm.selected,
        Some(FIRST.parse().unwrap()),
        "Down must establish the cursor on the first row"
    );

    let action = vm.handle_key(ViewKey::Enter, &mut controller);

    assert_eq!(action, Some(ViewAction::Complete(FIRST.parse().unwrap())));
    assert_eq!(
        controller.get(FIRST.parse().unwrap()).unwrap().state,
        State::Done
    );
    assert_eq!(
        controller.get(SECOND.parse().unwrap()).unwrap().state,
        State::Inbox,
        "Enter must not act on the row below"
    );
}

#[test]
fn x_drops_a_started_active_task_and_lowers_wip() {
    let task = started_task();
    let id = task.id;
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![task],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    );
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    assert_eq!(vm.selected, Some(id));
    assert_eq!(vm.wip, (1, 8));

    let action = vm.handle_key(ViewKey::Drop, &mut controller);

    assert_eq!(action, Some(ViewAction::Drop(id)));
    assert_eq!(controller.get(id).unwrap().state, State::Dropped);
    assert_eq!(vm.wip, (0, 8));
    assert_eq!(vm.rows, [] as [TaskId; 0]);
}

#[test]
fn project_rows_show_section_names_and_follow_section_position() {
    let project = Project::new("Work", ts(1)).unwrap();
    let project_id = project.id;
    let later = Section::new(project_id, "Later", 1).unwrap();
    let now_section = Section::new(project_id, "Now", 0).unwrap();
    let mut first = fixture_task(FIRST, "first");
    first
        .assign_section(Some(later.id), Some(project_id), ts(11))
        .unwrap();
    let mut second = fixture_task(SECOND, "second");
    second
        .assign_section(Some(now_section.id), Some(project_id), ts(11))
        .unwrap();
    let mut third = fixture_task(THIRD, "third");
    third
        .assign_section(Some(later.id), Some(project_id), ts(11))
        .unwrap();
    let mut loose = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAZ", "loose");
    loose.project_id = Some(project_id);
    let controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![first, second, third, loose],
            projects: vec![project],
            sections: vec![later, now_section],
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    );
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));

    vm.handle_sidebar(SidebarKind::Project(project_id), &controller);

    assert_eq!(
        vm.rows,
        [
            SECOND.parse().unwrap(),
            FIRST.parse().unwrap(),
            THIRD.parse().unwrap(),
            "01ARZ3NDEKTSV4RRFFQ69G5FAZ".parse().unwrap(),
        ],
        "Now, then Later in existing order, then leftover work"
    );
    let meta = |id: &str| {
        vm.display_rows
            .iter()
            .find(|row| row.id == id.parse().unwrap())
            .map(|row| row.meta.clone())
            .unwrap()
    };
    // The project view drops the project and the section: the title and the
    // headings say them.
    assert_eq!(meta(SECOND), "");
    assert_eq!(meta(FIRST), "");
    assert_eq!(meta("01ARZ3NDEKTSV4RRFFQ69G5FAZ"), "");
    assert_eq!(
        vm.headings
            .iter()
            .map(|heading| (heading.at, heading.section.is_some()))
            .collect::<Vec<_>>(),
        [(0, true), (1, true), (3, false)],
        "two sections, then a No section heading before the leftover work"
    );
    assert_eq!(vm.headings[2].name, "No section");
}

#[test]
fn enter_completes_the_selected_row_and_advances() {
    let mut vm = vm_with_two_tasks();
    vm.selected = vm.rows.first().copied();
    let action = vm.handle_key(ViewKey::Enter, &mut controller());
    assert!(matches!(action, Some(ViewAction::Complete(_))));
}

#[test]
fn selection_stops_at_the_ends() {
    let mut vm = vm_with_two_tasks();
    vm.selected = vm.rows.first().copied();
    vm.handle_key(ViewKey::Up, &mut controller());
    assert_eq!(vm.selected, vm.rows.first().copied());
}

#[test]
fn enter_persists_the_completion_and_selects_the_next_row() {
    let mut controller = controller();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    let first = vm.rows.first().copied().unwrap();
    let second = vm.rows.get(1).copied().unwrap();
    assert_eq!(vm.selected, Some(first));

    let action = vm.handle_key(ViewKey::Enter, &mut controller);

    assert_eq!(action, Some(ViewAction::Complete(first)));
    assert_eq!(vm.selected, Some(second));
    assert!(!vm.rows.contains(&first));
    assert_eq!(controller.get(first).unwrap().state, State::Done);
}

#[test]
fn a_failed_completion_keeps_the_row_and_reports_the_error() {
    let tasks = vec![fixture_task(FIRST, "first"), fixture_task(SECOND, "second")];
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks,
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: tally_core::WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        UpdateFails::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    );
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    let first = vm.selected.unwrap();

    let action = vm.handle_key(ViewKey::Enter, &mut controller);

    assert_eq!(action, None);
    assert_eq!(
        vm.rows.len(),
        2,
        "the row stays because nothing was written"
    );
    assert_eq!(vm.selected, Some(first));
    assert!(vm.error().is_some());
}

#[test]
fn refresh_builds_the_display_rows() {
    let controller = controller();
    let mut vm = TaskListViewModel::on_all();
    assert_eq!(vm.display_rows.len(), 0);

    vm.refresh(&controller, ts(100));

    let rows = vm.display_rows.as_slice();
    assert_eq!(rows.len(), 2);
    let first = rows.first().unwrap();
    assert_eq!(first.id, FIRST.parse().unwrap());
    assert_eq!(first.title, "first");
    assert_eq!(first.priority, "P4");
}

#[test]
fn a_new_view_model_opens_on_today() {
    assert_eq!(TaskListViewModel::new().view_filter, ViewFilter::Today);
}

#[test]
fn started_rows_lead_the_all_and_today_lists() {
    let day = date(2026, 11, 25);
    let mut plain = fixture_task(FIRST, "plain");
    plain.state = State::Active;
    plain.due_on = Some(day);
    let mut started = fixture_task(SECOND, "started");
    started.state = State::Active;
    started.started_at = Some(ts(20));
    started.due_on = Some(day);
    let mut inbox = fixture_task(THIRD, "inbox with a stamp");
    inbox.started_at = Some(ts(20));
    inbox.due_on = Some(day);
    let controller = controller_with(vec![plain, started, inbox], FixedClock::at(day));

    for filter in [ViewFilter::All, ViewFilter::Today] {
        let mut vm = TaskListViewModel::showing(filter);
        vm.refresh(&controller, ts(100));
        let flags: Vec<bool> = vm.display_rows.iter().map(|row| row.started).collect();
        assert_eq!(flags, [true, false, false], "{filter:?}");
        assert_eq!(vm.display_rows[0].id, SECOND.parse().unwrap(), "{filter:?}");
    }
}

#[test]
fn overdue_rows_follow_started_rows() {
    let day = date(2026, 11, 25);
    let mut plain = fixture_task(FIRST, "plain");
    plain.priority = Priority::P1;
    let mut overdue = fixture_task(SECOND, "overdue");
    overdue.priority = Priority::P2;
    overdue.due_on = Some(date(2026, 11, 24));
    let mut started = fixture_task(THIRD, "started");
    started.priority = Priority::P3;
    started.state = State::Active;
    started.started_at = Some(ts(20));
    let mut due_today = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAZ", "due today");
    due_today.priority = Priority::P1;
    due_today.due_on = Some(day);
    let ids = [FIRST, SECOND, THIRD, "01ARZ3NDEKTSV4RRFFQ69G5FAZ"].map(|id| id.parse().unwrap());

    let all = controller_with(
        vec![
            plain.clone(),
            overdue.clone(),
            started.clone(),
            due_today.clone(),
        ],
        FixedClock::at(day),
    );
    let mut vm = TaskListViewModel::showing(ViewFilter::All);
    vm.refresh(&all, ts(100));
    // Started, then overdue, then the index order for the rest.
    assert_eq!(vm.rows, [ids[2], ids[1], ids[3], ids[0]], "All");

    let mut vm = TaskListViewModel::showing(ViewFilter::Today);
    vm.refresh(&all, ts(100));
    assert_eq!(vm.rows, [ids[2], ids[1], ids[3]], "Today");

    let project = Project::new("Work", ts(1)).unwrap();
    let project_id = project.id;
    let now_section = Section::new(project_id, "Now", 0).unwrap();
    let later = Section::new(project_id, "Later", 1).unwrap();
    for (task, section) in [
        (&mut plain, &now_section),
        (&mut overdue, &now_section),
        (&mut started, &now_section),
        (&mut due_today, &later),
    ] {
        task.assign_section(Some(section.id), Some(project_id), ts(11))
            .unwrap();
    }
    let controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![plain, overdue, started, due_today],
            projects: vec![project],
            sections: vec![now_section, later],
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(day)),
    );
    let mut vm = TaskListViewModel::showing(ViewFilter::Project(project_id));
    vm.refresh(&controller, ts(100));
    assert_eq!(vm.rows, [ids[2], ids[1], ids[0], ids[3]], "project");
}

#[test]
fn today_includes_started_undated_and_future_work_and_counts_it() {
    let day = date(2026, 11, 25);
    let mut due = fixture_task(FIRST, "due today");
    due.due_on = Some(day);
    let mut started_undated = fixture_task(SECOND, "started undated");
    started_undated.state = State::Active;
    started_undated.started_at = Some(ts(20));
    let mut started_later = fixture_task(THIRD, "started later");
    started_later.state = State::Active;
    started_later.started_at = Some(ts(20));
    started_later.due_on = Some(date(2026, 12, 30));
    let mut later = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAY", "later, not started");
    later.due_on = Some(date(2026, 12, 30));
    let undated = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAZ", "undated");
    let controller = controller_with(
        vec![due, started_undated, started_later, later, undated],
        FixedClock::at(day),
    );

    let mut vm = TaskListViewModel::showing(ViewFilter::Today);
    vm.refresh(&controller, ts(100));

    let titles: Vec<&str> = vm.display_rows.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(titles.len(), 3, "{titles:?}");
    assert!(titles.contains(&"started undated"));
    assert!(titles.contains(&"started later"));
    assert!(titles.contains(&"due today"));
    let badge = vm
        .sidebar
        .iter()
        .find(|item| item.kind == SidebarKind::Today)
        .unwrap()
        .count;
    assert_eq!(badge, 3, "the badge uses the same predicate as the rows");
}

#[test]
fn rows_carry_the_due_label_and_tone_and_meta_omits_the_date() {
    let day = date(2026, 11, 25);
    let mut overdue = fixture_task(FIRST, "overdue");
    overdue.due_on = Some(date(2026, 11, 24));
    let mut today = fixture_task(SECOND, "today");
    today.due_on = Some(day);
    today.deadline_on = Some(date(2026, 11, 27));
    let mut later = fixture_task(THIRD, "later");
    later.due_on = Some(date(2026, 12, 12));
    later.deadline_on = Some(date(2026, 12, 20));
    let undated = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAZ", "undated");

    let row =
        |task: &Task| TaskListRow::from_task(task, Some("Work"), None, None, day, String::new());
    let overdue = row(&overdue);
    assert_eq!(overdue.due_label, "From yesterday");
    assert_eq!(overdue.due_tone, DueTone::Overdue);
    assert_eq!(overdue.meta, "Work");
    let today = row(&today);
    assert_eq!(today.due_label, "Today");
    assert_eq!(today.due_tone, DueTone::Today);
    assert_eq!(today.meta, "by Fri · Work");
    let later = row(&later);
    assert_eq!(later.due_label, "12 Dec");
    assert_eq!(later.due_tone, DueTone::None);
    assert_eq!(later.meta, "by 20 Dec · Work");
    let undated = row(&undated);
    assert_eq!(undated.due_label, "");
    assert_eq!(undated.due_tone, DueTone::None);
    assert!(!undated.started);
}

#[test]
fn meta_line_starts_with_the_deadline_then_the_project_without_a_priority() {
    let day = date(2026, 11, 25);
    let mut task = fixture_task(FIRST, "ship");
    task.priority = Priority::P2;
    task.deadline_on = Some(date(2026, 11, 27));
    let row = TaskListRow::from_task(&task, Some("Launch"), None, None, day, String::new());
    assert_eq!(row.meta, "by Fri · Launch");
    let row = TaskListRow::from_task(&task, None, None, None, day, String::new());
    assert_eq!(row.meta, "by Fri");
}

#[test]
fn waiting_meta_says_to_chase_once_the_chase_date_has_passed() {
    let day = date(2026, 11, 25);
    let mut task = fixture_task(FIRST, "ask");
    task.state = State::Waiting;
    task.chase_on = Some(date(2026, 11, 24));
    let row = TaskListRow::from_task(&task, Some("Launch"), None, Some("Ana"), day, String::new());
    assert_eq!(row.meta, "Launch · → Ana · to chase");
    let row = TaskListRow::from_task(&task, None, None, Some("Ana"), day, String::new());
    assert_eq!(row.meta, "→ Ana · to chase", "no leading separator");
    task.chase_on = Some(day);
    let row = TaskListRow::from_task(&task, None, None, None, day, String::new());
    assert_eq!(row.meta, "chase today");
}

#[test]
fn only_refresh_rebuilds_the_cached_display_rows() {
    let mut controller = controller();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    let cached = Rc::clone(&vm.display_rows);

    for key in [
        ViewKey::Down,
        ViewKey::Up,
        ViewKey::CmdK,
        ViewKey::Escape,
        ViewKey::Snooze,
    ] {
        vm.handle_key(key, &mut controller);
        assert!(
            Rc::ptr_eq(&vm.display_rows, &cached),
            "{key:?} rebuilt the display rows"
        );
    }
    vm.handle_key(ViewKey::Enter, &mut controller);
    assert!(
        Rc::ptr_eq(&vm.display_rows, &cached),
        "Enter rebuilt the display rows outside refresh"
    );

    vm.handle_key_in_mode(ViewKey::Enter, true, &mut controller);
    assert!(
        Rc::ptr_eq(&vm.display_rows, &cached),
        "search-mode Enter rebuilt the display rows"
    );

    vm.refresh(&controller, ts(100));
    assert!(
        !Rc::ptr_eq(&vm.display_rows, &cached),
        "refresh must replace the cache"
    );
}

#[test]
fn enter_in_list_mode_completes_and_enter_in_search_mode_only_focuses_the_list() {
    let mut list_controller = controller();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&list_controller, now());
    let first = vm.selected.unwrap();

    let action = vm.handle_key_in_mode(ViewKey::Enter, false, &mut list_controller);

    assert_eq!(action, Some(ViewAction::Complete(first)));
    assert_eq!(list_controller.get(first).unwrap().state, State::Done);

    let mut search_controller = controller();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&search_controller, now());
    let selected = vm.selected;
    let rows = vm.rows.clone();

    let action = vm.handle_key_in_mode(ViewKey::Enter, true, &mut search_controller);

    assert_eq!(action, Some(ViewAction::FocusList));
    assert_eq!(
        search_controller.get(first).unwrap().state,
        State::Inbox,
        "Enter in search mode must not complete anything"
    );
    assert_eq!(vm.rows, rows);
    assert_eq!(vm.selected, selected);
}

#[test]
fn escape_in_search_mode_clears_the_query() {
    let mut vm = vm_with_two_tasks();
    vm.query = "first".into();

    let action = vm.handle_key_in_mode(ViewKey::Escape, true, &mut controller());

    assert_eq!(action, Some(ViewAction::ClearSearch));
    assert_eq!(vm.query, "");
}

#[test]
fn a_snoozed_task_leaves_the_list_after_refresh() {
    let mut controller = controller();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    let first = vm.selected.unwrap();
    let second = vm.rows.get(1).copied().unwrap();
    let until = ts_within(date(2026, 11, 26), 9, 0);
    controller
        .dispatch(Command::Snooze { id: first, until })
        .unwrap();

    vm.refresh(&controller, ts(100));

    assert!(!vm.rows.contains(&first));
    assert_eq!(vm.selected, Some(second));
}

#[test]
fn down_and_up_move_one_row_and_clamp_at_the_ends() {
    let mut vm = vm_with_two_tasks();
    let first = vm.rows.first().copied().unwrap();
    let second = vm.rows.get(1).copied().unwrap();
    assert_eq!(vm.selected, Some(first), "the first row starts selected");

    vm.handle_key(ViewKey::Down, &mut controller());
    assert_eq!(vm.selected, Some(second));

    vm.handle_key(ViewKey::Down, &mut controller());
    assert_eq!(vm.selected, Some(second), "down stops at the last row");

    vm.handle_key(ViewKey::Up, &mut controller());
    assert_eq!(vm.selected, Some(first));
}

#[test]
fn refresh_keeps_the_selected_task_when_it_is_still_visible() {
    let controller = controller();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    let second = vm.rows.get(1).copied().unwrap();
    vm.selected = Some(second);

    vm.refresh(&controller, ts(100));

    assert_eq!(vm.selected, Some(second));
}

#[test]
fn refresh_selects_the_row_that_took_the_removed_row_s_place() {
    let mut controller = controller();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    let first = vm.rows.first().copied().unwrap();
    let second = vm.rows.get(1).copied().unwrap();
    controller
        .dispatch(tally_core::Command::Complete(first))
        .unwrap();

    vm.refresh(&controller, ts(100));

    assert_eq!(vm.rows, vec![second]);
    assert_eq!(vm.selected, Some(second));
}

#[test]
fn refresh_clamps_the_selection_when_the_last_row_disappears() {
    let mut controller = controller();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    let first = vm.rows.first().copied().unwrap();
    let second = vm.rows.get(1).copied().unwrap();
    vm.selected = Some(second);
    controller
        .dispatch(tally_core::Command::Complete(second))
        .unwrap();

    vm.refresh(&controller, ts(100));

    assert_eq!(vm.rows, vec![first]);
    assert_eq!(vm.selected, Some(first));
}

#[test]
fn refresh_of_an_empty_list_clears_the_selection() {
    let empty = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
    let mut vm = TaskListViewModel::on_all();

    vm.refresh(&empty, now());

    assert_eq!(vm.rows.len(), 0);
    assert_eq!(vm.selected, None);
    assert_eq!(vm.handle_key(ViewKey::Enter, &mut controller()), None);
}

#[test]
fn refresh_uses_the_query_to_filter_rows() {
    let controller = controller();
    let mut vm = TaskListViewModel::on_all();
    vm.query = "second".into();

    vm.refresh(&controller, ts(100));

    assert_eq!(vm.rows, vec![SECOND.parse().unwrap()]);
}

#[test]
fn refresh_hides_completed_tasks() {
    let mut controller = controller();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    let first = vm.rows.first().copied().unwrap();
    controller
        .dispatch(tally_core::Command::Complete(first))
        .unwrap();

    vm.refresh(&controller, ts(100));

    assert!(!vm.rows.contains(&first));
}

#[test]
fn refresh_hides_tasks_snoozed_into_the_future() {
    let mut snoozed = fixture_task(SECOND, "later");
    snoozed
        .snooze(ts(10), ts_within(date(2026, 11, 26), 9, 0))
        .unwrap();
    let controller = controller_with(
        vec![fixture_task(FIRST, "first"), snoozed],
        FixedClock::at(date(2026, 11, 25)),
    );
    let mut vm = TaskListViewModel::on_all();

    vm.refresh(&controller, ts(100));

    assert_eq!(vm.rows, vec![FIRST.parse().unwrap()]);
}

#[test]
fn cmd_k_asks_the_view_to_focus_search_without_changing_the_query() {
    let mut vm = vm_with_two_tasks();
    vm.query = "keep".into();

    let action = vm.handle_key(ViewKey::CmdK, &mut controller());

    assert_eq!(action, Some(ViewAction::FocusSearch));
    assert_eq!(vm.query, "keep");
}

#[test]
fn snooze_asks_the_view_to_snooze_the_selected_row_and_keeps_it_selected() {
    let mut vm = vm_with_two_tasks();
    let selected = vm.selected.unwrap();

    let action = vm.handle_key(ViewKey::Snooze, &mut controller());

    assert_eq!(action, Some(ViewAction::Snooze(selected)));
    assert_eq!(vm.selected, Some(selected));
    assert_eq!(vm.rows.len(), 2, "the view model does not dispatch snooze");
}

fn snoozed_fixture(id: &str, title: &str, until: Timestamp) -> Task {
    let mut task = fixture_task(id, title);
    task.state = State::Active;
    task.snooze_until = Some(until);
    task
}

fn monday_nine() -> Timestamp {
    ts_within(date(2026, 11, 30), 9, 0)
}

fn snoozed_controller() -> Controller<MemSink> {
    controller_with(
        vec![
            snoozed_fixture(FIRST, "napping", monday_nine()),
            {
                let mut task = fixture_task(SECOND, "awake");
                task.state = State::Active;
                task
            },
            {
                let mut task = fixture_task(THIRD, "started");
                task.state = State::Active;
                task.started_at = Some(ts(20));
                task
            },
        ],
        FixedClock::at(date(2026, 11, 25)),
    )
}

#[test]
fn show_snoozed_lists_snoozed_rows_last_with_a_label() {
    let controller = snoozed_controller();
    let now = controller.now();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, now);
    let awake_order = vm.rows.clone();
    assert_eq!(awake_order.len(), 2);
    assert_eq!(vm.snoozed_count, 1);

    vm.set_show_snoozed(true);
    vm.refresh(&controller, now);
    let napping: TaskId = FIRST.parse().unwrap();
    assert_eq!(vm.rows.len(), 3);
    assert_eq!(vm.rows[..2], awake_order[..], "awake order is unchanged");
    assert_eq!(vm.rows[2], napping);
    assert_eq!(vm.display_rows[2].snoozed_label, "snoozed until Mon 09:00");
    assert!(
        vm.display_rows[..2]
            .iter()
            .all(|r| r.snoozed_label.is_empty())
    );
    assert_eq!(vm.snoozed_count, 1);

    vm.set_show_snoozed(false);
    vm.refresh(&controller, now);
    assert_eq!(vm.rows, awake_order);
    assert_eq!(vm.snoozed_count, 1);
}

/// An active copy repeating every three days, due on 2026-12-11.
fn upcoming_fixture(id: &str, title: &str) -> Task {
    let mut task = fixture_task(id, title);
    task.state = State::Active;
    task.due_on = Some(date(2026, 12, 11));
    task.recurrence = Some(tally_core::Recurrence::EveryDays(3));
    task.recur_anchor = task.due_on;
    task.series_id = Some(task.id);
    task
}

#[test]
fn snoozed_count_includes_upcoming_copies() {
    let mut later = fixture_task(SECOND, "file the taxes");
    later.state = State::Active;
    later.due_on = Some(date(2026, 12, 11));
    let controller = controller_with(
        vec![upcoming_fixture(FIRST, "water the plants"), later],
        FixedClock::at(date(2026, 12, 8)),
    );
    let now = controller.now();
    let upcoming: TaskId = FIRST.parse().unwrap();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, now);
    assert_eq!(
        vm.rows,
        [SECOND.parse::<TaskId>().unwrap()],
        "a plain task due later stays visible; the upcoming copy is hidden"
    );
    assert_eq!(vm.snoozed_count, 1);
    assert_eq!(
        badge(&vm, SidebarKind::All),
        1,
        "the sidebar counts what the list shows"
    );

    vm.set_show_snoozed(true);
    vm.refresh(&controller, now);
    assert_eq!(vm.rows.len(), 2);
    assert_eq!(vm.rows[1], upcoming, "upcoming rows sort last");
    let expected = format!(
        "next on {}",
        crate::i18n::long_date(crate::i18n::Lang::En, date(2026, 12, 11))
    );
    assert_eq!(expected, "next on Friday, 11 December");
    assert_eq!(vm.display_rows[1].snoozed_label, expected);
    assert_eq!(vm.display_rows[0].snoozed_label, "");
    assert_eq!(vm.snoozed_count, 1);
}

#[test]
fn upcoming_label_names_the_preferred_block() {
    let mut copy = upcoming_fixture(FIRST, "water the plants");
    copy.pref_block = Some(tally_core::PreferredBlock {
        start_min: 9 * 60,
        kind: BlockKind::Admin,
    });
    let controller = controller_with(vec![copy], FixedClock::at(date(2026, 12, 8)));
    let mut vm = TaskListViewModel::on_all();
    vm.set_show_snoozed(true);
    vm.refresh(&controller, controller.now());
    assert_eq!(
        vm.display_rows[0].snoozed_label,
        "next on Friday, 11 December · 09:00 Admin"
    );
}

/// An active copy repeating every three days, due and anchored on `due`.
fn recurring_due(id: &str, title: &str, due: LocalDate) -> Task {
    let mut task = upcoming_fixture(id, title);
    task.due_on = Some(due);
    task.recur_anchor = Some(due);
    task
}

#[test]
fn list_row_shows_repeat_label() {
    let day = date(2026, 12, 8);
    let copy = recurring_due(FIRST, "water the plants", day);
    let row = TaskListRow::from_task(&copy, Some("Home"), None, None, day, String::new());
    assert_eq!(row.repeat_label, "every 3 days");
}

#[test]
fn a_plain_row_is_unchanged_by_repeat_labels() {
    let day = date(2026, 12, 8);
    let mut plain = fixture_task(FIRST, "water the plants");
    plain.state = State::Active;
    plain.due_on = Some(day);
    plain.deadline_on = Some(date(2026, 12, 10));
    let row = TaskListRow::from_task(&plain, Some("Home"), None, None, day, String::new());
    assert_eq!(row.repeat_label, "");
    assert_eq!(row.meta, "by Thu · Home");
    assert_eq!(row.due_label, "Today");
    assert_eq!(row.snoozed_label, "");
    let mut copy = plain;
    copy.recurrence = Some(tally_core::Recurrence::EveryDays(3));
    copy.recur_anchor = Some(day);
    copy.series_id = Some(copy.id);
    let repeating = TaskListRow::from_task(&copy, Some("Home"), None, None, day, String::new());
    assert_eq!(repeating.meta, row.meta, "the rule has its own field");
    assert_eq!(repeating.due_label, row.due_label);
}

fn list_over(task: Task) -> (Controller<MemSink>, TaskListViewModel) {
    let controller = controller_with(vec![task], FixedClock::at(date(2026, 12, 8)));
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, controller.now());
    (controller, vm)
}

#[test]
fn completing_recurring_row_sets_next_on_notice() {
    let (mut controller, mut vm) =
        list_over(recurring_due(FIRST, "water the plants", date(2026, 12, 8)));
    assert_eq!(vm.selected, Some(FIRST.parse().unwrap()));
    let action = vm.handle_key(ViewKey::Enter, &mut controller);
    assert_eq!(action, Some(ViewAction::Complete(FIRST.parse().unwrap())));
    assert_eq!(vm.error(), None);
    assert_eq!(
        vm.take_notice().as_deref(),
        Some("Completed “water the plants” · next on Friday, 11 December")
    );
    assert_eq!(vm.take_notice(), None, "taken once");
}

#[test]
fn completing_a_late_recurring_row_says_dates_were_skipped() {
    let (mut controller, mut vm) =
        list_over(recurring_due(FIRST, "water the plants", date(2026, 12, 1)));
    vm.handle_key(ViewKey::Enter, &mut controller);
    assert_eq!(
        vm.take_notice().as_deref(),
        Some(
            "Completed “water the plants” · next on Thursday, 10 December \
             (skipped dates already passed)"
        )
    );
}

#[test]
fn dropping_a_recurring_row_sets_next_on_notice() {
    let (mut controller, mut vm) =
        list_over(recurring_due(FIRST, "water the plants", date(2026, 12, 8)));
    let action = vm.handle_key(ViewKey::Drop, &mut controller);
    assert_eq!(action, Some(ViewAction::Drop(FIRST.parse().unwrap())));
    assert_eq!(
        vm.take_notice().as_deref(),
        Some("Dropped “water the plants” · next on Friday, 11 December")
    );
}

#[test]
fn completing_or_dropping_a_plain_row_sets_no_notice() {
    let mut plain = fixture_task(FIRST, "file the taxes");
    plain.state = State::Active;
    plain.due_on = Some(date(2026, 12, 8));
    let mut other = plain.clone();
    other.id = SECOND.parse().unwrap();
    let mut controller = controller_with(vec![plain, other], FixedClock::at(date(2026, 12, 8)));
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, controller.now());
    assert!(vm.handle_key(ViewKey::Enter, &mut controller).is_some());
    assert_eq!(vm.take_notice(), None);
    assert!(vm.handle_key(ViewKey::Drop, &mut controller).is_some());
    assert_eq!(vm.take_notice(), None);
}

#[test]
fn snooze_key_on_an_upcoming_copy_asks_to_snooze_it() {
    let mut controller = controller_with(
        vec![upcoming_fixture(FIRST, "water the plants")],
        FixedClock::at(date(2026, 12, 8)),
    );
    let mut vm = TaskListViewModel::on_all();
    vm.set_show_snoozed(true);
    vm.refresh(&controller, controller.now());
    let upcoming: TaskId = FIRST.parse().unwrap();
    vm.selected = Some(upcoming);
    assert_eq!(
        vm.handle_key(ViewKey::Snooze, &mut controller),
        Some(ViewAction::Snooze(upcoming)),
        "there is no snooze to wake"
    );
}

#[test]
fn snooze_key_on_an_upcoming_copy_with_an_elapsed_snooze_asks_to_snooze_it() {
    let mut copy = upcoming_fixture(FIRST, "water the plants");
    copy.snooze_until = Some(FixedClock::at(date(2026, 12, 1)).now);
    let mut controller = controller_with(vec![copy], FixedClock::at(date(2026, 12, 8)));
    let mut vm = TaskListViewModel::on_all();
    vm.set_show_snoozed(true);
    vm.refresh(&controller, controller.now());
    let upcoming: TaskId = FIRST.parse().unwrap();
    vm.selected = Some(upcoming);
    assert_eq!(
        vm.handle_key(ViewKey::Snooze, &mut controller),
        Some(ViewAction::Snooze(upcoming)),
        "an elapsed snooze is nothing to wake"
    );
    assert_eq!(vm.error, None);
}

#[test]
fn snooze_key_on_an_upcoming_copy_whose_snooze_ends_now_asks_to_snooze_it() {
    let mut copy = upcoming_fixture(FIRST, "water the plants");
    let clock = FixedClock::at(date(2026, 12, 8));
    copy.snooze_until = Some(clock.now);
    let mut controller = controller_with(vec![copy], clock);
    let mut vm = TaskListViewModel::on_all();
    vm.set_show_snoozed(true);
    vm.refresh(&controller, controller.now());
    let upcoming: TaskId = FIRST.parse().unwrap();
    vm.selected = Some(upcoming);
    assert_eq!(
        vm.handle_key(ViewKey::Snooze, &mut controller),
        Some(ViewAction::Snooze(upcoming)),
        "a snooze ending now has elapsed"
    );
}

#[test]
fn snoozed_count_computed_when_toggle_off() {
    let controller = snoozed_controller();
    let now = controller.now();
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, now);
    assert_eq!(vm.rows.len(), 2, "the snoozed row stays hidden");
    assert_eq!(
        vm.snoozed_count, 1,
        "but it is counted, so the header can say so"
    );

    vm.set_show_snoozed(true);
    vm.refresh(&controller, now);
    assert_eq!(
        vm.snoozed_count, 1,
        "showing them does not change the count"
    );

    // Inbox and Waiting never list snoozed work, so they never count it.
    let mut inbox = TaskListViewModel::showing(ViewFilter::Inbox);
    inbox.refresh(&controller, now);
    assert_eq!(inbox.snoozed_count, 0);
}

#[test]
fn today_shows_a_snoozed_task_only_if_it_would_qualify_awake() {
    let day = date(2026, 11, 25);
    let mut due = snoozed_fixture(FIRST, "due today", monday_nine());
    due.due_on = Some(day);
    let undated = snoozed_fixture(SECOND, "undated", monday_nine());
    let mut future = snoozed_fixture(THIRD, "due later", monday_nine());
    future.due_on = Some(date(2026, 12, 20));
    let controller = controller_with(vec![due, undated, future], FixedClock::at(day));
    let mut vm = TaskListViewModel::showing(ViewFilter::Today);
    vm.set_show_snoozed(true);
    vm.refresh(&controller, controller.now());

    assert_eq!(vm.rows, [FIRST.parse::<TaskId>().unwrap()]);
    assert_eq!(vm.snoozed_count, 1);
}

#[test]
fn snooze_key_wakes_a_snoozed_row() {
    let mut controller = snoozed_controller();
    let mut vm = TaskListViewModel::on_all();
    vm.set_show_snoozed(true);
    vm.refresh(&controller, controller.now());
    let napping: TaskId = FIRST.parse().unwrap();
    vm.selected = Some(napping);

    assert_eq!(vm.handle_key(ViewKey::Snooze, &mut controller), None);

    assert_eq!(controller.get(napping).unwrap().snooze_until, None);
    assert_eq!(vm.snoozed_count, 0);
    assert!(vm.display_rows.iter().all(|r| r.snoozed_label.is_empty()));
    assert_eq!(vm.selected, Some(napping));

    // An awake started row still hands `s` to the caller, whose dispatch
    // refuses it (R17).
    let started: TaskId = THIRD.parse().unwrap();
    vm.selected = Some(started);
    assert_eq!(
        vm.handle_key(ViewKey::Snooze, &mut controller),
        Some(ViewAction::Snooze(started))
    );
    assert_eq!(
        controller.dispatch(Command::SnoozeTomorrow(started)),
        Err(DomainError::SnoozeStarted)
    );
}

#[test]
fn turning_show_snoozed_off_moves_the_selection_to_a_visible_row() {
    let controller = snoozed_controller();
    let now = controller.now();
    let mut vm = TaskListViewModel::on_all();
    vm.set_show_snoozed(true);
    vm.refresh(&controller, now);
    let napping: TaskId = FIRST.parse().unwrap();
    vm.selected = Some(napping);

    vm.set_show_snoozed(false);
    vm.refresh(&controller, now);

    let selected = vm.selected.expect("a row is selected");
    assert_ne!(selected, napping);
    assert!(vm.rows.contains(&selected));
}

#[test]
fn an_expired_snooze_becomes_a_plain_row_on_rebuild() {
    let day = date(2026, 11, 25);
    let until = ts_within(day, 12, 0);
    let controller = controller_with(
        vec![snoozed_fixture(FIRST, "napping", until)],
        FixedClock::at(day),
    );
    let mut vm = TaskListViewModel::on_all();
    vm.set_show_snoozed(true);
    vm.refresh(&controller, ts_within(day, 11, 0));
    assert_eq!(vm.snoozed_count, 1);
    assert_eq!(vm.next_wake, Some(until), "the expiry schedules a rebuild");

    vm.refresh(&controller, ts_within(day, 12, 30));
    assert_eq!(vm.snoozed_count, 0);
    assert_eq!(vm.rows.len(), 1);
    assert_eq!(vm.display_rows[0].snoozed_label, "");
}

#[test]
fn a_new_query_rebuilds_the_rows_and_keeps_the_sidebar() {
    let day = date(2026, 11, 25);
    let controller = controller_with(
        vec![
            fixture_task(FIRST, "buy milk"),
            snoozed_fixture(SECOND, "buy bread", ts_within(day, 12, 0)),
        ],
        FixedClock::at(day),
    );
    let now = ts_within(day, 11, 0);
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, now);
    let sidebar = Rc::clone(&vm.sidebar);
    let rows = Rc::clone(&vm.display_rows);

    vm.query = "milk".to_owned();
    vm.refresh_for_query(&controller, now);
    assert!(!Rc::ptr_eq(&vm.display_rows, &rows), "the rows refilter");
    assert!(Rc::ptr_eq(&vm.sidebar, &sidebar), "the sidebar is kept");
    assert_eq!(vm.rows, vec![FIRST.parse::<TaskId>().unwrap()]);
    assert_eq!(vm.snoozed_count, 0, "the snoozed count follows the query");

    vm.query = "bread".to_owned();
    vm.refresh_for_query(&controller, now);
    assert_eq!(vm.rows, Vec::<TaskId>::new());
    assert_eq!(vm.snoozed_count, 1);
    assert!(Rc::ptr_eq(&vm.sidebar, &sidebar));
}

#[test]
fn a_new_query_after_a_snooze_expired_rebuilds_the_sidebar_too() {
    let day = date(2026, 11, 25);
    let until = ts_within(day, 12, 0);
    let controller = controller_with(
        vec![
            fixture_task(FIRST, "buy milk"),
            snoozed_fixture(SECOND, "buy bread", until),
        ],
        FixedClock::at(day),
    );
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts_within(day, 11, 0));
    let all = |vm: &TaskListViewModel| {
        vm.sidebar
            .iter()
            .find(|item| item.kind == SidebarKind::All)
            .map(|item| item.count)
    };
    assert_eq!(all(&vm), Some(1));

    vm.query = "buy".to_owned();
    vm.refresh_for_query(&controller, ts_within(day, 12, 30));
    assert_eq!(vm.rows.len(), 2, "the woken task is listed");
    assert_eq!(all(&vm), Some(2), "and counted");
    assert_eq!(vm.next_wake, None);
}

#[test]
fn the_wake_covers_snoozes_outside_the_current_view() {
    let day = date(2026, 11, 25);
    let until = ts_within(day, 12, 0);
    let mut inbox = fixture_task(FIRST, "triage me");
    inbox.state = State::Inbox;
    let controller = controller_with(
        vec![inbox, snoozed_fixture(SECOND, "napping", until)],
        FixedClock::at(day),
    );
    let mut vm = TaskListViewModel::showing(ViewFilter::Inbox);
    vm.query = "triage".to_owned();
    vm.refresh(&controller, ts_within(day, 11, 0));
    assert_eq!(
        vm.next_wake,
        Some(until),
        "an active snooze expiring changes the sidebar counts"
    );
}

#[test]
fn escape_clears_the_query_and_asks_the_view_to_clear_search() {
    let mut vm = vm_with_two_tasks();
    vm.query = "first".into();

    let action = vm.handle_key(ViewKey::Escape, &mut controller());

    assert_eq!(action, Some(ViewAction::ClearSearch));
    assert_eq!(vm.query, "");
}

#[test]
fn refreshing_after_clearing_the_search_brings_every_row_back() {
    let mut controller = controller();
    let mut vm = TaskListViewModel::on_all();
    vm.query = "second".into();
    vm.refresh(&controller, ts(100));
    assert_eq!(vm.rows.len(), 1);

    vm.handle_key(ViewKey::Escape, &mut controller);
    vm.refresh(&controller, ts(100));

    assert_eq!(vm.rows.len(), 2);
}

#[test]
fn typed_characters_append_to_the_query_and_backspace_removes_one() {
    let mut vm = TaskListViewModel::on_all();
    vm.type_char('a');
    vm.type_char('b');

    assert_eq!(vm.query, "ab");

    vm.backspace();

    assert_eq!(vm.query, "a");
}

#[test]
fn backspace_on_an_empty_query_is_a_no_op() {
    let mut vm = TaskListViewModel::on_all();
    vm.backspace();
    assert_eq!(vm.query, "");
}

#[test]
fn archiving_clears_a_filter_pointing_at_that_project() {
    let (mut controller, project) = controller_with_project("Work");
    let mut list = TaskListViewModel::on_all();
    list.refresh(&controller, now());
    list.handle_sidebar(SidebarKind::Project(project), &controller);
    assert_eq!(list.view_filter, ViewFilter::Project(project));

    controller
        .dispatch(Command::ArchiveProject(project))
        .unwrap();
    assert!(list.clear_filter_if_project(project, &controller));

    assert_eq!(list.view_filter, ViewFilter::All);
    assert!(!list.clear_filter_if_project(project, &controller));
}

#[test]
fn the_overdue_count_takes_every_open_task_past_a_due_or_hard_due_date() {
    let today = date(2026, 11, 25);
    let mut late = active_day_task(FIRST, "late", Kind::Deep, 30);
    late.due_on = Some(date(2026, 11, 24));
    let mut past_deadline = active_day_task(SECOND, "past deadline", Kind::Deep, 30);
    past_deadline.deadline_on = Some(date(2026, 11, 20));
    let mut due_today = active_day_task(THIRD, "due today", Kind::Deep, 30);
    due_today.due_on = Some(today);
    let mut done = active_day_task("01ARZ3NDEKTSV4RRFFQ69G5FB4", "done", Kind::Deep, 30);
    done.due_on = Some(date(2026, 11, 1));
    done.state = State::Done;
    let controller = day_controller(vec![late, past_deadline, due_today, done], Vec::new());
    let mut list = TaskListViewModel::new();
    list.refresh(&controller, controller.now());
    assert_eq!(list.overdue_count, 2);
}

#[test]
fn a_list_row_names_the_block_its_task_is_planned_into() {
    let today = date(2026, 11, 25);
    let block = day_block(today, 540, 600, BlockKind::Deep);
    let later = day_block(date(2026, 11, 27), 840, 900, BlockKind::Deep);
    let mut first = active_day_task(FIRST, "first", Kind::Deep, 30);
    first.block_id = Some(block.id);
    let mut second = active_day_task(SECOND, "second", Kind::Deep, 30);
    second.block_id = Some(later.id);
    let third = active_day_task(THIRD, "third", Kind::Deep, 30);
    let controller = day_controller(vec![first, second, third], vec![block, later]);
    let mut list = TaskListViewModel::new();
    list.view_filter = ViewFilter::All;
    list.refresh(&controller, controller.now());
    let labels: Vec<(String, Option<BlockKind>)> = list
        .display_rows
        .iter()
        .map(|row| (row.block_label.clone(), row.block_kind))
        .collect();
    assert!(
        labels.contains(&("Today 09:00".to_owned(), Some(BlockKind::Deep))),
        "{labels:?}"
    );
    assert!(
        labels.contains(&("Fri 14:00".to_owned(), Some(BlockKind::Deep))),
        "{labels:?}"
    );
    assert!(labels.contains(&(String::new(), None)), "{labels:?}");
}

#[test]
fn waiting_filter_orders_by_chase_and_appends_person_and_chase_metadata() {
    let day = date(2026, 11, 25);
    let (controller, ids) = waiting_controller(day);
    let mut vm = TaskListViewModel::on_all();
    vm.view_filter = ViewFilter::Waiting;
    vm.refresh(&controller, ts(100));

    assert_eq!(
        vm.rows,
        [ids[0], ids[2], ids[1], ids[3]],
        "due chases first, then oldest chase, then title"
    );
    assert_eq!(
        vm.display_rows
            .iter()
            .map(|row| row.meta.clone())
            .collect::<Vec<_>>(),
        [
            "→ Sam · to chase",
            "→ Priya · to chase",
            "→ Sam · chase today",
            "→ Priya",
        ],
        "waiting rows append the person and a due chase, cached per refresh"
    );
}

#[test]
fn waiting_sidebar_counts_every_row_and_the_due_badge() {
    let day = date(2026, 11, 25);
    let (controller, _) = waiting_controller(day);
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));

    let waiting = vm
        .sidebar
        .iter()
        .find(|item| item.kind == SidebarKind::Waiting)
        .unwrap();
    assert_eq!(waiting.label, "Waiting");
    assert_eq!(waiting.count, 4);
    assert_eq!(waiting.due, 3, "three chases are due today or earlier");
    assert!(
        vm.sidebar
            .iter()
            .filter(|item| item.kind != SidebarKind::Waiting)
            .all(|item| item.due == 0)
    );

    let action = vm.handle_sidebar(SidebarKind::Waiting, &controller);
    assert_eq!(action, Some(ViewAction::Filter(ViewFilter::Waiting)));
    assert_eq!(vm.rows.len(), 4);
}

#[test]
fn list_delegation_moves_started_active_work_to_waiting_and_frees_wip() {
    let day = date(2026, 11, 25);
    let task = started_task();
    let id = task.id;
    let mut controller = controller_with(vec![task], FixedClock::at(day));
    let Change::PersonCreated(person) = controller
        .dispatch(Command::CreatePerson {
            name: "Priya".into(),
            handle: None,
        })
        .unwrap()
    else {
        unreachable!()
    };
    let mut vm = TaskListViewModel::on_all();
    vm.refresh(&controller, ts(100));
    assert_eq!(vm.selected, Some(id));
    assert_eq!(vm.wip.0, 1, "the started task counts before delegation");

    vm.open_delegate_picker(&controller);
    assert!(vm.delegate_picker.is_some());
    assert!(vm.handle_delegate_picker(DelegatePickerKey::Confirm, &mut controller));

    let waiting = controller.get(id).unwrap();
    assert_eq!(waiting.state, State::Waiting);
    assert_eq!(waiting.assignee_id, Some(person));
    assert_eq!(waiting.chase_on, Some(tally_core::default_chase_date(day)));
    assert_eq!(vm.wip.0, 0, "waiting work leaves the WIP meter");
    assert!(vm.delegate_picker.is_none());
    assert!(vm.error().is_none());

    vm.open_delegate_picker(&controller);
    assert!(vm.delegate_picker.is_none());
    assert_eq!(
        vm.error(),
        Some("That task is already waiting on someone. Pick another task.")
    );
}

mod folder_view_tests {
    use super::*;

    use tally_core::{Controller, ControllerSeed, IconTarget, Project};

    fn controller() -> (Controller<MemSink>, ProjectId, ProjectId) {
        let website = Project::new("Website", ts(1)).unwrap();
        let reading = Project::new("Reading", ts(2)).unwrap();
        let controller = Controller::new(
            ControllerSeed {
                tasks: Vec::new(),
                projects: vec![website.clone(), reading.clone()],
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: tally_core::WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
                undo_entries: Vec::new(),
                templates: Vec::new(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        (controller, website.id, reading.id)
    }

    fn kinds(vm: &TaskListViewModel) -> Vec<SidebarKind> {
        vm.sidebar.iter().map(|item| item.kind).collect()
    }

    #[test]
    fn folders_group_projects_and_unfiled_projects_come_last() {
        let (mut controller, website, reading) = controller();
        controller
            .dispatch(Command::CreateFolder {
                name: "Work".into(),
            })
            .unwrap();
        let work = controller.folders()[0].id;
        controller
            .dispatch(Command::SetProjectFolder {
                project: website,
                folder: Some(work),
            })
            .unwrap();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));

        assert_eq!(
            kinds(&vm),
            [
                SidebarKind::Today,
                SidebarKind::Inbox,
                SidebarKind::All,
                SidebarKind::Waiting,
                SidebarKind::Heading,
                SidebarKind::Folder(work),
                SidebarKind::Project(website),
                SidebarKind::Heading,
                SidebarKind::Project(reading),
            ]
        );
        let depths: Vec<u8> = vm.sidebar.iter().map(|item| item.depth).collect();
        assert_eq!(depths, [0, 0, 0, 0, 0, 0, 1, 0, 1]);
    }

    #[test]
    fn collapsing_a_folder_hides_its_projects_but_keeps_its_count() {
        let (mut controller, website, _) = controller();
        controller
            .dispatch(Command::CreateFolder {
                name: "Work".into(),
            })
            .unwrap();
        let work = controller.folders()[0].id;
        controller
            .dispatch(Command::SetProjectFolder {
                project: website,
                folder: Some(work),
            })
            .unwrap();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));

        vm.toggle_folder(work);
        vm.refresh(&controller, ts(100));
        assert!(vm.folder_collapsed(work));
        assert!(!kinds(&vm).contains(&SidebarKind::Project(website)));
        let folder = vm
            .sidebar
            .iter()
            .find(|item| item.kind == SidebarKind::Folder(work))
            .unwrap();
        assert_eq!(folder.count, 0);

        vm.handle_sidebar(SidebarKind::Folder(work), &controller);
        assert!(!vm.folder_collapsed(work));
        assert!(kinds(&vm).contains(&SidebarKind::Project(website)));
    }

    #[test]
    fn folder_and_project_icons_reach_the_sidebar() {
        let (mut controller, website, _) = controller();
        controller
            .dispatch(Command::CreateFolder {
                name: "Work".into(),
            })
            .unwrap();
        let work = controller.folders()[0].id;
        controller
            .dispatch(Command::SetIcon {
                target: IconTarget::Folder(work),
                icon: Some("tabler:briefcase".into()),
            })
            .unwrap();
        controller
            .dispatch(Command::SetIcon {
                target: IconTarget::Project(website),
                icon: Some("tabler:world".into()),
            })
            .unwrap();
        controller
            .dispatch(Command::SetProjectFolder {
                project: website,
                folder: Some(work),
            })
            .unwrap();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));

        let folder = vm
            .sidebar
            .iter()
            .find(|item| item.kind == SidebarKind::Folder(work))
            .unwrap();
        assert_eq!(folder.icon.as_deref(), Some("tabler:briefcase"));
        let project = vm
            .sidebar
            .iter()
            .find(|item| item.kind == SidebarKind::Project(website))
            .unwrap();
        assert_eq!(project.icon.as_deref(), Some("tabler:world"));
    }
}

mod sidebar_health_tests {
    use super::*;

    use tally_core::{Controller, ControllerSeed, Project, Task};

    /// Today is 2026-11-25. Each project spec is `(name, folder, overdue, waiting, calm)`:
    /// that many overdue tasks, tasks waiting on someone, and tasks due today.
    type Spec = (&'static str, Option<usize>, u32, u32, u32);

    fn seed(folders: &[&str], specs: &[Spec]) -> Controller<MemSink> {
        let mut tasks = Vec::new();
        let mut projects = Vec::new();
        for &(name, folder, overdue, waiting, calm) in specs {
            let project = Project::new(name, ts(1)).unwrap();
            let id = project.id;
            let mut add = |due: Option<LocalDate>, state: State| {
                let mut task = Task::new("task", ts(10)).unwrap();
                task.project_id = Some(id);
                task.due_on = due;
                task.state = state;
                tasks.push(task);
            };
            for _ in 0..overdue {
                add(Some(date(2026, 11, 20)), State::Active);
            }
            for _ in 0..waiting {
                add(None, State::Waiting);
            }
            for _ in 0..calm {
                add(Some(date(2026, 11, 25)), State::Active);
            }
            projects.push((project, folder));
        }
        let mut seeded = Controller::new(
            ControllerSeed {
                tasks,
                projects: projects
                    .iter()
                    .map(|(project, _)| project.clone())
                    .collect(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: tally_core::WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
                undo_entries: Vec::new(),
                templates: Vec::new(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        for name in folders {
            seeded
                .dispatch(Command::CreateFolder {
                    name: (*name).into(),
                })
                .unwrap();
        }
        let folder_ids: Vec<_> = seeded.folders().iter().map(|folder| folder.id).collect();
        for (project, folder) in &projects {
            if let Some(folder) = folder {
                seeded
                    .dispatch(Command::SetProjectFolder {
                        project: project.id,
                        folder: Some(folder_ids[*folder]),
                    })
                    .unwrap();
            }
        }
        seeded
    }

    fn labels(vm: &TaskListViewModel) -> Vec<&str> {
        vm.sidebar.iter().map(|item| item.label.as_str()).collect()
    }

    fn project<'a>(vm: &'a TaskListViewModel, name: &str) -> &'a SidebarItem {
        vm.sidebar
            .iter()
            .find(|item| matches!(item.kind, SidebarKind::Project(_)) && item.label == name)
            .unwrap()
    }

    #[test]
    fn project_rows_carry_overdue_and_waiting() {
        let controller = seed(
            &[],
            &[("Website", None, 3, 2, 1), ("Reading", None, 0, 0, 0)],
        );
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));

        let website = project(&vm, "Website");
        assert_eq!(
            (website.count, website.overdue, website.waiting),
            (6, 3, 2),
            "open, overdue (before today) and waiting"
        );
        let reading = project(&vm, "Reading");
        assert_eq!((reading.count, reading.overdue, reading.waiting), (0, 0, 0));
        assert!(
            vm.sidebar
                .iter()
                .filter(|item| !matches!(item.kind, SidebarKind::Project(_)))
                .all(|item| item.overdue == 0 && item.waiting == 0),
            "only project rows carry the health counts"
        );
    }

    #[test]
    fn projects_follow_the_manual_order_inside_each_folder() {
        let controller = seed(
            &["Work", "Play"],
            &[
                ("Alpha", Some(0), 0, 0, 1),
                ("Bravo", Some(0), 2, 0, 0),
                ("Charlie", Some(0), 2, 1, 0),
                ("Delta", Some(0), 0, 3, 0),
                ("Foxtrot", Some(1), 1, 0, 0),
                ("Echo", Some(1), 1, 0, 0),
                ("Golf", None, 0, 0, 0),
                ("Hotel", None, 4, 0, 0),
            ],
        );
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        let manual: Vec<&str> = labels(&vm)
            .into_iter()
            .skip_while(|label| *label != "Work")
            .collect();
        assert_eq!(
            manual,
            [
                "Work",
                "Alpha",
                "Bravo",
                "Charlie",
                "Delta",
                "Play",
                "Echo",
                "Foxtrot",
                "Ungrouped",
                "Golf",
                "Hotel",
            ],
            "manual order is by name inside each folder"
        );
    }

    #[test]
    fn one_projects_heading_sits_above_the_tree_and_ungrouped_follows_folders() {
        let controller = seed(
            &["Work"],
            &[("Alpha", Some(0), 0, 0, 0), ("Golf", None, 0, 0, 0)],
        );
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        let kinds: Vec<SidebarKind> = vm.sidebar.iter().map(|item| item.kind).collect();
        assert_eq!(
            &kinds[..4],
            [
                SidebarKind::Today,
                SidebarKind::Inbox,
                SidebarKind::All,
                SidebarKind::Waiting
            ],
            "the fixed rows"
        );
        assert_eq!(vm.sidebar[4].kind, SidebarKind::Heading);
        assert_eq!(vm.sidebar[4].label, "Projects");
        assert!(matches!(vm.sidebar[5].kind, SidebarKind::Folder(_)));
        let second = kinds
            .iter()
            .enumerate()
            .filter(|(_, kind)| **kind == SidebarKind::Heading)
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        assert_eq!(second.len(), 2);
        assert_eq!(vm.sidebar[second[1]].label, "Ungrouped");

        // With no folders there is nothing to be ungrouped from.
        let flat = seed(&[], &[("Golf", None, 0, 0, 0)]);
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&flat, ts(100));
        assert_eq!(
            vm.sidebar
                .iter()
                .filter(|item| item.kind == SidebarKind::Heading)
                .count(),
            1
        );
    }
}

mod heading_tests {
    use super::*;

    use tally_core::{Controller, ControllerSeed, Project, Section, Task};

    fn controller() -> (Controller<MemSink>, ProjectId) {
        let project = Project::new("Website", ts(1)).unwrap();
        let project_id = project.id;
        let later = Section::new(project_id, "Later", 1).unwrap();
        let now = Section::new(project_id, "Now", 0).unwrap();
        let mut first = Task::new("first", ts(10)).unwrap();
        first
            .assign_section(Some(later.id), Some(project_id), ts(11))
            .unwrap();
        let mut second = Task::new("second", ts(10)).unwrap();
        second
            .assign_section(Some(now.id), Some(project_id), ts(11))
            .unwrap();
        let mut third = Task::new("third", ts(10)).unwrap();
        third
            .assign_section(Some(later.id), Some(project_id), ts(11))
            .unwrap();
        let controller = Controller::new(
            ControllerSeed {
                tasks: vec![first, second, third],
                projects: vec![project],
                sections: vec![later, now],
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: tally_core::WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
                undo_entries: Vec::new(),
                templates: Vec::new(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        (controller, project_id)
    }

    #[test]
    fn project_view_interleaves_one_heading_per_populated_section() {
        let (controller, project) = controller();
        let mut vm = TaskListViewModel::on_all();
        vm.view_filter = ViewFilter::Project(project);
        vm.refresh(&controller, ts(100));

        assert_eq!(
            vm.headings
                .iter()
                .map(|heading| (heading.at, heading.name.as_str()))
                .collect::<Vec<_>>(),
            [(0, "Now"), (1, "Later")]
        );
        assert_eq!(vm.visual_index(0), 1);
        assert_eq!(vm.visual_index(2), 4);
    }

    fn snoozed_project_controller() -> (Controller<MemSink>, ProjectId, [TaskId; 4]) {
        let project = Project::new("Website", ts(1)).unwrap();
        let project_id = project.id;
        let a = Section::new(project_id, "A", 0).unwrap();
        let b = Section::new(project_id, "B", 1).unwrap();
        let c = Section::new(project_id, "C", 2).unwrap();
        let until = ts_within(date(2026, 11, 30), 9, 0);
        let make = |title: &str, section: &Section, snoozed: bool| {
            let mut task = Task::new(title, ts(10)).unwrap();
            task.assign_section(Some(section.id), Some(project_id), ts(11))
                .unwrap();
            if snoozed {
                task.snooze_until = Some(until);
            }
            task
        };
        let a_snoozed = make("a-snoozed", &a, true);
        let a_awake = make("a-awake", &a, false);
        let b_awake = make("b-awake", &b, false);
        let c_snoozed = make("c-snoozed", &c, true);
        let ids = [a_awake.id, a_snoozed.id, b_awake.id, c_snoozed.id];
        let controller = Controller::new(
            ControllerSeed {
                tasks: vec![a_snoozed, a_awake, b_awake, c_snoozed],
                projects: vec![project],
                sections: vec![c, b, a],
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: tally_core::WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
                undo_entries: Vec::new(),
                templates: Vec::new(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        (controller, project_id, ids)
    }

    #[test]
    fn project_view_keeps_snoozed_rows_inside_their_own_section() {
        let (controller, project, [a_awake, a_snoozed, b_awake, c_snoozed]) =
            snoozed_project_controller();
        let mut vm = TaskListViewModel::on_all();
        vm.view_filter = ViewFilter::Project(project);
        vm.set_show_snoozed(true);
        vm.refresh(&controller, controller.now());

        assert_eq!(vm.rows, [a_awake, a_snoozed, b_awake, c_snoozed]);
        assert_eq!(
            vm.headings
                .iter()
                .map(|heading| (heading.at, heading.name.as_str()))
                .collect::<Vec<_>>(),
            [(0, "A"), (2, "B"), (3, "C")],
            "a section holding only a snoozed row keeps its heading in order"
        );
    }

    #[test]
    fn an_empty_section_keeps_its_heading_in_position_order() {
        let (mut controller, project) = controller();
        let later = controller
            .sections()
            .into_iter()
            .find(|section| section.name == "Later")
            .map(|section| section.id)
            .unwrap();
        let now = controller
            .sections()
            .into_iter()
            .find(|section| section.name == "Now")
            .map(|section| section.id)
            .unwrap();
        for (name, after) in [("Next", Some(now)), ("Last", Some(later)), ("Top", None)] {
            controller
                .dispatch(tally_core::Command::InsertSection {
                    project,
                    name: name.into(),
                    after,
                })
                .unwrap();
        }
        let mut vm = TaskListViewModel::on_all();
        vm.view_filter = ViewFilter::Project(project);
        vm.refresh(&controller, ts(100));

        assert_eq!(
            vm.headings
                .iter()
                .map(|heading| (heading.at, heading.name.as_str()))
                .collect::<Vec<_>>(),
            [
                (0, "Top"),
                (0, "Now"),
                (1, "Next"),
                (1, "Later"),
                (3, "Last")
            ]
        );

        vm.query = "first".into();
        vm.refresh(&controller, ts(100));
        assert_eq!(
            vm.headings
                .iter()
                .map(|heading| heading.name.as_str())
                .collect::<Vec<_>>(),
            ["Later"],
            "a search names only sections with matches"
        );
    }

    #[test]
    fn flat_views_have_no_headings() {
        let (controller, _) = controller();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        assert_eq!(vm.headings, []);
    }
}

mod round2_layout_tests {
    use super::*;

    use tally_core::{Command, Controller, ControllerSeed, Person, Project, Section, WipCap};

    struct Fixture {
        controller: Controller<MemSink>,
        work: ProjectId,
        folder: FolderId,
    }

    /// Work (in the folder Life, with an overdue and a due-today task), the
    /// section Ops, and a person named Priya.
    fn fixture() -> Fixture {
        let work = Project::new("Work", ts(1)).unwrap();
        let ops = Section::new(work.id, "Ops", 0).unwrap();
        let priya = Person::new("Priya", None, ts(3)).unwrap();
        let mut overdue = Task::new("late report", ts(10)).unwrap();
        overdue
            .assign_section(Some(ops.id), Some(work.id), ts(10))
            .unwrap();
        overdue.due_on = Some(date(2026, 11, 20));
        let mut loose = Task::new("loose task", ts(11)).unwrap();
        loose.assign_section(None, Some(work.id), ts(11)).unwrap();
        let mut controller = Controller::new(
            ControllerSeed {
                tasks: vec![overdue, loose],
                projects: vec![work.clone()],
                sections: vec![ops],
                persons: vec![priya],
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
                undo_entries: Vec::new(),
                templates: Vec::new(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        controller
            .dispatch(Command::CreateFolder {
                name: "Life".into(),
            })
            .unwrap();
        let folder = controller.folders()[0].id;
        controller
            .dispatch(Command::SetProjectFolder {
                project: work.id,
                folder: Some(folder),
            })
            .unwrap();
        Fixture {
            controller,
            work: work.id,
            folder,
        }
    }

    fn metas(vm: &TaskListViewModel) -> Vec<String> {
        vm.display_rows.iter().map(|row| row.meta.clone()).collect()
    }

    // L4
    #[test]
    fn a_project_view_drops_the_project_and_section_from_meta() {
        let f = fixture();
        let mut vm = TaskListViewModel::showing(ViewFilter::Project(f.work));
        vm.refresh(&f.controller, f.controller.now());
        assert_eq!(metas(&vm), ["", ""], "the view and its headings say them");
    }

    #[test]
    fn other_views_keep_the_project_and_section_in_meta() {
        let f = fixture();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&f.controller, f.controller.now());
        let metas = metas(&vm);
        assert!(metas.contains(&"Work · Ops".to_owned()), "{metas:?}");
        assert!(metas.contains(&"Work".to_owned()), "{metas:?}");
    }

    // L7
    #[test]
    fn a_collapsed_folder_rolls_its_projects_overdue_up() {
        let f = fixture();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&f.controller, f.controller.now());
        let overdue = |vm: &TaskListViewModel| {
            vm.sidebar
                .iter()
                .find(|item| item.kind == SidebarKind::Folder(f.folder))
                .unwrap()
                .overdue
        };
        assert_eq!(overdue(&vm), 0, "open: the project row below says it");
        vm.toggle_folder(f.folder);
        vm.refresh(&f.controller, f.controller.now());
        assert_eq!(overdue(&vm), 1, "collapsed: the folder row says it");
    }

    // L11
    fn preview(f: &Fixture, text: &str) -> String {
        capture_preview(&f.controller, text)
    }

    #[test]
    fn the_capture_preview_names_what_the_parser_recognised() {
        let f = fixture();
        assert_eq!(
            preview(&f, "Call Sam !p2 ~fri @work"),
            "P2 · due Fri · Work"
        );
        assert_eq!(
            preview(&f, "Call Sam !p1 ~tomorrow @work #ops /deep"),
            "P1 · Deep · due tomorrow · Work · Ops"
        );
        assert_eq!(preview(&f, "Chase it /to:priya"), "→ Priya · Inbox");
    }

    #[test]
    fn the_capture_preview_names_a_repeat_rule() {
        let f = fixture();
        assert_eq!(
            preview(&f, "Water the plants *every 3 days"),
            "every 3 days · Inbox"
        );
        assert_eq!(
            preview(&f, "Pay rent !p2 *monthly on the 1st @work"),
            "P2 · monthly on the 1st · Work"
        );
    }

    #[test]
    fn the_capture_preview_is_empty_without_tokens() {
        let f = fixture();
        assert_eq!(preview(&f, "Plain words"), "");
        assert_eq!(preview(&f, ""), "");
    }

    #[test]
    fn unrecognised_tokens_stay_in_the_title_and_are_not_previewed() {
        let f = fixture();
        assert_eq!(preview(&f, "Call Sam @nobody ~someday"), "");
        assert_eq!(preview(&f, "Call Sam !p3 @nobody"), "P3 · Inbox");
    }

    #[test]
    fn a_line_with_only_tokens_has_no_preview_yet() {
        let f = fixture();
        assert_eq!(preview(&f, "!p1 ~fri"), "");
    }
}

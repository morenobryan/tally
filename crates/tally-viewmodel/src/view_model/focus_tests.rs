//! Tests for the focus module.

use super::*;
use crate::view_model::test_support::{
    FIRST, MovableClock, SECOND, THIRD, active_day_task, day_block, flexible_day_block,
};
use tally_core::test_support::{FixedClock, MemSink, date, ts, ts_within};
use tally_core::{
    BlockKind, Command, Controller, ControllerSeed, Kind, Project, ProjectId, Section, TaskId,
    WipCap,
};

fn project_fixture(name: &str, created: i64) -> Project {
    Project::new(name, ts(created)).unwrap()
}

fn focus_controller() -> (Controller<MemSink>, ProjectId, ProjectId) {
    let day = date(2026, 11, 25);
    let alpha = project_fixture("Alpha", 1);
    let beta = project_fixture("Beta", 2);
    let mut alpha_task = active_day_task(FIRST, "alpha task", Kind::Deep, 30);
    alpha_task.project_id = Some(alpha.id);
    let mut beta_task = active_day_task(SECOND, "beta task", Kind::Deep, 30);
    beta_task.project_id = Some(beta.id);
    let mut archived = project_fixture("Hidden", 3);
    archived.archive(ts(4));
    let mut archived_task = active_day_task(THIRD, "hidden task", Kind::Deep, 30);
    archived_task.project_id = Some(archived.id);
    let controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![alpha_task, beta_task, archived_task],
            projects: vec![alpha.clone(), beta.clone(), archived],
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: vec![day_block(day, 540, 660, BlockKind::Deep)],
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(day)),
    );
    (controller, alpha.id, beta.id)
}

#[test]
fn focus_isolates_the_selected_project_and_never_lists_other_work() {
    let day = date(2026, 11, 25);
    let (mut controller, alpha, beta) = focus_controller();
    let mut focus = FocusViewModel::new();
    focus.show(Some(alpha));
    focus.refresh(&controller, day);

    assert_eq!(focus.project_name.as_deref(), Some("Alpha"));
    assert_eq!(focus.next.len(), 1);
    assert_eq!(focus.next[0].task_id, FIRST.parse().unwrap());
    assert!(
        focus
            .next
            .iter()
            .all(|item| item.task_id != SECOND.parse().unwrap()),
        "Beta's task must not leak into Alpha's focus"
    );

    focus.show(Some(beta));
    focus.refresh(&controller, day);
    assert_eq!(focus.next.len(), 1);
    assert_eq!(focus.next[0].task_id, SECOND.parse().unwrap());

    // A change to Alpha's task leaves Beta's focus row untouched.
    controller
        .dispatch(Command::Start(FIRST.parse().unwrap()))
        .unwrap();
    focus.refresh(&controller, day);
    assert_eq!(focus.next[0].task_id, SECOND.parse().unwrap());
}

#[test]
fn focus_takes_the_top_three_proposal_items_with_their_reasons() {
    let day = date(2026, 11, 25);
    let project = project_fixture("Alpha", 1);
    let mut tasks = Vec::new();
    for (id, title) in [
        (FIRST, "one"),
        (SECOND, "two"),
        (THIRD, "three"),
        ("01ARZ3NDEKTSV4RRFFQ69G5FAY", "four"),
    ] {
        let mut task = active_day_task(id, title, Kind::Admin, 15);
        task.project_id = Some(project.id);
        tasks.push(task);
    }
    let controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks,
            projects: vec![project.clone()],
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: vec![flexible_day_block(day, 540, 600, BlockKind::Admin)],
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(day)),
    );
    let proposal = controller.proposal(day);
    let expected: Vec<TaskId> = proposal
        .blocks
        .iter()
        .flat_map(|block| block.items.iter())
        .chain(proposal.unplanned.iter())
        .map(|item| item.task_id)
        .take(3)
        .collect();
    assert_eq!(expected.len(), 3);

    let mut focus = FocusViewModel::new();
    focus.show(Some(project.id));
    focus.refresh(&controller, day);

    assert_eq!(
        focus
            .next
            .iter()
            .map(|item| item.task_id)
            .collect::<Vec<_>>(),
        expected
    );
    assert!(
        focus.next.iter().all(|item| !item.explanation.is_empty()),
        "each next priority keeps the planner's explanation"
    );
}

#[test]
fn focus_groups_planned_work_by_section_position() {
    let day = date(2026, 11, 25);
    let project = project_fixture("Alpha", 1);
    let now_section = Section::new(project.id, "Now", 0).unwrap();
    let later_section = Section::new(project.id, "Later", 10).unwrap();
    let block = day_block(day, 540, 660, BlockKind::Deep);
    let mut later = active_day_task(FIRST, "later task", Kind::Deep, 30);
    later.project_id = Some(project.id);
    later.section_id = Some(later_section.id);
    later.block_id = Some(block.id);
    later.planned_order = Some(0);
    let mut now = active_day_task(SECOND, "now task", Kind::Deep, 30);
    now.project_id = Some(project.id);
    now.section_id = Some(now_section.id);
    now.block_id = Some(block.id);
    now.planned_order = Some(1);
    let controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![later, now],
            projects: vec![project.clone()],
            sections: vec![later_section, now_section],
            persons: Vec::new(),
            blocks: vec![block],
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(day)),
    );

    let mut focus = FocusViewModel::new();
    focus.show(Some(project.id));
    focus.refresh(&controller, day);

    assert_eq!(
        focus
            .sections
            .iter()
            .map(|section| section.name.as_str())
            .collect::<Vec<_>>(),
        ["Now", "Later"],
        "sections follow position, not plan order"
    );
    assert_eq!(focus.sections[0].tasks[0].task_id, SECOND.parse().unwrap());
    assert_eq!(focus.sections[1].tasks[0].task_id, FIRST.parse().unwrap());
}

#[test]
fn focus_without_a_project_prompts_and_clears_project_data() {
    let day = date(2026, 11, 25);
    let (controller, _, _) = focus_controller();
    let mut focus = FocusViewModel::new();
    focus.show(None);
    focus.refresh(&controller, day);

    assert!(focus.project.is_none());
    assert!(focus.project_name.is_none());
    assert_eq!(focus.next, [] as [FocusItem; 0]);
    assert_eq!(focus.sections, [] as [FocusSection; 0]);
    assert!(focus.current_block.is_none());
    assert_eq!(focus.wip, (0, tally_core::WIP_CAP_DEFAULT));
}

#[test]
fn focus_clears_a_retained_project_when_it_is_archived_or_missing() {
    let day = date(2026, 11, 25);
    let (mut controller, alpha, _) = focus_controller();
    let mut focus = FocusViewModel::new();
    focus.show(Some(alpha));
    focus.refresh(&controller, day);
    assert_eq!(focus.project, Some(alpha));
    assert_ne!(focus.next, [] as [FocusItem; 0]);

    controller.dispatch(Command::ArchiveProject(alpha)).unwrap();
    focus.refresh(&controller, day);
    assert_eq!(
        focus.project, None,
        "an archived project must not stay focused"
    );
    assert!(focus.project_name.is_none());
    assert_eq!(focus.next, [] as [FocusItem; 0]);
    assert_eq!(focus.sections, [] as [FocusSection; 0]);
    assert!(focus.current_block.is_none());

    let missing: ProjectId = "01ARZ3NDEKTSV4RRFFQ69G5FAZ".parse().unwrap();
    focus.show(Some(missing));
    focus.refresh(&controller, day);
    assert_eq!(
        focus.project, None,
        "a project missing from the vault must not stay focused"
    );
    assert!(focus.project_name.is_none());
}

#[test]
fn focus_counts_open_and_planned_work_per_project() {
    let day = date(2026, 11, 25);
    let (controller, alpha, beta) = focus_controller();
    let mut focus = FocusViewModel::new();
    focus.show(None);
    focus.refresh(&controller, day);
    focus.handle(FocusKey::OpenPicker, &controller, day);
    let by_id = |id: ProjectId| {
        focus
            .picker_rows
            .iter()
            .find(|row| row.id == id)
            .map(|row| (row.open_count, row.planned_today))
            .unwrap()
    };
    let (alpha_open, alpha_planned) = by_id(alpha);
    assert!(alpha_open > 0 && alpha_planned <= alpha_open);
    let (beta_open, _) = by_id(beta);
    assert!(beta_open > 0);
    focus.show(Some(alpha));
    focus.refresh(&controller, day);
    assert_eq!(focus.open_count, alpha_open);
    assert_eq!(focus.planned_count, alpha_planned);
}

#[test]
fn focus_picker_filters_moves_and_confirms_a_project() {
    let day = date(2026, 11, 25);
    let (controller, alpha, beta) = focus_controller();
    let mut focus = FocusViewModel::new();
    focus.show(None);
    focus.refresh(&controller, day);

    assert_eq!(
        focus.handle(FocusKey::OpenPicker, &controller, day),
        FocusAction::Changed
    );
    assert_eq!(
        focus
            .picker_rows
            .iter()
            .map(|row| row.name.as_str())
            .collect::<Vec<_>>(),
        ["Alpha", "Beta"],
        "the picker hides archived projects and sorts by name"
    );
    focus.handle(FocusKey::Char('b'), &controller, day);
    assert_eq!(
        focus
            .picker_rows
            .iter()
            .map(|row| row.id)
            .collect::<Vec<_>>(),
        [beta]
    );
    focus.handle(FocusKey::Backspace, &controller, day);
    focus.handle(FocusKey::PickerDown, &controller, day);
    assert_eq!(focus.picker.as_ref().unwrap().selected, 1);
    focus.handle(FocusKey::PickerUp, &controller, day);
    assert_eq!(focus.picker.as_ref().unwrap().selected, 0);
    assert_eq!(
        focus.handle(FocusKey::Confirm, &controller, day),
        FocusAction::Changed
    );
    assert_eq!(focus.project, Some(alpha));
    assert!(focus.picker.is_none());

    focus.handle(FocusKey::OpenPicker, &controller, day);
    focus.handle(FocusKey::Escape, &controller, day);
    assert!(focus.picker.is_none());
    assert_eq!(
        focus.handle(FocusKey::Escape, &controller, day),
        FocusAction::Leave
    );
    assert_eq!(
        focus.handle(FocusKey::Confirm, &controller, day),
        FocusAction::OpenDay
    );
}

#[test]
fn focus_key_mapping_ignores_control_and_alt_chords() {
    assert_eq!(
        focus_key_for(false, "p", false, false),
        Some(FocusKey::OpenPicker)
    );
    assert_eq!(focus_key_for(false, "p", true, false), None);
    assert_eq!(focus_key_for(false, "d", false, true), None);
    assert_eq!(
        focus_key_for(false, "d", false, false),
        Some(FocusKey::Confirm)
    );
    assert_eq!(focus_key_for(false, "enter", false, false), None);
    assert_eq!(focus_key_for(true, "j", true, false), None);
    assert_eq!(
        focus_key_for(true, "down", false, false),
        Some(FocusKey::PickerDown)
    );
    assert_eq!(
        focus_key_for(true, "up", false, false),
        Some(FocusKey::PickerUp)
    );
    assert_eq!(
        focus_key_for(true, "j", false, false),
        None,
        "j types into the picker filter instead of moving the highlight"
    );
    assert_eq!(
        focus_key_for(true, "k", false, false),
        None,
        "k types into the picker filter instead of moving the highlight"
    );
    assert_eq!(focus_key_for(false, "j", false, false), None);

    let day = date(2026, 11, 25);
    let (controller, alpha, _) = focus_controller();
    let mut focus = FocusViewModel::new();
    focus.show(Some(alpha));
    focus.refresh(&controller, day);
    let before = focus.project;
    assert_eq!(
        focus.handle(FocusKey::Escape, &controller, day),
        FocusAction::Leave
    );
    assert_eq!(focus.project, before, "Escape keeps the picker project");
}

#[test]
fn focus_current_block_is_the_one_containing_now_or_the_next_today() {
    let day = date(2026, 11, 25);
    let project = project_fixture("Alpha", 1);
    let morning = day_block(day, 540, 660, BlockKind::Deep);
    let afternoon = flexible_day_block(day, 780, 900, BlockKind::Deep);
    for (now, minute, expected) in [
        (ts_within(day, 10, 30), 630, 540),
        (ts_within(day, 11, 30), 690, 780),
        (ts_within(day, 18, 0), 1_080, u16::MAX),
    ] {
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects: vec![project.clone()],
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: vec![morning.clone(), afternoon.clone()],
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock { now, date: day }),
        );
        let mut focus = FocusViewModel::new();
        focus.show(Some(project.id));
        focus.refresh(&controller, day);
        let actual = focus
            .current_block
            .as_ref()
            .map_or(u16::MAX, |block| block.start_min);
        assert_eq!(actual, expected, "at minute {minute}");
    }
}

#[test]
fn focus_refreshes_when_the_clock_crosses_a_block_boundary() {
    let day = date(2026, 11, 25);
    let project = project_fixture("Alpha", 1);
    let clock = MovableClock::at(day);
    clock.advance(ts_within(day, 10, 59), day);
    let controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: Vec::new(),
            projects: vec![project.clone()],
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: vec![
                day_block(day, 540, 660, BlockKind::Deep),
                flexible_day_block(day, 780, 900, BlockKind::Deep),
            ],
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(clock.clone()),
    );
    let mut focus = FocusViewModel::new();
    focus.show(Some(project.id));
    focus.refresh(&controller, day);
    assert_eq!(
        focus.current_block.as_ref().map(|block| block.start_min),
        Some(540)
    );
    assert!(
        !focus.needs_refresh(controller.now(), day),
        "before 11:00 the cached block is current"
    );

    clock.advance(ts_within(day, 11, 0), day);
    assert!(
        focus.needs_refresh(controller.now(), day),
        "the 11:00 boundary invalidates the cached block"
    );
    focus.refresh(&controller, day);
    assert_eq!(
        focus.current_block.as_ref().map(|block| block.start_min),
        Some(780),
        "11:00 moves Focus to the next block"
    );
    assert!(!focus.needs_refresh(controller.now(), day));
    assert!(focus.needs_refresh(ts_within(day, 11, 0), date(2026, 11, 26)));
}

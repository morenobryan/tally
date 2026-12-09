//! Tests for the day module.

use super::*;
use crate::day_events::{BlockEvent, DayEventRow, GapEvent};
use crate::view_model::shared::{in_deadline_window, snoozed_label};
use crate::view_model::test_support::{
    FIRST, SECOND, THIRD, active_day_task, day_block, day_controller, day_controller_with_held,
    fixture_task, flexible_day_block,
};
use crate::view_model::week::{WEEK_READS, WeekStrip};
use tally_core::test_support::{FixedClock, MemSink, date, ts, ts_within};
use tally_core::{
    Block, BlockId, BlockKind, Change, Command, Controller, ControllerSeed, Flexibility, HeldId,
    HeldItem, HeldResolution, Kind, LocalDate, Priority, ProposedAction, State, Task, TaskId,
    Timestamp, WipCap, default_template,
};

#[test]
fn hard_deadline_window_matches_real_planner_output() {
    let today = date(2026, 11, 25);
    for offset in -3_i32..=10 {
        let mut task = fixture_task(FIRST, "t");
        task.deadline_on = Some(today.saturating_add(jiff::Span::new().days(offset)));
        let scored = tally_core::score_task(
            &task,
            today,
            None,
            &std::collections::HashMap::new(),
            ts(10),
        );
        let cited = tally_core::explain(&scored).contains("deadline ");
        assert_eq!(
            in_deadline_window(task.deadline_on, today),
            cited,
            "deadline {offset} days out"
        );
    }
    assert!(!in_deadline_window(None, today));
}

#[test]
fn deadline_overdue_is_strictly_before_today() {
    let today = date(2026, 11, 25);
    assert!(deadline_overdue(Some(date(2026, 11, 24)), today));
    assert!(!deadline_overdue(Some(today), today));
    assert!(!deadline_overdue(Some(date(2026, 11, 26)), today));
    assert!(!deadline_overdue(None, today));
}

#[test]
fn opening_another_date_materialises_only_that_date_and_keeps_today() {
    let today = date(2026, 11, 25);
    let tomorrow = date(2026, 11, 26);
    let saturday = date(2026, 11, 28);
    let templates = vec![
        (
            jiff::civil::Weekday::Wednesday,
            default_template(jiff::civil::Weekday::Wednesday),
        ),
        (
            jiff::civil::Weekday::Thursday,
            default_template(jiff::civil::Weekday::Thursday),
        ),
    ];
    let task = active_day_task(FIRST, "future work", Kind::Deep, 30);
    let task_id = task.id;
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates,
            tasks: vec![task.clone()],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::seeded(vec![task], Vec::new()),
        Box::new(FixedClock::at(today)),
    );
    let mut day_view = DayViewModel::new();

    assert_eq!(day_view.open(today, &mut controller), Ok(true));
    let today_blocks: Vec<_> = controller
        .blocks(today)
        .iter()
        .map(|block| block.id)
        .collect();
    assert_eq!(today_blocks.len(), 4);

    assert_eq!(day_view.open(tomorrow, &mut controller), Ok(true));
    assert_eq!(controller.blocks(tomorrow).len(), 4);
    assert_eq!(
        controller
            .blocks(today)
            .iter()
            .map(|block| block.id)
            .collect::<Vec<_>>(),
        today_blocks,
        "opening another date must not touch today's blocks"
    );
    assert_eq!(day_view.date, tomorrow);

    assert_eq!(
        day_view.open(tomorrow, &mut controller),
        Ok(false),
        "a date with blocks is not materialised again"
    );
    assert_eq!(controller.blocks(tomorrow).len(), 4);
    assert_eq!(
        day_view.open(saturday, &mut controller),
        Ok(true),
        "an empty weekend template is still a successful empty-day open"
    );
    assert_eq!(controller.blocks(saturday).len(), 0);

    // A future date accepts its plan, and a rollover for today leaves it
    // alone: rollover and expiry act on today only.
    assert_eq!(day_view.open(tomorrow, &mut controller), Ok(false));
    assert_eq!(
        day_view.handle(DayKey::AcceptAll, &mut controller),
        Some(DayAction::Changed)
    );
    let planned = controller.get(task_id).unwrap().block_id.unwrap();
    assert!(
        controller
            .blocks(tomorrow)
            .iter()
            .any(|block| block.id == planned)
    );
    controller.rollover(today).unwrap();
    assert_eq!(controller.get(task_id).unwrap().block_id, Some(planned));
}

/// Wednesday 2026-11-25 is "today" in `day_controller`. Monday and Tuesday
/// hold 2 h and 3 h committed, Wednesday 2.5 h flexible; two active
/// tasks sit in no block.
fn strip_fixture() -> Controller<MemSink> {
    let blocks = vec![
        day_block(date(2026, 11, 23), 540, 660, BlockKind::Deep),
        day_block(date(2026, 11, 24), 540, 720, BlockKind::Deep),
        flexible_day_block(date(2026, 11, 25), 540, 690, BlockKind::Admin),
    ];
    let mut due = active_day_task(FIRST, "due Wednesday", Kind::Deep, 30);
    due.due_on = Some(date(2026, 11, 25));
    let other = active_day_task(SECOND, "no date", Kind::Admin, 30);
    day_controller(vec![due, other], blocks)
}

#[test]
fn week_strip_marks_today_and_shown_separately() {
    let mut controller = strip_fixture();
    let mut day = DayViewModel::new();
    day.open(date(2026, 11, 27), &mut controller).unwrap();

    let strip = &day.week;
    assert_eq!(strip.days.len(), 7);
    assert_eq!(strip.days[0].date, date(2026, 11, 23));
    assert_eq!(strip.days[6].date, date(2026, 11, 29));
    let today: Vec<_> = strip.days.iter().filter(|d| d.is_today).collect();
    let shown: Vec<_> = strip.days.iter().filter(|d| d.is_shown).collect();
    assert_eq!(today.len(), 1);
    assert_eq!(shown.len(), 1);
    assert_eq!(today[0].date, date(2026, 11, 25));
    assert_eq!(shown[0].date, date(2026, 11, 27));
    assert_eq!(
        (today[0].weekday_label.as_str(), today[0].day_label.as_str()),
        ("Wed", "25")
    );
    assert_eq!(
        (
            today[0].committed_min,
            today[0].capacity_min,
            today[0].open_count
        ),
        (0, 150, 1)
    );
    assert_eq!(
        (strip.days[0].committed_min, strip.days[0].capacity_min),
        (120, 120)
    );

    // Opening today makes the same cell both.
    day.open(date(2026, 11, 25), &mut controller).unwrap();
    let both = day
        .week
        .days
        .iter()
        .filter(|d| d.is_today && d.is_shown)
        .count();
    assert_eq!(both, 1);
}

#[test]
fn next_day_crosses_week_boundary() {
    let mut controller = strip_fixture();
    let mut day = DayViewModel::new();
    day.open(date(2026, 11, 29), &mut controller).unwrap();
    assert_eq!(day.week.days[0].date, date(2026, 11, 23));

    assert_eq!(day.handle(DayKey::NextDay, &mut controller), None);
    assert_eq!(day.date, date(2026, 11, 30));
    assert!(!day.follows_today);
    assert_eq!(day.week.days[0].date, date(2026, 11, 30), "the new week");
    assert!(day.week.days[0].is_shown);

    assert_eq!(day.handle(DayKey::PrevDay, &mut controller), None);
    assert_eq!(day.date, date(2026, 11, 29));
    assert_eq!(day.week.days[0].date, date(2026, 11, 23));
    assert!(day.week.days[6].is_shown);
}

#[test]
fn next_week_keeps_weekday() {
    let mut controller = strip_fixture();
    let mut day = DayViewModel::new();
    day.open(date(2026, 11, 24), &mut controller).unwrap();

    day.handle(DayKey::NextWeek, &mut controller);
    assert_eq!(day.date, date(2026, 12, 1));
    assert_eq!(day.date.weekday(), jiff::civil::Weekday::Tuesday);
    assert_eq!(day.week.days[0].date, date(2026, 11, 30));
    assert!(day.week.days[1].is_shown);

    day.handle(DayKey::PrevWeek, &mut controller);
    day.handle(DayKey::PrevWeek, &mut controller);
    assert_eq!(day.date, date(2026, 11, 17));
    assert!(day.week.days[1].is_shown);
    assert!(!day.follows_today);
}

#[test]
fn totals_label_uses_hours() {
    let mut controller = strip_fixture();
    let mut day = DayViewModel::new();
    day.open(date(2026, 11, 25), &mut controller).unwrap();
    // 120 + 180 committed minutes, 150 flexible, two unplaced active tasks.
    assert_eq!(
        day.week.totals_label,
        "Week: 5 h committed · 2.5 h flexible"
    );
    // The totals follow the shown week, not today's.
    day.handle(DayKey::NextWeek, &mut controller);
    assert!(
        day.week
            .totals_label
            .starts_with("Week: 0 h committed · 0 h flexible"),
        "{}",
        day.week.totals_label
    );
}

fn week_reads() -> (u32, u32) {
    WEEK_READS.with(std::cell::Cell::get)
}

#[test]
fn strip_is_one_query_per_refresh() {
    let mut controller = strip_fixture();
    let mut day = DayViewModel::new();
    WEEK_READS.with(|reads| reads.set((0, 0)));
    day.open(date(2026, 11, 25), &mut controller).unwrap();
    // One task query and one block pass, however many days the week has.
    assert_eq!(week_reads(), (1, 1), "open refreshes once");
    day.refresh(&controller);
    assert_eq!(week_reads(), (2, 2));
    // Moving a cursor never reads the week again.
    day.handle(DayKey::NextBlock, &mut controller);
    day.handle(DayKey::NextTask, &mut controller);
    assert_eq!(week_reads(), (2, 2));
    // A day hop is one open, hence one refresh; so is a write.
    day.handle(DayKey::NextDay, &mut controller);
    assert_eq!(week_reads(), (3, 3));
    day.handle(DayKey::AcceptAll, &mut controller);
    assert_eq!(week_reads(), (4, 4));
}

#[test]
fn day_hops_do_not_auto_repeat() {
    for key in [
        DayKey::PrevDay,
        DayKey::NextDay,
        DayKey::PrevWeek,
        DayKey::NextWeek,
    ] {
        assert!(!key.accepts_repeat(), "{key:?}");
    }
    assert!(DayKey::NextBlock.accepts_repeat());
}

#[test]
fn day_hops_wait_while_a_swap_preview_is_open() {
    let day = date(2026, 11, 25);
    let block = day_block(day, 540, 600, BlockKind::Deep);
    let planned = planned_day_task(FIRST, "planned", Kind::Deep, 60, block.id);
    let mut incoming = active_day_task(SECOND, "incoming", Kind::Deep, 30);
    incoming.priority = Priority::P1;
    let held = held_for(&incoming, ProposedAction::Swap, 10);
    let mut controller = day_controller_with_held(vec![planned, incoming], vec![block], vec![held]);
    let mut view = DayViewModel::new();
    view.refresh(&controller);
    view.handle(DayKey::HoldSelected, &mut controller);
    view.handle(DayKey::ResolveSwap, &mut controller);
    assert!(view.held_preview.is_some());

    for key in [
        DayKey::NextDay,
        DayKey::PrevDay,
        DayKey::NextWeek,
        DayKey::PrevWeek,
    ] {
        assert_eq!(view.handle(key, &mut controller), None);
        assert_eq!(view.date, day, "{key:?} must not move the day");
        assert!(view.held_preview.is_some(), "{key:?} kept the preview");
    }
    // Esc closes the preview, and then a hop works again.
    view.handle(DayKey::Escape, &mut controller);
    view.handle(DayKey::NextDay, &mut controller);
    assert_eq!(view.date, date(2026, 11, 26));
}

#[test]
fn the_first_of_a_month_names_its_month() {
    let mut controller = strip_fixture();
    let mut day = DayViewModel::new();
    day.open(date(2026, 12, 2), &mut controller).unwrap();
    let labels: Vec<&str> = day.week.days.iter().map(|d| d.day_label.as_str()).collect();
    assert_eq!(labels, ["30", "1 Dec", "2", "3", "4", "5", "6"]);
}

#[test]
fn accept_all_moves_every_proposed_task_into_its_block() {
    let day = date(2026, 11, 25);
    let deep = day_block(day, 540, 600, BlockKind::Deep);
    let admin = day_block(day, 660, 720, BlockKind::Admin);
    let deep_task = active_day_task(FIRST, "deep task", Kind::Deep, 30);
    let admin_task = active_day_task(SECOND, "admin task", Kind::Admin, 30);
    let deep_task_id = deep_task.id;
    let admin_task_id = admin_task.id;
    let mut controller = day_controller(vec![deep_task, admin_task], vec![deep, admin]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    assert_eq!(day_view.proposal.blocks.len(), 2);
    assert_eq!(day_view.proposal.blocks[0].items.len(), 1);
    assert_eq!(day_view.proposal.blocks[1].items.len(), 1);

    let action = day_view.handle(DayKey::AcceptAll, &mut controller);

    assert_eq!(action, Some(DayAction::Changed));
    let planned_deep = controller.get(deep_task_id).unwrap();
    let planned_admin = controller.get(admin_task_id).unwrap();
    assert_eq!(
        planned_deep.block_id,
        Some(day_view.proposal.blocks[0].block_id)
    );
    assert_eq!(
        planned_admin.block_id,
        Some(day_view.proposal.blocks[1].block_id)
    );
    assert!(
        day_view
            .proposal
            .blocks
            .iter()
            .all(|block| block.items.is_empty())
    );
    let titles: Vec<&str> = day_view
        .timeline
        .blocks
        .iter()
        .flat_map(|block| block.items.iter())
        .map(|item| item.title.as_str())
        .collect();
    assert_eq!(titles, ["deep task", "admin task"]);
}

#[test]
fn day_current_block_selected_on_open() {
    let day = date(2026, 11, 25);
    let tomorrow = date(2026, 11, 26);
    let morning = day_block(day, 540, 660, BlockKind::Deep);
    let gap_next = day_block(day, 780, 900, BlockKind::Deep);
    let afternoon = day_block(day, 900, 1020, BlockKind::Admin);
    let (morning_id, gap_next_id, afternoon_id) = (morning.id, gap_next.id, afternoon.id);
    let blocks = vec![morning, gap_next, afternoon];
    let at = |hour, minute| {
        let sink = MemSink::seeded(Vec::new(), blocks.clone());
        let mut clock = FixedClock::at(day);
        clock.now = ts_within(day, hour, minute);
        Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: blocks.clone(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            sink,
            Box::new(clock),
        )
    };

    // 15:30 is inside the last block, not the first.
    let mut controller = at(15, 30);
    let mut day_view = DayViewModel::new();
    assert_eq!(day_view.open(day, &mut controller), Ok(false));
    assert_eq!(day_view.selected_block, Some(afternoon_id));
    assert_eq!(day_view.now_min, Some(15 * 60 + 30));

    // 12:30 is between blocks: the next one to start.
    let mut controller = at(12, 30);
    let mut day_view = DayViewModel::new();
    day_view.open(day, &mut controller).unwrap();
    assert_eq!(day_view.selected_block, Some(gap_next_id));

    // 09:00 is the first block.
    let mut controller = at(9, 0);
    let mut day_view = DayViewModel::new();
    day_view.open(day, &mut controller).unwrap();
    assert_eq!(day_view.selected_block, Some(morning_id));

    // Another day has no "now" and keeps the default selection.
    let mut controller = at(15, 30);
    let mut day_view = DayViewModel::new();
    day_view.open(tomorrow, &mut controller).unwrap();
    assert_eq!(day_view.now_min, None);
}

#[test]
fn day_view_refreshes_after_accept_and_preserves_selection() {
    let day = date(2026, 11, 25);
    let first = day_block(day, 540, 600, BlockKind::Deep);
    let second = day_block(day, 660, 720, BlockKind::Deep);
    let second_id = second.id;
    let task = active_day_task(FIRST, "deep task", Kind::Deep, 30);
    let mut controller = day_controller(vec![task], vec![first, second]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.selected_block = Some(second_id);

    let action = day_view.handle(DayKey::AcceptAll, &mut controller);

    assert_eq!(
        action,
        Some(DayAction::Changed),
        "notice: {:?}",
        day_view.notice
    );
    assert_eq!(day_view.selected_block, Some(second_id));
    assert_eq!(controller.blocks(day).len(), 2);
    assert_eq!(day_view.timeline.blocks[1].id, second_id);
    assert!(
        day_view
            .timeline
            .blocks
            .iter()
            .flat_map(|block| block.items.iter())
            .any(|item| item.title == "deep task")
    );
}

#[test]
fn timeline_caches_titles_explanations_usage_and_unplanned_work() {
    let day = date(2026, 11, 25);
    let block = day_block(day, 540, 600, BlockKind::Deep);
    let too_big = active_day_task(FIRST, "too big", Kind::Deep, 90);
    let controller = day_controller(vec![too_big], vec![block]);
    let mut day_view = DayViewModel::new();

    day_view.refresh(&controller);

    assert_eq!(day_view.date, day);
    assert!(
        day_view.follows_today,
        "a sentinel refresh that adopts today follows it"
    );
    assert_eq!(day_view.timeline.blocks.len(), 1);
    let row = &day_view.timeline.blocks[0];
    assert_eq!((row.start_min, row.end_min), (540, 600));
    assert_eq!(row.capacity_min, 60);
    assert_eq!(row.used_min, 0);
    assert_eq!(row.items.len(), 0);
    assert_eq!(day_view.timeline.unplanned.len(), 1);
    let item = &day_view.timeline.unplanned[0];
    assert_eq!(item.title, "too big");
    assert_eq!(item.minutes, 90);
    assert!(
        !item.explanation.is_empty(),
        "unplanned rows explain why they are out"
    );
}

#[test]
fn accept_block_plans_only_the_selected_block() {
    let day = date(2026, 11, 25);
    let deep = day_block(day, 540, 600, BlockKind::Deep);
    let admin = day_block(day, 660, 720, BlockKind::Admin);
    let deep_id = deep.id;
    let deep_task = active_day_task(FIRST, "deep task", Kind::Deep, 30);
    let admin_task = active_day_task(SECOND, "admin task", Kind::Admin, 30);
    let deep_task_id = deep_task.id;
    let admin_task_id = admin_task.id;
    let mut controller = day_controller(vec![deep_task, admin_task], vec![deep, admin]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.selected_block = Some(deep_id);

    let action = day_view.handle(DayKey::AcceptBlock, &mut controller);

    assert_eq!(action, Some(DayAction::Changed));
    assert_eq!(
        controller.get(deep_task_id).unwrap().block_id,
        Some(deep_id)
    );
    assert_eq!(controller.get(admin_task_id).unwrap().block_id, None);
}

#[test]
fn new_block_uses_the_first_free_hour_and_selects_it() {
    let day = date(2026, 11, 25);
    let mut controller = day_controller(Vec::new(), Vec::new());
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    assert_eq!(day_view.selected_block, None);

    let action = day_view.handle(DayKey::NewBlock, &mut controller);

    assert_eq!(action, Some(DayAction::Changed));
    let blocks = controller.blocks(day);
    assert_eq!(blocks.len(), 1);
    let created = blocks[0];
    assert_eq!((created.start_min, created.end_min), (7 * 60, 8 * 60));
    assert_eq!(created.kind, BlockKind::Admin);
    assert_eq!(created.flexibility, Flexibility::Flexible);
    assert_eq!(created.project_id, None);
    assert_eq!(day_view.selected_block, Some(created.id));
    assert_eq!(day_view.timeline.blocks[0].id, created.id);
}

#[test]
fn a_second_new_block_takes_the_next_free_hour() {
    let day = date(2026, 11, 25);
    let mut controller = day_controller(Vec::new(), Vec::new());
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.handle(DayKey::NewBlock, &mut controller);

    assert_eq!(
        day_view.handle(DayKey::NewBlock, &mut controller),
        Some(DayAction::Changed)
    );

    let blocks = controller.blocks(day);
    assert_eq!(blocks.len(), 2);
    assert_eq!((blocks[0].start_min, blocks[0].end_min), (7 * 60, 8 * 60));
    assert_eq!((blocks[1].start_min, blocks[1].end_min), (8 * 60, 9 * 60));
    assert_eq!(day_view.selected_block, Some(blocks[1].id));
}

#[test]
fn new_block_reports_when_the_day_has_no_free_hour() {
    let day = date(2026, 11, 25);
    let full = day_block(day, 7 * 60, 21 * 60, BlockKind::Admin);
    let mut controller = day_controller(Vec::new(), vec![full]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);

    assert_eq!(day_view.handle(DayKey::NewBlock, &mut controller), None);

    assert_eq!(controller.blocks(day).len(), 1);
    let notice = day_view.notice.as_deref().unwrap();
    assert!(
        notice.contains("No free 60-minute slot"),
        "unexpected: {notice}"
    );
}

#[test]
fn cycling_kind_persists_and_changes_the_proposals_kind_fit() {
    let day = date(2026, 11, 25);
    let block = day_block(day, 540, 600, BlockKind::Admin);
    let block_id = block.id;
    let deep = active_day_task(FIRST, "deep task", Kind::Deep, 30);
    let admin = active_day_task(SECOND, "admin task", Kind::Admin, 30);
    let deep_id = deep.id;
    let admin_id = admin.id;
    let mut controller = day_controller(vec![deep, admin], vec![block]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.selected_block = Some(block_id);
    assert_eq!(
        day_view.proposal.blocks[0].items[0].task_id, admin_id,
        "an Admin/Committed block proposes only Admin work"
    );

    assert_eq!(
        day_view.handle(DayKey::CycleKind, &mut controller),
        Some(DayAction::Changed)
    );

    let changed = controller.blocks(day)[0];
    assert_eq!(changed.kind, BlockKind::Deep);
    assert!(
        day_view.timeline.blocks[0].label.contains("Deep"),
        "the cached label must show the new kind"
    );
    let proposed: Vec<_> = day_view.proposal.blocks[0]
        .items
        .iter()
        .map(|item| item.task_id)
        .collect();
    assert_eq!(proposed, [deep_id], "kind fit follows the new block kind");

    assert_eq!(
        day_view.handle(DayKey::CycleKind, &mut controller),
        Some(DayAction::Changed)
    );
    assert_eq!(controller.blocks(day)[0].kind, BlockKind::Reactive);
    assert_eq!(
        day_view.handle(DayKey::CycleKind, &mut controller),
        Some(DayAction::Changed)
    );
    assert_eq!(controller.blocks(day)[0].kind, BlockKind::Admin);
}

#[test]
fn toggling_flexibility_persists_and_a_committed_planned_block_stays_put() {
    let day = date(2026, 11, 25);
    let block = Block::new(
        day,
        900,
        960,
        BlockKind::Admin,
        Flexibility::Flexible,
        ts(1),
    )
    .unwrap();
    let block_id = block.id;
    let mut task = active_day_task(FIRST, "admin task", Kind::Admin, 30);
    task.block_id = Some(block_id);
    task.planned_order = Some(0);
    let task_id = task.id;
    let mut controller = day_controller(vec![task], vec![block]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.selected_block = Some(block_id);

    assert_eq!(
        day_view.handle(DayKey::ToggleFlexibility, &mut controller),
        Some(DayAction::Changed)
    );

    let changed = controller.blocks(day)[0];
    assert_eq!(changed.flexibility, Flexibility::Committed);
    assert!(day_view.timeline.blocks[0].label.contains("Committed"));
    assert_eq!(controller.get(task_id).unwrap().block_id, Some(block_id));

    controller
        .dispatch(Command::ReflowDay(day))
        .expect("re-flow must accept a now-committed block");
    let after = controller.blocks(day)[0];
    assert_eq!((after.start_min, after.end_min), (900, 960));
    assert_eq!(controller.get(task_id).unwrap().block_id, Some(block_id));

    assert_eq!(
        day_view.handle(DayKey::ToggleFlexibility, &mut controller),
        Some(DayAction::Changed)
    );
    assert_eq!(controller.blocks(day)[0].flexibility, Flexibility::Flexible);
}

#[test]
fn kind_and_flexibility_keys_do_nothing_while_the_held_panel_owns_the_keys() {
    let day = date(2026, 11, 25);
    let block = day_block(day, 540, 600, BlockKind::Admin);
    let block_id = block.id;
    let mut controller = day_controller(Vec::new(), vec![block]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.selected_block = Some(block_id);
    day_view.handle(DayKey::HoldSelected, &mut controller);
    assert!(day_view.held_focused);

    assert_eq!(day_view.handle(DayKey::CycleKind, &mut controller), None);
    assert_eq!(
        day_view.handle(DayKey::ToggleFlexibility, &mut controller),
        None
    );

    let unchanged = controller.blocks(day)[0];
    assert_eq!(unchanged.kind, BlockKind::Admin);
    assert_eq!(unchanged.flexibility, Flexibility::Committed);
    assert!(day_view.notice.is_none());
}

#[test]
fn deleting_an_empty_block_works_but_a_populated_one_is_refused() {
    let day = date(2026, 11, 25);
    let block = day_block(day, 540, 600, BlockKind::Deep);
    let task = active_day_task(FIRST, "deep task", Kind::Deep, 30);
    let mut controller = day_controller(vec![task], vec![block]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.handle(DayKey::AcceptBlock, &mut controller);

    assert_eq!(day_view.handle(DayKey::DeleteBlock, &mut controller), None);
    let notice = day_view.notice.as_deref().unwrap();
    assert!(notice.contains("planned tasks"), "unexpected: {notice}");
    assert_eq!(controller.blocks(day).len(), 1);

    let Change::BlockCreated(empty_id) = controller
        .dispatch(Command::CreateBlock {
            date: day,
            start_min: 780,
            end_min: 840,
            kind: BlockKind::Admin,
            flexibility: Flexibility::Flexible,
            project: None,
            section: None,
        })
        .unwrap()
    else {
        unreachable!()
    };
    day_view.refresh(&controller);
    day_view.selected_block = Some(empty_id);

    assert_eq!(
        day_view.handle(DayKey::DeleteBlock, &mut controller),
        Some(DayAction::Changed)
    );
    assert!(day_view.notice.is_none());
    assert_eq!(controller.blocks(day).len(), 1);
}

#[test]
fn deleting_a_middle_block_selects_the_one_that_takes_its_place() {
    let day = date(2026, 11, 25);
    let first = day_block(day, 540, 600, BlockKind::Deep);
    let middle = day_block(day, 660, 720, BlockKind::Admin);
    let last = day_block(day, 780, 840, BlockKind::Admin);
    let first_id = first.id;
    let middle_id = middle.id;
    let last_id = last.id;
    let mut controller = day_controller(Vec::new(), vec![first, middle, last]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.selected_block = Some(middle_id);

    assert_eq!(
        day_view.handle(DayKey::DeleteBlock, &mut controller),
        Some(DayAction::Changed)
    );

    let remaining: Vec<_> = controller
        .blocks(day)
        .iter()
        .map(|block| block.id)
        .collect();
    assert_eq!(remaining, [first_id, last_id]);
    assert_eq!(day_view.selected_block, Some(last_id));
}

#[test]
fn deleting_the_last_block_selects_the_previous_last() {
    let day = date(2026, 11, 25);
    let first = day_block(day, 540, 600, BlockKind::Deep);
    let last = day_block(day, 660, 720, BlockKind::Admin);
    let first_id = first.id;
    let last_id = last.id;
    let mut controller = day_controller(Vec::new(), vec![first, last]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.selected_block = Some(last_id);

    assert_eq!(
        day_view.handle(DayKey::DeleteBlock, &mut controller),
        Some(DayAction::Changed)
    );

    assert_eq!(controller.blocks(day).len(), 1);
    assert_eq!(day_view.selected_block, Some(first_id));
}

#[test]
fn selection_wraps_within_the_timeline() {
    let day = date(2026, 11, 25);
    let first = day_block(day, 540, 600, BlockKind::Deep);
    let second = day_block(day, 660, 720, BlockKind::Deep);
    let first_id = first.id;
    let second_id = second.id;
    let mut controller = day_controller(Vec::new(), vec![first, second]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);

    assert_eq!(day_view.selected_block, Some(first_id));
    day_view.handle(DayKey::NextBlock, &mut controller);
    assert_eq!(day_view.selected_block, Some(second_id));
    day_view.handle(DayKey::NextBlock, &mut controller);
    assert_eq!(day_view.selected_block, Some(second_id));
    day_view.handle(DayKey::PrevBlock, &mut controller);
    assert_eq!(day_view.selected_block, Some(first_id));
    day_view.handle(DayKey::PrevBlock, &mut controller);
    assert_eq!(day_view.selected_block, Some(first_id));
}

#[test]
fn held_count_comes_from_the_controller() {
    let day = date(2026, 11, 25);
    let task = active_day_task(FIRST, "held task", Kind::Deep, 30);
    let held = HeldItem {
        id: HeldId::new(),
        task_id: task.id,
        arrived_at: ts(10),
        expires_at: ts_within(day, 17, 0),
        proposed_action: ProposedAction::Defer,
        created_at: ts(10),
    };
    let controller = day_controller_with_held(vec![task], Vec::new(), vec![held]);
    let mut day_view = DayViewModel::new();

    day_view.refresh(&controller);

    assert_eq!(day_view.held_count, 1);
}

#[test]
fn escape_asks_the_view_to_leave_the_day() {
    let mut controller = day_controller(Vec::new(), Vec::new());
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);

    assert_eq!(
        day_view.handle(DayKey::Escape, &mut controller),
        Some(DayAction::Leave)
    );
}

fn held_for(task: &Task, action: ProposedAction, arrived_ms: i64) -> HeldItem {
    HeldItem {
        id: HeldId::new(),
        task_id: task.id,
        arrived_at: ts(arrived_ms),
        expires_at: ts_within(date(2026, 11, 25), 17, 0),
        proposed_action: action,
        created_at: ts(arrived_ms),
    }
}

fn planned_day_task(id: &str, title: &str, kind: Kind, minutes: u16, block: BlockId) -> Task {
    let mut task = active_day_task(id, title, kind, minutes);
    task.block_id = Some(block);
    task.planned_order = Some(0);
    task
}

#[test]
fn swap_resolution_moves_the_displaced_tasks_out_and_the_new_task_in() {
    let day = date(2026, 11, 25);
    let block = day_block(day, 540, 600, BlockKind::Deep);
    let block_id = block.id;
    let planned = planned_day_task(FIRST, "planned", Kind::Deep, 60, block_id);
    let planned_id = planned.id;
    let mut incoming = active_day_task(SECOND, "incoming", Kind::Deep, 30);
    incoming.priority = Priority::P1;
    let incoming_id = incoming.id;
    let held = held_for(&incoming, ProposedAction::Swap, 10);
    let mut controller = day_controller_with_held(vec![planned, incoming], vec![block], vec![held]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);

    assert_eq!(day_view.held.len(), 1);
    let row = &day_view.held[0];
    assert_eq!(row.title, "incoming");
    assert_eq!(row.proposed_action, ProposedAction::Swap);
    assert_eq!(row.cost, HeldCost::Displaces(60));
    assert_eq!(row.detail_label, "displaces 60 min");
    let held_id = row.id;

    assert_eq!(day_view.handle(DayKey::HoldSelected, &mut controller), None);
    assert!(day_view.held_focused);

    assert_eq!(
        day_view.handle(DayKey::ResolveSwap, &mut controller),
        None,
        "the first swap key only opens the preview"
    );
    let (preview_id, preview) = day_view.held_preview.as_ref().unwrap();
    assert_eq!(*preview_id, held_id);
    assert_eq!(preview.block_id, block_id);
    assert_eq!(day_view.held_preview_rows.len(), 1);
    let displaced = &day_view.held_preview_rows[0];
    assert_eq!(displaced.title, "planned");
    assert_eq!(displaced.minutes, 60);
    assert_eq!(displaced.next_fit, None, "no other block can take it");
    assert!(controller.get(incoming_id).unwrap().block_id.is_none());

    assert_eq!(
        day_view.handle(DayKey::ResolveSwap, &mut controller),
        Some(DayAction::Changed),
        "notice: {:?}",
        day_view.notice
    );
    assert_eq!(controller.get(planned_id).unwrap().block_id, None);
    assert_eq!(
        controller.get(incoming_id).unwrap().block_id,
        Some(block_id)
    );
    assert_eq!(day_view.held, Vec::new());
    assert_eq!(day_view.held_count, 0);
    assert!(day_view.held_focused);
    assert!(day_view.held_preview.is_none());
}

#[test]
fn defer_falls_back_to_tomorrow_when_today_has_no_fit() {
    let day = date(2026, 11, 25);
    let tomorrow = date(2026, 11, 26);
    let today_block = day_block(day, 540, 600, BlockKind::Deep);
    let tomorrow_block = day_block(tomorrow, 540, 600, BlockKind::Deep);
    let tomorrow_id = tomorrow_block.id;
    let filler = planned_day_task(FIRST, "filler", Kind::Deep, 60, today_block.id);
    let mut incoming = active_day_task(SECOND, "incoming", Kind::Deep, 30);
    incoming.priority = Priority::P1;
    let incoming_id = incoming.id;
    let held = held_for(&incoming, ProposedAction::Defer, 10);
    let mut controller = day_controller_with_held(
        vec![filler, incoming],
        vec![today_block, tomorrow_block],
        vec![held],
    );
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.handle(DayKey::HoldSelected, &mut controller);

    assert_eq!(
        day_view.handle(DayKey::ResolveDefer, &mut controller),
        Some(DayAction::Changed),
        "notice: {:?}",
        day_view.notice
    );

    assert_eq!(
        controller.get(incoming_id).unwrap().block_id,
        Some(tomorrow_id)
    );
    assert_eq!(day_view.held, Vec::new());
    assert_eq!(day_view.held_count, 0);
}

#[test]
fn held_panel_opens_selects_and_moves_between_items() {
    let first = active_day_task(FIRST, "first held", Kind::Deep, 30);
    let second = active_day_task(SECOND, "second held", Kind::Deep, 30);
    let first_held = held_for(&first, ProposedAction::Defer, 10);
    let second_held = held_for(&second, ProposedAction::Defer, 20);
    let first_id = first_held.id;
    let second_id = second_held.id;
    let mut controller = day_controller_with_held(
        vec![first, second],
        Vec::new(),
        vec![first_held, second_held],
    );
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);

    assert_eq!(day_view.held_count, 2);
    assert!(!day_view.held_focused);
    assert_eq!(day_view.selected_block, None);

    assert_eq!(day_view.handle(DayKey::HoldSelected, &mut controller), None);
    assert!(day_view.held_focused);
    assert_eq!(day_view.selected_held, Some(first_id));

    assert_eq!(day_view.handle(DayKey::NextHeld, &mut controller), None);
    assert_eq!(day_view.selected_held, Some(second_id));
    assert_eq!(day_view.handle(DayKey::NextHeld, &mut controller), None);
    assert_eq!(day_view.selected_held, Some(second_id));
    assert_eq!(day_view.handle(DayKey::PrevHeld, &mut controller), None);
    assert_eq!(day_view.selected_held, Some(first_id));

    assert_eq!(
        day_view.handle(DayKey::Escape, &mut controller),
        None,
        "Escape closes the panel before leaving the day"
    );
    assert!(!day_view.held_focused);
    assert_eq!(
        day_view.handle(DayKey::Escape, &mut controller),
        Some(DayAction::Leave)
    );
}

#[test]
fn swap_preview_lists_each_displaced_task_and_its_next_fit() {
    let day = date(2026, 11, 25);
    let full = day_block(day, 540, 600, BlockKind::Deep);
    let spare = day_block(day, 660, 720, BlockKind::Deep);
    let spare_id = spare.id;
    let planned = planned_day_task(FIRST, "planned", Kind::Deep, 60, full.id);
    let mut incoming = active_day_task(SECOND, "incoming", Kind::Deep, 30);
    incoming.priority = Priority::P1;
    let held = held_for(&incoming, ProposedAction::Swap, 10);
    let mut controller =
        day_controller_with_held(vec![planned, incoming], vec![full, spare], vec![held]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.handle(DayKey::HoldSelected, &mut controller);

    assert_eq!(day_view.handle(DayKey::ResolveSwap, &mut controller), None);

    assert_eq!(day_view.held_preview_rows.len(), 1);
    let row = &day_view.held_preview_rows[0];
    assert_eq!(row.title, "planned");
    assert_eq!(row.minutes, 60);
    assert_eq!(row.next_fit, Some(spare_id));
}

#[test]
fn escape_closes_an_open_swap_preview_first() {
    let day = date(2026, 11, 25);
    let block = day_block(day, 540, 600, BlockKind::Deep);
    let planned = planned_day_task(FIRST, "planned", Kind::Deep, 60, block.id);
    let mut incoming = active_day_task(SECOND, "incoming", Kind::Deep, 30);
    incoming.priority = Priority::P1;
    let held = held_for(&incoming, ProposedAction::Swap, 10);
    let mut controller = day_controller_with_held(vec![planned, incoming], vec![block], vec![held]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.handle(DayKey::HoldSelected, &mut controller);
    day_view.handle(DayKey::ResolveSwap, &mut controller);
    assert!(day_view.held_preview.is_some());

    assert_eq!(day_view.handle(DayKey::Escape, &mut controller), None);

    assert!(day_view.held_preview.is_none());
    assert!(
        day_view.held_focused,
        "the item stays selected after cancel"
    );
    assert_eq!(day_view.held_count, 1);
}

#[test]
fn a_failed_swap_keeps_the_held_item_and_selection() {
    let day = date(2026, 11, 25);
    let block = day_block(day, 540, 600, BlockKind::Deep);
    let block_id = block.id;
    let planned = planned_day_task(FIRST, "planned", Kind::Deep, 60, block_id);
    let planned_id = planned.id;
    let mut incoming = active_day_task(SECOND, "incoming", Kind::Deep, 30);
    incoming.priority = Priority::P1;
    let held = held_for(&incoming, ProposedAction::Swap, 10);
    let held_id = held.id;
    let mut controller = day_controller_with_held(vec![planned, incoming], vec![block], vec![held]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.handle(DayKey::HoldSelected, &mut controller);
    day_view.handle(DayKey::ResolveSwap, &mut controller);
    assert!(day_view.held_preview.is_some());

    // Remove the plan the preview was built from, so confirmation fails.
    controller
        .dispatch(Command::UnplanTask(planned_id))
        .unwrap();
    controller.dispatch(Command::DeleteBlock(block_id)).unwrap();

    assert_eq!(day_view.handle(DayKey::ResolveSwap, &mut controller), None);

    assert_eq!(day_view.held_count, 1);
    assert_eq!(day_view.held.len(), 1);
    assert_eq!(day_view.selected_held, Some(held_id));
    let notice = day_view.notice.as_deref().unwrap();
    assert!(
        notice.contains("Could not resolve the held item"),
        "unexpected: {notice}"
    );
}

#[test]
fn a_swap_with_no_fit_is_reported_and_the_item_stays() {
    let mut incoming = active_day_task(FIRST, "incoming", Kind::Deep, 30);
    incoming.priority = Priority::P1;
    let held = held_for(&incoming, ProposedAction::Swap, 10);
    let held_id = held.id;
    let mut controller = day_controller_with_held(vec![incoming], Vec::new(), vec![held]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.handle(DayKey::HoldSelected, &mut controller);

    assert_eq!(day_view.handle(DayKey::ResolveSwap, &mut controller), None);

    assert!(day_view.held_preview.is_none());
    assert_eq!(day_view.selected_held, Some(held_id));
    assert_eq!(day_view.held_count, 1);
    let notice = day_view.notice.as_deref().unwrap();
    assert!(notice.contains("No swap fits"), "unexpected: {notice}");
}

#[test]
fn dismiss_removes_the_item_without_touching_the_plan() {
    let day = date(2026, 11, 25);
    let block = day_block(day, 540, 600, BlockKind::Deep);
    let block_id = block.id;
    let planned = planned_day_task(FIRST, "planned", Kind::Deep, 30, block_id);
    let planned_id = planned.id;
    let mut incoming = active_day_task(SECOND, "incoming", Kind::Deep, 30);
    incoming.priority = Priority::P1;
    let held = held_for(&incoming, ProposedAction::Defer, 10);
    let mut controller = day_controller_with_held(vec![planned, incoming], vec![block], vec![held]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.handle(DayKey::HoldSelected, &mut controller);

    assert_eq!(
        day_view.handle(DayKey::ResolveDismiss, &mut controller),
        Some(DayAction::Changed)
    );

    assert_eq!(controller.get(planned_id).unwrap().block_id, Some(block_id));
    assert_eq!(day_view.held, Vec::new());
}

#[test]
fn dismiss_does_not_reflow_a_flexible_block() {
    let day = date(2026, 11, 25);
    let block = Block::new(
        day,
        660,
        720,
        BlockKind::Admin,
        Flexibility::Flexible,
        ts(1),
    )
    .unwrap();
    let block_id = block.id;
    let incoming = active_day_task(FIRST, "incoming", Kind::Admin, 30);
    let held = held_for(&incoming, ProposedAction::Defer, 10);
    let mut controller = day_controller_with_held(vec![incoming], vec![block], vec![held]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.handle(DayKey::HoldSelected, &mut controller);

    assert_eq!(
        day_view.handle(DayKey::ResolveDismiss, &mut controller),
        Some(DayAction::Changed)
    );

    let after = controller.blocks(day)[0];
    assert_eq!(after.id, block_id);
    assert_eq!(
        (after.start_min, after.end_min),
        (660, 720),
        "dismiss must not re-flow a flexible block to 07:00"
    );
}

#[test]
fn defer_without_any_fit_reports_and_removes_the_item() {
    let mut incoming = active_day_task(FIRST, "incoming", Kind::Deep, 30);
    incoming.priority = Priority::P1;
    let held = held_for(&incoming, ProposedAction::Defer, 10);
    let mut controller = day_controller_with_held(vec![incoming], Vec::new(), vec![held]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.handle(DayKey::HoldSelected, &mut controller);

    assert_eq!(
        day_view.handle(DayKey::ResolveDefer, &mut controller),
        Some(DayAction::Changed)
    );

    assert_eq!(day_view.held, Vec::new());
    let notice = day_view.notice.as_deref().unwrap();
    assert!(notice.contains("Left unplanned"), "unexpected: {notice}");
}

#[test]
fn held_cost_reports_no_fit_free_fit_and_displacement() {
    let mut incoming = active_day_task(FIRST, "incoming", Kind::Deep, 30);
    incoming.priority = Priority::P1;
    let held = held_for(&incoming, ProposedAction::Swap, 10);
    let controller = day_controller_with_held(vec![incoming], Vec::new(), vec![held]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    assert_eq!(day_view.held[0].cost, HeldCost::NoFit);
    assert_eq!(day_view.held[0].detail_label, "no swap fits — defer");

    let day = date(2026, 11, 25);
    let block = day_block(day, 540, 600, BlockKind::Deep);
    let mut incoming = active_day_task(FIRST, "incoming", Kind::Deep, 30);
    incoming.priority = Priority::P1;
    let held = held_for(&incoming, ProposedAction::Swap, 10);
    let controller = day_controller_with_held(vec![incoming], vec![block], vec![held]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    assert_eq!(day_view.held[0].cost, HeldCost::FitsFree);
    assert_eq!(day_view.held[0].detail_label, "fits without displacing");

    let full = day_block(day, 540, 600, BlockKind::Deep);
    let planned = planned_day_task(FIRST, "planned", Kind::Deep, 60, full.id);
    let mut incoming = active_day_task(SECOND, "incoming", Kind::Deep, 30);
    incoming.priority = Priority::P1;
    let held = held_for(&incoming, ProposedAction::Swap, 10);
    let controller = day_controller_with_held(vec![planned, incoming], vec![full], vec![held]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    assert_eq!(day_view.held[0].cost, HeldCost::Displaces(60));
    assert_eq!(day_view.held[0].detail_label, "displaces 60 min");
}

#[test]
fn confirming_a_preview_after_the_selection_moved_does_nothing() {
    let day = date(2026, 11, 25);
    let block = day_block(day, 540, 600, BlockKind::Deep);
    let block_id = block.id;
    let planned = planned_day_task(FIRST, "planned", Kind::Deep, 60, block_id);
    let planned_id = planned.id;
    let mut first = active_day_task(SECOND, "first", Kind::Deep, 30);
    first.priority = Priority::P1;
    let first_id = first.id;
    let mut second = active_day_task(THIRD, "second", Kind::Deep, 30);
    second.priority = Priority::P1;
    let second_id = second.id;
    let first_held = held_for(&first, ProposedAction::Swap, 10);
    let second_held = held_for(&second, ProposedAction::Swap, 20);
    let second_held_id = second_held.id;
    let mut controller = day_controller_with_held(
        vec![planned, first, second],
        vec![block],
        vec![first_held, second_held],
    );
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.handle(DayKey::HoldSelected, &mut controller);
    day_view.handle(DayKey::ResolveSwap, &mut controller);
    assert!(day_view.held_preview.is_some());

    day_view.selected_held = Some(second_held_id);
    assert_eq!(day_view.handle(DayKey::ResolveSwap, &mut controller), None);

    assert!(day_view.held_preview.is_none());
    assert_eq!(day_view.held_count, 2);
    assert_eq!(controller.get(first_id).unwrap().block_id, None);
    assert_eq!(controller.get(second_id).unwrap().block_id, None);
    assert_eq!(controller.get(planned_id).unwrap().block_id, Some(block_id));
}

#[test]
fn held_panel_can_open_empty_and_closes_before_leaving() {
    let mut controller = day_controller(Vec::new(), Vec::new());
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);

    assert_eq!(day_view.handle(DayKey::HoldSelected, &mut controller), None);
    assert!(day_view.held_focused);
    assert_eq!(day_view.selected_held, None);
    assert_eq!(day_view.handle(DayKey::NextHeld, &mut controller), None);
    assert_eq!(day_view.selected_held, None);

    assert_eq!(day_view.handle(DayKey::Escape, &mut controller), None);
    assert!(!day_view.held_focused);
    assert_eq!(
        day_view.handle(DayKey::Escape, &mut controller),
        Some(DayAction::Leave)
    );
}

#[test]
fn held_footer_and_day_map_never_offer_d_as_defer() {
    assert!(HELD_FOOTER_HINTS.contains(&"f defer"));
    assert!(
        !HELD_FOOTER_HINTS.iter().any(|hint| hint.starts_with('d')),
        "the held legend must not advertise d"
    );
    assert!(DAY_FOOTER_HINTS.contains(&"d delete"));
    assert!(DAY_FOOTER_HINTS.contains(&"t kind"));
    assert!(DAY_FOOTER_HINTS.contains(&"u unplan"));
    assert!(DAY_FOOTER_HINTS.contains(&"j k task"));
    assert!(DAY_FOOTER_HINTS.contains(&"[ ] block"));
    assert!(DAY_FOOTER_HINTS.contains(&"c commit"));
    assert!(
        !DAY_FOOTER_HINTS.iter().any(|hint| hint.contains("f defer")),
        "the normal legend must not advertise a held-only key"
    );
    assert_eq!(day_key_for(true, "f"), Some(DayKey::ResolveDefer));
    assert_eq!(day_key_for(true, "d"), None);
    assert_eq!(day_key_for(true, "k"), Some(DayKey::PrevHeld));
    assert_eq!(day_key_for(true, "c"), None);
    assert_eq!(day_key_for(true, "t"), None);
    assert_eq!(day_key_for(true, "u"), None);
    assert_eq!(day_key_for(true, "s"), Some(DayKey::ResolveSwap));
    assert_eq!(day_key_for(true, "x"), Some(DayKey::ResolveDismiss));
    assert_eq!(day_key_for(false, "d"), Some(DayKey::DeleteBlock));
    assert_eq!(day_key_for(false, "f"), None);
    assert_eq!(day_key_for(false, "j"), Some(DayKey::NextTask));
    assert_eq!(day_key_for(false, "k"), Some(DayKey::PrevTask));
    assert_eq!(day_key_for(false, "t"), Some(DayKey::CycleKind));
    assert_eq!(day_key_for(false, "u"), Some(DayKey::UnplanTask));
    assert_eq!(day_key_for(false, "["), Some(DayKey::PrevBlock));
    assert_eq!(day_key_for(false, "]"), Some(DayKey::NextBlock));
    assert_eq!(day_key_for(false, "up"), Some(DayKey::PrevBlock));
    assert_eq!(day_key_for(false, "c"), Some(DayKey::ToggleFlexibility));
}

#[test]
fn refresh_rebuilds_held_rows_and_drops_resolved_items() {
    let first = active_day_task(FIRST, "first held", Kind::Deep, 30);
    let first_id = first.id;
    let held = held_for(&first, ProposedAction::Defer, 10);
    let held_id = held.id;
    let mut controller = day_controller_with_held(vec![first], Vec::new(), vec![held]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.handle(DayKey::HoldSelected, &mut controller);
    assert_eq!(day_view.selected_held, Some(held_id));

    controller
        .dispatch(Command::ResolveHeld {
            id: held_id,
            action: HeldResolution::Dismiss,
        })
        .unwrap();
    day_view.refresh(&controller);

    assert_eq!(day_view.held, Vec::new());
    assert_eq!(day_view.held_count, 0);
    assert_eq!(day_view.selected_held, None);
    assert!(day_view.held_focused, "the empty panel is a real state");
    assert_eq!(controller.get(first_id).unwrap().state, State::Active);
}

#[test]
fn task_cursor_navigates_planned_work_clamps_and_resets_per_block() {
    let day = date(2026, 11, 25);
    let first_block = day_block(day, 540, 600, BlockKind::Deep);
    let empty_block = day_block(day, 660, 720, BlockKind::Admin);
    let first_block_id = first_block.id;
    let empty_block_id = empty_block.id;
    let mut first = planned_day_task(FIRST, "first", Kind::Deep, 10, first_block_id);
    first.planned_order = Some(0);
    let first_id = first.id;
    let mut second = planned_day_task(SECOND, "second", Kind::Deep, 10, first_block_id);
    second.planned_order = Some(1);
    let second_id = second.id;
    let mut third = planned_day_task(THIRD, "third", Kind::Deep, 10, first_block_id);
    third.planned_order = Some(2);
    let third_id = third.id;
    let mut controller = day_controller(vec![third, first, second], vec![first_block, empty_block]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);

    assert_eq!(day_view.selected_block, Some(first_block_id));
    assert_eq!(day_view.selected_task, Some(first_id));

    day_view.handle(DayKey::NextTask, &mut controller);
    assert_eq!(day_view.selected_task, Some(second_id));
    day_view.handle(DayKey::NextTask, &mut controller);
    assert_eq!(day_view.selected_task, Some(third_id));
    day_view.handle(DayKey::NextTask, &mut controller);
    assert_eq!(day_view.selected_task, Some(third_id), "clamped at the end");
    day_view.handle(DayKey::PrevTask, &mut controller);
    assert_eq!(day_view.selected_task, Some(second_id));
    day_view.handle(DayKey::PrevTask, &mut controller);
    assert_eq!(day_view.selected_task, Some(first_id));
    day_view.handle(DayKey::PrevTask, &mut controller);
    assert_eq!(day_view.selected_task, Some(first_id), "clamped at the top");

    day_view.handle(DayKey::NextBlock, &mut controller);
    assert_eq!(day_view.selected_block, Some(empty_block_id));
    assert_eq!(day_view.selected_task, None, "an empty block has no cursor");

    day_view.handle(DayKey::PrevBlock, &mut controller);
    assert_eq!(day_view.selected_block, Some(first_block_id));
    assert_eq!(
        day_view.selected_task,
        Some(first_id),
        "the cursor restarts on the block's first planned task"
    );
}

fn work_calendar() -> tally_core::CalendarRef {
    tally_core::CalendarRef {
        id: "work".into(),
        account: "me@example.com".into(),
        title: "Work".into(),
    }
}

fn calendar_event(title: &str, start: Timestamp, end: Timestamp) -> tally_core::CalendarEvent {
    tally_core::CalendarEvent {
        calendar: work_calendar(),
        calendar_color: "#3366CC".into(),
        title: title.into(),
        start,
        end,
        all_day: false,
        declined: false,
    }
}

/// Switches the work calendar on, with the given all-day switch.
fn show_work_calendar(controller: &mut Controller<MemSink>, show_all_day: bool) {
    let mut prefs = tally_core::CalendarPrefs {
        show_all_day,
        ..tally_core::CalendarPrefs::default()
    };
    prefs.set_enabled(&work_calendar(), true);
    controller
        .dispatch(Command::SetCalendarPrefs(prefs))
        .unwrap();
}

/// Opens today in a fresh view, hands it `events` in UTC, and refreshes.
fn day_with_events(
    controller: &Controller<MemSink>,
    events: Vec<tally_core::CalendarEvent>,
) -> DayViewModel {
    let mut day_view = DayViewModel::new();
    day_view.refresh(controller);
    assert!(day_view.set_calendar_events(day_view.date, events, jiff::tz::TimeZone::UTC));
    day_view.refresh(controller);
    day_view
}

/// Block 09:00–11:00 holding a 60-minute task then a 30-minute task.
fn block_with_two_tasks() -> (Controller<MemSink>, BlockId, TaskId, TaskId) {
    let block = day_block(date(2026, 11, 25), 540, 660, BlockKind::Deep);
    let block_id = block.id;
    let first = planned_day_task(FIRST, "first", Kind::Deep, 60, block_id);
    let mut second = planned_day_task(SECOND, "second", Kind::Deep, 30, block_id);
    second.planned_order = Some(1);
    let (first_id, second_id) = (first.id, second.id);
    let mut controller = day_controller(vec![first, second], vec![block]);
    show_work_calendar(&mut controller, false);
    (controller, block_id, first_id, second_id)
}

#[test]
fn day_rows_show_an_event_inside_its_block_before_the_task_at_the_same_minute() {
    let (controller, _, _, _) = block_with_two_tasks();
    let today = date(2026, 11, 25);
    let event = calendar_event("Standup", ts_within(today, 10, 0), ts_within(today, 10, 30));
    let day_view = day_with_events(&controller, vec![event]);

    let block = &day_view.timeline.blocks[0];
    assert_eq!(block.items.len(), 2);
    assert_eq!(
        block.events,
        vec![BlockEvent {
            before_item: 1,
            row: DayEventRow {
                start_min: 600,
                time_label: "10:00–10:30".into(),
                title: "Standup".into(),
                calendar_name: "Work".into(),
                calendar_color: "#3366CC".into(),
                note: String::new(),
            },
        }]
    );
    assert_eq!(day_view.timeline.gap_events, Vec::<GapEvent>::new());
}

#[test]
fn day_rows_put_a_late_event_after_the_last_task() {
    let (controller, _, _, _) = block_with_two_tasks();
    let today = date(2026, 11, 25);
    let event = calendar_event("Call", ts_within(today, 10, 45), ts_within(today, 10, 55));
    let day_view = day_with_events(&controller, vec![event]);

    let block = &day_view.timeline.blocks[0];
    assert_eq!(block.events.len(), 1);
    assert_eq!(usize::from(block.events[0].before_item), block.items.len());
}

#[test]
fn day_rows_note_continued_and_continues_after() {
    let today = date(2026, 11, 25);
    let blocks = vec![
        day_block(today, 540, 600, BlockKind::Deep),
        day_block(today, 600, 660, BlockKind::Reactive),
        day_block(today, 660, 720, BlockKind::Admin),
    ];
    let mut controller = day_controller(Vec::new(), blocks);
    show_work_calendar(&mut controller, false);
    let event = calendar_event("Offsite", ts_within(today, 9, 30), ts_within(today, 11, 30));
    let day_view = day_with_events(&controller, vec![event]);

    let notes: Vec<&str> = day_view
        .timeline
        .blocks
        .iter()
        .map(|block| block.events[0].row.note.as_str())
        .collect();
    assert_eq!(
        notes,
        vec![
            "continues after",
            "continued · continues after",
            "continued"
        ]
    );
}

#[test]
fn day_rows_place_gap_events_after_the_previous_block() {
    let today = date(2026, 11, 25);
    let morning = day_block(today, 540, 600, BlockKind::Deep);
    let morning_id = morning.id;
    let afternoon = day_block(today, 720, 780, BlockKind::Admin);
    let mut controller = day_controller(Vec::new(), vec![morning, afternoon]);
    show_work_calendar(&mut controller, false);
    let early = calendar_event("Gym", ts_within(today, 7, 0), ts_within(today, 8, 0));
    let lunch = calendar_event("Lunch", ts_within(today, 10, 0), ts_within(today, 11, 0));
    let day_view = day_with_events(&controller, vec![lunch, early]);

    let gaps: Vec<(Option<BlockId>, &str, &str)> = day_view
        .timeline
        .gap_events
        .iter()
        .map(|gap| {
            (
                gap.after_block,
                gap.row.title.as_str(),
                gap.row.note.as_str(),
            )
        })
        .collect();
    assert_eq!(
        gaps,
        vec![(None, "Gym", ""), (Some(morning_id), "Lunch", "")]
    );
    assert!(
        day_view
            .timeline
            .blocks
            .iter()
            .all(|block| block.events.is_empty())
    );
}

#[test]
fn day_rows_list_events_on_a_day_without_blocks() {
    let today = date(2026, 11, 25);
    let mut controller = day_controller(Vec::new(), Vec::new());
    show_work_calendar(&mut controller, false);
    let events = vec![
        calendar_event("One", ts_within(today, 9, 0), ts_within(today, 10, 0)),
        calendar_event("Two", ts_within(today, 14, 0), ts_within(today, 15, 0)),
    ];
    let day_view = day_with_events(&controller, events);

    let gaps = &day_view.timeline.gap_events;
    assert_eq!(gaps.len(), 2);
    assert!(gaps.iter().all(|gap| gap.after_block.is_none()));
    assert_eq!(gaps[1].row.time_label, "14:00–15:00");
}

#[test]
fn day_rows_hide_disabled_calendars_declined_and_all_day_by_default() {
    let today = date(2026, 11, 25);
    let mut controller = day_controller(Vec::new(), Vec::new());
    show_work_calendar(&mut controller, false);
    let shown = calendar_event("Shown", ts_within(today, 9, 0), ts_within(today, 10, 0));
    let mut other_calendar = shown.clone();
    other_calendar.title = "Home".into();
    other_calendar.calendar = tally_core::CalendarRef {
        id: "home".into(),
        account: "me@example.com".into(),
        title: "Home".into(),
    };
    let mut declined = shown.clone();
    declined.title = "Declined".into();
    declined.declined = true;
    let mut all_day = calendar_event(
        "Ana's birthday",
        ts_within(today, 0, 0),
        ts_within(date(2026, 11, 26), 0, 0),
    );
    all_day.all_day = true;
    let day_view = day_with_events(&controller, vec![other_calendar, declined, all_day, shown]);

    let titles: Vec<&str> = day_view
        .timeline
        .gap_events
        .iter()
        .map(|gap| gap.row.title.as_str())
        .collect();
    assert_eq!(titles, vec!["Shown"]);
    assert_eq!(day_view.timeline.all_day, Vec::<String>::new());
}

#[test]
fn day_rows_show_all_day_titles_when_switched_on() {
    let today = date(2026, 11, 25);
    let mut controller = day_controller(Vec::new(), Vec::new());
    show_work_calendar(&mut controller, true);
    let mut birthday = calendar_event(
        "Ana's birthday",
        ts_within(today, 0, 0),
        ts_within(date(2026, 11, 26), 0, 0),
    );
    birthday.all_day = true;
    let day_view = day_with_events(&controller, vec![birthday]);

    assert_eq!(day_view.timeline.all_day, vec!["Ana's birthday".to_owned()]);
    assert_eq!(day_view.timeline.gap_events, Vec::<GapEvent>::new());
}

#[test]
fn calendar_events_for_another_date_are_refused() {
    let today = date(2026, 11, 25);
    let mut controller = day_controller(Vec::new(), Vec::new());
    show_work_calendar(&mut controller, false);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    let tomorrow = date(2026, 11, 26);
    let event = calendar_event(
        "Later",
        ts_within(tomorrow, 9, 0),
        ts_within(tomorrow, 10, 0),
    );

    assert!(!day_view.set_calendar_events(tomorrow, vec![event], jiff::tz::TimeZone::UTC));
    day_view.refresh(&controller);
    assert_eq!(day_view.date, today);
    assert_eq!(day_view.timeline.gap_events, Vec::<GapEvent>::new());
}

#[test]
fn opening_another_day_clears_events() {
    let today = date(2026, 11, 25);
    let mut controller = day_controller(Vec::new(), Vec::new());
    show_work_calendar(&mut controller, false);
    let event = calendar_event("Today", ts_within(today, 9, 0), ts_within(today, 10, 0));
    let mut day_view = day_with_events(&controller, vec![event]);
    assert_eq!(day_view.timeline.gap_events.len(), 1);

    day_view.open(date(2026, 11, 26), &mut controller).unwrap();
    assert_eq!(day_view.timeline.gap_events, Vec::<GapEvent>::new());
    day_view.open(today, &mut controller).unwrap();
    assert!(
        day_view.timeline.gap_events.is_empty(),
        "events for a day are dropped once another day opens"
    );
}

#[test]
fn cursor_never_lands_on_an_event_row() {
    let (mut controller, block_id, first_id, second_id) = block_with_two_tasks();
    let today = date(2026, 11, 25);
    let events = vec![
        calendar_event("Before", ts_within(today, 9, 0), ts_within(today, 9, 15)),
        calendar_event("Between", ts_within(today, 10, 0), ts_within(today, 10, 15)),
        calendar_event("After", ts_within(today, 10, 45), ts_within(today, 10, 55)),
    ];
    let mut day_view = day_with_events(&controller, events);
    assert_eq!(day_view.timeline.blocks[0].events.len(), 3);
    assert_eq!(day_view.selected_block, Some(block_id));
    assert_eq!(day_view.selected_task, Some(first_id));

    let keys = ["j", "j", "j", "k", "k", "k", "j", "k"];
    let mut seen = Vec::new();
    for key in keys {
        let key = day_key_for(false, key).unwrap();
        day_view.handle(key, &mut controller);
        seen.push(day_view.selected_task);
    }
    assert_eq!(
        seen,
        vec![
            Some(second_id),
            Some(second_id),
            Some(second_id),
            Some(first_id),
            Some(first_id),
            Some(first_id),
            Some(second_id),
            Some(first_id),
        ]
    );
}

#[test]
fn unplanning_the_highlighted_task_moves_the_cursor_and_leaves_the_block() {
    let day = date(2026, 11, 25);
    let block = day_block(day, 540, 600, BlockKind::Deep);
    let block_id = block.id;
    let mut first = planned_day_task(FIRST, "first", Kind::Deep, 10, block_id);
    first.planned_order = Some(0);
    let first_id = first.id;
    let mut second = planned_day_task(SECOND, "second", Kind::Deep, 10, block_id);
    second.planned_order = Some(1);
    let second_id = second.id;
    let mut third = planned_day_task(THIRD, "third", Kind::Deep, 10, block_id);
    third.planned_order = Some(2);
    let third_id = third.id;
    let mut controller = day_controller(vec![first, second, third], vec![block]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.handle(DayKey::NextTask, &mut controller);
    assert_eq!(day_view.selected_task, Some(second_id));

    assert_eq!(
        day_view.handle(DayKey::UnplanTask, &mut controller),
        Some(DayAction::Changed)
    );
    assert_eq!(controller.get(second_id).unwrap().block_id, None);
    assert_eq!(
        day_view.selected_task,
        Some(third_id),
        "the cursor follows the row that moved into place"
    );

    assert_eq!(
        day_view.handle(DayKey::UnplanTask, &mut controller),
        Some(DayAction::Changed)
    );
    assert_eq!(controller.get(third_id).unwrap().block_id, None);
    assert_eq!(
        day_view.selected_task,
        Some(first_id),
        "the cursor clamps at the end"
    );

    assert_eq!(
        day_view.handle(DayKey::UnplanTask, &mut controller),
        Some(DayAction::Changed)
    );
    assert_eq!(controller.get(first_id).unwrap().block_id, None);
    assert_eq!(day_view.selected_task, None);
    assert_eq!(controller.blocks(day).len(), 1, "the block itself remains");
    assert!(day_view.notice.is_none());
}

#[test]
fn held_keys_keep_navigating_held_items_and_never_unplan() {
    let day = date(2026, 11, 25);
    let block = day_block(day, 540, 600, BlockKind::Deep);
    let block_id = block.id;
    let planned = planned_day_task(FIRST, "planned", Kind::Deep, 30, block_id);
    let planned_id = planned.id;
    let first_held = active_day_task(SECOND, "first held", Kind::Deep, 30);
    let first_held_item = held_for(&first_held, ProposedAction::Defer, 10);
    let first_held_id = first_held_item.id;
    let second_held = active_day_task(THIRD, "second held", Kind::Deep, 30);
    let second_held_item = held_for(&second_held, ProposedAction::Defer, 20);
    let second_held_id = second_held_item.id;
    let mut controller = day_controller_with_held(
        vec![planned, first_held, second_held],
        vec![block],
        vec![first_held_item, second_held_item],
    );
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.handle(DayKey::HoldSelected, &mut controller);

    assert_eq!(day_key_for(true, "j"), Some(DayKey::NextHeld));
    assert_eq!(day_key_for(true, "k"), Some(DayKey::PrevHeld));
    assert_eq!(day_key_for(true, "u"), None);
    let cursor = day_view.selected_task;
    day_view.handle(DayKey::NextHeld, &mut controller);
    assert_eq!(day_view.selected_held, Some(second_held_id));
    assert_eq!(day_view.selected_task, cursor, "the task cursor stays put");
    day_view.handle(DayKey::PrevHeld, &mut controller);
    assert_eq!(day_view.selected_held, Some(first_held_id));

    assert_eq!(day_view.handle(DayKey::UnplanTask, &mut controller), None);
    assert_eq!(
        controller.get(planned_id).unwrap().block_id,
        Some(block_id),
        "u must not unplan while the held panel owns the keys"
    );
    assert!(day_view.notice.is_none());
}

/// A deep block that one proposal fills, so the second deep task is left
/// in the Not planned lane although the block still has room for accepted
/// work.
#[test]
fn the_block_picker_says_which_blocks_can_take_the_task_and_why_not() {
    use crate::block_plan::{BlockChoiceStatus, block_choices, plan_into, unplan};
    let day = date(2026, 11, 25);
    let deep = day_block(day, 600, 660, BlockKind::Deep);
    let small = day_block(day, 660, 690, BlockKind::Deep);
    let admin = day_block(day, 720, 780, BlockKind::Admin);
    let roomy = flexible_day_block(day, 840, 960, BlockKind::Admin);
    let task = active_day_task(FIRST, "write", Kind::Deep, 45);
    let ids = (deep.id, small.id, admin.id, roomy.id);
    let mut controller = day_controller(vec![task.clone()], vec![deep, small, admin, roomy]);

    let choices = block_choices(&controller, task.id, day);
    let statuses: Vec<BlockChoiceStatus> = choices.blocks.iter().map(|b| b.status).collect();
    assert_eq!(
        statuses,
        vec![
            BlockChoiceStatus::Open,
            BlockChoiceStatus::Full,
            BlockChoiceStatus::WrongKind,
            BlockChoiceStatus::Open,
        ],
        "a flexible block of another kind still takes it"
    );
    assert_eq!(choices.blocks[0].title, "10:00–11:00 · Deep");
    assert_eq!(choices.blocks[0].detail, "0 of 60 min planned");
    assert_eq!(choices.blocks[2].detail, "Admin work only");
    assert_eq!(choices.current_label, None);

    plan_into(&mut controller, task.id, ids.3).unwrap();
    let choices = block_choices(&controller, task.id, day);
    assert_eq!(choices.blocks[3].status, BlockChoiceStatus::Current);
    assert_eq!(choices.blocks[3].detail, "Planned here");
    assert_eq!(choices.current_label.as_deref(), Some("Today 14:00"));

    let refusal = plan_into(&mut controller, task.id, ids.1).unwrap_err();
    assert!(refusal.starts_with("That block has no room"), "{refusal}");
    let refusal = plan_into(&mut controller, task.id, ids.2).unwrap_err();
    assert!(refusal.starts_with("That block is committed"), "{refusal}");

    unplan(&mut controller, task.id).unwrap();
    assert_eq!(controller.get(task.id).unwrap().block_id, None);
    let _ = ids.0;
}

fn crowded_day() -> (Controller<MemSink>, TaskId, TaskId, BlockId) {
    let day = date(2026, 11, 25);
    let block = day_block(day, 600, 660, BlockKind::Deep);
    let block_id = block.id;
    let mut first = active_day_task(FIRST, "first", Kind::Deep, 60);
    first.priority = Priority::P1;
    let mut second = active_day_task(SECOND, "second", Kind::Deep, 30);
    second.priority = Priority::P4;
    let (first_id, second_id) = (first.id, second.id);
    (
        day_controller(vec![first, second], vec![block]),
        first_id,
        second_id,
        block_id,
    )
}

/// An Admin chore due today (2026-11-25), every three days, preferring
/// the 15:00 Admin block.
fn admin_chore() -> Task {
    let mut task = active_day_task(FIRST, "water the plants", Kind::Admin, 60);
    let today = date(2026, 11, 25);
    task.due_on = Some(today);
    task.recurrence = Some(tally_core::Recurrence::EveryDays(3));
    task.recur_anchor = Some(today);
    task.series_id = Some(task.id);
    task.pref_block = Some(tally_core::PreferredBlock {
        start_min: 15 * 60,
        kind: BlockKind::Admin,
    });
    task
}

fn unplanned_explanation(controller: &Controller<MemSink>, id: TaskId) -> String {
    let mut day_view = DayViewModel::new();
    day_view.refresh(controller);
    day_view
        .timeline
        .unplanned
        .iter()
        .find(|row| row.task_id == id)
        .map(|row| row.explanation.clone())
        .expect("the chore is in Not planned")
}

#[test]
fn preferred_block_reason_only_speaks_for_unplanned_copies_due_by_the_day() {
    let today = date(2026, 11, 25);
    let controller = day_controller(Vec::new(), Vec::new());
    let reason = |task: &Task| preferred_block_reason(task, today, &controller);

    let mut overdue = admin_chore();
    overdue.due_on = Some(date(2026, 11, 24));
    assert_eq!(
        reason(&overdue).as_deref(),
        Some("no 15:00 Admin block today"),
        "an overdue copy is offered today's block"
    );
    assert_eq!(
        reason(&admin_chore()).as_deref(),
        Some("no 15:00 Admin block today")
    );

    let mut later = admin_chore();
    later.due_on = Some(date(2026, 11, 26));
    assert_eq!(reason(&later), None, "not due yet");

    let mut planned = admin_chore();
    planned.block_id = Some(day_block(today, 9 * 60, 10 * 60, BlockKind::Admin).id);
    assert_eq!(reason(&planned), None, "already planned");
}

#[test]
fn preferred_block_reason_names_each_cause_on_today() {
    let today = date(2026, 11, 25);
    let reason = |task: Task, blocks: Vec<Block>| {
        let id = task.id;
        let controller = day_controller(vec![task], blocks);
        let task = controller.get(id).unwrap();
        preferred_block_reason(&task, today, &controller)
    };

    assert_eq!(
        reason(admin_chore(), Vec::new()).as_deref(),
        Some("no 15:00 Admin block today")
    );
    assert_eq!(
        reason(
            admin_chore(),
            vec![day_block(today, 15 * 60, 17 * 60, BlockKind::Deep)]
        )
        .as_deref(),
        Some("the 15:00 block today is Deep, not Admin"),
        "a block of another kind is not called full"
    );
    assert_eq!(
        reason(
            admin_chore(),
            vec![day_block(today, 15 * 60, 15 * 60 + 30, BlockKind::Admin)]
        )
        .as_deref(),
        Some("its 15:00 Admin block is full today")
    );
    let mut deep = admin_chore();
    deep.kind = Kind::Deep;
    assert_eq!(
        reason(
            deep,
            vec![day_block(today, 15 * 60, 17 * 60, BlockKind::Admin)]
        )
        .as_deref(),
        Some("its 15:00 Admin block today does not take Deep tasks")
    );
    // The clock reads 09:00, so an 08:00-09:00 block has ended.
    let mut early = admin_chore();
    early.pref_block = Some(tally_core::PreferredBlock {
        start_min: 8 * 60,
        kind: BlockKind::Admin,
    });
    assert_eq!(
        reason(
            early,
            vec![day_block(today, 8 * 60, 9 * 60, BlockKind::Admin)]
        )
        .as_deref(),
        Some("its 08:00 Admin block already ended")
    );
    assert_eq!(
        reason(
            admin_chore(),
            vec![day_block(today, 15 * 60, 17 * 60, BlockKind::Admin)]
        ),
        None,
        "the block can take it"
    );
}

#[test]
fn preferred_block_reason_names_the_viewed_day() {
    let today = date(2026, 11, 25);
    let at = |day: LocalDate, blocks: Vec<Block>| {
        let mut chore = admin_chore();
        chore.due_on = Some(day);
        chore.recur_anchor = Some(day);
        let id = chore.id;
        let controller = day_controller(vec![chore], blocks);
        let task = controller.get(id).unwrap();
        preferred_block_reason(&task, day, &controller)
    };
    let tomorrow = date(2026, 11, 26);
    assert_eq!(
        at(tomorrow, Vec::new()).as_deref(),
        Some("no 15:00 Admin block tomorrow")
    );
    let friday = date(2026, 11, 27);
    assert_eq!(
        at(
            friday,
            vec![day_block(friday, 15 * 60, 15 * 60 + 30, BlockKind::Admin)]
        )
        .as_deref(),
        Some("its 15:00 Admin block is full on Fri")
    );
    let later = date(2026, 12, 9);
    assert_eq!(
        at(
            later,
            vec![day_block(later, 15 * 60, 17 * 60, BlockKind::Reactive)]
        )
        .as_deref(),
        Some("the 15:00 block on 9 Dec is Reactive, not Admin")
    );
    // A block that ended at this minute on another day has not ended.
    let mut early = admin_chore();
    early.due_on = Some(tomorrow);
    early.pref_block = Some(tally_core::PreferredBlock {
        start_min: 8 * 60,
        kind: BlockKind::Admin,
    });
    let id = early.id;
    let controller = day_controller(
        vec![early],
        vec![day_block(tomorrow, 8 * 60, 9 * 60, BlockKind::Admin)],
    );
    let task = controller.get(id).unwrap();
    assert_eq!(preferred_block_reason(&task, tomorrow, &controller), None);
    assert_eq!(
        preferred_block_reason(&task, today, &controller),
        None,
        "not due by today"
    );
}

#[test]
fn day_phrase_names_near_days_and_dates_others() {
    use crate::i18n::{Lang, day_phrase};
    let today = date(2026, 11, 25);
    assert_eq!(day_phrase(Lang::PtBr, today, today), "hoje");
    // Wednesday 25 November: Friday is feminine, Saturday and Sunday masculine.
    assert_eq!(day_phrase(Lang::PtBr, date(2026, 11, 27), today), "na sex");
    assert_eq!(day_phrase(Lang::PtBr, date(2026, 11, 28), today), "no sáb");
    assert_eq!(day_phrase(Lang::PtBr, date(2026, 11, 29), today), "no dom");
    assert_eq!(day_phrase(Lang::PtBr, date(2026, 11, 30), today), "na seg");
    assert_eq!(day_phrase(Lang::PtBr, date(2026, 12, 9), today), "em 9 dez");
    for (day, en) in [
        (27, "on Fri"),
        (28, "on Sat"),
        (29, "on Sun"),
        (30, "on Mon"),
    ] {
        assert_eq!(day_phrase(Lang::En, date(2026, 11, day), today), en);
    }
    assert_eq!(day_phrase(Lang::En, date(2026, 12, 1), today), "on Tue");
    assert_eq!(day_phrase(Lang::En, date(2026, 11, 24), today), "yesterday");
    assert_eq!(day_phrase(Lang::En, date(2026, 11, 20), today), "on 20 Nov");
}

#[test]
fn a_snooze_ending_now_is_not_labelled_snoozed() {
    let today = date(2026, 11, 25);
    let controller = day_controller(Vec::new(), Vec::new());
    let now = controller.now();
    let mut task = active_day_task(FIRST, "call back", Kind::Admin, 15);
    task.snooze_until = Some(now);
    assert_eq!(snoozed_label(&controller, &task, now, today), "");
    task.snooze_until = Some(now + jiff::SignedDuration::from_hours(1));
    assert!(
        snoozed_label(&controller, &task, now, today).starts_with("snoozed until "),
        "a later snooze is labelled"
    );
}

#[test]
fn day_not_planned_reason_for_full_preferred_block() {
    let today = date(2026, 11, 25);
    let chore = admin_chore();
    let id = chore.id;
    // 30 minutes cannot take an hour of work.
    let small = day_block(today, 15 * 60, 15 * 60 + 30, BlockKind::Admin);
    let controller = day_controller(vec![chore], vec![small]);
    let explanation = unplanned_explanation(&controller, id);
    assert!(
        explanation.starts_with("its 15:00 Admin block is full today"),
        "{explanation}"
    );
}

#[test]
fn day_not_planned_reason_for_missing_preferred_block() {
    let today = date(2026, 11, 25);
    let chore = admin_chore();
    let id = chore.id;
    let elsewhere = day_block(today, 9 * 60, 11 * 60, BlockKind::Admin);
    let controller = day_controller(vec![chore], vec![elsewhere]);
    let explanation = unplanned_explanation(&controller, id);
    assert!(
        explanation.starts_with("no 15:00 Admin block today · Suggested for 09:00"),
        "{explanation}"
    );
}

#[test]
fn day_not_planned_has_no_block_reason_when_the_block_has_room() {
    let today = date(2026, 11, 25);
    let chore = admin_chore();
    let id = chore.id;
    let roomy = day_block(today, 15 * 60, 17 * 60, BlockKind::Admin);
    let controller = day_controller(vec![chore], vec![roomy]);
    let explanation = unplanned_explanation(&controller, id);
    assert!(
        explanation.starts_with("Suggested for 15:00"),
        "{explanation}"
    );
}

#[test]
fn day_not_planned_has_no_block_reason_without_a_preferred_block() {
    let today = date(2026, 11, 25);
    let mut chore = admin_chore();
    chore.pref_block = None;
    let id = chore.id;
    let elsewhere = day_block(today, 9 * 60, 11 * 60, BlockKind::Admin);
    let controller = day_controller(vec![chore], vec![elsewhere]);
    let explanation = unplanned_explanation(&controller, id);
    assert!(
        explanation.starts_with("Suggested for 09:00"),
        "{explanation}"
    );
}

#[test]
fn day_not_planned_has_no_block_reason_before_the_copy_is_due() {
    let today = date(2026, 11, 25);
    let mut chore = admin_chore();
    chore.due_on = Some(date(2026, 11, 26));
    chore.recur_anchor = chore.due_on;
    let id = chore.id;
    let elsewhere = day_block(today, 9 * 60, 11 * 60, BlockKind::Admin);
    let controller = day_controller(vec![chore], vec![elsewhere]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    let row = day_view
        .timeline
        .unplanned
        .iter()
        .find(|row| row.task_id == id);
    assert!(
        row.is_none_or(|row| !row.explanation.contains("block today")),
        "{row:?}"
    );
}

#[test]
fn day_rows_carry_the_repeat_label() {
    let today = date(2026, 11, 25);
    let chore = admin_chore();
    let id = chore.id;
    let mut planned = active_day_task(SECOND, "plain", Kind::Admin, 30);
    let block = day_block(today, 15 * 60, 17 * 60, BlockKind::Admin);
    planned.block_id = Some(block.id);
    let mut copy_in_block = admin_chore();
    copy_in_block.id = THIRD.parse().unwrap();
    copy_in_block.series_id = Some(copy_in_block.id);
    copy_in_block.block_id = Some(block.id);
    let controller = day_controller(vec![chore, planned, copy_in_block], vec![block]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    let items: Vec<&DayItemRow> = day_view
        .timeline
        .blocks
        .iter()
        .flat_map(|block| &block.items)
        .chain(&day_view.timeline.unplanned)
        .collect();
    let label = |id: TaskId| {
        items
            .iter()
            .find(|row| row.task_id == id)
            .map(|row| row.repeat_label.clone())
    };
    assert_eq!(label(id).as_deref(), Some("every 3 days"), "proposed");
    assert_eq!(
        label(THIRD.parse().unwrap()).as_deref(),
        Some("every 3 days"),
        "planned"
    );
    assert_eq!(label(SECOND.parse().unwrap()).as_deref(), Some(""));
}

#[test]
fn place_puts_the_unplanned_row_in_the_first_block_it_fits_and_one_undo_reverses_it() {
    let (mut controller, first_id, second_id, block_id) = crowded_day();
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    assert_eq!(
        day_view
            .timeline
            .unplanned
            .iter()
            .map(|row| row.task_id)
            .collect::<Vec<_>>(),
        vec![first_id, second_id],
        "the lane lists the suggested task too, then the one that does not fit"
    );
    assert!(
        day_view.timeline.unplanned[0]
            .explanation
            .starts_with("Suggested for 10:00"),
        "{}",
        day_view.timeline.unplanned[0].explanation
    );

    assert_eq!(
        day_view.handle(DayKey::FocusUnplanned, &mut controller),
        None
    );
    assert!(day_view.unplanned_focused);
    day_view.handle(DayKey::NextUnplanned, &mut controller);
    assert_eq!(day_view.selected_unplanned, Some(second_id));

    assert_eq!(
        day_view.handle(DayKey::PlaceTask, &mut controller),
        Some(DayAction::Changed)
    );
    assert_eq!(controller.get(second_id).unwrap().block_id, Some(block_id));
    // The block now holds accepted work, so the proposal that sat there is
    // left out: the cursor lands on the row that took its place.
    assert!(day_view.unplanned_focused);
    assert_eq!(day_view.selected_unplanned, Some(first_id));

    controller.undo().unwrap();
    day_view.refresh(&controller);
    assert_eq!(controller.get(second_id).unwrap().block_id, None);
    assert_eq!(day_view.timeline.unplanned.len(), 2, "back in the lane");
}

#[test]
fn the_unplanned_cursor_moves_and_escape_returns_to_the_timeline_first() {
    let day = date(2026, 11, 25);
    let block = day_block(day, 600, 630, BlockKind::Deep);
    let mut a = active_day_task(FIRST, "a", Kind::Deep, 30);
    a.priority = Priority::P1;
    let b = active_day_task(SECOND, "b", Kind::Deep, 30);
    let c = active_day_task(THIRD, "c", Kind::Deep, 30);
    let mut controller = day_controller(vec![a, b, c], vec![block]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    let lane: Vec<TaskId> = day_view
        .timeline
        .unplanned
        .iter()
        .map(|r| r.task_id)
        .collect();
    assert_eq!(
        lane.len(),
        3,
        "the suggested task and the two that do not fit"
    );

    day_view.handle(DayKey::FocusUnplanned, &mut controller);
    assert_eq!(day_view.selected_unplanned, Some(lane[0]));
    day_view.handle(DayKey::NextUnplanned, &mut controller);
    assert_eq!(day_view.selected_unplanned, Some(lane[1]));
    day_view.handle(DayKey::NextUnplanned, &mut controller);
    day_view.handle(DayKey::NextUnplanned, &mut controller);
    assert_eq!(day_view.selected_unplanned, Some(lane[2]), "clamped");
    day_view.handle(DayKey::PrevUnplanned, &mut controller);
    day_view.handle(DayKey::PrevUnplanned, &mut controller);
    assert_eq!(day_view.selected_unplanned, Some(lane[0]));

    assert_eq!(day_view.handle(DayKey::Escape, &mut controller), None);
    assert!(
        !day_view.unplanned_focused,
        "esc returns focus, not to the list"
    );
    assert_eq!(
        day_view.handle(DayKey::Escape, &mut controller),
        Some(DayAction::Leave)
    );
}

#[test]
fn focusing_an_empty_lane_does_nothing_and_the_held_lane_takes_the_keys() {
    let day = date(2026, 11, 25);
    let block = day_block(day, 600, 660, BlockKind::Deep);
    let mut controller = day_controller(Vec::new(), vec![block]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.handle(DayKey::FocusUnplanned, &mut controller);
    assert!(!day_view.unplanned_focused);

    let (mut controller, ..) = crowded_day();
    day_view.refresh(&controller);
    day_view.handle(DayKey::FocusUnplanned, &mut controller);
    assert!(day_view.unplanned_focused);
    day_view.handle(DayKey::HoldSelected, &mut controller);
    assert!(day_view.held_focused);
    assert!(
        !day_view.unplanned_focused,
        "one lane owns the keys at a time"
    );
}

#[test]
fn place_with_no_block_that_takes_the_task_says_why_and_changes_nothing() {
    let day = date(2026, 11, 25);
    let reactive = day_block(day, 600, 660, BlockKind::Reactive);
    let task = active_day_task(FIRST, "deep work", Kind::Deep, 30);
    let id = task.id;
    let mut controller = day_controller(vec![task], vec![reactive]);
    let mut day_view = DayViewModel::new();
    day_view.refresh(&controller);
    day_view.handle(DayKey::FocusUnplanned, &mut controller);
    assert_eq!(day_view.handle(DayKey::PlaceTask, &mut controller), None);
    assert_eq!(
        day_view.notice.as_deref(),
        Some(
            "Could not place the task. No block has room for this task. Make a block longer or add one."
        )
    );
    assert_eq!(controller.get(id).unwrap().block_id, None);
    assert!(!controller.can_undo());
}

#[test]
fn a_past_day_refuses_place_as_read_only() {
    let (mut controller, ..) = crowded_day();
    let mut day_view = DayViewModel::new();
    day_view.date = date(2026, 11, 24);
    day_view.refresh(&controller);
    assert_eq!(day_view.handle(DayKey::PlaceTask, &mut controller), None);
    assert_eq!(
        day_view.notice.as_deref(),
        Some("Past days are read-only. Nothing was changed.")
    );
}

#[test]
fn the_unplanned_lane_keys_are_named() {
    assert_eq!(day_key_for(false, "p"), Some(DayKey::FocusUnplanned));
    assert_eq!(day_key_for(true, "p"), None);
    assert_eq!(day_key_for_unplanned("enter"), Some(DayKey::PlaceTask));
    assert_eq!(day_key_for_unplanned("j"), Some(DayKey::NextUnplanned));
    assert_eq!(day_key_for_unplanned("down"), Some(DayKey::NextUnplanned));
    assert_eq!(day_key_for_unplanned("k"), Some(DayKey::PrevUnplanned));
    assert_eq!(day_key_for_unplanned("p"), Some(DayKey::FocusUnplanned));
    assert_eq!(day_key_for_unplanned("escape"), Some(DayKey::Escape));
    assert_eq!(day_key_for_unplanned("h"), Some(DayKey::HoldSelected));
    assert_eq!(day_key_for_unplanned("left"), Some(DayKey::PrevDay));
    assert_eq!(day_key_for_unplanned("a"), None, "timeline keys stay off");
    assert_eq!(day_key_for_unplanned("d"), None);
    assert!(DayKey::NextUnplanned.accepts_repeat());
    assert!(!DayKey::PlaceTask.accepts_repeat());
}

#[test]
fn the_lane_keys_stay_off_a_past_day() {
    let (mut controller, ..) = crowded_day();
    let mut day_view = DayViewModel::new();
    day_view.date = date(2026, 11, 24);
    day_view.refresh(&controller);
    assert_eq!(
        day_view.handle(DayKey::FocusUnplanned, &mut controller),
        None
    );
    assert!(!day_view.unplanned_focused);
    // A hop that lands on a past day gives the keys back.
    day_view.open(date(2026, 11, 25), &mut controller).unwrap();
    day_view.handle(DayKey::FocusUnplanned, &mut controller);
    assert!(day_view.unplanned_focused);
    day_view.handle(DayKey::PrevDay, &mut controller);
    assert!(!day_view.unplanned_focused, "a past day is read-only");
}

#[test]
fn past_dates_do_not_materialise_a_template_or_change_week_totals() {
    let today = date(2026, 11, 25);
    let monday = date(2026, 11, 23);
    let templates = vec![(
        jiff::civil::Weekday::Monday,
        default_template(jiff::civil::Weekday::Monday),
    )];
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates,
            tasks: Vec::new(),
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
        Box::new(FixedClock::at(today)),
    );
    let before = WeekStrip::build(&controller, monday, today);

    let mut day_view = DayViewModel::new();
    assert_eq!(day_view.open(monday, &mut controller), Ok(false));
    assert_eq!(day_view.date, monday);
    assert_eq!(controller.blocks(monday), Vec::<&Block>::new());
    assert_eq!(day_view.timeline.blocks, Vec::<DayBlockRow>::new());

    let after = WeekStrip::build(&controller, monday, today);
    assert_eq!(after, before, "past-date opening adds no blocks");
    assert!(after.days.iter().all(|day| day.capacity_min == 0));
}

#[test]
fn past_dates_refuse_every_mutating_key_without_writing() {
    let past = date(2026, 11, 24);
    let task = active_day_task(FIRST, "past work", Kind::Deep, 30);
    let task_id = task.id;
    let block = day_block(past, 540, 660, BlockKind::Deep);
    let block_id = block.id;
    let mut controller = day_controller(vec![task], vec![block]);
    let mut day_view = DayViewModel::new();
    assert_eq!(day_view.open(past, &mut controller), Ok(false));
    assert_eq!(day_view.selected_block, Some(block_id));
    let blocks_before = controller.blocks(past).len();

    for key in [
        DayKey::AcceptAll,
        DayKey::AcceptBlock,
        DayKey::NewBlock,
        DayKey::UnplanTask,
        DayKey::CycleKind,
        DayKey::ToggleFlexibility,
        DayKey::DeleteBlock,
        DayKey::ResolveSwap,
        DayKey::ResolveDefer,
        DayKey::ResolveDismiss,
    ] {
        assert_eq!(day_view.handle(key, &mut controller), None, "{key:?}");
        assert_eq!(
            day_view.notice.as_deref(),
            Some("Past days are read-only. Nothing was changed."),
            "{key:?}"
        );
        assert_eq!(
            controller.get(task_id).unwrap().block_id,
            None,
            "{key:?} must not plan a past task"
        );
        assert_eq!(
            controller.blocks(past).len(),
            blocks_before,
            "{key:?} must not add or delete a past block"
        );
        assert_eq!(
            controller.blocks(past)[0].kind,
            BlockKind::Deep,
            "{key:?} must not change a past block"
        );
        assert!(
            !controller.can_undo(),
            "{key:?} must not write a journal entry"
        );
    }
}

//! Recurring tasks end to end through the shell, the way the window drives
//! it: capture, triage, the Details save path, list keys, Show Snoozed, undo
//! and redo, and the wake tick that runs at local midnight. The overdue
//! scenario relaunches a real encrypted vault through [`Shell::load_from`].

use super::*;
use crate::test_support::{MovableClock, wake_app, wake_app_with};
use crate::view_model::{SidebarKind, TriageKey, ViewKey};
use tally_core::test_support::{date, ts, ts_within};
use tally_core::{
    Block, BlockKind, Flexibility, Kind, PreferredBlock, Query, Recurrence, State, Task,
};
use tally_viewmodel::details::DetailsDraft;

use crate::screens::details::DetailsSave;

/// A Tuesday: the default weekday template has a 15:00 Admin block.
const DAY: LocalDate = date(2026, 12, 8);
/// Three days later, a Friday, also with a 15:00 Admin block.
const NEXT: LocalDate = date(2026, 12, 11);
/// 15:00 Admin.
const ADMIN_AT_3: PreferredBlock = PreferredBlock {
    start_min: 900,
    kind: BlockKind::Admin,
};

/// What step 2 of the chore loop leaves behind.
struct Completed {
    app: Shell,
    clock: MovableClock,
    _dir: tempfile::TempDir,
    original: TaskId,
    copy: TaskId,
}

/// The id of the one open copy of `original`'s series other than `original`.
fn next_copy(app: &Shell, original: TaskId) -> Option<TaskId> {
    let controller = app.controller.as_ref().unwrap();
    let mut query = Query::new(controller.now());
    query.include_snoozed = true;
    let series = controller.get(original)?.series_id.unwrap_or(original);
    let copies: Vec<TaskId> = controller
        .tasks(&query)
        .into_iter()
        .filter(|task| task.id != original)
        .filter(|task| task.series_id == Some(series))
        .map(|task| task.id)
        .collect();
    assert!(copies.len() <= 1, "one open copy at most: {copies:?}");
    copies.first().copied()
}

/// The 15:00 Admin block on `day`.
fn admin_block(app: &Shell, day: LocalDate) -> tally_core::BlockId {
    app.controller
        .as_ref()
        .unwrap()
        .blocks(day)
        .into_iter()
        .find(|block| block.start_min == 900 && block.kind == BlockKind::Admin)
        .map(|block| block.id)
        .expect("the weekday template has a 15:00 Admin block")
}

fn choose(app: &mut Shell, kind: SidebarKind) {
    app.list_choose_sidebar(kind);
}

/// Steps 1 and 2 of the chore loop: capture, accept, set the preferred block
/// through Details, then complete it with `↵` on the list.
fn capture_accept_block_and_complete() -> Completed {
    let clock = MovableClock::at(DAY);
    clock.advance(ts_within(DAY, 9, 0), DAY);
    let (mut app, dir) = wake_app(clock.clone(), DAY, AppMode::List);
    // Startup materialises today's template before the window opens.
    app.controller
        .as_mut()
        .unwrap()
        .materialise_day(DAY)
        .unwrap();
    app.refresh_all_screens();

    // 1. Capture, accept in triage, set the preferred block in Details.
    app.capture("Water the plants *every 3 days ~today", None)
        .unwrap();
    let original = app.controller.as_ref().unwrap().inbox_queue()[0].id;
    let captured = app.details_task(original).unwrap();
    assert_eq!(captured.recurrence, Some(Recurrence::EveryDays(3)));
    assert_eq!(captured.due_on, Some(DAY));
    assert_eq!(captured.state, State::Inbox);

    app.toggle_triage();
    assert_eq!(app.triage.current, Some(original));
    let step = app.apply_triage(TriageKey::Accept);
    assert_eq!(step.notice, None);
    app.leave_triage();
    assert_eq!(app.details_task(original).unwrap().state, State::Active);

    assert!(app.open_details(original).is_some());
    let mut draft = DetailsDraft::from_task(&app.details_task(original).unwrap());
    assert_eq!(draft.repeat, "every 3 days");
    draft.repeat_block = Some(ADMIN_AT_3);
    assert_eq!(app.save_details(&draft), DetailsSave::Saved);
    let saved = app.details_task(original).unwrap();
    assert_eq!(saved.pref_block, Some(ADMIN_AT_3));
    assert_eq!(saved.recurrence, Some(Recurrence::EveryDays(3)));

    // 2. Complete it from the Today list with ↵.
    choose(&mut app, SidebarKind::Today);
    assert!(app.view_model.rows.contains(&original), "due today");
    assert!(app.list_select(original));
    let action = app.list_handle_key(ViewKey::Enter, false);
    assert_eq!(
        action,
        Some(crate::view_model::ViewAction::Complete(original))
    );
    assert_eq!(app.details_task(original).unwrap().state, State::Done);
    let copy = next_copy(&app, original).expect("completion creates the next copy");

    Completed {
        app,
        clock,
        _dir: dir,
        original,
        copy,
    }
}

#[test]
fn recurring_chore_full_loop() {
    let Completed {
        mut app,
        clock,
        _dir,
        original,
        copy,
    } = capture_accept_block_and_complete();

    // 2. The notice names the next date; the copy hides until it is due.
    let notice = app
        .notice
        .clone()
        .expect("completing a copy posts a notice");
    assert!(notice.contains("next on"), "{notice}");
    assert!(notice.contains("Water the plants"), "{notice}");
    let next = app.details_task(copy).unwrap();
    assert_eq!(next.state, State::Active);
    assert_eq!(next.due_on, Some(NEXT));
    assert_eq!(next.pref_block, Some(ADMIN_AT_3));
    assert_eq!(next.recurrence, Some(Recurrence::EveryDays(3)));
    assert_eq!(next.block_id, None, "its day has no blocks yet");
    assert!(!app.view_model.rows.contains(&copy), "hidden from Today");
    choose(&mut app, SidebarKind::All);
    assert!(!app.view_model.rows.contains(&copy), "hidden from All");
    assert!(
        !app.view_model.rows.contains(&original),
        "the original is done"
    );
    assert!(app.list_set_show_snoozed(true));
    assert!(app.view_model.rows.contains(&copy), "shown by Show Snoozed");
    assert!(app.list_set_show_snoozed(false));
    assert!(!app.view_model.rows.contains(&copy));

    // 3. Midnight into the copy's due date, through the app's wake tick, with
    // the list left open on Today. No extra refresh: the tick alone must show
    // the copy and plan it.
    choose(&mut app, SidebarKind::Today);
    assert!(!app.view_model.rows.contains(&copy));
    clock.advance(ts_within(NEXT, 0, 1), NEXT);
    let outcome = app.check_wakes();
    assert!(outcome.changed, "the date change repaints");
    assert_eq!(app.last_date, NEXT);
    assert!(
        app.view_model.rows.contains(&copy),
        "the copy is visible on Today once due: {:?}",
        app.view_model.rows
    );
    let block = admin_block(&app, NEXT);
    let planned = app.details_task(copy).unwrap();
    assert_eq!(planned.block_id, Some(block), "planned in 15:00 Admin");
    assert_eq!(planned.pref_block_offered_on, Some(NEXT));
    // A second tick on the same day changes nothing.
    app.check_wakes();
    assert_eq!(app.details_task(copy).unwrap().block_id, Some(block));
    assert!(app.view_model.rows.contains(&copy));
    // The Day screen shows it in that block.
    app.show_day();
    let row = app
        .day
        .timeline
        .blocks
        .iter()
        .find(|row| row.id == block)
        .expect("Day shows the 15:00 Admin block");
    assert!(
        row.items
            .iter()
            .any(|item| item.task_id == copy && !item.proposed),
        "Day shows the copy planned in its block: {:?}",
        row.items
    );
}

#[test]
fn undoing_the_completion_leaves_no_stray_copy_and_redo_restores_it() {
    let Completed {
        mut app,
        clock: _clock,
        _dir,
        original,
        copy,
    } = capture_accept_block_and_complete();

    // 4. One ⌘Z removes the copy and restores the original.
    assert!(app.undo());
    assert_eq!(app.details_task(original).unwrap().state, State::Active);
    assert_eq!(app.details_task(copy), None, "the copy is gone");
    assert_eq!(next_copy(&app, original), None, "no stray copy");
    assert!(app.view_model.rows.contains(&original), "back on Today");
    // Show Snoozed on All lists every upcoming copy, so a stray would show.
    choose(&mut app, SidebarKind::All);
    assert!(app.list_set_show_snoozed(true));
    assert!(!app.view_model.rows.contains(&copy));
    assert!(app.list_set_show_snoozed(false));

    // Redo completes it again and brings the same copy back.
    assert!(app.redo());
    assert_eq!(app.details_task(original).unwrap().state, State::Done);
    let restored = app.details_task(copy).expect("redo restores the copy");
    assert_eq!(restored.state, State::Active);
    assert_eq!(restored.due_on, Some(NEXT));
    assert_eq!(restored.pref_block, Some(ADMIN_AT_3));
    assert_eq!(next_copy(&app, original), Some(copy));
    assert!(!app.view_model.rows.contains(&copy), "still upcoming");
    assert!(app.list_set_show_snoozed(true));
    assert!(app.view_model.rows.contains(&copy));
}

#[test]
fn overdue_copy_is_offered_today_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let key = [11u8; 32];
    let keys = tally_store::StaticKeyProvider::some(key);
    // The launch reads the system clock; seed around its date.
    let today = tally_core::Clock::local_calendar(&SystemClock, Timestamp::now()).0;
    let yesterday = today.yesterday().unwrap();
    let (block, id) = {
        let mut store = TaskStore::open(&path, &key).unwrap();
        // A block on today, so the scenario holds on a weekend too (the
        // weekend template is empty); startup leaves a day with blocks alone.
        // It spans the whole day, so it has not ended whenever the test runs.
        let block = Block::new(
            today,
            0,
            1440,
            BlockKind::Admin,
            Flexibility::Flexible,
            ts(1),
        )
        .unwrap();
        store.insert_block(&block).unwrap();
        let mut task = Task::new("Water the plants", ts(1)).unwrap();
        task.state = State::Active;
        task.kind = Kind::Admin;
        task.due_on = Some(yesterday);
        task.recurrence = Some(Recurrence::EveryDays(3));
        task.recur_anchor = Some(yesterday);
        task.series_id = Some(task.id);
        task.pref_block = Some(PreferredBlock {
            start_min: 0,
            kind: BlockKind::Admin,
        });
        store.insert(&task).unwrap();
        (block.id, task.id)
    };

    // Launch: the overdue copy is offered today's all-day Admin block.
    let mut app = Shell::load_from(&path, &keys, None, Instant::now()).unwrap();
    assert_eq!(app.today(), today, "the test did not straddle midnight");
    let launched = app.details_task(id).unwrap();
    assert_eq!(launched.block_id, Some(block), "startup plans it");
    assert_eq!(launched.pref_block_offered_on, Some(today));

    // Unplan it by hand, then quit.
    app.unplan_task(id).unwrap();
    assert_eq!(app.details_task(id).unwrap().block_id, None);
    let lock = app.close_for_quit().unwrap();
    drop(lock);
    drop(app);

    // Relaunch the same day: it is not offered again.
    let mut app = Shell::load_from(&path, &keys, None, Instant::now()).unwrap();
    assert_eq!(app.today(), today, "the test did not straddle midnight");
    let relaunched = app.details_task(id).unwrap();
    assert_eq!(relaunched.block_id, None, "it stays unplanned");
    assert_eq!(relaunched.pref_block_offered_on, Some(today));
    assert_eq!(relaunched.due_on, Some(yesterday), "still overdue");
    // A wake tick on the same day does not offer it either.
    app.check_wakes();
    assert_eq!(app.details_task(id).unwrap().block_id, None);
}

#[test]
fn a_day_view_left_open_overnight_shows_the_copy_planned_at_midnight() {
    let Completed {
        mut app,
        clock,
        _dir,
        copy,
        ..
    } = capture_accept_block_and_complete();
    app.show_day();
    assert!(app.day.follows_today);

    clock.advance(ts_within(NEXT, 0, 1), NEXT);
    assert!(app.check_wakes().changed);

    // No show_day: the tick alone moves the open Day view to the new date.
    let block = admin_block(&app, NEXT);
    let row = app
        .day
        .timeline
        .blocks
        .iter()
        .find(|row| row.id == block)
        .expect("the open Day view moved to the copy's due date");
    assert!(
        row.items
            .iter()
            .any(|item| item.task_id == copy && !item.proposed),
        "{:?}",
        row.items
    );
}

/// A P1 chore due on `DAY`, completed on `DAY` so its next copy is due on
/// `NEXT`, preferring `block`. Returns the app at 09:00 on `DAY`, its clock,
/// and the copy.
fn urgent_copy_due_next(
    block: Option<PreferredBlock>,
) -> (Shell, MovableClock, tempfile::TempDir, TaskId) {
    let clock = MovableClock::at(DAY);
    clock.advance(ts_within(DAY, 9, 0), DAY);
    let mut task = Task::new("Pay the cleaner", ts(1)).unwrap();
    task.state = State::Active;
    task.kind = Kind::Admin;
    task.priority = tally_core::Priority::P1;
    task.due_on = Some(DAY);
    task.recurrence = Some(Recurrence::EveryDays(3));
    task.recur_anchor = Some(DAY);
    task.series_id = Some(task.id);
    task.pref_block = block;
    let id = task.id;
    let (mut app, dir) = wake_app_with(clock.clone(), DAY, AppMode::List, vec![task], Vec::new());
    let controller = app.controller.as_mut().unwrap();
    controller.materialise_day(DAY).unwrap();
    controller.dispatch(Command::Complete(id)).unwrap();
    let copy = next_copy(&app, id).expect("completion creates the next copy");
    assert_eq!(app.details_task(copy).unwrap().due_on, Some(NEXT));
    assert!(
        app.controller.as_ref().unwrap().held().is_empty(),
        "an upcoming P1 copy is not held"
    );
    (app, clock, dir, copy)
}

fn held_tasks(app: &Shell) -> Vec<TaskId> {
    app.controller
        .as_ref()
        .unwrap()
        .held()
        .into_iter()
        .map(|item| item.task_id)
        .collect()
}

#[test]
fn an_urgent_copy_is_held_when_it_falls_due() {
    let (mut app, clock, _dir, copy) = urgent_copy_due_next(None);

    clock.advance(ts_within(NEXT, 0, 1), NEXT);
    assert!(app.check_wakes().changed);

    assert_eq!(held_tasks(&app), [copy], "held on its due date");
    assert_eq!(app.details_task(copy).unwrap().block_id, None);
    // A second tick on the same day adds nothing.
    app.check_wakes();
    assert_eq!(held_tasks(&app), [copy]);
}

#[test]
fn an_urgent_copy_planned_into_its_block_is_not_held() {
    let (mut app, clock, _dir, copy) = urgent_copy_due_next(Some(ADMIN_AT_3));

    clock.advance(ts_within(NEXT, 0, 1), NEXT);
    assert!(app.check_wakes().changed);

    assert_eq!(
        app.details_task(copy).unwrap().block_id,
        Some(admin_block(&app, NEXT)),
        "planned into 15:00 Admin"
    );
    assert_eq!(held_tasks(&app), Vec::<TaskId>::new());
}

#[test]
fn startup_holds_an_urgent_copy_that_fell_due_while_closed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let key = [12u8; 32];
    let keys = tally_store::StaticKeyProvider::some(key);
    // The launch reads the system clock; seed around its date.
    let today = tally_core::Clock::local_calendar(&SystemClock, Timestamp::now()).0;
    let yesterday = today.yesterday().unwrap();
    let id = {
        let mut store = TaskStore::open(&path, &key).unwrap();
        // An all-day block, so today has blocks whatever the weekday.
        let block = Block::new(
            today,
            0,
            1440,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();
        store.insert_block(&block).unwrap();
        let mut task = Task::new("Pay the cleaner", ts(1)).unwrap();
        task.state = State::Active;
        task.kind = Kind::Admin;
        task.priority = tally_core::Priority::P1;
        task.due_on = Some(yesterday);
        task.recurrence = Some(Recurrence::EveryDays(3));
        task.recur_anchor = Some(yesterday);
        task.series_id = Some(task.id);
        store.insert(&task).unwrap();
        task.id
    };

    let app = Shell::load_from(&path, &keys, None, Instant::now()).unwrap();
    assert_eq!(app.today(), today, "the test did not straddle midnight");
    assert_eq!(held_tasks(&app), [id]);
}

/// Dismisses `task`'s held row through the controller.
fn dismiss_held(app: &mut Shell, task: TaskId) {
    let controller = app.controller.as_mut().unwrap();
    let held = controller
        .held()
        .into_iter()
        .find(|item| item.task_id == task)
        .map(|item| item.id)
        .expect("the task is held");
    controller
        .dispatch(Command::ResolveHeld {
            id: held,
            action: tally_core::HeldResolution::Dismiss,
        })
        .unwrap();
}

#[test]
fn a_dismissed_copy_stays_dismissed_across_the_next_midnight() {
    let (mut app, clock, _dir, copy) = urgent_copy_due_next(None);
    clock.advance(ts_within(NEXT, 0, 1), NEXT);
    app.check_wakes();
    assert_eq!(held_tasks(&app), [copy]);
    dismiss_held(&mut app, copy);

    // Still due and unplanned on the next weekday, which has blocks (the
    // weekend template has none): overdue, but already checked.
    let after = date(2026, 12, 14);
    clock.advance(ts_within(after, 0, 1), after);
    assert!(app.check_wakes().changed);
    assert_eq!(app.details_task(copy).unwrap().due_on, Some(NEXT));
    assert_eq!(app.details_task(copy).unwrap().block_id, None);
    assert!(
        !app.controller.as_ref().unwrap().blocks(after).is_empty(),
        "the day has blocks, so only the check keeps it out"
    );
    assert_eq!(held_tasks(&app), Vec::<TaskId>::new());
}

#[test]
fn a_dismissed_copy_stays_dismissed_after_a_relaunch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let key = [13u8; 32];
    let keys = tally_store::StaticKeyProvider::some(key);
    let today = tally_core::Clock::local_calendar(&SystemClock, Timestamp::now()).0;
    let id = {
        let mut store = TaskStore::open(&path, &key).unwrap();
        let block = Block::new(
            today,
            0,
            1440,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();
        store.insert_block(&block).unwrap();
        let mut task = Task::new("Pay the cleaner", ts(1)).unwrap();
        task.state = State::Active;
        task.kind = Kind::Admin;
        task.priority = tally_core::Priority::P1;
        task.due_on = Some(today);
        task.recurrence = Some(Recurrence::EveryDays(3));
        task.recur_anchor = Some(today);
        task.series_id = Some(task.id);
        store.insert(&task).unwrap();
        task.id
    };

    let mut app = Shell::load_from(&path, &keys, None, Instant::now()).unwrap();
    assert_eq!(app.today(), today, "the test did not straddle midnight");
    assert_eq!(held_tasks(&app), [id], "held on the first launch");
    dismiss_held(&mut app, id);
    let lock = app.close_for_quit().unwrap();
    drop(lock);
    drop(app);

    let app = Shell::load_from(&path, &keys, None, Instant::now()).unwrap();
    assert_eq!(app.today(), today, "the test did not straddle midnight");
    assert_eq!(held_tasks(&app), Vec::<TaskId>::new(), "not held again");
    assert_eq!(
        app.details_task(id).unwrap().due_hold_checked_on,
        Some(today)
    );
}

#[test]
fn a_dismissed_copy_moved_to_a_later_day_is_checked_again_there() {
    let (mut app, clock, _dir, copy) = urgent_copy_due_next(None);
    clock.advance(ts_within(NEXT, 0, 1), NEXT);
    app.check_wakes();
    assert_eq!(held_tasks(&app), [copy]);
    dismiss_held(&mut app, copy);

    // Moved to Monday, it falls due again there.
    let monday = date(2026, 12, 14);
    app.controller
        .as_mut()
        .unwrap()
        .dispatch(Command::SetDueOn {
            id: copy,
            due_on: Some(monday),
        })
        .unwrap();
    assert_eq!(app.details_task(copy).unwrap().due_hold_checked_on, None);
    clock.advance(ts_within(monday, 0, 1), monday);
    assert!(app.check_wakes().changed);

    assert_eq!(held_tasks(&app), [copy], "held on its new due date");
    assert_eq!(
        app.details_task(copy).unwrap().due_hold_checked_on,
        Some(monday)
    );
}

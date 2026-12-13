//! Tests for the Day exports, driven through [`TallySession`] over seeded
//! temporary dev vaults. The session runs on the real clock, so dates are
//! chosen relative to today (a future Monday and Saturday, yesterday).

use jiff::ToSpan as _;
use tally_core::{Command, LocalDate, TaskId};

use super::*;
use crate::common::PlanningBlockKind;
use crate::screens::shell::BridgeAppMode;
use crate::session::tests::open_seeded;

fn today(session: &TallySession) -> LocalDate {
    session
        .run(|state| state.shell.today())
        .expect("worker running")
}

/// The first `weekday` strictly after `from`.
fn next(from: LocalDate, weekday: jiff::civil::Weekday) -> LocalDate {
    let mut day = from.saturating_add(1.day());
    while day.weekday() != weekday {
        day = day.saturating_add(1.day());
    }
    day
}

/// Holds up to `count` seeded open tasks that sit in no block.
fn hold_tasks(session: &TallySession, count: usize) -> Vec<TaskId> {
    session
        .run(move |state| {
            let controller = state.shell.controller.as_mut().unwrap();
            let candidates: Vec<TaskId> = state
                .shell
                .view_model
                .rows
                .iter()
                .copied()
                .filter(|id| {
                    controller.get(*id).is_some_and(|task| {
                        task.block_id.is_none() && task.state != tally_core::State::Waiting
                    })
                })
                .collect();
            let mut held = Vec::new();
            for id in candidates {
                if held.len() == count {
                    break;
                }
                if controller.dispatch(Command::Hold(id)).is_ok() {
                    held.push(id);
                }
            }
            held
        })
        .unwrap()
}

#[test]
fn opening_today_follows_it_and_switches_the_shell_to_day() {
    let (_temp, session) = open_seeded(40);
    let today = today(&session);
    session.day_open(iso_date(today)).unwrap();
    let snap = session.day_snapshot();
    assert_eq!(snap.date, iso_date(today));
    assert!(snap.follows_today);
    assert_eq!(
        snap.date_label,
        tally_platform::locale::format_weekday_date(today, today)
    );
    assert_eq!(session.shell_snapshot().mode, BridgeAppMode::Day);
    assert!(snap.wip_cap > 0);
}

#[test]
fn only_today_carries_the_clock_minute() {
    let (_temp, session) = open_seeded(40);
    let today = today(&session);
    session.day_open(iso_date(today)).unwrap();
    let now = session.day_snapshot().now_min;
    assert!(now.is_some_and(|minute| minute < 24 * 60), "{now:?}");
    session
        .day_open(iso_date(today.saturating_add(1.day())))
        .unwrap();
    assert_eq!(session.day_snapshot().now_min, None);
}

#[test]
fn the_day_screen_moves_the_wip_cap() {
    let (_temp, session) = open_seeded(40);
    session.day_open(iso_date(today(&session))).unwrap();
    let cap = session.day_snapshot().wip_cap;
    let raised = session.day_adjust_wip_cap(1);
    assert_eq!(raised.action, Some(DayAction::Changed));
    assert_eq!(raised.snapshot.wip_cap, cap + 1);
    let lowered = session.day_adjust_wip_cap(-1);
    assert_eq!(lowered.snapshot.wip_cap, cap);
}

#[test]
fn weekdays_materialise_and_weekends_and_past_dates_do_not() {
    let (_temp, session) = open_seeded(40);
    let today = today(&session);
    let monday = next(today, jiff::civil::Weekday::Monday);
    assert_eq!(session.day_open(iso_date(monday)), Ok(true));
    let snap = session.day_snapshot();
    assert!(!snap.follows_today, "another date is pinned");
    let labels: Vec<&str> = snap.blocks.iter().map(|b| b.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "09:00–11:00 · Deep · Committed",
            "11:00–12:00 · Reactive · Flexible",
            "13:00–15:00 · Deep · Committed",
            "15:00–17:00 · Admin · Flexible",
        ]
    );
    assert_eq!(session.day_open(iso_date(monday)), Ok(false), "only once");

    let saturday = next(today, jiff::civil::Weekday::Saturday);
    assert_eq!(session.day_open(iso_date(saturday)), Ok(true));
    assert_eq!(session.day_snapshot().blocks, []);

    let yesterday = today.saturating_sub(1.day());
    assert_eq!(session.day_open(iso_date(yesterday)), Ok(false));
    let snap = session.day_snapshot();
    assert_eq!(snap.blocks, [], "past dates never materialise");

    assert!(session.day_open("nonsense".to_owned()).is_err());
}

#[test]
fn past_dates_are_read_only_but_navigable() {
    let (_temp, session) = open_seeded(40);
    let yesterday = today(&session).saturating_sub(1.day());
    session.day_open(iso_date(yesterday)).unwrap();
    for key in [
        DayKey::AcceptAll,
        DayKey::NewBlock,
        DayKey::CycleKind,
        DayKey::ToggleFlexibility,
        DayKey::DeleteBlock,
        DayKey::UnplanTask,
        DayKey::PlaceTask,
    ] {
        let outcome = session.day_handle(key);
        assert_eq!(outcome.action, None);
        assert_eq!(
            outcome.snapshot.notice.as_deref(),
            Some("Past days are read-only. Nothing was changed.")
        );
    }
    let outcome = session.day_handle(DayKey::NextBlock);
    assert_eq!(outcome.action, None);
    assert_eq!(outcome.snapshot.notice, None);
}

#[test]
fn a_future_weekday_takes_writes_and_explains_its_proposals() {
    let (_temp, session) = open_seeded(120);
    let monday = next(today(&session), jiff::civil::Weekday::Monday);
    session.day_open(iso_date(monday)).unwrap();
    let snap = session.day_snapshot();
    assert_eq!(snap.selected_block, Some(snap.blocks[0].id.clone()));
    let proposed: Vec<&DayItem> = snap
        .blocks
        .iter()
        .flat_map(|block| &block.items)
        .filter(|item| item.proposed)
        .collect();
    assert_ne!(proposed.len(), 0, "the planner proposes seeded work");
    assert!(proposed.iter().all(|item| !item.title_spans.is_empty()));

    // `t` cycles the kind, `c` toggles the flexibility.
    let outcome = session.day_handle(DayKey::CycleKind);
    assert_eq!(outcome.action, Some(DayAction::Changed));
    assert!(outcome.snapshot.blocks[0].label.contains("Reactive"));
    let outcome = session.day_handle(DayKey::ToggleFlexibility);
    assert!(outcome.snapshot.blocks[0].label.ends_with("Flexible"));

    // `a` accepts; planned rows take the cursor and `u` unplans one.
    let outcome = session.day_handle(DayKey::AcceptAll);
    assert_eq!(outcome.action, Some(DayAction::Changed));
    let snap = outcome.snapshot;
    let planned = snap.blocks[0].items.iter().filter(|i| !i.proposed).count();
    assert!(planned > 0);
    assert!(snap.selected_task.is_some());
    assert!(
        snap.blocks[0]
            .items
            .iter()
            .filter(|i| !i.proposed)
            .all(|i| i.explanation.is_empty())
    );
    let outcome = session.day_handle(DayKey::UnplanTask);
    assert_eq!(outcome.action, Some(DayAction::Changed));

    // `d` refuses a block with planned work.
    let outcome = session.day_handle(DayKey::DeleteBlock);
    if outcome.snapshot.blocks[0].items.iter().any(|i| !i.proposed) {
        assert_eq!(outcome.action, None);
        assert_eq!(
            outcome.snapshot.notice.as_deref(),
            Some(
                "Could not delete the block. This block has planned tasks. Unplan them, then delete the block."
            )
        );
    }

    // `n` adds a 60-minute Admin Flexible block and selects it.
    let before = session.day_snapshot().blocks.len();
    let outcome = session.day_handle(DayKey::NewBlock);
    assert_eq!(outcome.action, Some(DayAction::Changed));
    assert_eq!(outcome.snapshot.blocks.len(), before + 1);
    let selected = outcome.snapshot.selected_block.clone().unwrap();
    let block = outcome
        .snapshot
        .blocks
        .iter()
        .find(|b| b.id == selected)
        .unwrap();
    assert_eq!(block.end_min - block.start_min, 60);
    assert!(block.label.ends_with("Admin · Flexible"));
    // An empty block can be deleted.
    assert_eq!(
        session.day_handle(DayKey::DeleteBlock).action,
        Some(DayAction::Changed)
    );
}

#[test]
fn each_timeline_block_carries_its_kinds_initial() {
    // The process language is set once, so this checks the default (English): D, R, A.
    let (_temp, session) = open_seeded(120);
    let monday = next(today(&session), jiff::civil::Weekday::Monday);
    session.day_open(iso_date(monday)).unwrap();
    let snap = session.day_snapshot();
    assert_ne!(snap.blocks.len(), 0);
    for block in &snap.blocks {
        let expected = match block.kind {
            PlanningBlockKind::Deep => "D",
            PlanningBlockKind::Reactive => "R",
            PlanningBlockKind::Admin => "A",
        };
        assert_eq!(block.initial, expected);
    }
    // Cycling the kind updates the initial with it.
    let outcome = session.day_handle(DayKey::CycleKind);
    let first = &outcome.snapshot.blocks[0];
    assert_eq!(first.kind, PlanningBlockKind::Reactive);
    assert_eq!(first.initial, "R");
}

#[test]
fn escape_returns_to_the_list() {
    let (_temp, session) = open_seeded(10);
    session.day_open(iso_date(today(&session))).unwrap();
    let outcome = session.day_handle(DayKey::Escape);
    assert_eq!(outcome.action, Some(DayAction::Leave));
    assert_eq!(session.shell_snapshot().mode, BridgeAppMode::List);
}

#[test]
fn the_notice_setter_and_refresh() {
    let (_temp, session) = open_seeded(10);
    session.day_open(iso_date(today(&session))).unwrap();
    let snap = session.day_set_notice(Some("startup template failed".to_owned()));
    assert_eq!(snap.notice.as_deref(), Some("startup template failed"));
    assert_eq!(session.day_refresh().notice, None);
}

#[test]
fn the_held_lane_previews_swaps_defers_and_dismisses() {
    let (_temp, session) = open_seeded(120);
    let today = today(&session);
    session.day_open(iso_date(today)).unwrap();
    let ids = hold_tasks(&session, 3);
    assert_eq!(ids.len(), 3);
    let snap = session.day_refresh();
    assert_eq!(snap.held_count, 3);
    assert!(snap.held.iter().all(|row| !row.detail_label.is_empty()));

    // Keys that need the panel do nothing while it is closed.
    assert_eq!(
        session.day_resolve_held(DayHeldResolution::Dismiss).action,
        None
    );

    let snap = session.day_handle(DayKey::HoldSelected).snapshot;
    assert!(snap.held_focused);
    assert_eq!(snap.selected_held, Some(snap.held[0].id.clone()));

    // `s` previews (or refuses when nothing fits today); a second `s`
    // confirms.
    let outcome = session.day_handle(DayKey::ResolveSwap);
    if let Some(preview) = outcome.snapshot.held_preview {
        assert_eq!(preview.held_id, snap.held[0].id);
        assert_ne!(preview.target_label, "");
        assert_ne!(preview.cost_label, "");
        assert!(preview.rows.iter().all(|row| !row.next_label.is_empty()));
        // Moving closes the preview; esc cancels it first.
        assert!(
            session
                .day_handle(DayKey::NextHeld)
                .snapshot
                .held_preview
                .is_none()
        );
        session.day_handle(DayKey::PrevHeld);
        session.day_handle(DayKey::ResolveSwap);
        let snap = session.day_handle(DayKey::Escape).snapshot;
        assert!(snap.held_preview.is_none() && snap.held_focused);
        session.day_handle(DayKey::ResolveSwap);
        let outcome = session.day_handle(DayKey::ResolveSwap);
        assert_eq!(outcome.action, Some(DayAction::Changed));
        assert_eq!(outcome.snapshot.held_count, 2);
    } else {
        assert_eq!(
            outcome.snapshot.notice.as_deref(),
            Some("No swap fits today. Defer instead.")
        );
        assert_eq!(
            session.day_handle(DayKey::ResolveDismiss).action,
            Some(DayAction::Changed)
        );
    }

    // `f` defers (to a block today or tomorrow, else leaves it unplanned).
    let outcome = session.day_handle(DayKey::ResolveDefer);
    assert_eq!(outcome.action, Some(DayAction::Changed));
    assert_eq!(outcome.snapshot.held_count, 1);

    // `x` dismisses without planning the task.
    let last = ids[2];
    let outcome = session.day_handle(DayKey::ResolveDismiss);
    assert_eq!(outcome.action, Some(DayAction::Changed));
    assert_eq!(outcome.snapshot.held_count, 0);
    let planned = session
        .run(move |state| {
            state
                .shell
                .controller
                .as_ref()
                .unwrap()
                .get(last)
                .unwrap()
                .block_id
        })
        .unwrap();
    assert_eq!(planned, None);

    // esc closes the panel, then leaves.
    let snap = session.day_handle(DayKey::Escape).snapshot;
    assert!(!snap.held_focused);
    assert_eq!(
        session.day_handle(DayKey::Escape).action,
        Some(DayAction::Leave)
    );
}

#[test]
fn day_items_carry_priority_and_started() {
    let (_temp, session) = open_seeded(120);
    let monday = next(today(&session), jiff::civil::Weekday::Monday);
    session.day_open(iso_date(monday)).unwrap();
    session.day_handle(DayKey::AcceptAll);
    let snap = session.day_snapshot();
    let items: Vec<DayItem> = snap
        .blocks
        .iter()
        .flat_map(|block| block.items.clone())
        .chain(snap.unplanned.clone())
        .collect();
    assert_ne!(items.len(), 0);
    let expected = session
        .run(move |state| {
            let controller = state.shell.controller.as_ref().unwrap();
            items
                .iter()
                .map(|item| {
                    let task = controller.get(item.task_id.parse().unwrap()).unwrap();
                    let started =
                        task.state == tally_core::State::Active && task.started_at.is_some();
                    (
                        item.priority == task.priority as u8,
                        item.started == started,
                        item.priority,
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert!(
        expected
            .iter()
            .all(|(priority, started, _)| *priority && *started)
    );
    assert!(
        expected.iter().any(|(_, _, priority)| *priority != 4),
        "the seed has urgent work"
    );
}

#[test]
fn week_strip_follows_the_shown_day_and_arrow_keys_open_neighbours() {
    let (_temp, session) = open_seeded(40);
    let today = today(&session);
    session.day_open(iso_date(today)).unwrap();
    let snap = session.day_snapshot();
    assert_eq!(snap.week.days.len(), 7);
    let marked: Vec<_> = snap.week.days.iter().filter(|day| day.is_today).collect();
    assert_eq!(marked.len(), 1);
    assert_eq!(marked[0].date, iso_date(today));
    assert!(marked[0].is_shown, "today is shown when Day opens on today");
    assert!(snap.week.totals_label.contains(" committed · "));
    assert!(snap.week.totals_label.starts_with("Week: "));

    let outcome = session.day_handle(DayKey::NextDay);
    assert_eq!(outcome.action, None);
    let tomorrow = today.saturating_add(1.day());
    assert_eq!(outcome.snapshot.date, iso_date(tomorrow));
    assert!(!outcome.snapshot.follows_today);
    let shown: Vec<_> = outcome
        .snapshot
        .week
        .days
        .iter()
        .filter(|day| day.is_shown)
        .collect();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].date, iso_date(tomorrow));

    let outcome = session.day_handle(DayKey::PrevWeek);
    assert_eq!(
        outcome.snapshot.date,
        iso_date(tomorrow.saturating_sub(7.days()))
    );
    let outcome = session.day_handle(DayKey::PrevDay);
    assert_eq!(
        outcome.snapshot.date,
        iso_date(today.saturating_sub(7.days()))
    );
}

#[test]
fn the_not_planned_lane_takes_the_keys_and_place_is_one_undoable_write() {
    let (_temp, session) = open_seeded(120);
    let monday = next(today(&session), jiff::civil::Weekday::Monday);
    session.day_open(iso_date(monday)).unwrap();
    let snap = session.day_snapshot();
    assert!(!snap.unplanned_focused);
    assert!(
        !snap.unplanned.is_empty(),
        "120 seeded tasks overflow a Monday's blocks, so the lane has rows"
    );
    let outcome = session.day_handle(DayKey::FocusUnplanned);
    assert!(outcome.snapshot.unplanned_focused);
    assert_eq!(
        outcome.snapshot.selected_unplanned,
        Some(outcome.snapshot.unplanned[0].task_id.clone())
    );
    let placed = outcome.snapshot.unplanned[0].task_id.clone();
    let outcome = session.day_handle(DayKey::PlaceTask);
    assert_eq!(
        outcome.action,
        Some(DayAction::Changed),
        "{:?}",
        outcome.snapshot.notice
    );
    assert!(
        outcome
            .snapshot
            .blocks
            .iter()
            .flat_map(|block| &block.items)
            .any(|item| item.task_id == placed && !item.proposed)
    );
    assert!(session.shell_undo(false), "one undo reverses the place");
}

#[test]
fn nudges_the_block_editor_and_save_as_template_go_through_the_bridge() {
    let (_temp, session) = open_seeded(10);
    let monday = next(today(&session), jiff::civil::Weekday::Monday);
    session.day_open(iso_date(monday)).unwrap();
    let mut snap = session.day_snapshot();
    if snap.selected_block.is_none() {
        snap = session.day_handle(DayKey::NextBlock).snapshot;
    }
    let first = snap
        .selected_block
        .clone()
        .expect("a template block is selected");
    let times = |snap: &DaySnapshot| {
        let block = snap.blocks.iter().find(|block| block.id == first).unwrap();
        (block.start_min, block.end_min)
    };
    let (start, end) = times(&snap);
    let snap = session.day_handle(DayKey::ShiftLater).snapshot;
    assert_eq!(
        times(&snap),
        (start, end),
        "the next block starts right after: refused"
    );
    assert!(snap.notice.is_some(), "and the notice says why");
    let snap = session.day_handle(DayKey::ShiftEarlier).snapshot;
    assert_eq!(times(&snap), (start - 15, end - 15));
    let snap = session.day_handle(DayKey::EndEarlier).snapshot;
    assert_eq!(times(&snap), (start - 15, end - 30));
    let snap = session.day_handle(DayKey::EndLater).snapshot;
    assert_eq!(times(&snap), (start - 15, end - 15));

    let outcome = session.day_edit_block(
        first.clone(),
        7 * 60,
        8 * 60 + 30,
        PlanningBlockKind::Admin,
        crate::common::PlanningFlexibility::Flexible,
    );
    assert!(outcome.action.is_some(), "{:?}", outcome.snapshot.notice);
    let block = outcome
        .snapshot
        .blocks
        .iter()
        .find(|block| block.id == first)
        .unwrap();
    assert_eq!((block.start_min, block.end_min), (420, 510));
    assert_eq!(block.kind, PlanningBlockKind::Admin);
    assert_eq!(
        block.flexibility,
        crate::common::PlanningFlexibility::Flexible
    );

    let saved = session.day_save_template(false);
    assert!(
        saved
            .snapshot
            .notice
            .as_deref()
            .is_some_and(|notice| notice.starts_with("Saved as the template")),
        "{:?}",
        saved.snapshot.notice
    );
    let template = session
        .run(|state| {
            state
                .shell
                .controller
                .as_ref()
                .and_then(|controller| controller.template(jiff::civil::Weekday::Monday))
                .map(|blocks| {
                    blocks
                        .iter()
                        .map(|b| (b.start_min, b.end_min))
                        .collect::<Vec<_>>()
                })
        })
        .flatten()
        .unwrap();
    assert_eq!(
        template.first(),
        Some(&(420, 510)),
        "the edited block heads Monday's template"
    );
}

#[test]
fn the_block_picker_plans_and_unplans_through_the_bridge() {
    let (_temp, session) = open_seeded(10);
    let monday = next(today(&session), jiff::civil::Weekday::Monday);
    session.day_open(iso_date(monday)).unwrap();
    let task = session
        .run(|state| {
            let controller = state.shell.controller.as_ref()?;
            controller
                .unscheduled_active()
                .first()
                .map(|task| task.id.to_string())
        })
        .flatten()
        .expect("an unplanned active task");

    let day = session.block_choices(task.clone(), iso_date(monday));
    assert_eq!(day.date, iso_date(monday));
    assert_ne!(day.date_label, "");
    assert!(day.current_label.is_none());
    let open = day
        .blocks
        .iter()
        .find(|block| block.state == BlockChoiceState::Open)
        .expect("a block with room")
        .id
        .clone();

    assert_eq!(session.plan_task_into(task.clone(), open.clone()), None);
    let day = session.block_choices(task.clone(), iso_date(monday));
    let chosen = day.blocks.iter().find(|block| block.id == open).unwrap();
    assert_eq!(chosen.state, BlockChoiceState::Current);
    assert!(day.current_label.is_some());

    assert_eq!(session.unplan_task(task.clone()), None);
    assert!(
        session
            .block_choices(task.clone(), iso_date(monday))
            .current_label
            .is_none()
    );
    // A weekday nobody opened yet gets its template, as opening it in Day does.
    let unopened = next(monday, jiff::civil::Weekday::Wednesday);
    assert_ne!(
        session
            .block_choices(task.clone(), iso_date(unopened))
            .blocks
            .len(),
        0
    );
    assert!(
        session
            .plan_task_into(task, "nonsense".to_owned())
            .is_some()
    );
    assert_eq!(
        session
            .block_choices("x".to_owned(), "y".to_owned())
            .blocks
            .len(),
        0
    );
}

/// Epoch seconds of `minute` past local midnight on `day`, in the system zone
/// the shell reads events in.
fn epoch(day: LocalDate, minute: i64) -> i64 {
    day.at(0, 0, 0, 0)
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .unwrap()
        .timestamp()
        .as_second()
        + minute * 60
}

fn work_calendar() -> crate::screens::calendar::CalendarInfo {
    crate::screens::calendar::CalendarInfo {
        id: "work".to_owned(),
        account: "me@example.com".to_owned(),
        title: "Work".to_owned(),
        color: "#3366CC".to_owned(),
    }
}

fn event_input(title: &str, start: i64, end: i64, all_day: bool) -> CalendarEventInput {
    let calendar = work_calendar();
    CalendarEventInput {
        calendar_id: calendar.id,
        calendar_account: calendar.account,
        calendar_title: calendar.title,
        calendar_color: calendar.color,
        title: title.to_owned(),
        start_epoch_s: start,
        end_epoch_s: end,
        all_day,
        declined: false,
    }
}

#[test]
fn day_snapshot_carries_block_gap_and_all_day_events() {
    let (_temp, session) = open_seeded(40);
    let monday = next(today(&session), jiff::civil::Weekday::Monday);
    session.calendar_settings(vec![work_calendar()]);
    session.calendar_set_enabled(work_calendar(), true);
    session.calendar_set_show_all_day(true);
    session.day_open(iso_date(monday)).unwrap();

    let snap = session.day_set_calendar_events(
        iso_date(monday),
        vec![
            event_input(
                "Standup",
                epoch(monday, 9 * 60 + 30),
                epoch(monday, 10 * 60),
                false,
            ),
            event_input(
                "Lunch",
                epoch(monday, 12 * 60),
                epoch(monday, 13 * 60),
                false,
            ),
            event_input("Gym", epoch(monday, 7 * 60), epoch(monday, 8 * 60), false),
            event_input("Offsite", epoch(monday, 0), epoch(monday, 24 * 60), true),
            event_input("Broken", i64::MAX, i64::MAX, false),
        ],
    );

    assert_eq!(snap.all_day, ["Offsite"]);
    assert_eq!(snap.all_day_label, "All day");
    let first = &snap.blocks[0];
    assert_eq!(first.events.len(), 1);
    let standup = &first.events[0];
    // Before the first item starting at or after 09:30 (block start plus the
    // minutes of the items ahead of it).
    let mut start = u32::from(first.start_min);
    let expected = first
        .items
        .iter()
        .take_while(|item| {
            let before = start < 9 * 60 + 30;
            start += u32::from(item.minutes);
            before
        })
        .count();
    assert_eq!(standup.before_item, u32::try_from(expected).unwrap());
    assert_eq!(
        standup.event,
        DayEvent {
            time_label: "09:30–10:00".to_owned(),
            title: "Standup".to_owned(),
            calendar_name: "Work".to_owned(),
            calendar_color: "#3366CC".to_owned(),
            note: String::new(),
        }
    );
    let gaps: Vec<(Option<&str>, &str)> = snap
        .gap_events
        .iter()
        .map(|gap| (gap.after_block.as_deref(), gap.event.title.as_str()))
        .collect();
    assert_eq!(
        gaps,
        [(None, "Gym"), (Some(snap.blocks[1].id.as_str()), "Lunch")]
    );
    assert_eq!(session.day_snapshot(), snap, "the events stay");
}

#[test]
fn day_set_calendar_events_rejects_a_bad_date() {
    let (_temp, session) = open_seeded(10);
    let today = today(&session);
    session.calendar_settings(vec![work_calendar()]);
    session.calendar_set_enabled(work_calendar(), true);
    session.day_open(iso_date(today)).unwrap();
    let before = session.day_snapshot();
    let event = event_input(
        "Standup",
        epoch(today, 6 * 60),
        epoch(today, 6 * 60 + 30),
        false,
    );

    assert_eq!(
        session.day_set_calendar_events("nope".to_owned(), vec![event.clone()]),
        before
    );
    let tomorrow = today.saturating_add(1.day());
    assert_eq!(
        session.day_set_calendar_events(iso_date(tomorrow), vec![event]),
        before,
        "a date other than the open one is ignored"
    );
}

#[test]
fn day_items_carry_the_repeat_label() {
    let (_temp, session) = open_seeded(120);
    let today = today(&session);
    let monday = next(today, jiff::civil::Weekday::Monday);
    session.day_open(iso_date(monday)).unwrap();
    session.day_handle(DayKey::AcceptAll);
    let snap = session.day_snapshot();
    let items: Vec<DayItem> = snap
        .blocks
        .iter()
        .flat_map(|block| block.items.clone())
        .chain(snap.unplanned.clone())
        .collect();
    assert!(
        items.iter().all(|item| item.repeat_label.is_empty()),
        "seeded work does not repeat"
    );
    let ids: Vec<TaskId> = items
        .iter()
        .map(|item| item.task_id.parse().unwrap())
        .collect();
    session
        .run(move |state| {
            let controller = state.shell.controller.as_mut().unwrap();
            // A repeat starts today, so a task whose hard deadline has already
            // passed refuses it (the seed's deadlines move with the date).
            let id = ids
                .into_iter()
                .find(|id| {
                    controller
                        .get(*id)
                        .is_some_and(|task| task.deadline_on.is_none())
                })
                .expect("a seeded task without a hard deadline");
            let rule = tally_core::recurrence::parse_rule("every 3 days", today);
            controller
                .dispatch(Command::SetRecurrence {
                    id,
                    rule,
                    block: None,
                })
                .unwrap();
        })
        .unwrap();
    let snap = session.day_refresh();
    let labels: Vec<String> = snap
        .blocks
        .iter()
        .flat_map(|block| block.items.clone())
        .chain(snap.unplanned.clone())
        .filter(|item| !item.repeat_label.is_empty())
        .map(|item| item.repeat_label)
        .collect();
    assert_eq!(labels, ["every 3 days"]);
}

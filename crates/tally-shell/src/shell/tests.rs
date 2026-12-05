//! Shell behaviour without a window: startup errors, templates, wakes,
//! capture, backups, undo and the Waiting screen's refresh rules.

use super::*;
use crate::error::{database_directory_error, database_home_error};
use crate::test_support::{
    MovableClock, stored_controller, stored_controller_with, waiting_app, waiting_app_with_start,
    waiting_sidebar_count, wake_app, wake_app_with,
};
use tally_core::test_support::{FixedClock, MemSink, controller_with, date, ts, ts_within};
use tally_core::{
    Block, BlockKind, Change, EventKind, Flexibility, HeldId, HeldItem, Kind, Priority, Project,
    ProposedAction, State, Task, WipCap, default_template,
};
use tally_store::StoreError;

#[test]
fn diagnostics_remain_english_while_user_messages_are_portuguese() {
    let error = StartupError::from_store_in(crate::i18n::Lang::PtBr, &StoreError::AlreadyRunning);
    assert_eq!(
        error.diagnostic,
        "Tally is already running for this database.\nSwitch to the running copy of Tally, or quit it with Command-Q before launching another copy. Do not delete the vault lock file."
    );
    assert_ne!(error.message, "Tally is already running for this database.");
    assert_ne!(
        error.recovery,
        "Switch to the running copy of Tally, or quit it with Command-Q before launching another copy. Do not delete the vault lock file."
    );
    let error = StartupError::from_store_in(crate::i18n::Lang::PtBr, &StoreError::KeyMissing);
    assert_eq!(
        error.diagnostic,
        "The task database exists, but its key is missing from your keychain.\nRestore the db-key keychain item (service dev.tally) from a backup. If you restored tally.db from a backup, restore its keychain item too. Tally will not create a new database over existing data."
    );
    assert_ne!(
        error.message,
        "The task database exists, but its key is missing from your keychain."
    );
    assert_ne!(
        error.recovery,
        "Restore the db-key keychain item (service dev.tally) from a backup. If you restored tally.db from a backup, restore its keychain item too. Tally will not create a new database over existing data."
    );
    let template_error = tally_core::DomainError::EmptyTitle;
    let (diagnostic, notice) = template_failure_in(crate::i18n::Lang::PtBr, &template_error);
    assert_eq!(
        diagnostic,
        "could not create today's template blocks: a task title is required"
    );
    assert_ne!(notice, diagnostic);
}

#[test]
fn database_path_failures_keep_english_recovery_in_diagnostics() {
    let home = database_home_error(crate::i18n::Lang::PtBr);
    assert_eq!(
        home.diagnostic,
        "Tally could not find your home folder.\nSet the HOME environment variable and relaunch Tally."
    );
    assert_ne!(
        home.recovery,
        "Set the HOME environment variable and relaunch Tally."
    );

    let io = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
    let directory = database_directory_error(crate::i18n::Lang::PtBr, Path::new("/example"), &io);
    assert!(
        directory
            .diagnostic
            .starts_with("Tally could not create /example: ")
    );
    assert!(
        directory
            .diagnostic
            .ends_with("\nCheck that your home folder is writable and has room for the database.")
    );
    assert_ne!(
        directory.recovery,
        "Check that your home folder is writable and has room for the database."
    );
}

#[test]
fn stored_cap_parsing_falls_back_for_missing_malformed_or_out_of_range_values() {
    for stored in [
        None,
        Some("0".to_owned()),
        Some("33".to_owned()),
        Some("abc".to_owned()),
        Some("  ".to_owned()),
    ] {
        assert_eq!(
            parse_stored_cap(stored.as_deref()),
            WipCap::default(),
            "stored value {stored:?} should fall back to the default"
        );
    }
    assert_eq!(parse_stored_cap(Some("12")).get(), 12);
    assert_eq!(parse_stored_cap(Some(" 12 ")).get(), 12);
}

#[test]
fn materialising_today_applies_the_template_and_restores_an_emptied_day() {
    let day = date(2026, 11, 25);
    let templates = vec![(Weekday::Wednesday, default_template(Weekday::Wednesday))];
    let mut controller = controller_with(vec![], FixedClock::at(day));

    assert_eq!(materialise_day(&mut controller, &templates), Ok(true));
    assert_eq!(controller.blocks(day).len(), 4);

    assert_eq!(
        materialise_day(&mut controller, &templates),
        Ok(false),
        "a day with blocks is left alone"
    );
    assert_eq!(
        controller.blocks(day).len(),
        4,
        "reopening a day with blocks must not duplicate them"
    );

    let ids: Vec<_> = controller
        .blocks(day)
        .iter()
        .map(|block| block.id)
        .collect();
    for id in ids {
        controller.dispatch(Command::DeleteBlock(id)).unwrap();
    }
    assert_eq!(
        materialise_day(&mut controller, &templates),
        Ok(true),
        "the template is a default for an empty day, not a one-time marker"
    );
    assert_eq!(controller.blocks(day).len(), 4);

    let saturday = date(2026, 11, 28);
    let templates = vec![(Weekday::Saturday, default_template(Weekday::Saturday))];
    let mut weekend = controller_with(vec![], FixedClock::at(saturday));
    assert_eq!(materialise_day(&mut weekend, &templates), Ok(true));
    assert_eq!(
        weekend.blocks(saturday).len(),
        0,
        "a weekend template is empty"
    );
}

#[test]
fn a_real_store_seeds_and_materialises_the_default_template() {
    let day = date(2026, 11, 25);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let store = TaskStore::open(&path, &[9u8; 32]).unwrap();
    let templates = store.day_templates().unwrap();
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: Vec::new(),
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
        },
        store,
        Box::new(FixedClock::at(day)),
    );

    assert_eq!(materialise_day(&mut controller, &templates), Ok(true));
    assert_eq!(controller.blocks(day).len(), 4);
    let shape: Vec<(u16, u16, BlockKind, Flexibility)> = controller
        .blocks(day)
        .iter()
        .map(|block| {
            (
                block.start_min,
                block.end_min,
                block.kind,
                block.flexibility,
            )
        })
        .collect();
    assert_eq!(
        shape,
        vec![
            (540, 660, BlockKind::Deep, Flexibility::Committed),
            (660, 720, BlockKind::Reactive, Flexibility::Flexible),
            (780, 900, BlockKind::Deep, Flexibility::Committed),
            (900, 1020, BlockKind::Admin, Flexibility::Flexible),
        ]
    );
    let store = controller.into_sink();
    assert_eq!(store.all_blocks().unwrap().len(), 4);
    assert_eq!(
        store
            .events()
            .unwrap()
            .iter()
            .filter(|event| event.kind == EventKind::BlockCreated)
            .count(),
        4
    );

    let saturday = date(2026, 11, 28);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let store = TaskStore::open(&path, &[9u8; 32]).unwrap();
    let templates = store.day_templates().unwrap();
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: Vec::new(),
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
        },
        store,
        Box::new(FixedClock::at(saturday)),
    );

    assert_eq!(materialise_day(&mut controller, &templates), Ok(true));
    assert_eq!(controller.blocks(saturday).len(), 0);
    let store = controller.into_sink();
    assert_eq!(store.events().unwrap().len(), 0);
}

#[test]
fn a_focus_wake_refreshes_at_the_next_block_boundary() {
    let day = date(2026, 11, 25);
    let clock = MovableClock::at(day);
    clock.advance(ts_within(day, 10, 59), day);
    let dir = tempfile::tempdir().unwrap();
    let store = TaskStore::open(&dir.path().join("tally.db"), &[6u8; 32]).unwrap();
    let project = Project::new("Alpha", ts(1)).unwrap();
    let project_id = project.id;
    let controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: Vec::new(),
            projects: vec![project],
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: vec![
                Block::new(
                    day,
                    540,
                    660,
                    BlockKind::Deep,
                    Flexibility::Committed,
                    ts(1),
                )
                .unwrap(),
                Block::new(
                    day,
                    780,
                    900,
                    BlockKind::Deep,
                    Flexibility::Committed,
                    ts(1),
                )
                .unwrap(),
            ],
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
        },
        store,
        Box::new(clock.clone()),
    );
    let mut focus = FocusViewModel::new();
    focus.show(Some(project_id));
    focus.refresh(&controller, day);
    assert_eq!(
        focus.current_block.as_ref().map(|block| block.start_min),
        Some(540)
    );
    let mut app = Shell {
        calendar: CalendarViewModel::default(),
        focus,
        mode: AppMode::Focus,
        ..Shell::new(Some(controller), day)
    };

    {
        clock.advance(ts_within(day, 11, 0), day);
        app.check_wakes();
    }
    {
        assert_eq!(
            app.focus
                .current_block
                .as_ref()
                .map(|block| block.start_min),
            Some(780),
            "the one-second tick rebuilt Focus at 11:00"
        );
    }
}

#[test]
fn a_midnight_wake_materialises_the_new_day_once() {
    let day1 = date(2026, 11, 25);
    let day2 = date(2026, 11, 26);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let store = TaskStore::open(&path, &[8u8; 32]).unwrap();
    let templates = store.day_templates().unwrap();
    let clock = MovableClock::at(day1);
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: templates.clone(),
            tasks: Vec::new(),
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
        },
        store,
        Box::new(clock.clone()),
    );
    assert_eq!(materialise_day(&mut controller, &templates), Ok(true));
    let mut app = Shell {
        calendar: CalendarViewModel::default(),
        mode: AppMode::Day,
        ..Shell::new(Some(controller), day1)
    };
    let controller = app.controller.as_mut().unwrap();
    assert_eq!(app.day.open(day1, controller), Ok(false));
    app.notice = Some("undid: accept task".to_owned());

    {
        clock.advance(ts_within(day2, 0, 1), day2);
        app.check_wakes();
    }

    {
        assert!(app.notice.is_none(), "a date change clears the notice");
        assert_eq!(app.day.date, day2);
        assert_eq!(app.day.timeline.blocks.len(), 4);
        let controller = app.controller.as_ref().unwrap();
        assert_eq!(controller.blocks(day2).len(), 4);
        assert_eq!(controller.blocks(day1).len(), 4);
    }
    {
        app.check_wakes();
    }
    {
        assert_eq!(app.controller.as_ref().unwrap().blocks(day2).len(), 4);
    }
}

#[test]
fn a_midnight_wake_materialises_today_from_calendar_and_focus() {
    let day1 = date(2026, 11, 25);
    let day2 = date(2026, 11, 26);
    for mode in [AppMode::Calendar, AppMode::Focus] {
        let (mut app, _dir, clock, project) = midnight_screen_app(mode, day1);
        let before_week = app.overview.week.block_count;
        assert_eq!(before_week, 4);
        assert_eq!(
            app.controller.as_ref().unwrap().blocks(day2).len(),
            0,
            "only yesterday's blocks exist before the wake"
        );

        {
            clock.advance(ts_within(day2, 0, 1), day2);
            app.check_wakes();
        }

        {
            assert_eq!(
                app.controller.as_ref().unwrap().blocks(day2).len(),
                4,
                "{mode:?} wake must materialise today's template"
            );
            assert!(app.notice.is_none());
        }

        // Every screen, when reopened, sees today's blocks and counts.
        {
            app.show_focus_for(Some(project));
        }
        {
            assert_eq!(
                app.focus
                    .current_block
                    .as_ref()
                    .map(|block| block.start_min),
                Some(540),
                "{mode:?} wake must give Focus a current block"
            );
        }
        {
            app.show_calendar();
        }
        {
            let today = app
                .calendar
                .days
                .iter()
                .find(|day| day.date == day2)
                .expect("today is in the calendar week");
            assert_eq!(
                today.block_count, 4,
                "{mode:?} calendar counts today's blocks"
            );
        }
        {
            app.show_overview();
        }
        {
            assert_eq!(
                app.overview.week.block_count,
                before_week + 4,
                "{mode:?} overview totals include today's blocks"
            );
        }
    }
}

#[test]
fn a_following_day_view_advances_across_two_midnights() {
    let day1 = date(2026, 11, 25);
    let day2 = date(2026, 11, 26);
    let day3 = date(2026, 11, 27);
    let clock = MovableClock::at(day1);
    let (mut app, _dir) = wake_app(clock.clone(), day1, AppMode::Day);
    assert_eq!(
        app.day.open(day1, app.controller.as_mut().unwrap()),
        Ok(true)
    );
    assert!(app.day.follows_today);

    for day in [day2, day3] {
        {
            clock.advance(ts_within(day, 0, 1), day);
            app.check_wakes();
        }
        {
            assert_eq!(app.day.date, day, "a following view advances");
            assert!(app.day.follows_today);
            assert_eq!(
                app.controller.as_ref().unwrap().blocks(day).len(),
                4,
                "the new day's template exists"
            );
        }
    }
}

#[test]
fn a_pinned_day_view_survives_two_midnights() {
    let day1 = date(2026, 11, 25);
    let day2 = date(2026, 11, 26);
    let day3 = date(2026, 11, 27);
    let pinned = day2;
    let clock = MovableClock::at(day1);
    let (mut app, _dir) = wake_app(clock.clone(), day1, AppMode::Day);
    assert_eq!(
        app.day.open(pinned, app.controller.as_mut().unwrap()),
        Ok(true)
    );
    assert!(!app.day.follows_today);

    for day in [day2, day3] {
        {
            clock.advance(ts_within(day, 0, 1), day);
            app.check_wakes();
        }
        {
            assert_eq!(app.day.date, pinned, "a pinned date never follows midnight");
            assert!(!app.day.follows_today);
        }
    }
}

#[test]
fn a_midnight_wake_refreshes_day_after_an_expired_item_defers() {
    let day1 = date(2026, 11, 25);
    let day2 = date(2026, 11, 26);
    let mut task = Task::new("expired interruption", ts_within(day1, 8, 0)).unwrap();
    task.state = State::Active;
    task.priority = Priority::P1;
    task.kind = Kind::Deep;
    task.estimate_min = Some(30);
    let task_id = task.id;
    let held = HeldItem {
        id: HeldId::new(),
        task_id,
        arrived_at: ts_within(day1, 8, 0),
        expires_at: ts_within(day1, 23, 0),
        proposed_action: ProposedAction::Defer,
        created_at: ts_within(day1, 8, 0),
    };
    let clock = MovableClock::at(day1);
    let (mut app, _dir) = wake_app_with(clock.clone(), day1, AppMode::Day, vec![task], vec![held]);
    assert_eq!(
        app.day.open(day1, app.controller.as_mut().unwrap()),
        Ok(true)
    );
    assert_eq!(app.day.held.len(), 1);

    {
        clock.advance(ts_within(day2, 0, 1), day2);
        app.check_wakes();
    }

    {
        let controller = app.controller.as_ref().unwrap();
        assert_eq!(app.day.date, day2);
        assert!(app.day.follows_today);
        assert_eq!(controller.held().len(), 0, "expiry resolved the held item");
        assert_eq!(
            app.day.held.len(),
            controller.held().len(),
            "the cached held lane matches the controller"
        );
        assert_eq!(app.day.held_count, 0);

        let planned = controller.get(task_id).unwrap();
        let block = planned.block_id.expect("the expired item deferred");
        let day2_blocks = controller.blocks(day2);
        let morning = day2_blocks
            .iter()
            .find(|candidate| candidate.id == block)
            .expect("the deferred task is planned on the new day");
        assert_eq!((morning.start_min, morning.end_min), (540, 660));

        let cached: Vec<_> = app.day.timeline.blocks.iter().map(|row| row.id).collect();
        let expected: Vec<_> = day2_blocks.iter().map(|candidate| candidate.id).collect();
        assert_eq!(
            cached, expected,
            "the cached timeline matches the controller"
        );
        assert!(
            app.day
                .timeline
                .blocks
                .iter()
                .flat_map(|row| row.items.iter())
                .any(|item| item.task_id == task_id && !item.proposed),
            "the refreshed timeline shows the deferred task"
        );
    }
}

#[test]
fn calendar_follows_today_across_a_monday_boundary() {
    let sunday = date(2026, 11, 29);
    let monday = date(2026, 11, 30);
    let clock = MovableClock::at(sunday);
    let (mut app, _dir) = wake_app(clock.clone(), sunday, AppMode::Calendar);
    app.show_calendar();
    assert_eq!(app.calendar.week_start, date(2026, 11, 23));
    assert!(app.calendar.following);

    {
        clock.advance(ts_within(monday, 0, 1), monday);
        app.check_wakes();
    }

    {
        let calendar = &app.calendar;
        assert_eq!(calendar.week_start, monday);
        assert_eq!(calendar.days[0].date, monday);
        assert!(calendar.days[0].is_today);
        assert!(calendar.following);
    }
}

#[test]
fn calendar_wake_refreshes_stale_counts() {
    let day1 = date(2026, 11, 25);
    let day2 = date(2026, 11, 26);
    let clock = MovableClock::at(day1);
    let (mut app, _dir) = wake_app(clock.clone(), day1, AppMode::Calendar);
    app.show_calendar();
    let before = app
        .calendar
        .days
        .iter()
        .find(|day| day.date == day2)
        .unwrap()
        .block_count;
    assert_eq!(before, 0);

    app.controller
        .as_mut()
        .unwrap()
        .dispatch(Command::CreateBlock {
            date: day2,
            start_min: 540,
            end_min: 600,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
            project: None,
            section: None,
        })
        .unwrap();

    {
        clock.advance(ts_within(day2, 0, 1), day2);
        app.check_wakes();
    }

    {
        let calendar = &app.calendar;
        let day = calendar.days.iter().find(|day| day.date == day2).unwrap();
        assert_eq!(day.block_count, 1, "the wake rebuilt the cached counts");
        assert!(day.is_today);
    }
}

#[test]
fn a_list_mode_wake_clears_a_plan_from_the_previous_day() {
    let day1 = date(2026, 11, 25);
    let day2 = date(2026, 11, 26);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let mut store = TaskStore::open(&path, &[6u8; 32]).unwrap();
    let clock = MovableClock::at(day1);
    let block = Block::new(
        day1,
        540,
        660,
        BlockKind::Admin,
        Flexibility::Committed,
        ts_within(day1, 8, 0),
    )
    .unwrap();
    let mut task = Task::new("carried", ts_within(day1, 8, 0)).unwrap();
    task.state = State::Active;
    task.activated_at = Some(ts_within(day1, 8, 0));
    task.priority = Priority::P2;
    task.estimate_min = Some(30);
    task.plan(Some(block.id), Some(0), ts_within(day1, 8, 0));
    store.insert_block(&block).unwrap();
    store.insert(&task).unwrap();
    let task_id = task.id;
    let controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![task],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: vec![block],
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
        },
        store,
        Box::new(clock.clone()),
    );
    let mut app = Shell {
        calendar: CalendarViewModel::default(),
        ..Shell::new(Some(controller), day1)
    };
    app.refresh_rows();

    {
        clock.advance(ts_within(day2, 0, 1), day2);
        app.check_wakes();
    }

    {
        let controller = app.controller.as_ref().unwrap();
        let cleared = controller.get(task_id).unwrap();
        assert_eq!(cleared.block_id, None, "a List-mode wake rolls over too");
        assert_eq!(cleared.planned_order, None);
        assert_eq!(app.last_date, day2);
    }
    {
        app.check_wakes();
    }
    {
        assert_eq!(
            app.controller
                .as_ref()
                .unwrap()
                .get(task_id)
                .unwrap()
                .block_id,
            None,
            "the cleared plan is not restored by a later tick"
        );
    }
}

#[test]
fn only_a_successful_materialisation_clears_a_stale_startup_notice() {
    let day = date(2026, 11, 25);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let store = TaskStore::open(&path, &[7u8; 32]).unwrap();
    let templates = store.day_templates().unwrap();
    let controller = Controller::new(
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
        },
        store,
        Box::new(FixedClock::at(day)),
    );
    let mut app = Shell {
        calendar: CalendarViewModel::default(),
        template_notice: Some("startup template failed".to_owned()),
        ..Shell::new(Some(controller), day)
    };
    app.show_day();
    assert!(app.day.notice.is_none());
    assert!(app.template_notice.is_none());
    assert_eq!(app.day.timeline.blocks.len(), 4);

    // An occupied day is not a materialisation: the startup notice is
    // still shown, then removed.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let store = TaskStore::open(&path, &[7u8; 32]).unwrap();
    let templates = store.day_templates().unwrap();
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
        },
        store,
        Box::new(FixedClock::at(day)),
    );
    controller
        .dispatch(Command::CreateBlock {
            date: day,
            start_min: 540,
            end_min: 600,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
            project: None,
            section: None,
        })
        .unwrap();
    let mut app = Shell {
        calendar: CalendarViewModel::default(),
        template_notice: Some("startup template failed".to_owned()),
        ..Shell::new(Some(controller), day)
    };
    app.show_day();
    assert_eq!(app.day.notice.as_deref(), Some("startup template failed"));
    assert!(app.template_notice.is_none());
}

#[test]
fn a_partial_template_failure_reports_a_notice_and_keeps_the_created_block() {
    let day = date(2026, 11, 25);
    let templates = vec![(
        Weekday::Wednesday,
        vec![
            TemplateBlock {
                start_min: 540,
                end_min: 660,
                kind: BlockKind::Deep,
                flexibility: Flexibility::Committed,
                position: 0,
            },
            TemplateBlock {
                start_min: 600,
                end_min: 660,
                kind: BlockKind::Admin,
                flexibility: Flexibility::Flexible,
                position: 1,
            },
        ],
    )];
    let mut controller = controller_with(vec![], FixedClock::at(day));

    let notice = materialise_day(&mut controller, &templates).unwrap_err();

    assert_eq!(controller.blocks(day).len(), 1);
    assert_eq!(notice, tally_core::DomainError::BlocksOverlap);
}

#[test]
fn the_wake_tick_expires_held_items_whose_deadline_passed() {
    let day = date(2026, 11, 25);
    let mut task = Task::new("urgent interruption", ts(10)).unwrap();
    task.state = State::Active;
    task.priority = Priority::P1;
    let task_id = task.id;
    let expired = HeldItem {
        id: HeldId::new(),
        task_id,
        arrived_at: ts(10),
        expires_at: ts_within(day, 8, 0),
        proposed_action: ProposedAction::Defer,
        created_at: ts(10),
    };
    let expired_id = expired.id;
    let sink = MemSink::seeded(vec![task.clone()], Vec::new()).with_held(vec![expired.clone()]);
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![task],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: vec![expired],
            cap: WipCap::default(),
            cap_persisted: false,
        },
        sink,
        Box::new(FixedClock::at(day)),
    );
    assert_eq!(controller.held().len(), 1);

    assert!(expire_held_now(&mut controller));

    assert_eq!(controller.held(), Vec::<&HeldItem>::new());
    assert!(controller.get(task_id).is_some());
    assert!(!expire_held_now(&mut controller), "nothing left to expire");
    assert_eq!(
        controller
            .held()
            .iter()
            .filter(|item| item.id == expired_id)
            .count(),
        0
    );
}

#[test]
fn an_expiry_with_nothing_resolved_does_not_refresh_the_day() {
    assert!(
        !wake_requires_refresh(false, false, false),
        "an empty sweep must not rebuild the Day view"
    );
    assert!(wake_requires_refresh(false, false, true));
    assert!(wake_requires_refresh(true, false, false));
    assert!(wake_requires_refresh(false, true, false));
}

#[test]
fn capture_while_triage_is_active_refreshes_an_empty_queue() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = listed(stored_controller(&dir));
    app.toggle_triage();
    assert_eq!(app.mode, AppMode::Triage);
    assert_eq!(app.triage.current, None);
    assert_eq!(app.triage.remaining, 0);

    app.capture("new task", None).unwrap();

    let id = app
        .controller
        .as_ref()
        .unwrap()
        .inbox_queue()
        .first()
        .map(|task| task.id)
        .unwrap();
    assert_eq!(app.triage.current, Some(id));
    assert_eq!(app.triage.remaining, 1);
    assert_eq!(app.view_model.rows, [id]);
}

#[test]
fn composer_capture_in_a_project_view_files_the_task_there_and_keeps_it_visible() {
    let dir = tempfile::tempdir().unwrap();
    let mut controller = stored_controller(&dir);
    let Change::ProjectCreated(work) = controller
        .dispatch(Command::CreateProject {
            name: "Work".into(),
        })
        .unwrap()
    else {
        unreachable!()
    };
    let mut app = listed(controller);
    app.view_model.view_filter = crate::view_model::ViewFilter::Project(work);

    app.capture_from_composer("draft roadmap").unwrap();

    let controller = app.controller.as_ref().unwrap();
    let task = (*controller.inbox_queue().first().unwrap()).clone();
    assert_eq!(task.project_id, Some(work));
    assert_eq!(task.state, State::Inbox, "it still waits for triage");
    assert_eq!(app.view_model.rows, [task.id]);
}

#[test]
fn capture_without_a_project_stays_a_plain_capture() {
    assert_eq!(capture_command("x", None), Command::Capture("x".to_owned()));
}

#[test]
fn backup_writes_a_private_timestamped_copy_and_suffixes_collisions() {
    use std::os::unix::fs::PermissionsExt as _;

    const CANARY: &str = "PLAINTEXT-CANARY-APP-4K9Z";
    let day = date(2026, 11, 25);
    let task = Task::new(CANARY, ts(1)).unwrap();
    let (app, dir) = wake_app_with(
        MovableClock::at(day),
        day,
        AppMode::List,
        vec![task.clone()],
        vec![],
    );
    let backups = dir.path().join("Backups");
    let now = day.at(12, 30, 5, 0);

    let first = app.back_up_at(&backups, now).unwrap();
    assert_eq!(
        first.file_name().and_then(|name| name.to_str()),
        Some("tally-20261125-123005.db")
    );
    let mode = std::fs::metadata(&backups).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700, "the backup folder must be private");
    let bytes = std::fs::read(&first).unwrap();
    assert!(
        !bytes
            .windows(CANARY.len())
            .any(|window| window == CANARY.as_bytes()),
        "the backup must hold no plaintext canary"
    );

    let second = app.back_up_at(&backups, now).unwrap();
    assert_eq!(
        second.file_name().and_then(|name| name.to_str()),
        Some("tally-20261125-123005-1.db"),
        "a collision within the same second must not overwrite"
    );

    let reopened = TaskStore::open(&first, &[5u8; 32]).unwrap();
    assert_eq!(reopened.all().unwrap(), vec![task]);
}

#[test]
fn backup_sweeps_only_its_own_stale_temps() {
    let day = date(2026, 11, 25);
    let (app, dir) = wake_app_with(
        MovableClock::at(day),
        day,
        AppMode::List,
        Vec::new(),
        Vec::new(),
    );
    let backups = dir.path().join("Backups");
    std::fs::create_dir(&backups).unwrap();
    let stale = backups.join("tally-20260101-000000.db.tmp");
    let unrelated = backups.join("notes.txt");
    std::fs::write(&stale, b"stale").unwrap();
    std::fs::write(&unrelated, b"keep").unwrap();

    app.back_up_at(&backups, day.at(12, 0, 0, 0)).unwrap();

    assert!(!stale.exists(), "a stale tally temp must be swept");
    assert!(unrelated.exists(), "unrelated files must be left alone");
}

/// Builds an app on a screen with only `day`'s blocks materialised.
fn midnight_screen_app(
    mode: AppMode,
    day: LocalDate,
) -> (Shell, tempfile::TempDir, MovableClock, ProjectId) {
    let dir = tempfile::tempdir().unwrap();
    let mut store = TaskStore::open(&dir.path().join("tally.db"), &[9u8; 32]).unwrap();
    let templates = store.day_templates().unwrap();
    let project = Project::new("Alpha", ts(1)).unwrap();
    let project_id = project.id;
    let mut task = Task::new("focus task", ts_within(day, 8, 0)).unwrap();
    task.state = State::Active;
    task.project_id = Some(project_id);
    store.insert_project(&project).unwrap();
    store.insert(&task).unwrap();
    let clock = MovableClock::at(day);
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates,
            tasks: vec![task],
            projects: vec![project],
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
        },
        store,
        Box::new(clock.clone()),
    );
    assert_eq!(controller.materialise_day(day).unwrap().len(), 4);
    let mut app = Shell {
        mode,
        ..Shell::new(Some(controller), day)
    };
    app.focus.show(Some(project_id));
    let controller = app.controller.as_ref().unwrap();
    app.focus.refresh(controller, day);
    app.calendar.refresh(controller, day);
    app.overview.refresh(controller, day);
    (app, dir, clock, project_id)
}

#[test]
fn named_screens_receive_the_app_undo_notice() {
    let day = date(2026, 11, 25);
    let (mut app, _dir) = wake_app(MovableClock::at(day), day, AppMode::Calendar);
    app.notice = Some("undid: accept plan".to_owned());

    assert_eq!(
        app.named_screen_notice(),
        Some("undid: accept plan"),
        "calendar, focus, and overview share the app-wide banner"
    );
}

#[test]
fn undo_of_a_resume_restores_the_waiting_row_and_selection() {
    let day = date(2026, 11, 25);
    let (mut app, _dir, id) = waiting_app(MovableClock::at(day), day, AppMode::Waiting);
    assert_eq!(app.waiting.rows.len(), 1);
    assert_eq!(app.waiting.selected, Some(id));
    assert_eq!(waiting_sidebar_count(&app), (1, 1));

    app.handle_waiting(WaitingKey::Resume);
    assert_eq!(app.waiting.rows, [] as [crate::view_model::WaitingRow; 0]);
    assert_eq!(app.waiting.selected, None);
    assert_eq!(
        waiting_sidebar_count(&app),
        (0, 0),
        "R16: the badge follows the resumed row immediately"
    );
    assert!(app.can_undo(), "resume is journaled");

    app.undo();
    assert_eq!(app.waiting.rows.len(), 1, "undo rebuilt the Waiting cache");
    assert_eq!(app.waiting.selected, Some(id));
    assert_eq!(waiting_sidebar_count(&app), (1, 1));
    assert_eq!(
        app.controller.as_ref().unwrap().get(id).unwrap().state,
        State::Waiting
    );
}

#[test]
fn resume_at_the_wip_cap_shows_on_waiting_and_does_not_leak_to_the_list() {
    let day = date(2026, 11, 25);
    let (mut app, _dir, id) =
        waiting_app_with_start(MovableClock::at(day), day, AppMode::Waiting, true);
    {
        let controller = app.controller.as_mut().unwrap();
        controller.dispatch(Command::SetWipCap(1)).unwrap();
        let Change::Captured(blocker) = controller
            .dispatch(Command::Capture("blocker".into()))
            .unwrap()
        else {
            unreachable!()
        };
        controller.dispatch(Command::Start(blocker)).unwrap();
    }
    app.show_waiting();

    app.handle_waiting(WaitingKey::Resume);
    assert_eq!(app.waiting.rows.len(), 1, "the task stays waiting");
    assert_eq!(
        app.controller.as_ref().unwrap().get(id).unwrap().state,
        State::Waiting
    );
    assert!(
        app.waiting.error().is_some(),
        "the refusal is recorded on the model"
    );
    let notice = app.named_screen_notice().unwrap();
    assert!(
        notice.contains("could not resume the task"),
        "the Waiting screen paints the refusal: {notice}"
    );
    assert!(
        app.notice.is_none(),
        "the refusal is not an app-wide notice"
    );

    app.handle_waiting(WaitingKey::Escape);
    assert_eq!(app.mode, AppMode::List);
    assert!(app.waiting.error().is_none(), "leaving clears the refusal");
    assert!(
        app.named_screen_notice().is_none(),
        "the list does not inherit the Waiting refusal"
    );
}

#[test]
fn triage_delegation_then_waiting_shows_the_new_count() {
    let day = date(2026, 11, 25);
    let (mut app, _dir, _) = waiting_app(MovableClock::at(day), day, AppMode::List);
    {
        let controller = app.controller.as_mut().unwrap();
        controller
            .dispatch(Command::Capture("delegate me".into()))
            .unwrap();
    }
    app.toggle_triage();
    {
        let controller = app.controller.as_mut().unwrap();
        assert!(app.triage.current.is_some());
        app.triage
            .handle(crate::view_model::TriageKey::Delegate, controller);
        app.triage
            .handle(crate::view_model::TriageKey::Accept, controller);
    }
    assert_eq!(
        waiting_sidebar_count(&app),
        (1, 1),
        "the list cache has not seen the delegation yet"
    );

    app.show_waiting();
    assert_eq!(app.waiting.rows.len(), 2, "the new waiting task appears");
    assert_eq!(
        waiting_sidebar_count(&app),
        (2, 1),
        "entering Waiting rebuilds the list and badge"
    );
}

#[test]
fn a_wake_leaves_hidden_waiting_to_rebuild_when_shown() {
    let day1 = date(2026, 11, 25);
    let day2 = date(2026, 11, 26);
    let clock = MovableClock::at(day1);
    let (mut app, _dir, _) = waiting_app(clock.clone(), day1, AppMode::List);
    assert_eq!(app.waiting.rows[0].days_waiting, 0);

    clock.advance(ts_within(day2, 0, 1), day2);
    assert!(app.check_wakes().changed, "the date rolled over");

    assert_eq!(
        app.waiting.rows[0].days_waiting, 0,
        "hidden Waiting is not rebuilt by the wake"
    );
    app.show_waiting();
    assert_eq!(
        app.waiting.rows[0].days_waiting, 1,
        "Waiting is current when shown"
    );
}

#[test]
fn a_waiting_wake_rebuilds_the_chase_and_days_waiting() {
    let day1 = date(2026, 11, 25);
    let day2 = date(2026, 11, 26);
    let clock = MovableClock::at(day1);
    let (mut app, _dir, id) = waiting_app(clock.clone(), day1, AppMode::Waiting);
    assert_eq!(app.waiting.rows.len(), 1);
    assert_eq!(app.waiting.rows[0].days_waiting, 0);
    assert!(app.waiting.rows[0].due, "the chase is today");

    {
        clock.advance(ts_within(day2, 0, 1), day2);
        app.check_wakes();
    }

    {
        let waiting = &app.waiting;
        assert_eq!(waiting.rows.len(), 1);
        assert_eq!(waiting.rows[0].task_id, id);
        assert_eq!(waiting.rows[0].days_waiting, 1, "a day passed");
        assert!(waiting.rows[0].due, "yesterday's chase is overdue");
        assert_eq!(waiting.rows[0].chase_on, Some(day1));
    }
}

#[test]
fn capture_on_waiting_rebuilds_it_for_a_delegated_task() {
    let day = date(2026, 11, 25);
    let (mut app, _dir, _) = waiting_app(MovableClock::at(day), day, AppMode::Waiting);

    app.capture("reply now /to:Priya", None).unwrap();

    assert_eq!(
        app.waiting.rows.len(),
        2,
        "the captured task waits on Priya"
    );
    assert!(
        app.waiting
            .rows
            .iter()
            .any(|row| row.title == "reply now" && row.person == "Priya")
    );
    assert_eq!(waiting_sidebar_count(&app), (2, 1));
}

#[test]
fn capture_from_the_list_leaves_waiting_to_rebuild_when_shown() {
    let day = date(2026, 11, 25);
    let (mut app, _dir, _) = waiting_app(MovableClock::at(day), day, AppMode::List);
    assert_eq!(app.waiting.rows.len(), 1);

    app.capture("reply now /to:Priya", None).unwrap();

    assert_eq!(
        waiting_sidebar_count(&app),
        (2, 1),
        "the sidebar badge is current at once"
    );
    assert_eq!(app.waiting.rows.len(), 1, "hidden Waiting is not rebuilt");
    app.show_waiting();
    assert_eq!(app.waiting.rows.len(), 2, "Waiting is current when shown");
}

/// A list-mode shell over `controller` with the list, triage and Day caches
/// built, the way the main window opens.
fn listed(controller: Controller<TaskStore>) -> Shell {
    let mut app = Shell {
        calendar: CalendarViewModel::default(),
        ..Shell::new(Some(controller), date(2026, 11, 25))
    };
    app.refresh_rows();
    if let Some(controller) = app.controller.as_ref() {
        app.triage.refresh(controller);
        app.day.refresh(controller);
    }
    app
}

/// A listed shell whose only task was captured and accepted.
fn one_accepted_task(dir: &tempfile::TempDir) -> (Shell, TaskId) {
    let mut controller = stored_controller(dir);
    controller
        .dispatch(Command::Capture("finish the draft".to_owned()))
        .unwrap();
    let id = controller.inbox_queue()[0].id;
    controller.dispatch(Command::Accept(id)).unwrap();
    (listed(controller), id)
}

#[test]
fn undo_and_redo_name_the_entry_and_refresh_rows_and_triage() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, id) = one_accepted_task(&dir);
    assert_eq!(app.triage.current, None);

    assert!(app.undo());
    assert_eq!(app.notice.as_deref(), Some("undid: accept task"));
    assert_eq!(
        app.controller.as_ref().unwrap().get(id).unwrap().state,
        State::Inbox
    );
    assert_eq!(app.view_model.rows, [id]);
    assert_eq!(app.view_model.sidebar[0].count, 1, "Inbox badge refreshed");
    // The hidden triage queue is rebuilt when it is entered.
    app.toggle_triage();
    assert_eq!(app.triage.current, Some(id));
    assert!(app.can_redo());

    // Redo from the visible triage screen rebuilds it at once.
    assert!(app.redo());
    assert_eq!(app.notice.as_deref(), Some("redid: accept task"));
    assert_eq!(
        app.controller.as_ref().unwrap().get(id).unwrap().state,
        State::Active
    );
    assert_eq!(app.triage.current, None);
    assert!(app.can_undo());
    assert!(!app.can_redo());
}

#[test]
fn undo_refreshes_the_day_timeline_for_a_completed_planned_task() {
    let day = date(2026, 11, 25);
    let dir = tempfile::tempdir().unwrap();
    let mut store = TaskStore::open(&dir.path().join("tally.db"), &[4u8; 32]).unwrap();
    let block = Block::new(
        day,
        540,
        600,
        BlockKind::Deep,
        Flexibility::Committed,
        ts(1),
    )
    .unwrap();
    let block_id = block.id;
    let mut task = Task::new("planned task", ts(1)).unwrap();
    task.state = State::Active;
    task.kind = Kind::Deep;
    task.estimate_min = Some(30);
    task.plan(Some(block_id), Some(0), ts(1));
    let id = task.id;
    store.insert_block(&block).unwrap();
    store.insert(&task).unwrap();
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![task],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: vec![block],
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
        },
        store,
        Box::new(FixedClock::at(day)),
    );
    controller.dispatch(Command::Complete(id)).unwrap();
    let mut app = listed(controller);
    assert!(
        app.day.timeline.blocks[0]
            .items
            .iter()
            .all(|item| item.task_id != id)
    );

    assert!(app.undo());

    assert_eq!(
        app.controller.as_ref().unwrap().get(id).unwrap().block_id,
        Some(block_id)
    );
    app.show_day();
    assert!(
        app.day.timeline.blocks[0]
            .items
            .iter()
            .any(|item| item.task_id == id),
        "the Day timeline is rebuilt, not just the list"
    );
}

#[test]
fn repeated_or_empty_undo_shortcut_changes_nothing_and_reports_the_refusal() {
    let dir = tempfile::tempdir().unwrap();
    let task = Task::new("inbox task", ts(1)).unwrap();
    let id = task.id;
    let mut controller = stored_controller_with(&dir, vec![task]);
    controller.dispatch(Command::Accept(id)).unwrap();
    let mut app = listed(controller);

    assert!(!app.undo_shortcut(true));
    assert!(app.notice.is_none(), "a repeated press is silently ignored");
    assert!(!app.redo_shortcut(true));
    assert_eq!(
        app.controller.as_ref().unwrap().get(id).unwrap().state,
        State::Active
    );

    assert!(app.undo_shortcut(false));
    assert!(!app.undo_shortcut(false));
    assert_eq!(
        app.notice.as_deref(),
        Some("could not undo: there is nothing to undo")
    );
    assert_eq!(
        app.controller.as_ref().unwrap().get(id).unwrap().state,
        State::Inbox
    );
    assert!(app.redo_shortcut(false));
    assert!(!app.redo_shortcut(false));
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|notice| notice.starts_with("could not redo: ")),
        "{:?}",
        app.notice
    );
}

#[test]
fn undo_shortcuts_are_ignored_while_an_app_level_editor_owns_the_keyboard() {
    let dir = tempfile::tempdir().unwrap();
    let task = Task::new("delegate me", ts(1)).unwrap();
    let id = task.id;
    let mut controller = stored_controller_with(&dir, vec![task]);
    controller.dispatch(Command::Accept(id)).unwrap();
    controller
        .dispatch(Command::CreatePerson {
            name: "Priya".into(),
            handle: None,
        })
        .unwrap();
    let mut app = listed(controller);
    assert!(!app.app_text_editor_open());

    app.management.open_projects();
    assert!(app.app_text_editor_open());
    assert!(!app.undo_shortcut(false));
    assert!(!app.redo_shortcut(false));
    app.management.close();

    app.view_model.selected = Some(id);
    app.view_model
        .open_delegate_picker(app.controller.as_ref().unwrap());
    assert!(app.view_model.delegate_picker.is_some());
    assert!(!app.undo_shortcut(false));
    assert_eq!(
        app.controller.as_ref().unwrap().get(id).unwrap().state,
        State::Active,
        "undo must not fire behind the delegate picker"
    );
    assert!(app.notice.is_none());

    // Any screen change closes the list-only picker and frees the keys.
    app.show_overview();
    assert!(app.view_model.delegate_picker.is_none());
    assert!(app.undo_shortcut(false));
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|notice| notice.starts_with("undid: ")),
        "{:?}",
        app.notice
    );
}

#[test]
fn entering_any_other_screen_closes_the_management_panel() {
    type Enter = fn(&mut Shell);
    let entries: [(Enter, AppMode); 6] = [
        (Shell::show_day, AppMode::Day),
        (Shell::show_calendar, AppMode::Calendar),
        (Shell::show_focus, AppMode::Focus),
        (Shell::show_overview, AppMode::Overview),
        (Shell::show_waiting, AppMode::Waiting),
        (Shell::toggle_triage, AppMode::Triage),
    ];
    for (enter, mode) in entries {
        let dir = tempfile::tempdir().unwrap();
        let mut app = listed(stored_controller(&dir));
        app.management.open_people();
        enter(&mut app);
        assert_eq!(app.mode, mode);
        assert!(
            !app.management.is_open(),
            "{mode:?} must not leave the list-only modal open"
        );
    }
}

#[test]
fn toggling_triage_twice_returns_to_the_list() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = listed(stored_controller(&dir));
    app.toggle_triage();
    assert_eq!(app.mode, AppMode::Triage);
    app.toggle_triage();
    assert_eq!(app.mode, AppMode::List);
    assert!(app.triage.picker.is_none());
    // Leaving when not in triage is a no-op.
    app.show_calendar();
    app.leave_triage();
    assert_eq!(app.mode, AppMode::Calendar);
}

#[test]
fn undo_during_a_completion_animation_commits_it_and_then_reverses_it() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, id) = one_accepted_task(&dir);
    app.view_model.selected = Some(id);
    assert!(app.begin_completion(id));
    assert!(!app.begin_completion(id), "a row completes once");
    assert_eq!(app.view_model.completing(), [id]);

    assert!(app.undo());
    assert_eq!(app.notice.as_deref(), Some("undid: complete task"));
    assert_eq!(
        app.controller.as_ref().unwrap().get(id).unwrap().state,
        State::Active
    );
    assert_eq!(app.view_model.rows, [id]);

    // The animation's timer still fires; it must not complete the task a
    // second time behind the undo.
    assert_eq!(app.finish_completion(id), None);
    assert_eq!(
        app.controller.as_ref().unwrap().get(id).unwrap().state,
        State::Active
    );
}

#[test]
fn a_finished_completion_animation_commits_the_task() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, id) = one_accepted_task(&dir);
    assert!(app.begin_completion(id));
    assert_eq!(app.finish_completion(id), None);
    assert_eq!(
        app.controller.as_ref().unwrap().get(id).unwrap().state,
        State::Done
    );
    assert_eq!(app.view_model.rows, []);
    assert_eq!(app.view_model.completing(), []);
}

#[test]
fn closing_for_quit_flushes_completions_and_hands_back_the_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let keys = tally_store::StaticKeyProvider::none();
    let mut app = Shell::load_from(&path, &keys, None, Instant::now()).unwrap();
    app.capture("finish the draft", None).unwrap();
    let id = app.controller.as_ref().unwrap().inbox_queue()[0].id;
    app.controller
        .as_mut()
        .unwrap()
        .dispatch(Command::Accept(id))
        .unwrap();
    // The launch lands on Today, which hides this undated task.
    app.view_model.view_filter = crate::view_model::ViewFilter::All;
    app.refresh_rows();
    assert!(app.begin_completion(id));

    let lock = app.close_for_quit();
    assert!(lock.is_some(), "the process lock outlives the connection");
    assert!(app.controller.is_none());
    assert!(app.close_for_quit().is_none(), "a second close is a no-op");
    assert_eq!(
        app.capture("late", None),
        Err("Tally is quitting".to_owned())
    );
    assert!(!app.undo());
    let outcome = app.check_wakes();
    assert_eq!(outcome.delay, Duration::from_secs(1));
    assert!(!outcome.changed);
    drop(lock);

    let reopened = Shell::load_from(&path, &keys, None, Instant::now()).unwrap();
    assert_eq!(
        reopened.controller.as_ref().unwrap().get(id).unwrap().state,
        State::Done,
        "the animating completion was committed before the close"
    );
}

#[test]
fn load_from_opens_a_new_vault_and_refuses_a_second_owner() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let appearance = dir.path().join("appearance");
    std::fs::write(&appearance, "dark").unwrap();
    let keys = tally_store::StaticKeyProvider::none();

    let app = Shell::load_from(&path, &keys, Some(appearance.clone()), Instant::now()).unwrap();
    assert!(keys.stored().is_some(), "a new vault provisions its key");
    assert_eq!(app.mode, AppMode::List);
    assert_eq!(app.theme_mode, ThemeMode::Dark);
    assert_eq!(app.appearance_path.as_deref(), Some(appearance.as_path()));
    assert!(app.notice.is_none());
    assert!(app.template_notice.is_none());
    let controller = app.controller.as_ref().unwrap();
    assert_eq!(app.last_date, controller.today());
    assert_eq!(app.calendar.selected_date(), controller.today());
    assert!(
        !controller.blocks(controller.today()).is_empty()
            || matches!(
                controller.today().weekday(),
                Weekday::Saturday | Weekday::Sunday
            ),
        "startup materialises today's template"
    );

    let second = Shell::load_from(&path, &keys, None, Instant::now()).unwrap_err();
    assert_eq!(
        second.diagnostic,
        "Tally is already running for this database.\nSwitch to the running copy of Tally, or quit it with Command-Q before launching another copy. Do not delete the vault lock file."
    );

    // An existing vault whose key is gone is refused, never replaced.
    drop(app);
    let missing = Shell::load_from(
        &path,
        &tally_store::StaticKeyProvider::none(),
        None,
        Instant::now(),
    )
    .unwrap_err();
    assert!(
        missing
            .diagnostic
            .starts_with("The task database exists, but its key is missing from your keychain."),
        "{}",
        missing.diagnostic
    );
}

#[test]
fn set_theme_mode_saves_only_to_the_shell_preference_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = listed(stored_controller(&dir));
    app.set_theme_mode(ThemeMode::Light);
    assert_eq!(app.theme_mode, ThemeMode::Light);

    let path = dir.path().join("appearance");
    app.appearance_path = Some(path.clone());
    app.set_theme_mode(ThemeMode::Dark);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "dark");
}

#[test]
fn capture_from_the_composer_files_into_the_viewed_project_and_clears_the_notice() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = listed(stored_controller(&dir));
    let Change::ProjectCreated(work) = app
        .controller
        .as_mut()
        .unwrap()
        .dispatch(Command::CreateProject {
            name: "Work".into(),
        })
        .unwrap()
    else {
        unreachable!()
    };
    assert_eq!(app.composer_project(), None);
    app.view_model.view_filter = ViewFilter::Project(work);
    app.refresh_rows();
    assert_eq!(app.composer_project(), Some(work));
    app.notice = Some("undid: accept task".to_owned());

    app.capture_from_composer("draft roadmap").unwrap();

    assert!(app.notice.is_none(), "filing is a new mutation");
    let task = (*app.controller.as_ref().unwrap().inbox_queue()[0]).clone();
    assert_eq!(task.project_id, Some(work));
    assert_eq!(app.view_model.rows, [task.id]);

    let refused = app.capture_from_composer("   ");
    assert!(
        refused
            .as_ref()
            .is_err_and(|notice| notice.starts_with("could not capture the task: ")),
        "{refused:?}"
    );
}

#[test]
fn back_up_vault_posts_the_path_then_a_single_failure_prefix_and_ignores_repeats() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = listed(stored_controller(&dir));
    let backups = dir.path().join("Backups");

    assert!(!app.back_up_vault(Some(&backups), true));
    assert!(app.notice.is_none(), "a repeated press writes nothing");
    assert!(!backups.exists());

    assert!(app.back_up_vault(Some(&backups), false));
    let notice = app.notice.clone().unwrap();
    let path = PathBuf::from(notice.strip_prefix("backed up to ").unwrap());
    assert!(path.is_file(), "{notice}");
    assert_eq!(path.parent(), Some(backups.as_path()));

    let blocked = dir.path().join("blocked");
    std::fs::write(&blocked, b"not a folder").unwrap();
    assert!(app.back_up_vault(Some(&blocked), false));
    let notice = app.notice.clone().unwrap();
    assert!(notice.starts_with("could not back up: "), "{notice}");
    assert_eq!(notice.matches("could not back up").count(), 1, "{notice}");
}

#[test]
fn leaving_waiting_by_any_route_drops_its_refusal() {
    let day = date(2026, 11, 25);
    let (mut app, _dir, _) =
        waiting_app_with_start(MovableClock::at(day), day, AppMode::Waiting, true);
    {
        let controller = app.controller.as_mut().unwrap();
        controller.dispatch(Command::SetWipCap(1)).unwrap();
        let Change::Captured(blocker) = controller
            .dispatch(Command::Capture("blocker".into()))
            .unwrap()
        else {
            unreachable!()
        };
        controller.dispatch(Command::Start(blocker)).unwrap();
    }
    app.show_waiting();
    app.handle_waiting(WaitingKey::Resume);
    assert!(app.waiting.error().is_some());

    app.show_calendar();
    app.show_waiting();
    assert!(
        app.waiting.error().is_none(),
        "a fresh entry never reuses a refusal"
    );
}

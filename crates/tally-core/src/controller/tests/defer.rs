//! Deferring held work to the next working day.

use super::*;

#[test]
fn defer_with_a_full_today_materialises_tomorrow_and_plans_a_deep_task() {
    let today = date(2026, 11, 26); // Thursday
    let tomorrow = today.saturating_add(1_i32.day());
    let clock = SharedClock::at(today);
    clock.advance(ts_within(today, 18, 0), today);
    let full = block_on(today, 540, 660, BlockKind::Deep);
    let mut blocker = candidate_with_estimate("blocker", Kind::Deep, 120);
    blocker.plan(Some(full.id), Some(0), ts(1));
    let incoming = candidate_with_estimate("incoming", Kind::Deep, 120);
    let item = held_item(&incoming, ts_within(today, 17, 0), ts_within(today, 23, 0));
    let second = candidate_with_estimate("second", Kind::Deep, 30);
    let second_item = held_item(&second, ts_within(today, 17, 30), ts_within(today, 23, 0));
    let templates = vec![
        (
            Weekday::Thursday,
            crate::day::default_template(Weekday::Thursday),
        ),
        (
            Weekday::Friday,
            crate::day::default_template(Weekday::Friday),
        ),
    ];
    let mut c = controller_with_templates(
        vec![blocker, incoming.clone(), second.clone()],
        vec![full],
        vec![item.clone(), second_item.clone()],
        templates,
        clock,
    );

    assert_eq!(
        c.dispatch(Command::ResolveHeld {
            id: item.id,
            action: HeldResolution::Defer,
        })
        .unwrap(),
        Change::HeldResolved {
            id: item.id,
            notice: None,
        }
    );

    let blocks = c.blocks(tomorrow);
    assert_eq!(blocks.len(), 4, "tomorrow's template is materialised");
    assert_eq!(
        c.sink()
            .events()
            .iter()
            .filter(|event| event.kind == EventKind::BlockCreated)
            .count(),
        4,
        "one event per materialised block"
    );
    let morning = blocks
        .iter()
        .find(|block| (block.start_min, block.end_min) == (540, 660))
        .unwrap();
    let planned = c.get(incoming.id).unwrap();
    assert_eq!(planned.block_id, Some(morning.id));
    assert_eq!(planned.planned_order, Some(0));
    assert!(!c.held().iter().any(|held| held.id == item.id));

    // A second defer into the same morning must reuse the blocks rather
    // than materialise Friday a second time.
    c.dispatch(Command::ResolveHeld {
        id: second_item.id,
        action: HeldResolution::Defer,
    })
    .unwrap();

    assert_eq!(c.blocks(tomorrow).len(), 4);
    assert_eq!(
        c.sink()
            .events()
            .iter()
            .filter(|event| event.kind == EventKind::BlockCreated)
            .count(),
        4,
        "deferring again must not create duplicate blocks"
    );
    assert!(c.get(second.id).unwrap().block_id.is_some());
    assert_eq!(c.materialise_day(tomorrow).unwrap(), Vec::new());
    assert_eq!(c.blocks(tomorrow).len(), 4);
}

#[test]
fn defer_that_fits_today_does_not_materialise_tomorrow() {
    let today = date(2026, 11, 26);
    let tomorrow = today.saturating_add(1.day());
    let clock = SharedClock::at(today);
    clock.advance(ts_within(today, 9, 30), today);
    let block = block_on(today, 540, 660, BlockKind::Deep);
    let incoming = candidate_with_estimate("incoming", Kind::Deep, 30);
    let item = held_item(&incoming, ts_within(today, 9, 0), ts_within(today, 23, 0));
    let templates = vec![
        (
            Weekday::Thursday,
            crate::day::default_template(Weekday::Thursday),
        ),
        (
            Weekday::Friday,
            crate::day::default_template(Weekday::Friday),
        ),
    ];
    let mut c = controller_with_templates(
        vec![incoming.clone()],
        vec![block.clone()],
        vec![item.clone()],
        templates,
        clock,
    );

    c.dispatch(Command::ResolveHeld {
        id: item.id,
        action: HeldResolution::Defer,
    })
    .unwrap();

    assert_eq!(c.get(incoming.id).unwrap().block_id, Some(block.id));
    assert_eq!(c.blocks(tomorrow).len(), 0);
    assert!(
        c.sink()
            .events()
            .iter()
            .all(|event| event.kind != EventKind::BlockCreated),
        "tomorrow is only materialised when today has no fit"
    );
}

#[test]
fn defer_on_a_weekend_leaves_the_task_unplanned_with_a_notice() {
    let saturday = date(2026, 11, 28);
    let clock = SharedClock::at(saturday);
    clock.advance(ts_within(saturday, 10, 0), saturday);
    let incoming = candidate_with_estimate("incoming", Kind::Deep, 120);
    let item = held_item(
        &incoming,
        ts_within(saturday, 9, 0),
        ts_within(saturday, 23, 0),
    );
    let templates = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ]
    .into_iter()
    .map(|weekday| (weekday, crate::day::default_template(weekday)))
    .collect();
    let mut c = controller_with_templates(
        vec![incoming.clone()],
        Vec::new(),
        vec![item.clone()],
        templates,
        clock,
    );

    assert_eq!(
        c.dispatch(Command::ResolveHeld {
            id: item.id,
            action: HeldResolution::Defer,
        })
        .unwrap(),
        Change::HeldResolved {
            id: item.id,
            notice: Some("no compatible block today or tomorrow; left unplanned"),
        }
    );

    assert_eq!(c.get(incoming.id).unwrap().block_id, None);
    assert_eq!(c.held(), [] as [&HeldItem; 0]);
    assert_eq!(c.blocks(saturday.saturating_add(1_i32.day())).len(), 0);
    assert!(
        c.sink()
            .events()
            .iter()
            .all(|event| event.kind != EventKind::BlockCreated),
        "an empty weekend template creates no blocks"
    );
}

#[test]
fn defer_at_six_with_a_full_five_to_seven_block_uses_tomorrow_morning() {
    let today = date(2026, 11, 26);
    let tomorrow = today.saturating_add(1_i32.day());
    let clock = SharedClock::at(today);
    clock.advance(ts_within(today, 18, 0), today);
    let full = block_on(today, 17 * 60, 19 * 60, BlockKind::Deep);
    let mut blocker = candidate_with_estimate("blocker", Kind::Deep, 120);
    blocker.plan(Some(full.id), Some(0), ts(1));
    let incoming = candidate_with_estimate("incoming", Kind::Deep, 120);
    let item = held_item(&incoming, ts_within(today, 17, 30), ts_within(today, 23, 0));
    let templates = vec![
        (
            Weekday::Thursday,
            crate::day::default_template(Weekday::Thursday),
        ),
        (
            Weekday::Friday,
            crate::day::default_template(Weekday::Friday),
        ),
    ];
    let mut c = controller_with_templates(
        vec![blocker, incoming.clone()],
        vec![full],
        vec![item.clone()],
        templates,
        clock,
    );

    assert_eq!(
        c.dispatch(Command::ResolveHeld {
            id: item.id,
            action: HeldResolution::Defer,
        })
        .unwrap(),
        Change::HeldResolved {
            id: item.id,
            notice: None,
        }
    );

    let morning = c
        .blocks(tomorrow)
        .into_iter()
        .find(|block| (block.start_min, block.end_min) == (540, 660))
        .expect("tomorrow's morning deep block");
    assert_eq!(c.get(incoming.id).unwrap().block_id, Some(morning.id));
    assert_eq!(c.blocks(tomorrow).len(), 4);
    assert!(!c.held().iter().any(|held| held.id == item.id));
}

#[test]
fn defer_with_a_non_empty_no_fit_template_keeps_the_blocks_and_reports_a_notice() {
    let today = date(2026, 11, 26);
    let tomorrow = today.saturating_add(1_i32.day());
    let clock = SharedClock::at(today);
    clock.advance(ts_within(today, 18, 0), today);
    let full = block_on(today, 540, 660, BlockKind::Deep);
    let mut blocker = candidate_with_estimate("blocker", Kind::Deep, 120);
    blocker.plan(Some(full.id), Some(0), ts(1));
    let incoming = candidate_with_estimate("incoming", Kind::Deep, 120);
    let item = held_item(&incoming, ts_within(today, 17, 0), ts_within(today, 23, 0));
    let small_tomorrow = vec![crate::day::TemplateBlock {
        start_min: 540,
        end_min: 570,
        kind: BlockKind::Deep,
        flexibility: Flexibility::Committed,
        position: 0,
    }];
    let templates = vec![
        (
            Weekday::Thursday,
            crate::day::default_template(Weekday::Thursday),
        ),
        (Weekday::Friday, small_tomorrow),
    ];
    let mut c = controller_with_templates(
        vec![blocker, incoming.clone()],
        vec![full],
        vec![item.clone()],
        templates,
        clock,
    );

    assert_eq!(
        c.dispatch(Command::ResolveHeld {
            id: item.id,
            action: HeldResolution::Defer,
        })
        .unwrap(),
        Change::HeldResolved {
            id: item.id,
            notice: Some("no compatible block today or tomorrow; left unplanned"),
        }
    );

    assert_eq!(c.get(incoming.id).unwrap().block_id, None);
    assert_eq!(c.blocks(tomorrow).len(), 1, "the template still exists");
    assert!(!c.held().iter().any(|held| held.id == item.id));
    assert_eq!(
        c.sink()
            .events()
            .iter()
            .filter(|event| event.kind == EventKind::BlockCreated)
            .count(),
        1
    );
}

#[test]
fn defer_repairs_a_partially_materialised_tomorrow_after_a_block_failure() {
    let today = date(2026, 11, 26);
    let tomorrow = today.saturating_add(1_i32.day());
    let clock = SharedClock::at(today);
    clock.advance(ts_within(today, 18, 0), today);
    let full = block_on(today, 540, 660, BlockKind::Deep);
    let mut blocker = candidate_with_estimate("blocker", Kind::Deep, 120);
    blocker.plan(Some(full.id), Some(0), ts(1));
    let incoming = candidate_with_estimate("incoming", Kind::Deep, 120);
    let item = held_item(&incoming, ts_within(today, 17, 0), ts_within(today, 23, 0));
    let templates = vec![
        (
            Weekday::Thursday,
            crate::day::default_template(Weekday::Thursday),
        ),
        (
            Weekday::Friday,
            crate::day::default_template(Weekday::Friday),
        ),
    ];
    let mut c = controller_with_templates(
        vec![blocker, incoming.clone()],
        vec![full],
        vec![item.clone()],
        templates,
        clock,
    );

    // The first block commits, the second is rejected.
    c.sink_mut().fail_block_after(1);
    assert!(matches!(
        c.dispatch(Command::ResolveHeld {
            id: item.id,
            action: HeldResolution::Defer,
        }),
        Err(DomainError::Persistence(_))
    ));
    assert_eq!(c.blocks(tomorrow).len(), 1);
    assert_eq!(c.get(incoming.id).unwrap().block_id, None);
    assert_eq!(c.held().len(), 1);

    assert_eq!(
        c.dispatch(Command::ResolveHeld {
            id: item.id,
            action: HeldResolution::Defer,
        })
        .unwrap(),
        Change::HeldResolved {
            id: item.id,
            notice: None,
        }
    );

    let blocks = c.blocks(tomorrow);
    assert_eq!(blocks.len(), 4, "the retry completes the template");
    let morning = blocks
        .iter()
        .find(|block| (block.start_min, block.end_min) == (540, 660))
        .expect("tomorrow's morning deep block");
    assert_eq!(c.get(incoming.id).unwrap().block_id, Some(morning.id));
    assert_eq!(c.held().len(), 0);
}

#[test]
fn defer_undo_is_one_action_and_leaves_no_orphan_block_entries() {
    let today = date(2026, 11, 26);
    let tomorrow = today.saturating_add(1_i32.day());
    let clock = SharedClock::at(today);
    clock.advance(ts_within(today, 18, 0), today);
    let full = block_on(today, 540, 660, BlockKind::Deep);
    let mut blocker = candidate_with_estimate("blocker", Kind::Deep, 120);
    blocker.plan(Some(full.id), Some(0), ts(1));
    let incoming = candidate_with_estimate("incoming", Kind::Deep, 120);
    let item = held_item(&incoming, ts_within(today, 17, 0), ts_within(today, 23, 0));
    let templates = vec![
        (
            Weekday::Thursday,
            crate::day::default_template(Weekday::Thursday),
        ),
        (
            Weekday::Friday,
            crate::day::default_template(Weekday::Friday),
        ),
    ];
    let mut c = controller_with_templates(
        vec![blocker.clone(), incoming.clone()],
        vec![full],
        vec![item.clone()],
        templates,
        clock,
    );
    c.dispatch(Command::ResolveHeld {
        id: item.id,
        action: HeldResolution::Defer,
    })
    .unwrap();
    assert_eq!(c.blocks(tomorrow).len(), 4);

    // Materialising inside the defer is journal-suppressed: the whole user
    // action is one entry whose diff includes the blocks.
    assert_eq!(c.sink().journal().len(), 1);
    assert_eq!(c.sink().journal()[0].label, "resolve held item");
    assert_eq!(
        c.sink().journal()[0]
            .undo_ops
            .iter()
            .filter(|op| matches!(op, UndoOp::DeleteBlock(_)))
            .count(),
        4
    );

    let outcome = c.undo().unwrap();
    assert_eq!(outcome.label, "resolve held item");
    assert!(outcome.undone);
    let restored = c.get(incoming.id).unwrap();
    assert_eq!(restored.block_id, None);
    assert_eq!(restored.planned_order, None);
    assert_eq!(c.held().len(), 1);
    assert_eq!(c.held()[0].id, item.id);
    assert_eq!(c.blocks(tomorrow), [] as [&Block; 0]);
    assert_eq!(c.sink().blocks().len(), 1, "today's block stays");
    assert!(!c.can_undo(), "the defer was one undo unit");

    // A new command clears the undone entry; no create-block no-ops remain.
    c.dispatch(Command::Complete(blocker.id)).unwrap();
    let journal = c.sink().journal();
    assert_eq!(journal.len(), 1);
    assert!(journal.iter().all(|entry| !entry.undone));
    assert!(journal.iter().all(|entry| entry.label != "create block"));
    assert!(c.can_undo());
    assert!(!c.can_redo());
    assert_eq!(c.redo(), Err(DomainError::NothingToRedo));
}

#[test]
fn a_next_day_defer_undo_survives_a_restart() {
    let today = date(2026, 11, 26);
    let tomorrow = today.saturating_add(1_i32.day());
    let clock = SharedClock::at(today);
    clock.advance(ts_within(today, 18, 0), today);
    let full = block_on(today, 540, 660, BlockKind::Deep);
    let mut blocker = candidate_with_estimate("blocker", Kind::Deep, 120);
    blocker.plan(Some(full.id), Some(0), ts(1));
    let incoming = candidate_with_estimate("incoming", Kind::Deep, 120);
    let item = held_item(&incoming, ts_within(today, 17, 0), ts_within(today, 23, 0));
    let templates = vec![
        (
            Weekday::Thursday,
            crate::day::default_template(Weekday::Thursday),
        ),
        (
            Weekday::Friday,
            crate::day::default_template(Weekday::Friday),
        ),
    ];
    let mut c = controller_with_templates(
        vec![blocker, incoming.clone()],
        vec![full],
        vec![item.clone()],
        templates.clone(),
        clock,
    );
    c.dispatch(Command::ResolveHeld {
        id: item.id,
        action: HeldResolution::Defer,
    })
    .unwrap();

    let entries = c.sink().undo_entries(50);
    assert_eq!(entries.len(), 1);
    let planned = c.get(incoming.id).unwrap();
    let blocks = c.sink().blocks().to_vec();
    let sink = MemSink::seeded(Vec::new(), blocks.clone()).with_undo_entries(entries.clone());
    let restarted_clock = SharedClock::at(today);
    restarted_clock.advance(ts_within(today, 18, 0), today);
    let mut restarted = Controller::new(
        ControllerSeed {
            undo_entries: entries,
            templates,
            tasks: vec![planned],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks,
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        sink,
        Box::new(restarted_clock),
    );

    let outcome = restarted.undo().unwrap();
    assert_eq!(outcome.label, "resolve held item");
    assert_eq!(restarted.blocks(tomorrow), [] as [&Block; 0]);
    assert_eq!(restarted.get(incoming.id).unwrap().block_id, None);
    assert_eq!(restarted.held().len(), 1);
    assert_eq!(restarted.held()[0].id, item.id);
}

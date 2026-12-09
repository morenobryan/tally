//! Undo and redo across commands, restarts, and failures.

use super::*;

#[test]
fn automatic_expiry_records_no_journal_entry() {
    let today = date(2026, 11, 25);
    let clock = test_clock();
    let block = block_on(today, 540, 660, BlockKind::Deep);
    let task = candidate_with_estimate("expiring", Kind::Deep, 30);
    let item = held_item(&task, ts(1), ts(2));
    let sink =
        MemSink::seeded(vec![task.clone()], vec![block.clone()]).with_held(vec![item.clone()]);
    let mut c = Controller::new(
        ControllerSeed {
            tasks: vec![task.clone()],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: vec![block],
            held: vec![item.clone()],
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
            undo_entries: Vec::new(),
            templates: Vec::new(),
        },
        sink,
        Box::new(clock),
    );

    assert_eq!(c.expire_held(clock.now).unwrap(), vec![item.id]);
    assert_eq!(c.sink().journal(), [] as [UndoEntry; 0]);
    assert!(!c.can_undo());
    assert_eq!(c.held(), [] as [&HeldItem; 0]);
    assert!(c.get(task.id).unwrap().block_id.is_some());
}

#[test]
fn undoing_a_completion_restores_the_exact_task_and_one_event() {
    let mut task = active_candidate("finish the report", Priority::P2, Kind::Deep);
    task.due_on = Some(date(2026, 11, 26));
    task.deadline_on = Some(date(2026, 11, 27));
    task.notes = Some("exact fields matter".into());
    let before = task.clone();
    let id = task.id;
    let mut c = controller_with(vec![task], test_clock());
    c.dispatch(Command::Complete(id)).unwrap();
    let done = c.get(id).unwrap();
    assert_eq!(done.state, State::Done);
    let events_before_undo = c.sink().events().len();

    let outcome = c.undo().unwrap();
    assert_eq!(outcome.label, "complete task");
    assert!(outcome.undone);
    assert_eq!(c.get(id).unwrap(), before, "undo restores every field");
    assert_eq!(c.sink().stored(id).unwrap(), &before);
    assert!(!c.can_undo());
    assert!(c.can_redo());

    let events = c.sink().events();
    assert_eq!(events.len(), events_before_undo + 1, "one Undone event");
    assert_eq!(events.last().unwrap().kind, EventKind::Undone);
    assert_eq!(
        events.last().unwrap().after.as_ref().unwrap()["label"],
        "complete task"
    );

    let outcome = c.redo().unwrap();
    assert_eq!(outcome.label, "complete task");
    assert!(!outcome.undone);
    assert_eq!(
        c.get(id).unwrap(),
        done,
        "redo restores the post-command row"
    );
    assert_eq!(c.sink().stored(id).unwrap(), &done);
    assert!(c.can_undo());
    assert!(!c.can_redo());
    assert_eq!(
        c.sink().events().last().unwrap().kind,
        EventKind::Redone,
        "redo adds only its own event"
    );
}

#[test]
fn a_new_command_drops_the_redo_side() {
    let mut c = controller_with(vec![], test_clock());
    let id = capture_one(&mut c, "first");
    c.dispatch(Command::Complete(id)).unwrap();
    c.undo().unwrap();
    assert!(c.can_redo());

    capture_one(&mut c, "second");

    assert!(c.can_undo());
    assert!(!c.can_redo(), "a new command clears redo in memory");
    assert_eq!(c.redo(), Err(DomainError::NothingToRedo));
    assert!(
        c.sink().undo_entries(50).iter().all(|entry| !entry.undone),
        "the store's redo side is cleared too"
    );
}

#[test]
fn undoing_a_capture_removes_its_task_and_held_row_and_redo_restores_both() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 540, 660, BlockKind::Deep);
    let mut c = controller_with_blocks(Vec::new(), vec![block]);
    let id = capture_one(&mut c, "urgent request !p1");
    let captured = c.get(id).unwrap();
    let held = c
        .held()
        .first()
        .map(|item| (*item).clone())
        .expect("auto-hold created a row");

    let outcome = c.undo().unwrap();
    assert_eq!(outcome.label, "capture task");
    assert!(c.get(id).is_none());
    assert!(c.sink().stored(id).is_none());
    assert!(c.sink().held().is_empty(), "the held row is gone");
    assert_eq!(c.held().len(), 0);

    c.redo().unwrap();
    assert_eq!(c.get(id).unwrap(), captured);
    assert_eq!(c.sink().stored(id).unwrap(), &captured);
    assert_eq!(c.sink().held(), std::slice::from_ref(&held));
    assert_eq!(c.held(), vec![&held]);
}

#[test]
fn a_failed_journal_push_clears_the_stored_redo_side_across_restart() {
    let mut c = controller_with(vec![], test_clock());
    let first = capture_one(&mut c, "first");
    c.dispatch(Command::Complete(first)).unwrap();
    c.undo().unwrap();
    assert!(c.can_redo(), "the completion is on the redo side");

    c.sink_mut().fail_next_push_undo();
    let second = capture_one(&mut c, "second");
    assert!(c.get(second).is_some(), "the command still succeeded");
    assert!(!c.can_redo(), "memory drops the stale redo side");
    assert!(
        c.sink().undo_entries(50).iter().all(|entry| !entry.undone),
        "the store's redo rows are cleared too"
    );

    let tasks: Vec<Task> = [first, second]
        .into_iter()
        .filter_map(|id| c.get(id))
        .collect();
    let sink = c.into_sink();
    let journal = sink.undo_entries(50);
    let restarted = Controller::new(
        ControllerSeed {
            tasks,
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
            undo_entries: journal,
            templates: Vec::new(),
        },
        sink,
        Box::new(test_clock()),
    );
    assert!(
        !restarted.can_redo(),
        "a restart cannot redo a stale, unjournaled change"
    );
}

#[test]
fn three_undone_entries_redo_back_in_command_order() {
    let mut c = controller_with(vec![], test_clock());
    let first = capture_one(&mut c, "first");
    let first_captured = c.get(first).unwrap();
    let second = capture_one(&mut c, "second");
    let second_captured = c.get(second).unwrap();
    c.dispatch(Command::Complete(first)).unwrap();
    let first_done = c.get(first).unwrap();

    c.undo().unwrap();
    c.undo().unwrap();
    c.undo().unwrap();
    assert!(c.get(first).is_none());
    assert!(c.get(second).is_none());
    assert!(!c.can_undo());
    assert!(c.can_redo());

    c.redo().unwrap();
    assert_eq!(c.get(first).unwrap(), first_captured, "A is redone first");
    assert!(c.can_redo());
    c.redo().unwrap();
    assert_eq!(
        c.get(second).unwrap(),
        second_captured,
        "B is redone second"
    );
    assert!(c.can_redo());
    c.redo().unwrap();
    assert_eq!(c.get(first).unwrap(), first_done, "C is redone last");
    assert!(!c.can_redo());
    assert!(c.can_undo());
    assert_eq!(c.sink().stored(first).unwrap(), &first_done);
    assert_eq!(c.sink().stored(second).unwrap(), &second_captured);
}

#[test]
fn an_undo_sink_block_error_surfaces_as_persistence() {
    let mut c = controller_with(vec![], test_clock());
    let id = capture_one(&mut c, "keep the exact error");
    c.dispatch(Command::Complete(id)).unwrap();
    let done = c.get(id).unwrap();
    let events = c.sink().events().len();

    c.sink_mut().fail_next_undo_with(SinkError::BlockNotEmpty);
    assert_eq!(
        c.undo(),
        Err(DomainError::Persistence(SinkError::BlockNotEmpty)),
        "an undo never surfaces a command-level block error"
    );
    assert_eq!(c.get(id).unwrap(), done, "memory did not move");
    assert!(c.can_undo());
    assert!(!c.can_redo());
    assert_eq!(c.sink().events().len(), events, "no event was appended");
}

#[test]
fn undoing_a_drop_restores_the_task_and_its_held_row() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 540, 660, BlockKind::Deep);
    let mut c = controller_with_blocks(Vec::new(), vec![block]);
    let id = capture_one(&mut c, "urgent !p1");
    let captured = c.get(id).unwrap();
    let held = c.held()[0].clone();
    assert_eq!(held.task_id, id);
    c.dispatch(Command::Drop(id)).unwrap();
    let dropped = c.get(id).unwrap();
    assert_eq!(c.held(), [] as [&HeldItem; 0]);
    assert_eq!(c.sink().held(), [] as [HeldItem; 0]);

    c.undo().unwrap();
    assert_eq!(c.get(id).unwrap(), captured);
    assert_eq!(c.sink().stored(id).unwrap(), &captured);
    assert_eq!(c.held(), vec![&held]);
    assert_eq!(c.sink().held(), std::slice::from_ref(&held));

    c.redo().unwrap();
    assert_eq!(c.get(id).unwrap(), dropped);
    assert_eq!(c.sink().stored(id).unwrap(), &dropped);
    assert_eq!(c.held(), [] as [&HeldItem; 0]);
    assert_eq!(c.sink().held(), [] as [HeldItem; 0]);
}

#[test]
fn undoing_unplan_restores_the_exact_planned_row() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 540, 600, BlockKind::Deep);
    let mut task = active_candidate("planned", Priority::P1, Kind::Deep);
    task.plan(Some(block.id), Some(3), ts(7));
    let before = task.clone();
    let id = task.id;
    let mut c = controller_with_blocks(vec![task], vec![block]);

    c.dispatch(Command::UnplanTask(id)).unwrap();
    let unplanned = c.get(id).unwrap();
    assert_eq!(unplanned.block_id, None);
    assert_eq!(unplanned.planned_order, None);

    c.undo().unwrap();
    assert_eq!(c.get(id).unwrap(), before, "undo restores the plan exactly");
    assert_eq!(c.sink().stored(id).unwrap(), &before);

    c.redo().unwrap();
    assert_eq!(c.get(id).unwrap(), unplanned);
    assert_eq!(c.sink().stored(id).unwrap(), &unplanned);
}

#[test]
fn undoing_a_held_swap_restores_both_tasks_and_the_held_row() {
    let day = date(2026, 11, 25);
    let target = block_on(day, 540, 615, BlockKind::Deep);
    let mut low = active_candidate("low", Priority::P4, Kind::Deep);
    low.estimate_min = Some(45);
    low.plan(Some(target.id), Some(0), ts(1));
    let mut high = active_candidate("high", Priority::P3, Kind::Deep);
    high.estimate_min = Some(30);
    high.plan(Some(target.id), Some(1), ts(1));
    let mut incoming = active_candidate("incoming", Priority::P1, Kind::Deep);
    incoming.estimate_min = Some(60);
    let item = HeldItem {
        id: HeldId::new(),
        task_id: incoming.id,
        arrived_at: ts(1),
        // Later than the test clock, so undo's automatic expiry leaves the
        // restored held row in place for this test to observe.
        expires_at: ts_within(date(2026, 11, 25), 23, 0),
        proposed_action: ProposedAction::Swap,
        created_at: ts(1),
    };
    let before_low = low.clone();
    let before_high = high.clone();
    let before_incoming = incoming.clone();
    let tasks = vec![incoming, low, high];
    let sink = MemSink::seeded(tasks.clone(), vec![target.clone()]).with_held(vec![item.clone()]);
    let mut c = Controller::new(
        ControllerSeed {
            tasks,
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: vec![target.clone()],
            held: vec![item.clone()],
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
            undo_entries: Vec::new(),
            templates: Vec::new(),
        },
        sink,
        Box::new(test_clock()),
    );

    c.dispatch(Command::ResolveHeld {
        id: item.id,
        action: HeldResolution::Swap,
    })
    .unwrap();
    let after_low = c.get(before_low.id).unwrap();
    let after_high = c.get(before_high.id).unwrap();
    let after_incoming = c.get(before_incoming.id).unwrap();
    assert_eq!(after_low.block_id, None);
    assert_eq!(after_high.block_id, None);
    assert_eq!(after_incoming.block_id, Some(target.id));
    assert_eq!(c.held(), [] as [&HeldItem; 0]);

    c.undo().unwrap();
    assert_eq!(c.get(before_low.id).unwrap(), before_low);
    assert_eq!(c.get(before_high.id).unwrap(), before_high);
    assert_eq!(c.get(before_incoming.id).unwrap(), before_incoming);
    assert_eq!(c.sink().stored(before_low.id).unwrap(), &before_low);
    assert_eq!(c.sink().stored(before_high.id).unwrap(), &before_high);
    assert_eq!(
        c.sink().stored(before_incoming.id).unwrap(),
        &before_incoming
    );
    assert_eq!(c.held(), vec![&item]);
    assert_eq!(c.sink().held(), std::slice::from_ref(&item));

    c.redo().unwrap();
    assert_eq!(c.get(before_low.id).unwrap(), after_low);
    assert_eq!(c.get(before_high.id).unwrap(), after_high);
    assert_eq!(c.get(before_incoming.id).unwrap(), after_incoming);
    assert_eq!(c.held(), [] as [&HeldItem; 0]);
    assert_eq!(c.sink().held(), [] as [HeldItem; 0]);
}

#[test]
fn undoing_a_multi_block_reflow_restores_every_block_and_leaves_the_unmoved_one() {
    let day = date(2026, 11, 25);
    let committed = block_on(day, 600, 660, BlockKind::Deep);
    let first = flexible_block_on(day, 720, 780, BlockKind::Admin);
    let second = flexible_block_on(day, 900, 960, BlockKind::Reactive);
    let mut c = controller_with_blocks(
        Vec::new(),
        vec![committed.clone(), first.clone(), second.clone()],
    );

    c.dispatch(Command::ReflowDay(day)).unwrap();
    let moved_first = c.sink().block(first.id).unwrap().clone();
    let moved_second = c.sink().block(second.id).unwrap().clone();
    assert_ne!(moved_first, first, "the first flexible block moved");
    assert_ne!(moved_second, second, "the second flexible block moved");
    assert_eq!(c.sink().block(committed.id).unwrap(), &committed);

    c.undo().unwrap();
    assert_eq!(c.sink().block(first.id).unwrap(), &first);
    assert_eq!(c.sink().block(second.id).unwrap(), &second);
    assert_eq!(c.sink().block(committed.id).unwrap(), &committed);
    assert_eq!(
        c.blocks(day)
            .into_iter()
            .find(|block| block.id == first.id)
            .unwrap(),
        &first,
        "memory is restored too"
    );
    assert_eq!(
        c.blocks(day)
            .into_iter()
            .find(|block| block.id == second.id)
            .unwrap(),
        &second
    );

    c.redo().unwrap();
    assert_eq!(c.sink().block(first.id).unwrap(), &moved_first);
    assert_eq!(c.sink().block(second.id).unwrap(), &moved_second);
    assert_eq!(c.sink().block(committed.id).unwrap(), &committed);
}

#[test]
fn undoing_a_completion_that_reflows_the_template_restores_every_block() {
    let day = date(2026, 11, 25);
    let committed = block_on(day, 540, 660, BlockKind::Deep);
    let first = flexible_block_on(day, 660, 720, BlockKind::Reactive);
    let committed_late = block_on(day, 780, 900, BlockKind::Deep);
    let second = flexible_block_on(day, 900, 1020, BlockKind::Admin);
    let mut planned = candidate_with_estimate("planned", Kind::Deep, 30);
    planned.plan(Some(committed.id), Some(0), test_clock().now);
    let originals = vec![committed, first, committed_late, second];
    let mut c = controller_with_blocks(vec![planned.clone()], originals.clone());

    c.dispatch(Command::Complete(planned.id)).unwrap();
    let moved: Vec<(u16, u16)> = c
        .blocks(day)
        .iter()
        .map(|block| (block.start_min, block.end_min))
        .collect();
    assert!(
        moved.contains(&(420, 480)) && moved.contains(&(660, 780)),
        "the completion reflows both flexible blocks: {moved:?}"
    );

    // The restored order briefly names a slot the other block still
    // occupies; the batch may pass through it but must end non-overlapping.
    c.undo().unwrap();
    let restored: Vec<Block> = c.blocks(day).into_iter().cloned().collect();
    assert_eq!(restored, originals);
    for (index, block) in restored.iter().enumerate() {
        assert!(
            restored
                .iter()
                .skip(index.saturating_add(1))
                .all(|other| !blocks_overlap(block, other)),
            "the restored day has no overlap"
        );
    }
}

#[test]
fn undo_after_rollover_does_not_leave_a_task_in_a_past_block() {
    let day1 = date(2026, 11, 25);
    let day2 = date(2026, 11, 26);
    let block = block_on(day1, 540, 660, BlockKind::Deep);
    let mut task = active_candidate("planned", Priority::P2, Kind::Deep);
    task.plan(Some(block.id), Some(0), ts(1));
    let clock = SharedClock::at(day1);
    let sink = MemSink::seeded(vec![task.clone()], vec![block.clone()]);
    let mut c = Controller::new(
        ControllerSeed {
            tasks: vec![task.clone()],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: vec![block],
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
            undo_entries: Vec::new(),
            templates: Vec::new(),
        },
        sink,
        Box::new(clock.clone()),
    );
    c.dispatch(Command::SetPriority {
        id: task.id,
        priority: Priority::P3,
    })
    .unwrap();

    clock.advance(ts_within(day2, 9, 0), day2);
    assert_eq!(c.rollover(day2).unwrap(), vec![task.id]);
    assert_eq!(
        c.get(task.id).unwrap().block_id,
        None,
        "the rollover unplans it"
    );

    c.undo().unwrap();

    let restored = c.get(task.id).unwrap();
    assert_eq!(restored.priority, Priority::P2);
    assert_eq!(
        restored.block_id, None,
        "undo's normalisation must not leave the plan in a past block"
    );
    assert_eq!(c.sink().stored(task.id).unwrap().block_id, None);
}

#[test]
fn undo_after_held_expiry_does_not_leave_a_stale_held_row() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 780, 900, BlockKind::Deep);
    let task = active_candidate("urgent", Priority::P1, Kind::Deep);
    let item = held_item(&task, ts_within(day, 8, 0), ts_within(day, 10, 0));
    let clock = SharedClock::at(day);
    let sink =
        MemSink::seeded(vec![task.clone()], vec![block.clone()]).with_held(vec![item.clone()]);
    let mut c = Controller::new(
        ControllerSeed {
            tasks: vec![task.clone()],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: vec![block.clone()],
            held: vec![item.clone()],
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
            undo_entries: Vec::new(),
            templates: Vec::new(),
        },
        sink,
        Box::new(clock.clone()),
    );
    c.dispatch(Command::ResolveHeld {
        id: item.id,
        action: HeldResolution::Dismiss,
    })
    .unwrap();
    assert_eq!(c.held(), [] as [&HeldItem; 0]);

    // Undo runs after the row's expiry, so restoring it must not leave an
    // expired item in the lane.
    clock.advance(ts_within(day, 12, 0), day);
    c.undo().unwrap();

    assert_eq!(c.held(), [] as [&HeldItem; 0]);
    assert!(
        c.sink().held().is_empty(),
        "no stale held row survives the undo"
    );
    assert_eq!(
        c.get(task.id).unwrap().block_id,
        Some(block.id),
        "expiry defers the restored row into a live block"
    );
}

#[test]
fn a_successful_entity_command_clears_the_redo_side_without_a_journal_entry() {
    let mut c = empty_controller();
    let Change::Captured(id) = c.dispatch(Command::Capture("first".into())).unwrap() else {
        panic!("expected a capture");
    };
    c.dispatch(Command::Accept(id)).unwrap();
    c.undo().unwrap();
    assert!(c.can_redo());

    c.dispatch(Command::CreateProject {
        name: "Work".into(),
    })
    .unwrap();

    assert!(!c.can_redo(), "a successful entity command clears redo");
    assert!(matches!(c.redo(), Err(DomainError::NothingToRedo)));
    assert!(
        c.sink().journal().iter().all(|entry| !entry.undone),
        "the store's redo side is cleared too"
    );
}

#[test]
fn undoing_a_created_block_deletes_it_and_redo_restores_it() {
    let day = date(2026, 11, 25);
    let mut c = empty_controller();
    let Change::BlockCreated(id) = c
        .dispatch(Command::CreateBlock {
            date: day,
            start_min: 540,
            end_min: 600,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
            project: None,
            section: None,
        })
        .unwrap()
    else {
        panic!("expected a created block");
    };
    let created = c.sink().block(id).unwrap().clone();

    c.undo().unwrap();
    assert_eq!(c.blocks(day), [] as [&Block; 0]);
    assert!(c.sink().block(id).is_none());

    c.redo().unwrap();
    assert_eq!(c.blocks(day), vec![&created]);
    assert_eq!(c.sink().block(id).unwrap(), &created);
}

#[test]
fn undoing_a_block_move_restores_the_original_interval() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 540, 600, BlockKind::Deep);
    let mut c = controller_with_blocks(Vec::new(), vec![block.clone()]);

    c.dispatch(Command::MoveBlock {
        block: block.id,
        start_min: 600,
        end_min: 660,
    })
    .unwrap();
    let moved = c.sink().block(block.id).unwrap().clone();
    assert_eq!((moved.start_min, moved.end_min), (600, 660));

    c.undo().unwrap();
    assert_eq!(c.sink().block(block.id).unwrap(), &block);
    assert_eq!(
        (c.blocks(day)[0].start_min, c.blocks(day)[0].end_min),
        (540, 600)
    );

    c.redo().unwrap();
    assert_eq!(c.sink().block(block.id).unwrap(), &moved);
    assert_eq!(
        (c.blocks(day)[0].start_min, c.blocks(day)[0].end_min),
        (600, 660)
    );
}

#[test]
fn undoing_a_block_delete_recreates_the_same_block() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 540, 600, BlockKind::Deep);
    let mut c = controller_with_blocks(Vec::new(), vec![block.clone()]);

    c.dispatch(Command::DeleteBlock(block.id)).unwrap();
    assert_eq!(c.blocks(day), [] as [&Block; 0]);
    assert!(c.sink().block(block.id).is_none());

    c.undo().unwrap();
    assert_eq!(c.blocks(day), vec![&block], "same id and timestamps");
    assert_eq!(c.sink().block(block.id).unwrap(), &block);

    c.redo().unwrap();
    assert_eq!(c.blocks(day), [] as [&Block; 0]);
    assert!(c.sink().block(block.id).is_none());
}

#[test]
fn undoing_block_kind_and_flexibility_restores_prior_values() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 540, 600, BlockKind::Deep);
    let mut c = controller_with_blocks(Vec::new(), vec![block.clone()]);

    c.dispatch(Command::SetBlockKind {
        block: block.id,
        kind: BlockKind::Reactive,
    })
    .unwrap();
    let kind_changed = c.sink().block(block.id).unwrap().clone();
    assert_eq!(kind_changed.kind, BlockKind::Reactive);

    c.undo().unwrap();
    assert_eq!(c.sink().block(block.id).unwrap(), &block);
    c.redo().unwrap();
    assert_eq!(c.sink().block(block.id).unwrap(), &kind_changed);

    c.dispatch(Command::SetBlockFlexibility {
        block: block.id,
        flexibility: Flexibility::Flexible,
    })
    .unwrap();
    let flexibility_changed = c.sink().block(block.id).unwrap().clone();
    assert_eq!(flexibility_changed.flexibility, Flexibility::Flexible);

    c.undo().unwrap();
    assert_eq!(c.sink().block(block.id).unwrap(), &kind_changed);
    c.redo().unwrap();
    assert_eq!(c.sink().block(block.id).unwrap(), &flexibility_changed);
}

#[test]
fn undoing_a_hold_deletes_the_held_row_and_redo_restores_it() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 540, 660, BlockKind::Deep);
    let task = active_candidate("hold me", Priority::P4, Kind::Admin);
    let mut c = controller_with_blocks(vec![task.clone()], vec![block]);

    let Change::Held(held_id) = c.dispatch(Command::Hold(task.id)).unwrap() else {
        panic!("expected a held item");
    };
    let held = c.held()[0].clone();
    assert_eq!(held.id, held_id);
    assert_eq!(c.get(task.id).unwrap(), task, "holding changes no task");

    c.undo().unwrap();
    assert_eq!(c.held(), [] as [&HeldItem; 0]);
    assert_eq!(c.sink().held(), [] as [HeldItem; 0]);

    c.redo().unwrap();
    assert_eq!(c.held(), vec![&held]);
    assert_eq!(c.sink().held(), std::slice::from_ref(&held));
}

#[test]
fn entity_creation_records_no_undo_entry() {
    let mut c = empty_controller();
    let Change::ProjectCreated(project) = c
        .dispatch(Command::CreateProject {
            name: "Work".into(),
        })
        .unwrap()
    else {
        panic!("expected a project");
    };
    c.dispatch(Command::CreateSection {
        project,
        name: "Admin".into(),
    })
    .unwrap();
    c.dispatch(Command::CreatePerson {
        name: "Priya".into(),
        handle: Some("@priya".into()),
    })
    .unwrap();

    assert!(!c.can_undo());
    assert!(!c.can_redo());
    assert_eq!(c.sink().journal(), [] as [UndoEntry; 0]);
}

#[test]
fn template_returns_the_seeded_weekday_blocks() {
    let monday = crate::default_template(Weekday::Monday);
    let c = Controller::new(
        ControllerSeed {
            tasks: Vec::new(),
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
            undo_entries: Vec::new(),
            templates: vec![(Weekday::Monday, monday.clone())],
        },
        MemSink::default(),
        Box::new(test_clock()),
    );

    assert_eq!(c.template(Weekday::Monday), Some(monday.as_slice()));
    assert_eq!(c.template(Weekday::Tuesday), None);
}

#[test]
fn accepting_a_plan_of_three_tasks_undoes_and_redoes_in_one_action() {
    let day = date(2026, 11, 25);
    let deep = block_on(day, 540, 600, BlockKind::Deep);
    let admin = block_on(day, 660, 720, BlockKind::Admin);
    let first = active_candidate("first", Priority::P1, Kind::Deep);
    let second = active_candidate("second", Priority::P2, Kind::Deep);
    let third = active_candidate("third", Priority::P1, Kind::Admin);
    let before = [first.clone(), second.clone(), third.clone()];
    let mut c = controller_with_blocks(before.to_vec(), vec![admin.clone(), deep.clone()]);

    c.dispatch(Command::AcceptPlan { date: day }).unwrap();
    assert!(c.can_undo());
    assert!(!c.can_redo());
    let events_before_undo = c.sink().events().len();

    c.undo().unwrap();
    for task in &before {
        assert_eq!(c.get(task.id).unwrap(), *task, "one action restored all");
    }
    assert_eq!(c.sink().events().len(), events_before_undo + 1);

    c.redo().unwrap();
    assert_eq!(c.get(first.id).unwrap().block_id, Some(deep.id));
    assert_eq!(c.get(second.id).unwrap().block_id, Some(deep.id));
    assert_eq!(c.get(third.id).unwrap().block_id, Some(admin.id));
}

#[test]
fn redo_applies_the_oldest_undone_entry_first() {
    let day = date(2026, 11, 25);
    let mut c = controller_with_blocks(Vec::new(), Vec::new());
    let Change::BlockCreated(id) = c
        .dispatch(Command::CreateBlock {
            date: day,
            start_min: 540,
            end_min: 600,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
            project: None,
            section: None,
        })
        .unwrap()
    else {
        panic!("expected a created block");
    };
    c.dispatch(Command::MoveBlock {
        block: id,
        start_min: 600,
        end_min: 660,
    })
    .unwrap();
    assert_eq!(
        (c.blocks(day)[0].start_min, c.blocks(day)[0].end_min),
        (600, 660)
    );

    c.undo().unwrap();
    assert_eq!(
        (c.blocks(day)[0].start_min, c.blocks(day)[0].end_min),
        (540, 600),
        "the move is undone first"
    );
    assert!(c.can_redo());
    c.undo().unwrap();
    assert!(c.blocks(day).is_empty(), "the creation is undone second");
    assert!(!c.can_undo());
    assert!(c.can_redo());

    c.redo().unwrap();
    assert_eq!(
        (c.blocks(day)[0].start_min, c.blocks(day)[0].end_min),
        (540, 600),
        "the creation is redone first"
    );
    assert!(c.can_redo());
    c.redo().unwrap();
    assert_eq!(
        (c.blocks(day)[0].start_min, c.blocks(day)[0].end_min),
        (600, 660),
        "the move is redone last"
    );
    assert!(!c.can_redo());
}

#[test]
fn redo_replays_capture_then_complete_in_command_order() {
    let mut c = controller_with(vec![], test_clock());
    let id = capture_one(&mut c, "two levels");
    let captured = c.get(id).unwrap();
    c.dispatch(Command::Complete(id)).unwrap();
    let done = c.get(id).unwrap();

    c.undo().unwrap();
    c.undo().unwrap();
    assert!(c.get(id).is_none());
    assert!(c.can_redo());

    c.redo().unwrap();
    assert_eq!(c.get(id).unwrap(), captured, "capture is redone first");
    assert!(c.can_redo());
    c.redo().unwrap();
    assert_eq!(c.get(id).unwrap(), done, "completion is redone last");
    assert!(!c.can_redo());
}

#[test]
fn undoing_a_wip_cap_change_removes_a_row_that_did_not_exist() {
    let mut c = controller_with(vec![], test_clock());
    assert_eq!(c.wip().1, WipCap::default());
    c.dispatch(Command::SetWipCap(3)).unwrap();
    assert_eq!(c.wip().1.get(), 3);
    assert_eq!(c.sink().setting("wip_cap"), Some("3"));

    c.undo().unwrap();
    assert_eq!(c.wip().1, WipCap::default());
    assert_eq!(
        c.sink().setting("wip_cap"),
        None,
        "undo removes the row instead of writing the default"
    );

    c.redo().unwrap();
    assert_eq!(c.wip().1.get(), 3);
    assert_eq!(c.sink().setting("wip_cap"), Some("3"));
}

#[test]
fn undoing_a_wip_cap_change_restores_a_prior_stored_value() {
    let mut c = Controller::new(
        ControllerSeed {
            tasks: Vec::new(),
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::new(5).unwrap(),
            cap_persisted: true,
            calendar_prefs: CalendarPrefs::default(),
            undo_entries: Vec::new(),
            templates: Vec::new(),
        },
        MemSink::default(),
        Box::new(test_clock()),
    );

    c.dispatch(Command::SetWipCap(3)).unwrap();
    c.undo().unwrap();
    assert_eq!(c.wip().1.get(), 5);
    assert_eq!(c.sink().setting("wip_cap"), Some("5"));
}

#[test]
fn a_failed_journal_write_keeps_the_command_successful() {
    let mut c = controller_with(vec![], test_clock());
    c.sink_mut().fail_next_push_undo();

    let Change::Captured(id) = c
        .dispatch(Command::Capture("still durable".into()))
        .unwrap()
    else {
        panic!("expected the command to succeed");
    };
    let stored = c.sink().stored(id).unwrap();
    assert_eq!(stored.title, "still durable");
    assert_eq!(c.get(id).unwrap(), *stored);
    assert_eq!(c.sink().events().len(), 1, "the command event landed");
    assert!(!c.can_undo(), "no journal entry was recorded");
    assert_eq!(c.sink().undo_entries(1).len(), 0);
}

#[test]
fn a_partial_reflow_failure_records_the_blocks_that_moved() {
    let day = date(2026, 11, 25);
    let committed = block_on(day, 600, 660, BlockKind::Deep);
    let first = flexible_block_on(day, 720, 780, BlockKind::Admin);
    let second = flexible_block_on(day, 900, 960, BlockKind::Reactive);
    let mut c = controller_with_blocks(Vec::new(), vec![committed, first.clone(), second.clone()]);
    c.sink_mut().fail_block_after(1);

    assert!(matches!(
        c.dispatch(Command::ReflowDay(day)),
        Err(DomainError::Persistence(SinkError::Backend(_)))
    ));
    let first_after = c.sink().block(first.id).unwrap();
    assert_eq!(
        (first_after.start_min, first_after.end_min),
        (420, 480),
        "the first move is durable"
    );
    assert_eq!(
        (
            c.sink().block(second.id).unwrap().start_min,
            c.sink().block(second.id).unwrap().end_min
        ),
        (900, 960),
        "the failed second move did not land"
    );
    assert!(c.can_undo(), "the partial effect was journaled");

    c.undo().unwrap();
    let restored = c.sink().block(first.id).unwrap();
    assert_eq!((restored.start_min, restored.end_min), (720, 780));
}

#[test]
fn a_failed_undo_leaves_memory_and_the_journal_flag_untouched() {
    let mut c = controller_with(vec![], test_clock());
    let id = capture_one(&mut c, "keep me");
    c.dispatch(Command::Complete(id)).unwrap();
    let done = c.get(id).unwrap();
    let events = c.sink().events().len();
    c.sink_mut().fail_next_undo();

    assert!(matches!(
        c.undo(),
        Err(DomainError::Persistence(SinkError::Backend(_)))
    ));
    assert_eq!(c.get(id).unwrap(), done, "memory did not move");
    assert!(c.can_undo());
    assert!(!c.can_redo());
    assert_eq!(c.sink().events().len(), events, "no event was appended");
    assert!(
        c.sink()
            .undo_entries(1)
            .first()
            .is_some_and(|entry| !entry.undone),
        "the entry stays on the undo side"
    );

    // The injected failure is consumed, so the retry behaves normally.
    c.undo().unwrap();
    assert_ne!(c.get(id).unwrap(), done);
    assert!(c.can_redo());
}

#[test]
fn a_restart_seeds_the_journal_and_can_undo() {
    let mut c = controller_with(vec![], test_clock());
    let id = capture_one(&mut c, "survive restart");
    let before = c.get(id).unwrap();
    c.dispatch(Command::Complete(id)).unwrap();
    let done = c.get(id).unwrap();

    let sink = c.into_sink();
    let journal = sink.undo_entries(50);
    assert_eq!(journal.len(), 2, "capture and completion");
    let mut restarted = Controller::new(
        ControllerSeed {
            tasks: vec![done],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
            undo_entries: journal,
            templates: Vec::new(),
        },
        sink,
        Box::new(test_clock()),
    );
    assert!(restarted.can_undo());
    restarted.undo().unwrap();
    assert_eq!(restarted.get(id).unwrap(), before);
}

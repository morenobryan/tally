//! Accepting and placing plans, the proposal, and rollover.

use super::*;

#[test]
fn accept_plan_writes_block_and_order_for_every_item() {
    let day = date(2026, 11, 25);
    let deep = block_on(day, 540, 600, BlockKind::Deep);
    let admin = block_on(day, 660, 720, BlockKind::Admin);
    let first = active_candidate("first", Priority::P1, Kind::Deep);
    let second = active_candidate("second", Priority::P2, Kind::Deep);
    let third = active_candidate("third", Priority::P1, Kind::Admin);
    let mut c = controller_with_blocks(
        vec![first.clone(), second.clone(), third.clone()],
        vec![admin.clone(), deep.clone()],
    );

    assert_eq!(
        c.dispatch(Command::AcceptPlan { date: day }).unwrap(),
        Change::PlanAccepted(day)
    );

    let planned = c.get(first.id).unwrap();
    assert_eq!(planned.block_id, Some(deep.id));
    assert_eq!(planned.planned_order, Some(0));
    let planned = c.get(second.id).unwrap();
    assert_eq!(planned.block_id, Some(deep.id));
    assert_eq!(planned.planned_order, Some(1));
    let planned = c.get(third.id).unwrap();
    assert_eq!(planned.block_id, Some(admin.id));
    assert_eq!(planned.planned_order, Some(0));

    assert_eq!(c.sink().stored(first.id).unwrap().block_id, Some(deep.id));
    let events = c.sink().events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, EventKind::PlanAccepted);
    assert_eq!(events[0].task_id, None);
    assert_eq!(events[0].after.as_ref().unwrap()["date"], "2026-11-25");
    assert_eq!(
        events[0].after.as_ref().unwrap()["assignments"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn accept_plan_places_work_in_an_empty_block_instead_of_dropping_it() {
    let day = date(2026, 11, 25);
    let first_block = block_on(day, 540, 600, BlockKind::Deep);
    let empty_block = block_on(day, 660, 720, BlockKind::Deep);
    let mut planned = active_candidate("planned", Priority::P1, Kind::Deep);
    planned.estimate_min = Some(45);
    planned.block_id = Some(first_block.id);
    planned.planned_order = Some(0);
    let loose = active_candidate("loose", Priority::P1, Kind::Deep);
    let mut c = controller_with_blocks(
        vec![planned.clone(), loose.clone()],
        vec![first_block.clone(), empty_block.clone()],
    );

    let proposal = c.proposal(day);
    assert_eq!(proposal.blocks.len(), 2);
    assert_eq!(proposal.blocks[0].used_min, 45);
    assert_eq!(proposal.blocks[0].items.len(), 0);
    assert_eq!(proposal.blocks[1].items.len(), 1);
    assert_eq!(proposal.blocks[1].items[0].task_id, loose.id);
    assert_eq!(proposal.unplanned.len(), 0);

    assert_eq!(
        c.dispatch(Command::AcceptPlan { date: day }).unwrap(),
        Change::PlanAccepted(day)
    );
    assert_eq!(c.get(loose.id).unwrap().block_id, Some(empty_block.id));
    assert_eq!(c.get(loose.id).unwrap().planned_order, Some(0));
    assert_eq!(c.get(planned.id).unwrap().block_id, Some(first_block.id));
    assert_eq!(c.sink().events().len(), 1);
}

#[test]
fn a_proposal_item_that_no_longer_fits_is_stale() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 540, 600, BlockKind::Deep);
    let c = controller_with_blocks(Vec::new(), vec![block.clone()]);
    let stale = crate::planner::BlockProposal {
        block_id: block.id,
        items: vec![crate::planner::ProposalItem {
            task_id: TaskId::new(),
            minutes: 60,
            explanation: String::new(),
        }],
        used_min: 0,
        capacity_min: 30,
        oversized: Vec::new(),
    };

    assert_eq!(c.assignments_for(&stale), Err(DomainError::PlanStale));
}

#[test]
fn accept_plan_fills_only_the_remaining_room_and_never_reuses_a_slot() {
    let day = date(2026, 11, 25);
    let deep = block_on(day, 540, 600, BlockKind::Deep);
    let first = active_candidate("first", Priority::P1, Kind::Deep);
    let second = active_candidate("second", Priority::P2, Kind::Deep);
    let third = active_candidate("third", Priority::P3, Kind::Deep);
    let mut c = controller_with_blocks(
        vec![first.clone(), second.clone(), third.clone()],
        vec![deep],
    );
    c.dispatch(Command::AcceptPlan { date: day }).unwrap();
    assert_eq!(c.get(first.id).unwrap().planned_order, Some(0));
    assert_eq!(c.get(second.id).unwrap().planned_order, Some(1));
    assert_eq!(c.get(third.id).unwrap().block_id, None);
    let events = c.sink().events().len();

    assert_eq!(
        c.dispatch(Command::AcceptPlan { date: day }).unwrap(),
        Change::PlanAccepted(day)
    );
    assert_eq!(c.get(third.id).unwrap().block_id, None);
    assert_eq!(c.sink().events().len(), events);
}

#[test]
fn accept_plan_is_atomic_when_one_task_fails() {
    let day = date(2026, 11, 25);
    let deep = block_on(day, 540, 600, BlockKind::Deep);
    let first = active_candidate("first", Priority::P1, Kind::Deep);
    let second = active_candidate("second", Priority::P2, Kind::Deep);
    let mut c = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![first.clone(), second.clone()],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: vec![deep],
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        UpdateFails::default(),
        Box::new(test_clock()),
    );
    let proposal = c.proposal(day);

    let err = c.dispatch(Command::AcceptPlan { date: day });
    assert!(matches!(err, Err(DomainError::Persistence(_))));
    assert_eq!(c.get(first.id).unwrap().block_id, None);
    assert_eq!(c.get(second.id).unwrap().block_id, None);
    assert_eq!(c.sink().inner().events().len(), 0);
    assert_eq!(c.proposal(day), proposal);
}

#[test]
fn accepting_an_empty_proposal_writes_nothing() {
    let day = date(2026, 11, 25);
    let mut c = controller_with_blocks(Vec::new(), Vec::new());
    assert_eq!(
        c.dispatch(Command::AcceptPlan { date: day }).unwrap(),
        Change::PlanAccepted(day)
    );
    assert_eq!(c.sink().events().len(), 0);
}

#[test]
fn accept_block_plans_only_that_blocks_items() {
    let day = date(2026, 11, 25);
    let deep = block_on(day, 540, 600, BlockKind::Deep);
    let admin = block_on(day, 660, 720, BlockKind::Admin);
    let deep_task = active_candidate("deep", Priority::P1, Kind::Deep);
    let admin_task = active_candidate("admin", Priority::P1, Kind::Admin);
    let mut c = controller_with_blocks(
        vec![deep_task.clone(), admin_task.clone()],
        vec![deep.clone(), admin],
    );

    assert_eq!(
        c.dispatch(Command::AcceptBlock(deep.id)).unwrap(),
        Change::PlanAccepted(day)
    );
    assert_eq!(c.get(deep_task.id).unwrap().block_id, Some(deep.id));
    assert_eq!(c.get(admin_task.id).unwrap().block_id, None);
    assert_eq!(c.sink().events().len(), 1);
    assert_eq!(c.sink().events()[0].kind, EventKind::PlanAccepted);
}

#[test]
fn unplan_task_clears_the_plan_and_records_before_and_after() {
    let day = date(2026, 11, 25);
    let deep = block_on(day, 540, 600, BlockKind::Deep);
    let task = active_candidate("planned", Priority::P1, Kind::Deep);
    let mut c = controller_with_blocks(vec![task.clone()], vec![deep.clone()]);
    c.dispatch(Command::AcceptPlan { date: day }).unwrap();

    assert_eq!(
        c.dispatch(Command::UnplanTask(task.id)).unwrap(),
        Change::TaskPlanned(task.id)
    );
    let unplanned = c.get(task.id).unwrap();
    assert_eq!(unplanned.block_id, None);
    assert_eq!(unplanned.planned_order, None);
    let events = c.sink().events();
    let event = events.last().unwrap();
    assert_eq!(event.kind, EventKind::TaskPlanned);
    assert_eq!(
        event.before.as_ref().unwrap()["block_id"],
        deep.id.to_string()
    );
    assert_eq!(
        event.after.as_ref().unwrap()["block_id"],
        serde_json::Value::Null
    );
}

#[test]
fn place_task_puts_the_task_in_the_first_block_that_fits_and_undoes() {
    let day = date(2026, 11, 25);
    let reactive = block_on(day, 540, 600, BlockKind::Reactive);
    let full = block_on(day, 600, 630, BlockKind::Deep);
    let open = block_on(day, 660, 720, BlockKind::Deep);
    let planned = active_candidate("fills the block", Priority::P1, Kind::Deep);
    let task = active_candidate("place me", Priority::P3, Kind::Deep);
    let mut c = controller_with_blocks(
        vec![planned.clone(), task.clone()],
        vec![reactive, full.clone(), open.clone()],
    );
    c.dispatch(Command::AcceptBlock(full.id)).unwrap();
    assert_eq!(c.get(planned.id).unwrap().block_id, Some(full.id));
    assert_eq!(c.get(task.id).unwrap().block_id, None);

    assert_eq!(
        c.dispatch(Command::PlaceTask {
            task: task.id,
            date: day
        })
        .unwrap(),
        Change::TaskPlanned(task.id)
    );
    let placed = c.get(task.id).unwrap();
    assert_eq!(
        placed.block_id,
        Some(open.id),
        "skips the wrong kind and the full block"
    );
    assert_eq!(placed.planned_order, Some(0));

    let outcome = c.undo().unwrap();
    assert_eq!(outcome.label, "place task");
    assert_eq!(
        c.get(task.id).unwrap().block_id,
        None,
        "one undo reverses it"
    );
    assert_eq!(
        c.get(planned.id).unwrap().block_id,
        Some(full.id),
        "earlier work stays planned"
    );
    c.redo().unwrap();
    assert_eq!(c.get(task.id).unwrap().block_id, Some(open.id));
}

#[test]
fn place_task_with_no_room_refuses_and_records_nothing() {
    let day = date(2026, 11, 25);
    let reactive = block_on(day, 540, 600, BlockKind::Reactive);
    let task = active_candidate("deep work", Priority::P2, Kind::Deep);
    let mut c = controller_with_blocks(vec![task.clone()], vec![reactive]);
    let error = c
        .dispatch(Command::PlaceTask {
            task: task.id,
            date: day,
        })
        .unwrap_err();
    assert!(matches!(error, DomainError::NoRoom), "{error:?}");
    assert_eq!(c.get(task.id).unwrap().block_id, None);
    assert!(!c.can_undo(), "a refusal leaves the journal alone");
}

#[test]
fn place_task_uses_free_room_before_evicting_a_proposal() {
    let day = date(2026, 11, 25);
    let roomy = block_on(day, 600, 660, BlockKind::Deep);
    let proposed = active_candidate("proposed", Priority::P1, Kind::Deep);
    let task = active_candidate("place me", Priority::P4, Kind::Deep);
    let mut c = controller_with_blocks(vec![proposed.clone(), task.clone()], vec![roomy.clone()]);
    assert!(
        c.proposal(day).blocks[0]
            .items
            .iter()
            .any(|item| item.task_id == proposed.id)
    );
    c.dispatch(Command::PlaceTask {
        task: task.id,
        date: day,
    })
    .unwrap();
    assert_eq!(c.get(task.id).unwrap().block_id, Some(roomy.id));
    let proposal = c.proposal(day);
    assert!(
        proposal.blocks[0]
            .items
            .iter()
            .any(|item| item.task_id == proposed.id),
        "the proposal keeps its place"
    );
    assert_eq!(proposal.unplanned, []);
}

#[test]
fn place_task_evicts_only_when_nothing_has_free_room_and_undo_restores_it() {
    let day = date(2026, 11, 25);
    let tight = block_on(day, 600, 630, BlockKind::Deep);
    let proposed = active_candidate("proposed", Priority::P1, Kind::Deep);
    let task = active_candidate("place me", Priority::P4, Kind::Deep);
    let mut c = controller_with_blocks(vec![proposed.clone(), task.clone()], vec![tight.clone()]);
    assert_eq!(c.proposal(day).unplanned.len(), 1, "place me is left out");
    c.dispatch(Command::PlaceTask {
        task: task.id,
        date: day,
    })
    .unwrap();
    assert_eq!(c.get(task.id).unwrap().block_id, Some(tight.id));
    let after = c.proposal(day);
    assert!(
        after
            .unplanned
            .iter()
            .any(|item| item.task_id == proposed.id)
    );

    c.undo().unwrap();
    assert_eq!(c.get(task.id).unwrap().block_id, None);
    assert!(
        c.proposal(day).blocks[0]
            .items
            .iter()
            .any(|item| item.task_id == proposed.id),
        "the proposal returns"
    );
    c.redo().unwrap();
    assert_eq!(c.get(task.id).unwrap().block_id, Some(tight.id));
}

#[test]
fn place_task_rejects_finished_waiting_and_held_tasks_and_past_days() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 600, 660, BlockKind::Deep);
    let mut done = active_candidate("done", Priority::P2, Kind::Deep);
    done.state = State::Done;
    let mut waiting = active_candidate("waiting", Priority::P2, Kind::Deep);
    waiting.state = State::Waiting;
    let held = active_candidate("held", Priority::P2, Kind::Deep);
    let fine = active_candidate("fine", Priority::P2, Kind::Deep);
    let mut c = controller_with_blocks(
        vec![done.clone(), waiting.clone(), held.clone(), fine.clone()],
        vec![block],
    );
    c.dispatch(Command::Hold(held.id)).unwrap();
    for id in [done.id, waiting.id, held.id] {
        let error = c
            .dispatch(Command::PlaceTask {
                task: id,
                date: day,
            })
            .unwrap_err();
        assert!(matches!(error, DomainError::NotPlaceable), "{error:?}");
    }
    let error = c
        .dispatch(Command::PlaceTask {
            task: fine.id,
            date: date(2026, 11, 24),
        })
        .unwrap_err();
    assert!(matches!(error, DomainError::PlacePastDay), "{error:?}");
}

#[test]
fn plan_into_puts_the_task_in_the_chosen_block_moves_it_and_undoes() {
    let day = date(2026, 11, 25);
    let first = block_on(day, 600, 660, BlockKind::Deep);
    let second = flexible_block_on(date(2026, 11, 26), 540, 600, BlockKind::Admin);
    let task = active_candidate("plan me", Priority::P3, Kind::Deep);
    let mut c = controller_with_blocks(vec![task.clone()], vec![first.clone(), second.clone()]);

    c.dispatch(Command::PlanInto {
        task: task.id,
        block: first.id,
    })
    .unwrap();
    assert_eq!(c.get(task.id).unwrap().block_id, Some(first.id));
    assert_eq!(c.block_used_min(first.id), 30);

    // A flexible block of another kind takes it; it leaves the first.
    c.dispatch(Command::PlanInto {
        task: task.id,
        block: second.id,
    })
    .unwrap();
    assert_eq!(c.get(task.id).unwrap().block_id, Some(second.id));
    assert_eq!(c.block_used_min(first.id), 0);

    assert_eq!(c.undo().unwrap().label, "place task");
    assert_eq!(c.get(task.id).unwrap().block_id, Some(first.id));
    c.undo().unwrap();
    assert_eq!(c.get(task.id).unwrap().block_id, None);
}

#[test]
fn plan_into_accepts_an_inbox_task_in_one_undoable_write() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 600, 660, BlockKind::Deep);
    let mut task = active_candidate("from triage", Priority::P3, Kind::Deep);
    task.state = State::Inbox;
    task.activated_at = None;
    let mut c = controller_with_blocks(vec![task.clone()], vec![block.clone()]);

    c.dispatch(Command::PlanInto {
        task: task.id,
        block: block.id,
    })
    .unwrap();
    let planned = c.get(task.id).unwrap();
    assert_eq!(planned.state, State::Active);
    assert_eq!(planned.block_id, Some(block.id));
    assert_eq!(c.inbox_queue().len(), 0);

    c.undo().unwrap();
    let back = c.get(task.id).unwrap();
    assert_eq!(back.state, State::Inbox, "one undo reverses both");
    assert_eq!(back.block_id, None);
}

#[test]
fn plan_into_refuses_a_wrong_kind_a_full_block_a_past_day_and_held_work() {
    let day = date(2026, 11, 25);
    let reactive = block_on(day, 540, 600, BlockKind::Reactive);
    let small = block_on(day, 600, 630, BlockKind::Deep);
    let past = block_on(date(2026, 11, 24), 600, 660, BlockKind::Deep);
    let filler = active_candidate("filler", Priority::P1, Kind::Deep);
    let task = active_candidate("task", Priority::P3, Kind::Deep);
    let held = active_candidate("held", Priority::P2, Kind::Deep);
    let mut c = controller_with_blocks(
        vec![filler.clone(), task.clone(), held.clone()],
        vec![reactive.clone(), small.clone(), past.clone()],
    );
    c.dispatch(Command::PlanInto {
        task: filler.id,
        block: small.id,
    })
    .unwrap();
    c.dispatch(Command::Hold(held.id)).unwrap();
    let refusal = |c: &mut Controller<MemSink>, task, block| {
        c.dispatch(Command::PlanInto { task, block }).unwrap_err()
    };
    assert!(matches!(
        refusal(&mut c, task.id, reactive.id),
        DomainError::BlockWrongKind
    ));
    assert!(matches!(
        refusal(&mut c, task.id, small.id),
        DomainError::BlockFull
    ));
    assert!(matches!(
        refusal(&mut c, task.id, past.id),
        DomainError::PlacePastDay
    ));
    assert!(matches!(
        refusal(&mut c, held.id, small.id),
        DomainError::NotPlaceable
    ));
    assert_eq!(c.get(task.id).unwrap().block_id, None);
}

#[test]
fn place_task_on_a_future_day_ignores_the_clock() {
    let tomorrow = date(2026, 11, 26);
    let early = block_on(tomorrow, 420, 480, BlockKind::Deep);
    let task = active_candidate("later", Priority::P2, Kind::Deep);
    let mut c = controller_with_blocks(vec![task.clone()], vec![early.clone()]);
    c.dispatch(Command::PlaceTask {
        task: task.id,
        date: tomorrow,
    })
    .unwrap();
    assert_eq!(c.get(task.id).unwrap().block_id, Some(early.id));
}

#[test]
fn proposal_skips_inbox_waiting_planned_and_future_snoozed_tasks() {
    let day = date(2026, 11, 25);
    let active = active_candidate("active", Priority::P1, Kind::Deep);
    let mut inbox = active_candidate("inbox", Priority::P1, Kind::Deep);
    inbox.state = State::Inbox;
    let mut waiting = active_candidate("waiting", Priority::P1, Kind::Deep);
    waiting.state = State::Waiting;
    let mut planned = active_candidate("planned", Priority::P1, Kind::Deep);
    planned.block_id = Some(BlockId::new());
    planned.planned_order = Some(0);
    let mut snoozed = active_candidate("snoozed", Priority::P1, Kind::Deep);
    snoozed.snooze_until = Some(ts_within(date(2026, 11, 26), 9, 0));
    let c = controller_with_blocks(
        vec![active.clone(), inbox, waiting, planned, snoozed],
        vec![],
    );

    let proposal = c.proposal(day);
    assert_eq!(proposal.blocks.len(), 0);
    let unplanned: Vec<TaskId> = proposal.unplanned.iter().map(|item| item.task_id).collect();
    assert_eq!(unplanned, vec![active.id]);
}

#[test]
fn blocks_are_sorted_by_start_for_the_requested_date() {
    let day = date(2026, 11, 25);
    let evening = block_on(day, 900, 960, BlockKind::Deep);
    let morning = block_on(day, 540, 600, BlockKind::Deep);
    let other_day = block_on(date(2026, 11, 26), 540, 600, BlockKind::Deep);
    let c = controller_with_blocks(
        Vec::new(),
        vec![evening.clone(), other_day, morning.clone()],
    );

    let ids: Vec<BlockId> = c.blocks(day).iter().map(|block| block.id).collect();
    assert_eq!(ids, vec![morning.id, evening.id]);
}

#[test]
fn proposal_uses_the_last_block_date_for_project_starvation() {
    let day = date(2026, 11, 25);
    let project = ProjectId::new();
    let mut task = active_candidate("starved", Priority::P4, Kind::Deep);
    task.project_id = Some(project);
    let mut yesterday = block_on(date(2026, 11, 24), 540, 600, BlockKind::Deep);
    yesterday.project_id = Some(project);
    let c = controller_with_blocks(vec![task], vec![yesterday]);

    let proposal = c.proposal(day);
    assert_eq!(proposal.unplanned.len(), 1);
    assert!(
        proposal.unplanned[0]
            .explanation
            .contains("project idle for 1 day"),
        "unexpected explanation: {}",
        proposal.unplanned[0].explanation
    );
}

#[test]
fn rollover_clears_another_days_plan_and_reproposes_the_task() {
    let day1 = date(2026, 11, 25);
    let day2 = date(2026, 11, 26);
    let clock = SharedClock::at(day1);
    let block1 = block_on(day1, 540, 660, BlockKind::Admin);
    let block2 = block_on(day2, 540, 660, BlockKind::Admin);
    let mut carried = active_candidate("carried", Priority::P2, Kind::Admin);
    carried.plan(Some(block1.id), Some(0), ts(1));
    let sink = MemSink::seeded(vec![carried.clone()], vec![block1.clone(), block2.clone()]);
    let mut c = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![carried.clone()],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: vec![block1.clone(), block2],
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        sink,
        Box::new(clock.clone()),
    );
    clock.advance(ts_within(day2, 0, 1), day2);

    assert_eq!(c.rollover(day2), Ok(vec![carried.id]));

    let task = c.get(carried.id).unwrap();
    assert_eq!(task.block_id, None, "yesterday's block must be cleared");
    assert_eq!(task.planned_order, None);
    let proposal = c.proposal(day2);
    assert!(
        proposal
            .blocks
            .iter()
            .any(|block| block.items.iter().any(|item| item.task_id == carried.id)),
        "the carried task is proposed into today's block"
    );
    let events = c.sink().events();
    assert_eq!(events.len(), 1, "one TaskPlanned event per cleared task");
    assert_eq!(events[0].kind, EventKind::TaskPlanned);
    let before = events[0].before.as_ref().unwrap();
    assert_eq!(before["block_id"], block1.id.to_string());
    assert_eq!(before["planned_order"], 0);
    let after = events[0].after.as_ref().unwrap();
    assert_eq!(after["block_id"], serde_json::Value::Null);
    assert_eq!(after["planned_order"], serde_json::Value::Null);

    assert_eq!(c.rollover(day2), Ok(Vec::new()), "rollover is repeatable");
    assert_eq!(c.sink().events().len(), 1, "nothing stale means no writes");
}

#[test]
fn rollover_keeps_a_plan_made_for_tomorrow_until_its_date_arrives() {
    let today = date(2026, 11, 25);
    let tomorrow = today.saturating_add(1_i32.day());
    let clock = SharedClock::at(today);
    clock.advance(ts_within(today, 23, 0), today);
    let todays_block = block_on(today, 540, 660, BlockKind::Admin);
    let tomorrows_block = block_on(tomorrow, 540, 660, BlockKind::Admin);
    let mut yesterday_plan = active_candidate("yesterday", Priority::P2, Kind::Admin);
    yesterday_plan.plan(Some(todays_block.id), Some(0), ts(1));
    let mut tomorrow_plan = active_candidate("tomorrow", Priority::P2, Kind::Admin);
    tomorrow_plan.plan(Some(tomorrows_block.id), Some(0), ts(1));
    let mut ghost_plan = active_candidate("ghost", Priority::P2, Kind::Admin);
    ghost_plan.plan(Some(BlockId::new()), Some(0), ts(1));
    let mut c = controller_with_templates(
        vec![
            yesterday_plan.clone(),
            tomorrow_plan.clone(),
            ghost_plan.clone(),
        ],
        vec![todays_block, tomorrows_block.clone()],
        Vec::new(),
        Vec::new(),
        clock.clone(),
    );
    clock.advance(ts_within(tomorrow, 0, 1), tomorrow);

    let cleared = c.rollover(tomorrow).unwrap();
    assert_eq!(cleared.len(), 2);
    assert!(cleared.contains(&yesterday_plan.id));
    assert!(cleared.contains(&ghost_plan.id));

    assert_eq!(c.get(yesterday_plan.id).unwrap().block_id, None);
    assert_eq!(c.get(ghost_plan.id).unwrap().block_id, None);
    let kept = c.get(tomorrow_plan.id).unwrap();
    assert_eq!(kept.block_id, Some(tomorrows_block.id));
    assert_eq!(kept.planned_order, Some(0));
    assert_eq!(c.sink().events().len(), 2, "only stale plans moved");
    assert_eq!(
        c.rollover(tomorrow),
        Ok(Vec::new()),
        "the kept plan is not stale on its own date"
    );
}

#[test]
fn a_p1_task_carried_across_the_rollover_can_enter_the_held_lane() {
    let day1 = date(2026, 11, 25);
    let day2 = date(2026, 11, 26);
    let clock = SharedClock::at(day1);
    let block1 = block_on(day1, 540, 660, BlockKind::Admin);
    let block2 = block_on(day2, 540, 660, BlockKind::Admin);
    let mut urgent = active_candidate("urgent", Priority::P1, Kind::Admin);
    urgent.plan(Some(block1.id), Some(0), ts(1));
    let sink = MemSink::seeded(vec![urgent.clone()], vec![block1.clone(), block2.clone()]);
    let mut c = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![urgent.clone()],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: vec![block1, block2],
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        sink,
        Box::new(clock.clone()),
    );
    clock.advance(ts_within(day2, 0, 1), day2);

    assert_eq!(
        c.dispatch(Command::Hold(urgent.id)),
        Err(DomainError::NotUrgent)
    );
    c.rollover(day2).unwrap();
    assert!(matches!(
        c.dispatch(Command::Hold(urgent.id)),
        Ok(Change::Held(_))
    ));
    assert_eq!(c.held().len(), 1);
}

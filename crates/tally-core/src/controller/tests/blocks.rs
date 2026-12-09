//! Blocks and templates: create, move, edit, delete, and materialise.

use super::*;

#[test]
fn blocks_between_is_one_ordered_range() {
    let day = date(2026, 11, 25);
    let next = date(2026, 11, 26);
    let late = block_on(day, 780, 840, BlockKind::Deep);
    let early = block_on(day, 540, 600, BlockKind::Deep);
    let tomorrow = block_on(next, 540, 600, BlockKind::Admin);
    let outside = block_on(date(2026, 11, 30), 540, 600, BlockKind::Deep);
    let c = controller_with_blocks(
        Vec::new(),
        vec![outside, tomorrow.clone(), late.clone(), early.clone()],
    );

    let ids: Vec<_> = c.blocks_between(day, next).iter().map(|b| b.id).collect();
    assert_eq!(ids, [early.id, late.id, tomorrow.id]);
    assert_eq!(c.blocks_between(day, day).len(), 2);
    assert_eq!(c.blocks_between(next, day).len(), 0);
}

#[test]
fn deleting_a_block_with_tasks_is_refused() {
    let day = date(2026, 11, 25);
    let deep = block_on(day, 540, 600, BlockKind::Deep);
    let task = active_candidate("planned", Priority::P1, Kind::Deep);
    let mut c = controller_with_blocks(vec![task], vec![deep.clone()]);
    c.dispatch(Command::AcceptPlan { date: day }).unwrap();
    let events = c.sink().events().len();

    assert_eq!(
        c.dispatch(Command::DeleteBlock(deep.id)),
        Err(DomainError::BlockNotEmpty)
    );
    assert_eq!(c.blocks(day).len(), 1);
    assert_eq!(c.sink().events().len(), events);
}

#[test]
fn create_block_persists_and_rejects_invalid_or_overlapping_times() {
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
        unreachable!()
    };
    assert_eq!(c.blocks(day).len(), 1);
    assert_eq!(c.blocks(day)[0].id, id);
    assert_eq!(c.sink().block(id).unwrap().start_min, 540);
    assert_eq!(c.sink().events()[0].kind, EventKind::BlockCreated);

    assert_eq!(
        c.dispatch(Command::CreateBlock {
            date: day,
            start_min: 600,
            end_min: 600,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
            project: None,
            section: None,
        }),
        Err(DomainError::InvalidBlockTime)
    );
    assert_eq!(
        c.dispatch(Command::CreateBlock {
            date: day,
            start_min: 570,
            end_min: 630,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
            project: None,
            section: None,
        }),
        Err(DomainError::BlocksOverlap)
    );
    assert_eq!(c.blocks(day).len(), 1);
    assert_eq!(c.sink().events().len(), 1);
}

#[test]
fn move_block_persists_and_rejects_invalid_or_overlapping_times() {
    let day = date(2026, 11, 25);
    let morning = block_on(day, 540, 600, BlockKind::Deep);
    let evening = block_on(day, 900, 960, BlockKind::Deep);
    let mut c = controller_with_blocks(Vec::new(), vec![morning.clone(), evening]);
    assert_eq!(
        c.dispatch(Command::MoveBlock {
            block: morning.id,
            start_min: 600,
            end_min: 660,
        })
        .unwrap(),
        Change::BlockMoved(morning.id)
    );
    let moved = c.blocks(day);
    assert_eq!((moved[0].start_min, moved[0].end_min), (600, 660));
    assert_eq!(
        c.sink().block(morning.id).map(|block| block.start_min),
        Some(600)
    );
    assert_eq!(
        c.sink().events().last().unwrap().kind,
        EventKind::BlockMoved
    );

    let events = c.sink().events().len();
    assert_eq!(
        c.dispatch(Command::MoveBlock {
            block: morning.id,
            start_min: 0,
            end_min: 1441,
        }),
        Err(DomainError::InvalidBlockTime)
    );
    assert_eq!(
        c.dispatch(Command::MoveBlock {
            block: morning.id,
            start_min: 900,
            end_min: 960,
        }),
        Err(DomainError::BlocksOverlap)
    );
    let unchanged = c.blocks(day);
    assert_eq!((unchanged[0].start_min, unchanged[0].end_min), (600, 660));
    assert_eq!(c.sink().events().len(), events);
}

#[test]
fn move_block_cannot_shrink_below_planned_minutes() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 540, 600, BlockKind::Deep);
    let mut planned = active_candidate("planned", Priority::P1, Kind::Deep);
    planned.estimate_min = Some(45);
    planned.block_id = Some(block.id);
    planned.planned_order = Some(0);
    let mut c = controller_with_blocks(vec![planned], vec![block.clone()]);
    let events = c.sink().events().len();

    assert_eq!(
        c.dispatch(Command::MoveBlock {
            block: block.id,
            start_min: 540,
            end_min: 570,
        }),
        Err(DomainError::BlockTooSmall)
    );
    let unchanged = c.blocks(day);
    assert_eq!((unchanged[0].start_min, unchanged[0].end_min), (540, 600));
    assert_eq!(c.sink().events().len(), events);

    assert_eq!(
        c.dispatch(Command::MoveBlock {
            block: block.id,
            start_min: 600,
            end_min: 660,
        })
        .unwrap(),
        Change::BlockMoved(block.id)
    );
}

#[test]
fn completing_a_planned_task_clears_its_block_and_frees_the_minutes() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 540, 600, BlockKind::Deep);
    let mut planned = active_candidate("planned", Priority::P1, Kind::Deep);
    planned.estimate_min = Some(45);
    planned.block_id = Some(block.id);
    planned.planned_order = Some(0);
    let loose = active_candidate("loose", Priority::P2, Kind::Deep);
    let mut c = controller_with_blocks(vec![planned.clone(), loose.clone()], vec![block.clone()]);
    assert_eq!(c.proposal(day).blocks[0].used_min, 45);

    c.dispatch(Command::Complete(planned.id)).unwrap();

    let done = c.get(planned.id).unwrap();
    assert_eq!(done.state, State::Done);
    assert_eq!(done.block_id, None);
    assert_eq!(done.planned_order, None);
    let event = c.sink().events().last().unwrap();
    assert_eq!(event.kind, EventKind::Completed);
    assert_eq!(
        event.before.as_ref().unwrap()["block_id"],
        block.id.to_string()
    );
    assert_eq!(
        event.after.as_ref().unwrap()["block_id"],
        serde_json::Value::Null
    );

    let proposal = c.proposal(day);
    assert_eq!(proposal.blocks[0].used_min, 30);
    assert_eq!(proposal.blocks[0].items[0].task_id, loose.id);
    assert_eq!(
        c.dispatch(Command::MoveBlock {
            block: block.id,
            start_min: 540,
            end_min: 570,
        })
        .unwrap(),
        Change::BlockMoved(block.id)
    );
}

#[test]
fn day_reads_delegate_to_the_index_and_clock() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 540, 660, BlockKind::Deep);

    let mut planned = active_candidate("planned", Priority::P2, Kind::Deep);
    planned.block_id = Some(block.id);
    planned.planned_order = Some(0);
    let loose = active_candidate("loose", Priority::P1, Kind::Deep);

    let mut snoozed = active_candidate("snoozed", Priority::P1, Kind::Deep);
    snoozed
        .snooze(test_clock().now, ts_within(date(2026, 11, 26), 9, 0))
        .unwrap();

    let c = controller_with_blocks(
        vec![planned.clone(), loose.clone(), snoozed],
        vec![block.clone()],
    );

    let ids: Vec<_> = c
        .tasks_in_block(block.id)
        .iter()
        .map(|task| task.id)
        .collect();
    assert_eq!(ids, [planned.id]);

    let ids: Vec<_> = c.unscheduled_active().iter().map(|task| task.id).collect();
    assert_eq!(ids, [loose.id]);
}

#[test]
fn dropping_a_planned_task_clears_its_block_and_frees_the_minutes() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 540, 600, BlockKind::Deep);
    let mut planned = active_candidate("planned", Priority::P1, Kind::Deep);
    planned.estimate_min = Some(45);
    planned.block_id = Some(block.id);
    planned.planned_order = Some(0);
    let loose = active_candidate("loose", Priority::P2, Kind::Deep);
    let mut c = controller_with_blocks(vec![planned.clone(), loose.clone()], vec![block.clone()]);

    c.dispatch(Command::Drop(planned.id)).unwrap();

    let dropped = c.get(planned.id).unwrap();
    assert_eq!(dropped.state, State::Dropped);
    assert_eq!(dropped.block_id, None);
    assert_eq!(dropped.planned_order, None);
    let event = c.sink().events().last().unwrap();
    assert_eq!(event.kind, EventKind::Dropped);
    assert_eq!(
        event.before.as_ref().unwrap()["block_id"],
        block.id.to_string()
    );
    assert_eq!(
        event.after.as_ref().unwrap()["block_id"],
        serde_json::Value::Null
    );

    let proposal = c.proposal(day);
    assert_eq!(proposal.blocks[0].used_min, 30);
    assert_eq!(proposal.blocks[0].items[0].task_id, loose.id);
    assert_eq!(
        c.dispatch(Command::MoveBlock {
            block: block.id,
            start_min: 540,
            end_min: 570,
        })
        .unwrap(),
        Change::BlockMoved(block.id)
    );
}

#[test]
fn delete_block_removes_an_empty_block_and_reports_unknown_ones() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 540, 600, BlockKind::Deep);
    let mut c = controller_with_blocks(Vec::new(), vec![block.clone()]);
    assert_eq!(
        c.dispatch(Command::DeleteBlock(block.id)).unwrap(),
        Change::BlockDeleted(block.id)
    );
    assert_eq!(c.blocks(day).len(), 0);
    assert!(c.sink().block(block.id).is_none());
    assert_eq!(
        c.sink().events().last().unwrap().kind,
        EventKind::BlockDeleted
    );

    let ghost = BlockId::new();
    assert_eq!(
        c.dispatch(Command::DeleteBlock(ghost)),
        Err(DomainError::BlockNotFound(ghost))
    );
    assert_eq!(
        c.dispatch(Command::MoveBlock {
            block: ghost,
            start_min: 540,
            end_min: 600,
        }),
        Err(DomainError::BlockNotFound(ghost))
    );
    assert_eq!(
        c.dispatch(Command::AcceptBlock(ghost)),
        Err(DomainError::BlockNotFound(ghost))
    );
}

#[test]
fn set_block_kind_and_flexibility_persist_and_log_before_and_after() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 540, 600, BlockKind::Deep);
    let mut c = controller_with_blocks(Vec::new(), vec![block.clone()]);

    assert_eq!(
        c.dispatch(Command::SetBlockKind {
            block: block.id,
            kind: BlockKind::Reactive,
        })
        .unwrap(),
        Change::BlockChanged(block.id)
    );
    let changed = c.blocks(day)[0];
    assert_eq!(changed.kind, BlockKind::Reactive);
    assert_eq!(c.sink().block(block.id).unwrap().kind, BlockKind::Reactive);
    let event = c.sink().events().last().unwrap();
    assert_eq!(event.kind, EventKind::BlockChanged);
    assert_eq!(event.before.as_ref().unwrap()["kind"], "deep");
    assert_eq!(event.after.as_ref().unwrap()["kind"], "reactive");

    assert_eq!(
        c.dispatch(Command::SetBlockFlexibility {
            block: block.id,
            flexibility: Flexibility::Flexible,
        })
        .unwrap(),
        Change::BlockChanged(block.id)
    );
    let changed = c.blocks(day)[0];
    assert_eq!(changed.flexibility, Flexibility::Flexible);
    assert_eq!(
        c.sink().block(block.id).unwrap().flexibility,
        Flexibility::Flexible
    );
    let event = c.sink().events().last().unwrap();
    assert_eq!(event.kind, EventKind::BlockChanged);
    assert_eq!(event.before.as_ref().unwrap()["flexibility"], "committed");
    assert_eq!(event.after.as_ref().unwrap()["flexibility"], "flexible");

    let ghost = BlockId::new();
    assert_eq!(
        c.dispatch(Command::SetBlockKind {
            block: ghost,
            kind: BlockKind::Admin,
        }),
        Err(DomainError::BlockNotFound(ghost))
    );
    assert_eq!(
        c.dispatch(Command::SetBlockFlexibility {
            block: ghost,
            flexibility: Flexibility::Flexible,
        }),
        Err(DomainError::BlockNotFound(ghost))
    );
}

#[test]
fn changing_kind_is_refused_when_planned_work_would_no_longer_fit() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 540, 600, BlockKind::Deep);
    let mut task = active_candidate("deep planned", Priority::P3, Kind::Deep);
    task.block_id = Some(block.id);
    task.planned_order = Some(0);
    let task_id = task.id;
    let mut c = controller_with_blocks(vec![task], vec![block.clone()]);
    let events_before = c.sink().events().len();

    assert_eq!(
        c.dispatch(Command::SetBlockKind {
            block: block.id,
            kind: BlockKind::Reactive,
        }),
        Err(DomainError::BlockKindMismatch)
    );
    assert_eq!(c.blocks(day)[0].kind, BlockKind::Deep);
    assert_eq!(c.sink().events().len(), events_before);

    assert_eq!(
        c.dispatch(Command::SetBlockFlexibility {
            block: block.id,
            flexibility: Flexibility::Flexible,
        })
        .unwrap(),
        Change::BlockChanged(block.id)
    );
    assert_eq!(
        c.dispatch(Command::SetBlockKind {
            block: block.id,
            kind: BlockKind::Reactive,
        })
        .unwrap(),
        Change::BlockChanged(block.id)
    );
    assert_eq!(c.blocks(day)[0].kind, BlockKind::Reactive);
    assert_eq!(c.get(task_id).unwrap().block_id, Some(block.id));
}

#[test]
fn a_no_op_block_change_writes_no_event() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 540, 600, BlockKind::Deep);
    let mut c = controller_with_blocks(Vec::new(), vec![block.clone()]);

    assert_eq!(
        c.dispatch(Command::SetBlockKind {
            block: block.id,
            kind: BlockKind::Deep,
        })
        .unwrap(),
        Change::BlockChanged(block.id)
    );

    assert_eq!(c.sink().events().len(), 0);
}

#[test]
fn committing_a_planned_block_leaves_its_tasks_and_reflow_alone() {
    let day = date(2026, 11, 25);
    let block = flexible_block_on(day, 900, 960, BlockKind::Admin);
    let mut task = active_candidate("planned", Priority::P3, Kind::Admin);
    task.block_id = Some(block.id);
    task.planned_order = Some(0);
    let mut c = controller_with_blocks(vec![task.clone()], vec![block.clone()]);

    c.dispatch(Command::SetBlockFlexibility {
        block: block.id,
        flexibility: Flexibility::Committed,
    })
    .unwrap();
    assert_eq!(c.reflow_day(day).unwrap(), Vec::new());

    let after = c.blocks(day)[0];
    assert_eq!((after.start_min, after.end_min), (900, 960));
    assert_eq!(after.flexibility, Flexibility::Committed);
    assert_eq!(c.get(task.id).unwrap().block_id, Some(block.id));
}

#[test]
fn materialise_template_creates_one_event_per_block_and_skips_an_occupied_date() {
    let day = date(2026, 11, 25);
    let template = crate::day::default_template(jiff::civil::Weekday::Wednesday);
    let mut c = empty_controller();

    let created = c.materialise_template(day, &template).unwrap();

    assert_eq!(created.len(), 4);
    let blocks = c.blocks(day);
    assert_eq!(blocks.len(), 4);
    let kinds: Vec<(u16, u16, BlockKind, Flexibility)> = blocks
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
        kinds,
        vec![
            (540, 660, BlockKind::Deep, Flexibility::Committed),
            (660, 720, BlockKind::Reactive, Flexibility::Flexible),
            (780, 900, BlockKind::Deep, Flexibility::Committed),
            (900, 1020, BlockKind::Admin, Flexibility::Flexible),
        ]
    );
    assert_eq!(
        c.sink()
            .events()
            .iter()
            .map(|event| event.kind)
            .collect::<Vec<_>>(),
        vec![EventKind::BlockCreated; 4]
    );

    assert_eq!(c.materialise_template(day, &template).unwrap(), Vec::new());
    assert_eq!(c.blocks(day).len(), 4);
    assert_eq!(c.sink().events().len(), 4, "reopening must not duplicate");

    let weekend = crate::day::default_template(jiff::civil::Weekday::Saturday);
    assert_eq!(
        c.materialise_template(date(2026, 11, 28), &weekend),
        Ok(Vec::new())
    );
    assert_eq!(c.blocks(date(2026, 11, 28)).len(), 0);
    assert_eq!(c.sink().events().len(), 4);
}

#[test]
fn materialise_template_keeps_the_blocks_created_before_a_failure() {
    let day = date(2026, 11, 25);
    let template = [
        crate::day::TemplateBlock {
            start_min: 540,
            end_min: 660,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
            position: 0,
        },
        crate::day::TemplateBlock {
            start_min: 600,
            end_min: 660,
            kind: BlockKind::Admin,
            flexibility: Flexibility::Flexible,
            position: 1,
        },
    ];
    let mut c = empty_controller();

    assert_eq!(
        c.materialise_template(day, &template),
        Err(DomainError::BlocksOverlap)
    );

    let blocks = c.blocks(day);
    assert_eq!(blocks.len(), 1, "the first block is independent and stays");
    assert_eq!((blocks[0].start_min, blocks[0].end_min), (540, 660));
    assert_eq!(c.sink().blocks().len(), 1);
    assert_eq!(
        c.sink().events().last().unwrap().kind,
        EventKind::BlockCreated
    );
}

#[test]
fn edit_block_changes_times_kind_and_flexibility_in_one_undo_step() {
    let day = date(2026, 11, 25);
    let morning = block_on(day, 540, 660, BlockKind::Deep);
    let lunch = block_on(day, 720, 780, BlockKind::Admin);
    let mut c = controller_with_blocks(Vec::new(), vec![morning.clone(), lunch]);
    let events = c.sink().events().len();
    c.dispatch(Command::EditBlock {
        block: morning.id,
        start_min: 510,
        end_min: 690,
        kind: BlockKind::Reactive,
        flexibility: Flexibility::Flexible,
    })
    .unwrap();
    let edited = c
        .blocks(day)
        .into_iter()
        .find(|b| b.id == morning.id)
        .unwrap()
        .clone();
    assert_eq!(
        (
            edited.start_min,
            edited.end_min,
            edited.kind,
            edited.flexibility
        ),
        (510, 690, BlockKind::Reactive, Flexibility::Flexible)
    );
    assert_eq!(c.sink().events().len(), events + 1, "one write");
    assert_eq!(
        c.dispatch(Command::EditBlock {
            block: morning.id,
            start_min: 600,
            end_min: 750,
            kind: BlockKind::Reactive,
            flexibility: Flexibility::Flexible,
        }),
        Err(DomainError::BlocksOverlap)
    );
    assert_eq!(
        c.dispatch(Command::EditBlock {
            block: morning.id,
            start_min: 700,
            end_min: 690,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
        }),
        Err(DomainError::InvalidBlockTime)
    );
    assert_eq!(c.undo().unwrap().label, "edit block");
    let restored = c
        .blocks(day)
        .into_iter()
        .find(|b| b.id == morning.id)
        .unwrap()
        .clone();
    assert_eq!(restored, morning);
}

#[test]
fn set_template_replaces_weekdays_refuses_bad_blocks_and_undoes() {
    let day = date(2026, 11, 25); // Wednesday
    let mut c = controller_with_templates(
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec![(
            Weekday::Wednesday,
            crate::day::default_template(Weekday::Wednesday),
        )],
        SharedClock::at(day),
    );
    let template = |start: u16, end: u16, kind: BlockKind| crate::day::TemplateBlock {
        start_min: start,
        end_min: end,
        kind,
        flexibility: Flexibility::Flexible,
        position: 9,
    };
    assert_eq!(
        c.dispatch(Command::SetTemplate {
            weekdays: vec![Weekday::Wednesday],
            blocks: Vec::new(),
        }),
        Err(DomainError::EmptyTemplate)
    );
    assert_eq!(
        c.dispatch(Command::SetTemplate {
            weekdays: vec![Weekday::Wednesday],
            blocks: vec![
                template(540, 660, BlockKind::Deep),
                template(600, 700, BlockKind::Admin)
            ],
        }),
        Err(DomainError::BlocksOverlap)
    );
    c.dispatch(Command::SetTemplate {
        weekdays: vec![Weekday::Wednesday, Weekday::Thursday],
        blocks: vec![
            template(840, 960, BlockKind::Admin),
            template(480, 600, BlockKind::Deep),
        ],
    })
    .unwrap();
    let saved = c.template(Weekday::Thursday).unwrap().to_vec();
    assert_eq!(
        saved
            .iter()
            .map(|b| (b.start_min, b.end_min, b.position))
            .collect::<Vec<_>>(),
        [(480, 600, 0), (840, 960, 1)],
        "sorted by start and renumbered"
    );
    assert_eq!(c.template(Weekday::Wednesday).unwrap().to_vec(), saved);
    let created = c.materialise_day(day).unwrap();
    assert_eq!(created.len(), 2, "an empty day takes the new template");

    assert_eq!(c.undo().unwrap().label, "save day template");
    assert_eq!(
        c.template(Weekday::Wednesday).unwrap().to_vec(),
        crate::day::default_template(Weekday::Wednesday)
    );
    assert_eq!(c.template(Weekday::Thursday).unwrap().to_vec(), Vec::new());
}

#[test]
fn materialise_day_creates_the_stored_weekday_template_once() {
    let day = date(2026, 11, 25); // Wednesday
    let saturday = date(2026, 11, 28);
    let templates = vec![
        (
            Weekday::Wednesday,
            crate::day::default_template(Weekday::Wednesday),
        ),
        (Weekday::Saturday, Vec::new()),
    ];
    let mut c = controller_with_templates(
        Vec::new(),
        Vec::new(),
        Vec::new(),
        templates,
        SharedClock::at(day),
    );

    let created = c.materialise_day(day).unwrap();

    assert_eq!(created.len(), 4);
    let blocks = c.blocks(day);
    assert_eq!(blocks.len(), 4);
    let intervals: Vec<(u16, u16)> = blocks
        .iter()
        .map(|block| (block.start_min, block.end_min))
        .collect();
    assert_eq!(
        intervals,
        vec![(540, 660), (660, 720), (780, 900), (900, 1020)]
    );
    assert_eq!(
        c.sink()
            .events()
            .iter()
            .map(|event| event.kind)
            .collect::<Vec<_>>(),
        vec![EventKind::BlockCreated; 4]
    );

    assert_eq!(c.materialise_day(day).unwrap(), Vec::new());
    assert_eq!(c.blocks(day).len(), 4);
    assert_eq!(
        c.sink().events().len(),
        4,
        "materialising an occupied date must not duplicate blocks"
    );

    assert_eq!(c.materialise_day(saturday).unwrap(), Vec::new());
    assert_eq!(c.blocks(saturday).len(), 0);
    assert_eq!(c.sink().events().len(), 4, "a weekend template is empty");
}

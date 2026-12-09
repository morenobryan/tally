//! Re-flowing flexible blocks around fixed ones.

use super::*;

#[test]
fn reflow_moves_only_flexible_blocks_and_logs_one_event() {
    let day = date(2026, 11, 25);
    let committed = block_on(day, 540, 600, BlockKind::Deep);
    let flexible = flexible_block_on(day, 660, 720, BlockKind::Admin);
    let mut c = controller_with_blocks(Vec::new(), vec![committed.clone(), flexible.clone()]);

    assert_eq!(
        c.dispatch(Command::ReflowDay(day)).unwrap(),
        Change::DayReflowed {
            date: day,
            notice: None
        }
    );

    let blocks = c.blocks(day);
    assert_eq!(blocks.len(), 2);
    let committed_after = blocks
        .iter()
        .find(|block| block.id == committed.id)
        .unwrap();
    assert_eq!(
        (committed_after.start_min, committed_after.end_min),
        (540, 600)
    );
    let moved = blocks.iter().find(|block| block.id == flexible.id).unwrap();
    assert_eq!((moved.start_min, moved.end_min), (420, 480));
    assert_eq!(c.sink().block(flexible.id).unwrap().start_min, 420);
    let events = c.sink().events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, EventKind::BlockMoved);
    assert_eq!(events[0].before.as_ref().unwrap()["start_min"], 660);
    assert_eq!(events[0].after.as_ref().unwrap()["start_min"], 420);
}

#[test]
fn reflow_processes_blocks_in_start_order_without_overlapping_them() {
    let day = date(2026, 11, 25);
    let committed = block_on(day, 600, 660, BlockKind::Deep);
    let first = flexible_block_on(day, 720, 780, BlockKind::Admin);
    let second = flexible_block_on(day, 900, 960, BlockKind::Reactive);
    let mut c = controller_with_blocks(Vec::new(), vec![committed, first.clone(), second.clone()]);

    let moved = c.reflow_day(day).unwrap();
    assert_eq!(moved, vec![first.id, second.id]);

    let blocks = c.blocks(day);
    let first_after = blocks.iter().find(|block| block.id == first.id).unwrap();
    assert_eq!((first_after.start_min, first_after.end_min), (420, 480));
    let second_after = blocks.iter().find(|block| block.id == second.id).unwrap();
    assert_eq!((second_after.start_min, second_after.end_min), (480, 540));
    for (index, block) in blocks.iter().enumerate() {
        for other in blocks.iter().skip(index + 1) {
            assert!(!blocks_overlap(block, other));
        }
    }
    assert_eq!(c.sink().events().len(), 2);
}

#[test]
fn reflow_day_returns_only_the_ids_it_moved() {
    let day = date(2026, 11, 25);
    let committed = block_on(day, 540, 600, BlockKind::Deep);
    let flexible = flexible_block_on(day, 660, 720, BlockKind::Admin);
    let mut c = controller_with_blocks(Vec::new(), vec![committed, flexible.clone()]);

    assert_eq!(c.reflow_day(day).unwrap(), vec![flexible.id]);
    assert_eq!(c.reflow_day(day).unwrap(), Vec::new());
}

#[test]
fn reflow_keeps_a_moved_blocks_tasks_in_place() {
    let day = date(2026, 11, 25);
    let flexible = flexible_block_on(day, 660, 720, BlockKind::Admin);
    let mut planned = active_candidate("planned", Priority::P1, Kind::Admin);
    planned.block_id = Some(flexible.id);
    planned.planned_order = Some(3);
    let mut c = controller_with_blocks(vec![planned.clone()], vec![flexible.clone()]);

    c.dispatch(Command::ReflowDay(day)).unwrap();

    let task = c.get(planned.id).unwrap();
    assert_eq!(task.block_id, Some(flexible.id));
    assert_eq!(task.planned_order, Some(3));
    assert_eq!(
        c.sink().stored(planned.id).unwrap().block_id,
        Some(flexible.id)
    );
    let events = c.sink().events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, EventKind::BlockMoved);
}

#[test]
fn reflow_leaves_a_block_without_a_free_slot_and_reports_it() {
    let day = date(2026, 11, 25);
    let full = block_on(day, 420, 1260, BlockKind::Admin);
    let stranded = flexible_block_on(day, 0, 60, BlockKind::Admin);
    let mut c = controller_with_blocks(Vec::new(), vec![full, stranded.clone()]);

    let change = c.dispatch(Command::ReflowDay(day)).unwrap();
    assert!(matches!(
        change,
        Change::DayReflowed {
            date,
            notice: Some(_)
        } if date == day
    ));
    let after = c.blocks(day);
    let stranded_after = after.iter().find(|block| block.id == stranded.id).unwrap();
    assert_eq!((stranded_after.start_min, stranded_after.end_min), (0, 60));
    assert_eq!(c.sink().events().len(), 0);
}

#[test]
fn reflow_without_flexible_blocks_is_a_no_op() {
    let day = date(2026, 11, 25);
    let committed = block_on(day, 660, 720, BlockKind::Deep);
    let mut c = controller_with_blocks(Vec::new(), vec![committed.clone()]);

    assert_eq!(
        c.dispatch(Command::ReflowDay(day)).unwrap(),
        Change::DayReflowed {
            date: day,
            notice: None
        }
    );
    let after = c.blocks(day);
    assert_eq!(
        (after[0].start_min, after[0].end_min),
        (committed.start_min, committed.end_min)
    );
    assert_eq!(c.sink().events().len(), 0);
}

#[test]
fn completing_a_planned_task_reflows_the_days_flexible_blocks() {
    let day = date(2026, 11, 25);
    let committed = block_on(day, 540, 600, BlockKind::Deep);
    let flexible = flexible_block_on(day, 660, 720, BlockKind::Admin);
    let mut planned = active_candidate("planned", Priority::P1, Kind::Deep);
    planned.estimate_min = Some(45);
    planned.block_id = Some(committed.id);
    planned.planned_order = Some(0);
    let mut c = controller_with_blocks(
        vec![planned.clone()],
        vec![committed.clone(), flexible.clone()],
    );

    c.dispatch(Command::Complete(planned.id)).unwrap();

    let blocks = c.blocks(day);
    let committed_after = blocks
        .iter()
        .find(|block| block.id == committed.id)
        .unwrap();
    assert_eq!(
        (committed_after.start_min, committed_after.end_min),
        (540, 600)
    );
    let flexible_after = blocks.iter().find(|block| block.id == flexible.id).unwrap();
    assert_eq!(
        (flexible_after.start_min, flexible_after.end_min),
        (420, 480)
    );
    let kinds: Vec<EventKind> = c.sink().events().iter().map(|event| event.kind).collect();
    assert_eq!(kinds, vec![EventKind::Completed, EventKind::BlockMoved]);
}

fn reflow_block_strategy() -> impl Strategy<Value = Vec<Block>> {
    prop::collection::vec(
        (0_u16..1400, 1_u16..40, any::<bool>()).prop_map(|(start_min, length, flexible)| {
            let flexibility = if flexible {
                Flexibility::Flexible
            } else {
                Flexibility::Committed
            };
            Block::new(
                test_clock().date,
                start_min,
                start_min + length,
                BlockKind::Admin,
                flexibility,
                test_clock().now,
            )
            .unwrap()
        }),
        0..6,
    )
    .prop_filter("blocks must not overlap", |blocks| {
        blocks.iter().enumerate().all(|(index, block)| {
            blocks
                .iter()
                .skip(index + 1)
                .all(|other| !blocks_overlap(block, other))
        })
    })
}

proptest! {
    #[test]
    fn reflow_never_overlaps_or_moves_committed(blocks in reflow_block_strategy()) {
        let day = test_clock().date;
        let committed: Vec<(BlockId, u16, u16)> = blocks
            .iter()
            .filter(|block| block.flexibility == Flexibility::Committed)
            .map(|block| (block.id, block.start_min, block.end_min))
            .collect();
        let flexible: Vec<BlockId> = blocks
            .iter()
            .filter(|block| block.flexibility == Flexibility::Flexible)
            .map(|block| block.id)
            .collect();
        let durations: Vec<(BlockId, u16)> = blocks
            .iter()
            .map(|block| (block.id, block.duration_min()))
            .collect();

        let mut c = controller_with_blocks(Vec::new(), blocks);
        let moved = c.reflow_day(day).unwrap();
        prop_assert!(moved.iter().all(|id| flexible.contains(id)));

        let after = c.blocks(day);
        for (index, block) in after.iter().enumerate() {
            for other in after.iter().skip(index + 1) {
                prop_assert!(!blocks_overlap(block, other));
            }
        }
        for (id, start, end) in committed {
            let block = after.iter().find(|block| block.id == id).unwrap();
            prop_assert_eq!((block.start_min, block.end_min), (start, end));
        }
        for (id, duration) in durations {
            let block = after.iter().find(|block| block.id == id).unwrap();
            prop_assert_eq!(block.duration_min(), duration);
        }
    }
}

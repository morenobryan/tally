//! The held lane: urgent interruptions waiting on a decision.
//!
//! An urgent task does not change the day plan on arrival. It waits in the
//! held lane until the manager swaps it in, defers it, or dismisses it, so the
//! cost of an interruption is visible before anything moves.
//!
//! The module is pure: it reads tasks and blocks and returns the item or
//! preview the controller should persist. Time and the local timezone are
//! supplied by the caller.

use std::collections::HashMap;
use std::hash::BuildHasher;

use jiff::ToSpan;
use jiff::tz::TimeZone;
use thiserror::Error;

use crate::day::{Block, BlockId, HeldId};
use crate::entities::ProjectId;
use crate::error::DomainError;
use crate::ids::TaskId;
use crate::planner::{next_fit, score_task, task_fits};
use crate::task::{Priority, State, Task};
use crate::time::{LocalDate, Timestamp};

/// Most interruptions the held lane keeps at once.
pub const HELD_MAX: usize = 5;

/// What resolving a held item does to the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HeldResolution {
    /// Displace the cheapest planned tasks and plan the arriving one now.
    Swap,
    /// Plan the arriving task in the next compatible free slot.
    Defer,
    /// Remove the item without touching the plan.
    Dismiss,
}

/// The cost of swapping one held task into the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwapPreview {
    /// Block the arriving task would enter.
    pub block_id: BlockId,
    /// Planned tasks that would leave the block, cheapest first, with their
    /// minutes.
    pub displaced: Vec<(TaskId, u16)>,
    /// Total minutes the displaced tasks free.
    pub freed_min: u16,
    /// Where each displaced task would fit next, in the same order as
    /// [`SwapPreview::displaced`]. [`None`] means no block today can take it.
    pub next_fit: Vec<(TaskId, Option<BlockId>)>,
}

/// Failure while expiring the held lane, with the items already resolved.
#[derive(Debug, Error)]
#[error("could not expire the held lane after resolving {resolved:?}: {error}")]
pub struct ExpireHeldError {
    /// Items resolved before the failure, oldest first.
    pub resolved: Vec<HeldId>,
    /// Underlying domain failure.
    #[source]
    pub error: DomainError,
}

/// Returns whether `task` belongs in the held lane on `today`.
///
/// A task is held when it is not terminal, not waiting on someone else, has no
/// block, and is urgent: its priority is [`Priority::P1`] or its deadline is
/// today or tomorrow. Waiting work belongs to the chase lane, never the held
/// lane, so delegation cannot make a task look like an interruption.
///
/// A recurring task due after `today` is never held: an upcoming copy stays out
/// of sight until it falls due, and an inbox capture with such a rule becomes
/// one when accepted.
#[must_use]
pub fn should_hold(task: &Task, today: LocalDate) -> bool {
    !task.is_terminal()
        && task.state != State::Waiting
        && task.block_id.is_none()
        && !(task.recurrence.is_some() && task.due_on > Some(today))
        && (task.priority == Priority::P1
            || task
                .deadline_on
                .is_some_and(|deadline| deadline <= today.saturating_add(1.day())))
}

/// Returns the minutes `task` is planned to take.
pub(crate) fn estimate_min(task: &Task) -> u16 {
    task.estimate_min
        .unwrap_or_else(|| task.kind.default_estimate_min())
}

/// Returns the local minute of `now`, counted from midnight.
#[must_use]
pub fn minute_of_day(now: Timestamp, zone: &TimeZone) -> u16 {
    let zoned = now.to_zoned_datetime(zone.clone());
    let hour = u16::try_from(zoned.hour()).unwrap_or(0);
    let minute = u16::try_from(zoned.minute()).unwrap_or(0);
    hour.saturating_mul(60).saturating_add(minute)
}

/// Returns when an item arriving at `now` expires.
///
/// Expiry is the end of the block containing `now`, or 23:59 local when no
/// block contains it. A date/time that cannot be represented falls back to
/// `now`, so the item expires at the next check rather than lingering.
#[must_use]
pub fn expires_at(blocks: &[Block], date: LocalDate, now: Timestamp, zone: &TimeZone) -> Timestamp {
    let minute = minute_of_day(now, zone);
    if let Some(block) = blocks
        .iter()
        .find(|block| block.date == date && block.contains(minute))
    {
        return end_of_date(date, block.end_min, zone).unwrap_or(now);
    }
    end_of_date(date, 1439, zone).unwrap_or(now)
}

/// Builds the swap preview for `task` on `today`.
///
/// The target is the block containing `minute` when the task fits it, else the
/// earliest compatible block with room. Planned tasks in the target are scored
/// against that block and displaced cheapest first until the incoming estimate
/// fits. [`SwapPreview::next_fit`] accounts for the incoming task and for each
/// displaced task in turn, so two previews never claim the same minutes.
///
/// Returns [`None`] when the task is terminal or already planned, when no
/// block can take it, or when even displacing every planned task is not enough.
#[must_use]
pub fn swap_preview<S: BuildHasher>(
    task: &Task,
    blocks: &[Block],
    planned: &[Task],
    minute: u16,
    today: LocalDate,
    now: Timestamp,
    project_idle_days: &HashMap<ProjectId, u32, S>,
) -> Option<SwapPreview> {
    if task.is_terminal() || task.block_id.is_some() {
        return None;
    }
    let estimate = estimate_min(task);
    let used = occupancy(planned);
    let idle: HashMap<ProjectId, u32> = project_idle_days
        .iter()
        .map(|(project, days)| (*project, *days))
        .collect();
    let mut ordered: Vec<&Block> = blocks
        .iter()
        .filter(|block| block.date == today && block.end_min > minute)
        .collect();
    ordered.sort_by_key(|block| (block.start_min, block.end_min, block.id));

    let current = ordered
        .iter()
        .copied()
        .find(|block| block.contains(minute) && task_fits(task, block));
    let mut candidates: Vec<&Block> = Vec::new();
    if let Some(current) = current {
        candidates.push(current);
    }
    for block in ordered {
        if current.is_some_and(|chosen| chosen.id == block.id) || !task_fits(task, block) {
            continue;
        }
        let used_min = used.get(&block.id).copied().unwrap_or(0);
        if used_min.saturating_add(estimate) <= block.duration_min() {
            candidates.push(block);
        }
    }

    candidates.into_iter().find_map(|block| {
        preview_in_block(
            &PreviewContext {
                planned,
                blocks,
                used: &used,
                estimate,
                today,
                now,
                minute,
                project_idle_days: &idle,
            },
            block,
        )
    })
}

/// Returns the minutes already committed to each block by `planned`.
fn occupancy(planned: &[Task]) -> HashMap<BlockId, u16> {
    let mut used: HashMap<BlockId, u16> = HashMap::new();
    for task in planned {
        if task.is_terminal() {
            continue;
        }
        let Some(block) = task.block_id else {
            continue;
        };
        let entry = used.entry(block).or_insert(0);
        *entry = entry.saturating_add(estimate_min(task));
    }
    used
}

/// Inputs shared by every candidate block for one preview.
#[derive(Clone, Copy)]
struct PreviewContext<'a> {
    planned: &'a [Task],
    blocks: &'a [Block],
    used: &'a HashMap<BlockId, u16>,
    estimate: u16,
    today: LocalDate,
    now: Timestamp,
    minute: u16,
    project_idle_days: &'a HashMap<ProjectId, u32>,
}

fn preview_in_block(context: &PreviewContext<'_>, block: &Block) -> Option<SwapPreview> {
    let PreviewContext {
        planned,
        blocks,
        used,
        estimate,
        today,
        now,
        minute,
        project_idle_days,
    } = *context;
    let capacity = block.duration_min();
    if estimate > capacity {
        return None;
    }
    let used_min = used.get(&block.id).copied().unwrap_or(0);
    let free = capacity.saturating_sub(used_min);
    let need = estimate.saturating_sub(free);

    let mut candidates: Vec<&Task> = planned
        .iter()
        .filter(|candidate| !candidate.is_terminal() && candidate.block_id == Some(block.id))
        .collect();
    candidates.sort_by_key(|candidate| {
        (
            score_task(candidate, today, Some(block), project_idle_days, now).score,
            candidate.created_at,
            candidate.id,
        )
    });

    let mut displaced = Vec::new();
    let mut freed_min = 0_u16;
    for candidate in candidates {
        if freed_min >= need {
            break;
        }
        let minutes = estimate_min(candidate);
        displaced.push((candidate.id, minutes));
        freed_min = freed_min.saturating_add(minutes);
    }
    if freed_min < need {
        return None;
    }

    // Occupancy after the swap: the displaced tasks leave and the incoming
    // task takes their place. Every later next-fit call sees and updates this
    // map, so two displaced tasks cannot be offered the same minutes.
    let mut after: HashMap<BlockId, u16> = used
        .iter()
        .map(|(block_id, minutes)| (*block_id, *minutes))
        .collect();
    for (_, minutes) in &displaced {
        if let Some(entry) = after.get_mut(&block.id) {
            *entry = entry.saturating_sub(*minutes);
        }
    }
    let entry = after.entry(block.id).or_insert(0);
    *entry = entry.saturating_add(estimate);

    let mut next = Vec::with_capacity(displaced.len());
    for (task_id, _) in &displaced {
        let Some(candidate) = planned.iter().find(|candidate| candidate.id == *task_id) else {
            next.push((*task_id, None));
            continue;
        };
        if let Some((target, minutes)) = next_fit(blocks, candidate, today, &after, Some(minute)) {
            let entry = after.entry(target).or_insert(0);
            *entry = entry.saturating_add(minutes);
            next.push((*task_id, Some(target)));
        } else {
            next.push((*task_id, None));
        }
    }

    Some(SwapPreview {
        block_id: block.id,
        displaced,
        freed_min,
        next_fit: next,
    })
}

/// Returns when `date` at `minute` occurs locally.
fn end_of_date(date: LocalDate, minute: u16, zone: &TimeZone) -> Option<Timestamp> {
    let minute = minute.min(1439);
    let hour = i8::try_from(minute / 60).ok()?;
    let minute = i8::try_from(minute % 60).ok()?;
    date.at(hour, minute, 0, 0)
        .to_zoned_datetime(zone.clone())
        .ok()
        .map(|zoned| zoned.timestamp())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use jiff::ToSpan;
    use proptest::prelude::*;

    use crate::day::{Block, BlockId, BlockKind, Flexibility, HeldId, HeldItem, ProposedAction};
    use crate::held::should_hold;
    use crate::test_support::{MemSink, date, ts, ts_within};
    use crate::time::{FixedClock, LocalDate, Timestamp};
    use crate::{
        Change, Command, Controller, ControllerSeed, DomainError, EventKind, HELD_MAX,
        HeldResolution, Kind, Person, PersonId, Priority, State, Task, WipCap,
    };

    const DAY: LocalDate = date(2026, 11, 25);

    fn active(title: &str, priority: Priority, kind: Kind, estimate: u16) -> Task {
        let mut task = Task::new(title, ts(1)).unwrap();
        task.state = State::Active;
        task.activated_at = Some(ts(1));
        task.priority = priority;
        task.kind = kind;
        task.estimate_min = Some(estimate);
        task
    }

    fn block(day: LocalDate, start_min: u16, end_min: u16) -> Block {
        Block::new(
            day,
            start_min,
            end_min,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap()
    }

    fn held_for(task: &Task, expires_at: Timestamp) -> HeldItem {
        HeldItem {
            id: HeldId::new(),
            task_id: task.id,
            arrived_at: ts(1),
            expires_at,
            proposed_action: ProposedAction::Swap,
            created_at: ts(1),
        }
    }

    fn controller_with_clock(
        tasks: Vec<Task>,
        blocks: Vec<Block>,
        held: Vec<HeldItem>,
        clock: FixedClock,
    ) -> Controller<MemSink> {
        let sink = MemSink::seeded(tasks.clone(), blocks.clone()).with_held(held.clone());
        Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks,
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks,
                held,
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: crate::calendar_events::CalendarPrefs::default(),
            },
            sink,
            Box::new(clock),
        )
    }

    fn controller(
        tasks: Vec<Task>,
        blocks: Vec<Block>,
        held: Vec<HeldItem>,
    ) -> Controller<MemSink> {
        controller_with_clock(tasks, blocks, held, FixedClock::at(DAY))
    }

    fn nine_thirty() -> FixedClock {
        FixedClock {
            now: ts_within(DAY, 9, 30),
            date: DAY,
        }
    }

    #[test]
    fn sixth_held_item_is_refused() {
        let tasks: Vec<Task> = (0..6)
            .map(|index| active(&format!("task {index}"), Priority::P4, Kind::Admin, 15))
            .collect();
        let mut c = controller(tasks.clone(), Vec::new(), Vec::new());

        for task in &tasks[..5] {
            assert!(matches!(
                c.dispatch(Command::Hold(task.id)).unwrap(),
                Change::Held(_)
            ));
        }
        assert_eq!(c.held().len(), HELD_MAX);
        assert_eq!(
            c.dispatch(Command::Hold(tasks[5].id)),
            Err(DomainError::HeldFull)
        );
        assert_eq!(c.held().len(), HELD_MAX);
    }

    #[test]
    fn swap_preview_names_the_cheapest_displacements() {
        let target = block(DAY, 540, 615);
        let low = active("low", Priority::P4, Kind::Deep, 45);
        let high = active("high", Priority::P3, Kind::Deep, 30);
        let mut low_planned = low.clone();
        low_planned.plan(Some(target.id), Some(0), ts(1));
        let mut high_planned = high.clone();
        high_planned.plan(Some(target.id), Some(1), ts(1));
        let incoming = active("incoming", Priority::P1, Kind::Deep, 60);
        let item = held_for(&incoming, ts(10_000));

        let c = controller(
            vec![incoming, low_planned, high_planned],
            vec![target.clone()],
            vec![item.clone()],
        );

        let preview = c.hold_preview(item.id).unwrap();
        assert_eq!(preview.block_id, target.id);
        assert_eq!(
            preview.displaced,
            vec![(low.id, 45), (high.id, 30)],
            "the lowest-scoring task is displaced first"
        );
        assert_eq!(preview.freed_min, 75);
        assert_eq!(preview.next_fit.len(), 2);
        assert!(
            preview.next_fit.iter().all(|(_, fit)| fit.is_none()),
            "the only block is full once the incoming task fits"
        );
    }

    #[test]
    fn a_preview_names_the_next_block_for_a_displaced_task() {
        let target = block(DAY, 540, 585);
        let later = block(DAY, 600, 660);
        let low = active("low", Priority::P4, Kind::Deep, 45);
        let mut low_planned = low.clone();
        low_planned.plan(Some(target.id), Some(0), ts(1));
        let incoming = active("incoming", Priority::P1, Kind::Deep, 45);
        let item = held_for(&incoming, ts(10_000));
        let c = controller(
            vec![incoming, low_planned],
            vec![target, later.clone()],
            vec![item.clone()],
        );

        let preview = c.hold_preview(item.id).unwrap();
        assert_eq!(preview.displaced, vec![(low.id, 45)]);
        assert_eq!(preview.next_fit, vec![(low.id, Some(later.id))]);
    }

    #[test]
    fn two_displaced_tasks_never_share_the_same_preview_minutes() {
        let target = block(DAY, 540, 615);
        let later = block(DAY, 615, 675);
        let low = active("low", Priority::P4, Kind::Deep, 45);
        let high = active("high", Priority::P3, Kind::Deep, 30);
        let mut low_planned = low.clone();
        low_planned.plan(Some(target.id), Some(0), ts(1));
        let mut high_planned = high.clone();
        high_planned.plan(Some(target.id), Some(1), ts(1));
        let incoming = active("incoming", Priority::P1, Kind::Deep, 60);
        let item = held_for(&incoming, ts(10_000));
        let c = controller(
            vec![incoming, low_planned, high_planned],
            vec![target, later.clone()],
            vec![item.clone()],
        );

        let preview = c.hold_preview(item.id).unwrap();
        assert_eq!(
            preview.next_fit,
            vec![(low.id, Some(later.id)), (high.id, None)]
        );
    }

    #[test]
    fn a_full_lane_does_not_fail_the_capture_that_triggered_it() {
        let waiting: Vec<Task> = (0..HELD_MAX)
            .map(|index| active(&format!("waiting {index}"), Priority::P4, Kind::Admin, 15))
            .collect();
        let held: Vec<HeldItem> = waiting
            .iter()
            .enumerate()
            .map(|(index, task)| HeldItem {
                id: HeldId::new(),
                task_id: task.id,
                arrived_at: ts(1 + i64::try_from(index).unwrap()),
                expires_at: ts(10_000),
                proposed_action: ProposedAction::Swap,
                created_at: ts(1),
            })
            .collect();
        let mut c = controller(waiting, vec![block(DAY, 540, 600)], held);

        let Change::Captured(id) = c.dispatch(Command::Capture("urgent !p1".into())).unwrap()
        else {
            panic!("expected a capture");
        };
        assert_eq!(c.get(id).unwrap().state, State::Inbox);
        assert_eq!(c.held().len(), HELD_MAX);
        assert!(
            c.held().iter().all(|item| item.task_id != id),
            "the sixth urgent task waits outside a full lane"
        );
    }

    #[test]
    fn expiry_defers_rather_than_deletes() {
        let target = block(DAY, 540, 660);
        let incoming = active("incoming", Priority::P1, Kind::Deep, 30);
        let item = held_for(&incoming, ts_within(DAY, 10, 0));
        let mut c = controller(
            vec![incoming.clone()],
            vec![target.clone()],
            vec![item.clone()],
        );

        let resolved = c.expire_held(ts_within(DAY, 10, 0)).unwrap();

        assert_eq!(resolved, vec![item.id]);
        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        let task = c.get(incoming.id).unwrap();
        assert_eq!(task.block_id, Some(target.id));
        assert_eq!(task.planned_order, Some(0));
        assert_eq!(
            c.sink().events().last().unwrap().kind,
            EventKind::HeldResolved
        );
    }

    #[test]
    fn capture_holds_an_urgent_task_only_when_today_has_a_plan() {
        let mut planned = controller(vec![], vec![block(DAY, 540, 600)], Vec::new());
        let Change::Captured(id) = planned
            .dispatch(Command::Capture("urgent !p1".into()))
            .unwrap()
        else {
            panic!("expected a capture");
        };
        assert_eq!(planned.held().len(), 1);
        assert_eq!(planned.held()[0].task_id, id);
        assert_eq!(
            planned.sink().events().last().unwrap().kind,
            EventKind::HeldArrived
        );

        let mut loose = controller(vec![], Vec::new(), Vec::new());
        let Change::Captured(id) = loose
            .dispatch(Command::Capture("urgent !p1".into()))
            .unwrap()
        else {
            panic!("expected a capture");
        };
        assert!(loose.held().is_empty(), "no plan means no held lane");
        assert_eq!(loose.get(id).unwrap().state, State::Inbox);
    }

    #[test]
    fn accept_and_priority_change_hold_an_urgent_unplanned_task() {
        let mut c = controller(vec![], Vec::new(), Vec::new());
        let Change::Captured(accepted) = c
            .dispatch(Command::Capture("accept me !p1".into()))
            .unwrap()
        else {
            panic!("expected a capture");
        };
        c.dispatch(Command::CreateBlock {
            date: DAY,
            start_min: 540,
            end_min: 600,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
            project: None,
            section: None,
        })
        .unwrap();
        c.dispatch(Command::Accept(accepted)).unwrap();
        assert_eq!(c.held().len(), 1);
        assert_eq!(c.held()[0].task_id, accepted);

        let Change::Captured(promoted) = c.dispatch(Command::Capture("promote me".into())).unwrap()
        else {
            panic!("expected a capture");
        };
        assert_eq!(c.held().len(), 1);
        c.dispatch(Command::SetPriority {
            id: promoted,
            priority: Priority::P1,
        })
        .unwrap();
        assert_eq!(c.held().len(), 2);
        assert!(c.held().iter().any(|item| item.task_id == promoted));
    }

    #[test]
    fn explicit_hold_accepts_a_non_urgent_task_but_not_a_finished_or_planned_one() {
        let target = block(DAY, 540, 600);
        let ordinary = active("ordinary", Priority::P4, Kind::Admin, 30);
        let mut finished = active("finished", Priority::P4, Kind::Admin, 30);
        finished.complete(ts(2)).unwrap();
        let mut planned = active("planned", Priority::P4, Kind::Admin, 30);
        planned.plan(Some(target.id), Some(0), ts(2));
        let mut c = controller(
            vec![ordinary.clone(), finished.clone(), planned.clone()],
            vec![target],
            Vec::new(),
        );

        assert!(matches!(
            c.dispatch(Command::Hold(ordinary.id)).unwrap(),
            Change::Held(_)
        ));
        assert_eq!(
            c.dispatch(Command::Hold(finished.id)),
            Err(DomainError::NotUrgent)
        );
        assert_eq!(
            c.dispatch(Command::Hold(planned.id)),
            Err(DomainError::NotUrgent)
        );
        assert_eq!(c.held().len(), 1);
    }

    #[test]
    fn holding_an_already_held_task_keeps_the_existing_item() {
        let task = active("already", Priority::P1, Kind::Deep, 30);
        let item = held_for(&task, ts(10_000));
        let mut c = controller(vec![task.clone()], Vec::new(), vec![item.clone()]);

        assert_eq!(
            c.dispatch(Command::Hold(task.id)).unwrap(),
            Change::Held(item.id)
        );
        assert_eq!(c.held().len(), 1);
        assert_eq!(c.held()[0].id, item.id);
        assert!(
            c.sink().events().is_empty(),
            "no duplicate event is written"
        );
    }

    #[test]
    fn resolution_rejects_an_unknown_held_id() {
        let mut c = controller(Vec::new(), Vec::new(), Vec::new());
        let ghost = HeldId::new();
        assert_eq!(
            c.dispatch(Command::ResolveHeld {
                id: ghost,
                action: HeldResolution::Dismiss,
            }),
            Err(DomainError::HeldNotFound(ghost))
        );
    }

    #[test]
    fn swap_unplans_the_displaced_tasks_and_plans_the_incoming_one() {
        let target = block(DAY, 540, 615);
        let low = active("low", Priority::P4, Kind::Deep, 45);
        let high = active("high", Priority::P3, Kind::Deep, 30);
        let mut low_planned = low.clone();
        low_planned.plan(Some(target.id), Some(0), ts(1));
        let mut high_planned = high.clone();
        high_planned.plan(Some(target.id), Some(1), ts(1));
        let incoming = active("incoming", Priority::P1, Kind::Deep, 60);
        let item = held_for(&incoming, ts(10_000));
        let mut c = controller(
            vec![incoming.clone(), low_planned, high_planned],
            vec![target.clone()],
            vec![item.clone()],
        );

        assert_eq!(
            c.dispatch(Command::ResolveHeld {
                id: item.id,
                action: HeldResolution::Swap,
            })
            .unwrap(),
            Change::HeldResolved {
                id: item.id,
                notice: None,
            }
        );

        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        let planned = c.get(incoming.id).unwrap();
        assert_eq!(planned.block_id, Some(target.id));
        assert_eq!(planned.planned_order, Some(0));
        assert_eq!(c.get(low.id).unwrap().block_id, None);
        assert_eq!(c.get(high.id).unwrap().block_id, None);
        let events = c.sink().events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, EventKind::HeldResolved);
        assert_eq!(events[0].task_id, Some(incoming.id));
        let before = events[0].before.as_ref().unwrap();
        assert_eq!(before["held_id"], item.id.to_string());
        assert_eq!(before["action"], "swap");
        assert_eq!(before["displaced"][0]["task_id"], low.id.to_string());
        assert_eq!(before["displaced"][0]["block_id"], target.id.to_string());
        assert_eq!(before["displaced"][0]["planned_order"], 0);
        assert_eq!(before["displaced"][1]["planned_order"], 1);
        let after = events[0].after.as_ref().unwrap();
        assert_eq!(after["held_id"], item.id.to_string());
        assert_eq!(after["action"], "swap");
        assert_eq!(after["displaced"][0]["planned_order"], 0);
        assert_eq!(after["assignments"][0]["task_id"], incoming.id.to_string());
        assert_eq!(after["assignments"][0]["block_id"], target.id.to_string());
        assert_eq!(after["assignments"][0]["planned_order"], 0);
    }

    #[test]
    fn defer_uses_todays_next_fit_before_tomorrow() {
        let today = block(DAY, 540, 660);
        let tomorrow = block(DAY.saturating_add(1.day()), 540, 660);
        let incoming = active("incoming", Priority::P1, Kind::Deep, 30);
        let item = held_for(&incoming, ts(10_000));
        let mut c = controller(
            vec![incoming.clone()],
            vec![today.clone(), tomorrow],
            vec![item.clone()],
        );

        c.dispatch(Command::ResolveHeld {
            id: item.id,
            action: HeldResolution::Defer,
        })
        .unwrap();

        let task = c.get(incoming.id).unwrap();
        assert_eq!(task.block_id, Some(today.id));
        assert_eq!(task.planned_order, Some(0));
        assert_eq!(c.held(), [] as [&HeldItem; 0]);
    }

    #[test]
    fn defer_falls_back_to_tomorrows_first_compatible_block() {
        let today = block(DAY, 540, 600);
        let tomorrow = block(DAY.saturating_add(1.day()), 600, 660);
        let blocker = active("blocker", Priority::P2, Kind::Deep, 60);
        let mut blocker_planned = blocker;
        blocker_planned.plan(Some(today.id), Some(0), ts(1));
        let incoming = active("incoming", Priority::P1, Kind::Deep, 30);
        let item = held_for(&incoming, ts(10_000));
        let mut c = controller(
            vec![incoming.clone(), blocker_planned],
            vec![today, tomorrow.clone()],
            vec![item.clone()],
        );

        c.dispatch(Command::ResolveHeld {
            id: item.id,
            action: HeldResolution::Defer,
        })
        .unwrap();

        assert_eq!(c.get(incoming.id).unwrap().block_id, Some(tomorrow.id));
    }

    #[test]
    fn defer_with_no_fit_leaves_the_task_unplanned_with_a_notice() {
        let incoming = active("incoming", Priority::P1, Kind::Deep, 30);
        let item = held_for(&incoming, ts(10_000));
        let mut c = controller(vec![incoming.clone()], Vec::new(), vec![item.clone()]);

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
        assert_eq!(
            c.sink().events().last().unwrap().after.as_ref().unwrap()["action"],
            "defer"
        );
    }

    #[test]
    fn dismiss_removes_only_the_held_item() {
        let target = block(DAY, 540, 660);
        let incoming = active("incoming", Priority::P1, Kind::Deep, 30);
        let item = held_for(&incoming, ts(10_000));
        let mut c = controller(vec![incoming.clone()], vec![target], vec![item.clone()]);

        c.dispatch(Command::ResolveHeld {
            id: item.id,
            action: HeldResolution::Dismiss,
        })
        .unwrap();

        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        assert_eq!(c.get(incoming.id).unwrap().block_id, None);
        let event = c.sink().events().last().unwrap();
        assert_eq!(event.kind, EventKind::HeldResolved);
        assert_eq!(event.after.as_ref().unwrap()["action"], "dismiss");
    }

    #[test]
    fn swap_without_a_target_is_stale() {
        let incoming = active("incoming", Priority::P1, Kind::Deep, 30);
        let item = held_for(&incoming, ts(10_000));
        let mut c = controller(vec![incoming], Vec::new(), vec![item.clone()]);

        assert_eq!(
            c.dispatch(Command::ResolveHeld {
                id: item.id,
                action: HeldResolution::Swap,
            }),
            Err(DomainError::PlanStale)
        );
        assert_eq!(c.held().len(), 1);
    }

    #[test]
    fn held_items_expire_at_the_end_of_the_current_block_or_the_day() {
        let inside = block(DAY, 540, 600);
        let later = block(DAY, 660, 720);
        let task = active("hold me", Priority::P1, Kind::Deep, 30);
        let mut c = controller_with_clock(
            vec![task.clone()],
            vec![inside, later],
            Vec::new(),
            nine_thirty(),
        );
        c.dispatch(Command::Hold(task.id)).unwrap();
        assert_eq!(c.held()[0].expires_at, ts_within(DAY, 10, 0));

        let mut outside = controller_with_clock(
            vec![task.clone()],
            vec![block(DAY, 600, 660)],
            Vec::new(),
            nine_thirty(),
        );
        outside.dispatch(Command::Hold(task.id)).unwrap();
        assert_eq!(outside.held()[0].expires_at, ts_within(DAY, 23, 59));
    }

    #[test]
    fn should_hold_uses_deadline_and_priority_but_never_planned_or_terminal_tasks() {
        let mut p1 = active("p1", Priority::P1, Kind::Deep, 30);
        assert!(should_hold(&p1, DAY));

        let mut tomorrow = active("tomorrow", Priority::P4, Kind::Deep, 30);
        tomorrow.deadline_on = Some(DAY.saturating_add(1.day()));
        assert!(should_hold(&tomorrow, DAY));

        let mut day_after = active("day after", Priority::P4, Kind::Deep, 30);
        day_after.deadline_on = Some(DAY.saturating_add(2.days()));
        assert!(!should_hold(&day_after, DAY));

        let mut done = p1.clone();
        done.complete(ts(2)).unwrap();
        assert!(!should_hold(&done, DAY));

        let mut waiting = p1.clone();
        waiting.delegate(PersonId::new(), DAY, DAY, ts(2)).unwrap();
        assert!(!should_hold(&waiting, DAY));

        p1.block_id = Some(BlockId::new());
        p1.planned_order = Some(0);
        assert!(!should_hold(&p1, DAY));
    }

    #[test]
    fn should_hold_skips_a_recurring_task_until_it_is_due() {
        let mut copy = active("chore", Priority::P1, Kind::Admin, 30);
        copy.recurrence = Some(crate::Recurrence::EveryDays(3));
        copy.due_on = Some(DAY.saturating_add(1.day()));
        assert!(!should_hold(&copy, DAY), "upcoming copy");

        copy.state = State::Inbox;
        assert!(!should_hold(&copy, DAY), "an inbox rule due later");

        copy.state = State::Active;
        copy.due_on = Some(DAY);
        assert!(should_hold(&copy, DAY), "due today");

        copy.due_on = Some(DAY.saturating_add(1.day()));
        copy.recurrence = None;
        assert!(should_hold(&copy, DAY), "a plain task due later");
    }

    proptest! {
        #[test]
        fn only_non_terminal_unplanned_tasks_are_held(
            priority in 1u8..=4,
            deadline_days in -5i64..5,
            terminal in any::<bool>(),
            planned in any::<bool>(),
        ) {
            let mut task = active("prop", Priority::P4, Kind::Deep, 30);
            task.priority = Priority::from_u8(priority).unwrap();
            task.deadline_on = Some(DAY.saturating_add(deadline_days.days()));
            if terminal {
                task.complete(ts(2)).unwrap();
            } else if planned {
                task.block_id = Some(BlockId::new());
                task.planned_order = Some(0);
            }

            let held = should_hold(&task, DAY);
            if task.is_terminal() || task.block_id.is_some() {
                prop_assert!(!held);
            }
            if !task.is_terminal()
                && task.block_id.is_none()
                && (priority == 1 || deadline_days <= 1)
            {
                prop_assert!(held);
            }
        }

        #[test]
        fn a_preview_always_frees_enough_minutes_for_the_incoming_task(
            estimates in prop::collection::vec(0u16..=40, 0..=3),
            incoming in 0u16..=120,
        ) {
            let target = block(DAY, 540, 660);
            let mut planned = Vec::new();
            for (index, estimate) in estimates.iter().enumerate() {
                let mut task = active(&format!("planned {index}"), Priority::P4, Kind::Deep, *estimate);
                task.plan(Some(target.id), Some(u16::try_from(index).unwrap()), ts(1));
                planned.push(task);
            }
            let incoming_task = active("incoming", Priority::P1, Kind::Deep, incoming);
            let preview = crate::held::swap_preview(
                &incoming_task,
                std::slice::from_ref(&target),
                &planned,
                540,
                DAY,
                ts(1),
                &HashMap::new(),
            );
            if incoming > target.duration_min() {
                prop_assert!(preview.is_none());
            } else {
                let preview = preview.unwrap();
                prop_assert_eq!(preview.block_id, target.id);
                prop_assert!(preview.freed_min >= incoming.saturating_sub(
                    target.duration_min() - estimates.iter().copied().sum::<u16>()
                ));
                if let Some((block, _)) = crate::planner::next_fit(
                    std::slice::from_ref(&target),
                    &incoming_task,
                    DAY,
                    &HashMap::new(),
                    None,
                ) {
                    prop_assert_eq!(block, target.id);
                }
            }
        }
    }

    #[test]
    fn accept_plan_never_plans_a_held_task() {
        let mut c = controller(Vec::new(), Vec::new(), Vec::new());
        let Change::Captured(id) = c.dispatch(Command::Capture("urgent !p1".into())).unwrap()
        else {
            panic!("expected a capture");
        };
        let Change::BlockCreated(block_id) = c
            .dispatch(Command::CreateBlock {
                date: DAY,
                start_min: 540,
                end_min: 600,
                kind: BlockKind::Deep,
                flexibility: Flexibility::Committed,
                project: None,
                section: None,
            })
            .unwrap()
        else {
            panic!("expected a block");
        };
        c.dispatch(Command::Accept(id)).unwrap();
        assert_eq!(c.held().len(), 1);

        c.dispatch(Command::AcceptBlock(block_id)).unwrap();
        c.dispatch(Command::AcceptPlan { date: DAY }).unwrap();

        assert_eq!(c.get(id).unwrap().block_id, None);
        assert_eq!(c.held().len(), 1);
        assert_eq!(c.held()[0].task_id, id);
    }

    #[test]
    fn completing_a_held_task_frees_the_slot() {
        let tasks: Vec<Task> = (0..6)
            .map(|index| active(&format!("task {index}"), Priority::P4, Kind::Admin, 15))
            .collect();
        let mut c = controller(tasks.clone(), Vec::new(), Vec::new());
        for task in &tasks[..5] {
            c.dispatch(Command::Hold(task.id)).unwrap();
        }
        assert_eq!(
            c.dispatch(Command::Hold(tasks[5].id)),
            Err(DomainError::HeldFull)
        );

        c.dispatch(Command::Complete(tasks[0].id)).unwrap();

        assert_eq!(c.held().len(), 4);
        assert_eq!(c.sink().held().len(), 4);
        assert!(matches!(
            c.dispatch(Command::Hold(tasks[5].id)).unwrap(),
            Change::Held(_)
        ));
        assert_eq!(c.held().len(), HELD_MAX);
    }

    #[test]
    fn terminal_held_rows_are_hidden_and_do_not_use_capacity() {
        let mut done: Vec<Task> = (0..HELD_MAX)
            .map(|index| active(&format!("done {index}"), Priority::P4, Kind::Admin, 15))
            .collect();
        let held: Vec<HeldItem> = done
            .iter_mut()
            .enumerate()
            .map(|(index, task)| {
                task.complete(ts(2)).unwrap();
                HeldItem {
                    id: HeldId::new(),
                    task_id: task.id,
                    arrived_at: ts(1 + i64::try_from(index).unwrap()),
                    expires_at: ts(10_000),
                    proposed_action: ProposedAction::Defer,
                    created_at: ts(1),
                }
            })
            .collect();
        let live = active("live", Priority::P4, Kind::Admin, 15);
        let mut c = controller(
            done.into_iter().chain([live.clone()]).collect(),
            Vec::new(),
            held,
        );

        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        assert!(matches!(
            c.dispatch(Command::Hold(live.id)).unwrap(),
            Change::Held(_)
        ));
        assert_eq!(c.held().len(), 1);
    }

    #[test]
    fn dismissing_a_ghost_held_row_deletes_it() {
        let ghost = crate::TaskId::new();
        let item = HeldItem {
            id: HeldId::new(),
            task_id: ghost,
            arrived_at: ts(1),
            expires_at: ts(10_000),
            proposed_action: ProposedAction::Defer,
            created_at: ts(1),
        };
        let mut c = controller(Vec::new(), Vec::new(), vec![item.clone()]);

        let Change::HeldResolved { id, notice } = c
            .dispatch(Command::ResolveHeld {
                id: item.id,
                action: HeldResolution::Dismiss,
            })
            .unwrap()
        else {
            panic!("expected a resolution");
        };
        assert_eq!(id, item.id);
        assert!(notice.is_some());
        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        assert_eq!(c.sink().held(), [] as [HeldItem; 0]);
        let event = c.sink().events().last().unwrap();
        assert_eq!(event.kind, EventKind::HeldResolved);
        assert_eq!(
            event.after.as_ref().unwrap()["held_id"],
            item.id.to_string()
        );
        assert_eq!(
            event.after.as_ref().unwrap()["task"],
            serde_json::Value::Null
        );
    }

    #[test]
    fn expiry_skips_ghost_rows_and_resolves_the_rest() {
        let target = block(DAY, 540, 660);
        let incoming = active("incoming", Priority::P1, Kind::Deep, 30);
        let ghost = HeldItem {
            id: HeldId::new(),
            task_id: crate::TaskId::new(),
            arrived_at: ts(1),
            expires_at: ts(5),
            proposed_action: ProposedAction::Defer,
            created_at: ts(1),
        };
        let real = HeldItem {
            id: HeldId::new(),
            task_id: incoming.id,
            arrived_at: ts(2),
            expires_at: ts(5),
            proposed_action: ProposedAction::Defer,
            created_at: ts(2),
        };
        let mut c = controller(
            vec![incoming.clone()],
            vec![target.clone()],
            vec![real.clone(), ghost.clone()],
        );

        let resolved = c.expire_held(ts(10)).unwrap();

        assert_eq!(resolved, vec![ghost.id, real.id]);
        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        assert_eq!(c.get(incoming.id).unwrap().block_id, Some(target.id));
    }

    #[test]
    fn seeded_held_items_are_sorted_and_clamped() {
        let tasks: Vec<Task> = (0..6)
            .map(|index| active(&format!("seed {index}"), Priority::P4, Kind::Admin, 15))
            .collect();
        let arrivals = [50, 10, 60, 20, 40, 30];
        let held: Vec<HeldItem> = tasks
            .iter()
            .zip(arrivals)
            .map(|(task, arrived)| HeldItem {
                id: HeldId::new(),
                task_id: task.id,
                arrived_at: ts(arrived),
                expires_at: ts(10_000),
                proposed_action: ProposedAction::Defer,
                created_at: ts(arrived),
            })
            .collect();
        let c = controller(tasks, Vec::new(), held);

        let arrivals: Vec<Timestamp> = c.held().iter().map(|item| item.arrived_at).collect();
        assert_eq!(
            arrivals,
            vec![ts(10), ts(20), ts(30), ts(40), ts(50)],
            "the newest row is dropped when the seed exceeds the cap"
        );
    }

    #[test]
    fn stale_seed_rows_never_push_a_live_held_row_out_of_memory() {
        let mut terminal: Vec<Task> = (0..HELD_MAX)
            .map(|index| active(&format!("done {index}"), Priority::P4, Kind::Admin, 15))
            .collect();
        let mut held: Vec<HeldItem> = terminal
            .iter_mut()
            .enumerate()
            .map(|(index, task)| {
                task.complete(ts(2)).unwrap();
                HeldItem {
                    id: HeldId::new(),
                    task_id: task.id,
                    arrived_at: ts(1 + i64::try_from(index).unwrap()),
                    expires_at: ts(10_000),
                    proposed_action: ProposedAction::Defer,
                    created_at: ts(1),
                }
            })
            .collect();
        let live = active("live", Priority::P4, Kind::Deep, 30);
        held.push(HeldItem {
            id: HeldId::new(),
            task_id: live.id,
            arrived_at: ts(100),
            expires_at: ts(10_000),
            proposed_action: ProposedAction::Swap,
            created_at: ts(100),
        });
        let mut tasks = terminal;
        tasks.push(live.clone());
        let block = block(DAY, 540, 600);
        let mut c = controller(tasks, vec![block], held);

        assert_eq!(c.held().len(), 1);
        assert_eq!(c.held()[0].task_id, live.id);

        let proposal = c.proposal(DAY);
        assert!(
            proposal
                .blocks
                .iter()
                .all(|block| block.items.iter().all(|item| item.task_id != live.id))
        );
        assert!(
            proposal
                .unplanned
                .iter()
                .all(|item| item.task_id != live.id)
        );
        c.dispatch(Command::AcceptPlan { date: DAY }).unwrap();
        assert_eq!(c.get(live.id).unwrap().block_id, None);
        assert_eq!(c.held().len(), 1);
    }

    #[test]
    fn an_auto_hold_write_failure_does_not_fail_capture() {
        let mut c = controller(vec![], vec![block(DAY, 540, 600)], Vec::new());
        c.sink_mut().fail_next_held();

        let Change::Captured(id) = c.dispatch(Command::Capture("urgent !p1".into())).unwrap()
        else {
            panic!("expected a capture");
        };

        assert_eq!(c.get(id).unwrap().state, State::Inbox);
        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        assert_eq!(c.sink().held(), [] as [HeldItem; 0]);
        assert!(!c.sink().held_failure_armed());
        let events = c.sink().events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, EventKind::Captured);
    }

    #[test]
    fn a_delegated_capture_is_never_held() {
        let person = Person::new("Priya", None, ts(1)).unwrap();
        let today_block = block(DAY, 540, 660);
        let mut c = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects: Vec::new(),
                sections: Vec::new(),
                persons: vec![person],
                blocks: vec![today_block.clone()],
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: crate::calendar_events::CalendarPrefs::default(),
            },
            MemSink::seeded(Vec::new(), vec![today_block]),
            Box::new(FixedClock::at(DAY)),
        );

        let Change::Captured(id) = c
            .dispatch(Command::Capture("later /to:priya !p1".into()))
            .unwrap()
        else {
            panic!("expected a capture");
        };

        let task = c.get(id).unwrap();
        assert_eq!(task.title, "later");
        assert_eq!(task.state, State::Waiting);
        assert_eq!(task.block_id, None);
        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        assert_eq!(c.sink().held(), [] as [HeldItem; 0]);
        let events = c.sink().events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, EventKind::Captured);

        // The defensive guard refuses a direct hold as well.
        assert_eq!(c.dispatch(Command::Hold(id)), Err(DomainError::NotUrgent));
        assert_eq!(c.held(), [] as [&HeldItem; 0]);
    }

    #[test]
    fn resolving_a_stale_held_waiting_task_leaves_it_unplanned() {
        let mut waiting = Task::new("waiting", ts(1)).unwrap();
        waiting.delegate(PersonId::new(), DAY, DAY, ts(1)).unwrap();
        let item = held_for(&waiting, ts_within(DAY, 23, 59));
        let mut c = controller(
            vec![waiting.clone()],
            vec![block(DAY, 540, 660)],
            vec![item.clone()],
        );

        let Change::HeldResolved { notice, .. } = c
            .dispatch(Command::ResolveHeld {
                id: item.id,
                action: HeldResolution::Swap,
            })
            .unwrap()
        else {
            panic!("expected a held resolution");
        };
        assert!(notice.is_some());
        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        let task = c.get(waiting.id).unwrap();
        assert_eq!(task.state, State::Waiting);
        assert_eq!(task.block_id, None);
    }

    #[test]
    fn an_auto_hold_write_failure_does_not_fail_accept() {
        let mut c = controller(vec![], Vec::new(), Vec::new());
        let Change::Captured(id) = c.dispatch(Command::Capture("later !p1".into())).unwrap() else {
            panic!("expected a capture");
        };
        assert_eq!(c.held(), [] as [&HeldItem; 0], "no plan yet");
        c.dispatch(Command::CreateBlock {
            date: DAY,
            start_min: 540,
            end_min: 600,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
            project: None,
            section: None,
        })
        .unwrap();
        c.sink_mut().fail_next_held();

        assert_eq!(
            c.dispatch(Command::Accept(id)).unwrap(),
            Change::Accepted(id)
        );
        assert_eq!(c.get(id).unwrap().state, State::Active);
        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        assert_eq!(c.sink().held(), [] as [HeldItem; 0]);
        assert!(
            !c.sink().held_failure_armed(),
            "the injected held failure must have been consumed"
        );
        let events = c.sink().events();
        assert_eq!(events.len(), 3, "capture, block, and triage only");
        assert_eq!(events[0].kind, EventKind::Captured);
        assert_eq!(events[1].kind, EventKind::BlockCreated);
        assert_eq!(events[2].kind, EventKind::Triaged);
        assert!(
            events
                .iter()
                .all(|event| event.kind != EventKind::HeldArrived),
            "a failed held write must not leave a HeldArrived event"
        );
    }

    #[test]
    fn an_auto_hold_write_failure_does_not_fail_a_priority_change() {
        let mut c = controller(vec![], Vec::new(), Vec::new());
        let Change::Captured(id) = c.dispatch(Command::Capture("later".into())).unwrap() else {
            panic!("expected a capture");
        };
        c.dispatch(Command::CreateBlock {
            date: DAY,
            start_min: 540,
            end_min: 600,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
            project: None,
            section: None,
        })
        .unwrap();
        c.sink_mut().fail_next_held();

        assert_eq!(
            c.dispatch(Command::SetPriority {
                id,
                priority: Priority::P1,
            })
            .unwrap(),
            Change::Updated(id)
        );
        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        assert_eq!(c.sink().held(), [] as [HeldItem; 0]);
        assert!(!c.sink().held_failure_armed());
        let events = c.sink().events();
        assert_eq!(events.last().unwrap().kind, EventKind::PriorityChanged);
        assert!(
            events
                .iter()
                .all(|event| event.kind != EventKind::HeldArrived)
        );
    }

    #[test]
    fn a_failed_resolution_leaves_the_held_row_and_task_unchanged() {
        let target = block(DAY, 540, 660);
        let incoming = active("incoming", Priority::P1, Kind::Deep, 30);
        let item = held_for(&incoming, ts(10_000));
        let mut c = controller(vec![incoming.clone()], vec![target], vec![item.clone()]);
        c.sink_mut().fail_next_held();

        assert!(matches!(
            c.dispatch(Command::ResolveHeld {
                id: item.id,
                action: HeldResolution::Defer,
            }),
            Err(DomainError::Persistence(_))
        ));
        assert_eq!(c.held().len(), 1);
        assert_eq!(c.held()[0].id, item.id);
        assert_eq!(c.get(incoming.id).unwrap().block_id, None);
        assert_eq!(c.sink().held().len(), 1);
        assert_eq!(c.sink().events().len(), 0);
    }

    #[test]
    fn defer_at_twelve_thirty_skips_a_morning_block_with_room() {
        let morning = block(DAY, 540, 660);
        let afternoon = block(DAY, 780, 840);
        let incoming = active("incoming", Priority::P1, Kind::Deep, 30);
        let item = held_for(&incoming, ts(10_000));
        let mut c = controller_with_clock(
            vec![incoming.clone()],
            vec![morning, afternoon.clone()],
            vec![item.clone()],
            FixedClock {
                now: ts_within(DAY, 12, 30),
                date: DAY,
            },
        );

        c.dispatch(Command::ResolveHeld {
            id: item.id,
            action: HeldResolution::Defer,
        })
        .unwrap();

        assert_eq!(
            c.get(incoming.id).unwrap().block_id,
            Some(afternoon.id),
            "a block that ended at 11:00 is not a defer target at 12:30"
        );
    }

    #[test]
    fn defer_at_six_pm_does_not_reuse_a_morning_block() {
        let morning = block(DAY, 540, 660);
        let incoming = active("incoming", Priority::P1, Kind::Deep, 30);
        let item = held_for(&incoming, ts(10_000));
        let mut c = controller_with_clock(
            vec![incoming.clone()],
            vec![morning],
            vec![item.clone()],
            FixedClock {
                now: ts_within(DAY, 18, 0),
                date: DAY,
            },
        );

        assert!(matches!(
            c.dispatch(Command::ResolveHeld {
                id: item.id,
                action: HeldResolution::Defer,
            })
            .unwrap(),
            Change::HeldResolved {
                notice: Some(_),
                ..
            }
        ));
        assert_eq!(c.get(incoming.id).unwrap().block_id, None);
    }

    #[test]
    fn swap_preview_ignores_morning_blocks_after_they_pass() {
        let morning = block(DAY, 540, 660);
        let afternoon = block(DAY, 780, 840);
        let incoming = active("incoming", Priority::P1, Kind::Deep, 30);
        let item = held_for(&incoming, ts(10_000));
        let c = controller_with_clock(
            vec![incoming],
            vec![morning.clone(), afternoon.clone()],
            vec![item.clone()],
            FixedClock {
                now: ts_within(DAY, 12, 30),
                date: DAY,
            },
        );
        assert_eq!(
            c.hold_preview(item.id).map(|preview| preview.block_id),
            Some(afternoon.id),
            "the containing/later block wins over a passed morning block"
        );

        let incoming = active("late", Priority::P1, Kind::Deep, 30);
        let item = held_for(&incoming, ts(10_000));
        let c = controller_with_clock(
            vec![incoming],
            vec![morning],
            vec![item.clone()],
            FixedClock {
                now: ts_within(DAY, 18, 0),
                date: DAY,
            },
        );
        assert_eq!(c.hold_preview(item.id), None);
    }
}

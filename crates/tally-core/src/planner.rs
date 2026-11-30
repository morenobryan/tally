//! Deterministic planner scoring and capacity-aware proposals.
//!
//! The planner ranks `active` tasks for a day's blocks. Scoring is a pure
//! function of the task, the target block, the project starvation map, the
//! local date, and the current instant: no clock is read and no state is kept,
//! so identical inputs always produce identical scores and explanations.
//!
//! Every weight lives in `WEIGHTS`. A contribution either fires or does not;
//! [`ScoredTask::reasons`] holds one human-readable string per contribution
//! that fired, ordered by absolute weight (strongest first), so [`explain`] can
//! join the top three without re-scoring.
//!
//! [`propose`] turns that ranking into a [`DayProposal`]: it fills each block
//! from its date and start time with compatible tasks in planner order, never
//! exceeding the block's capacity. The WIP cap deliberately plays no part here:
//! the cap gates starting work through [`crate::wip::can_start`], while a
//! proposal only plans it.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;

use crate::day::{Block, BlockId, BlockKind, Flexibility};
use crate::entities::ProjectId;
use crate::ids::TaskId;
use crate::task::{Kind, Priority, State, Task};
use crate::time::{LocalDate, Timestamp};

/// Seconds in one whole day, used for instant-based starvation and snooze.
const SECONDS_PER_DAY: i64 = 86_400;

/// Every score contribution.
///
/// The struct is one table so a reader can see the whole ranking at once and a
/// test can pin each number.
#[derive(Debug, Clone, Copy)]
struct Weights {
    /// Priority weights, P1 through P4.
    priority: [i64; 4],
    /// Deadline already passed.
    deadline_overdue: i64,
    /// Deadline falls today.
    deadline_today: i64,
    /// Deadline falls one or two days out.
    deadline_soon: i64,
    /// Deadline falls three to six days out.
    deadline_this_week: i64,
    /// Due date falls today.
    due_today: i64,
    /// Due date falls one or two days out.
    due_soon: i64,
    /// Due date already passed.
    due_past: i64,
    /// The block focuses on the task's project.
    project_focus: i64,
    /// Per day a project has had no block.
    project_starvation_per_day: i64,
    /// Cap on project starvation.
    project_starvation_cap: i64,
    /// Per whole day the task has been `active`.
    task_starvation_per_day: i64,
    /// Cap on task starvation.
    task_starvation_cap: i64,
    /// Snooze elapsed less than 24 hours ago.
    snooze_recent: i64,
    /// Snooze elapsed 24 hours ago or longer.
    snooze_old: i64,
}

const WEIGHTS: Weights = Weights {
    priority: [1_000, 300, 150, 0],
    deadline_overdue: 900,
    deadline_today: 500,
    deadline_soon: 200,
    deadline_this_week: 60,
    due_today: 200,
    due_soon: 80,
    due_past: 120,
    project_focus: 150,
    project_starvation_per_day: 40,
    project_starvation_cap: 200,
    task_starvation_per_day: 5,
    task_starvation_cap: 100,
    snooze_recent: -80,
    snooze_old: -20,
};

/// A task with its planner score and the contributions that produced it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoredTask<'a> {
    /// The task being scored.
    pub task: &'a Task,
    /// Sum of every contribution that fired.
    pub score: i64,
    /// Human-readable contributions, strongest first by absolute weight.
    pub reasons: Vec<String>,
}

/// Scores `task` for planning on `today`.
///
/// `block` is the block the task is being considered for, if any; only its
/// `project_id` matters for scoring. `project_idle_days` maps each project
/// to the number of days it has gone without a block, as observed by the
/// caller before this call. `now` is the instant used for the snooze penalty
/// and for measuring task starvation.
///
/// Date-only terms compare whole local days: a deadline before `today` scores
/// `WEIGHTS.deadline_overdue`, exactly `today` scores `WEIGHTS.deadline_today`,
/// and later deadlines fall into the soon and this-week buckets. Due dates use
/// the same day differences with their own table entries.
///
/// Task starvation uses [`Task::activated_at`] as the instant a task entered
/// `active`, falling back to [`Task::created_at`] for rows that predate the
/// field. Only whole elapsed days count, and only while the task is
/// [`State::Active`].
///
/// A snooze that is still in the future contributes nothing because such tasks
/// are hidden from proposals. A snooze that has elapsed contributes
/// `WEIGHTS.snooze_recent` within its first 24 hours and `WEIGHTS.snooze_old`
/// afterwards.
///
/// The result depends on nothing but the arguments, so scoring a task never
/// depends on which other tasks are being scored.
#[must_use]
pub fn score_task<'a, S: BuildHasher>(
    task: &'a Task,
    today: LocalDate,
    block: Option<&Block>,
    project_idle_days: &HashMap<ProjectId, u32, S>,
    now: Timestamp,
) -> ScoredTask<'a> {
    let mut contributions: Vec<(i64, String)> = Vec::with_capacity(8);

    let (priority_weight, priority_label) = match task.priority {
        Priority::P1 => (WEIGHTS.priority[0], "P1"),
        Priority::P2 => (WEIGHTS.priority[1], "P2"),
        Priority::P3 => (WEIGHTS.priority[2], "P3"),
        Priority::P4 => (WEIGHTS.priority[3], "P4"),
    };
    contributions.push((priority_weight, priority_label.to_owned()));

    if let Some(deadline) = task.deadline_on {
        let days = i64::from((deadline - today).get_days());
        if days < 0 {
            contributions.push((WEIGHTS.deadline_overdue, "deadline overdue".to_owned()));
        } else if days == 0 {
            contributions.push((WEIGHTS.deadline_today, "deadline today".to_owned()));
        } else if days <= 2 {
            contributions.push((WEIGHTS.deadline_soon, in_days("deadline", days)));
        } else if days <= 6 {
            contributions.push((WEIGHTS.deadline_this_week, in_days("deadline", days)));
        }
    }

    if let Some(due) = task.due_on {
        let days = i64::from((due - today).get_days());
        if days == 0 {
            contributions.push((WEIGHTS.due_today, "due today".to_owned()));
        } else if days > 0 && days <= 2 {
            contributions.push((WEIGHTS.due_soon, in_days("due", days)));
        } else if days < 0 {
            contributions.push((WEIGHTS.due_past, "due date passed".to_owned()));
        }
    }

    if let (Some(block), Some(project)) = (block, task.project_id)
        && block.project_id == Some(project)
    {
        contributions.push((WEIGHTS.project_focus, "project focus".to_owned()));
    }

    if let Some(project) = task.project_id
        && let Some(days) = project_idle_days.get(&project).copied()
    {
        let days = i64::from(days);
        if days > 0 {
            let weight =
                (days * WEIGHTS.project_starvation_per_day).min(WEIGHTS.project_starvation_cap);
            contributions.push((weight, for_days("project idle", days)));
        }
    }

    // `activated_at` marks the current active spell; rows written before the
    // field fall back to `created_at` as their best available activation time.
    if task.state == State::Active {
        let since = task.activated_at.unwrap_or(task.created_at);
        let seconds = now.duration_since(since).as_secs().max(0);
        let days = seconds / SECONDS_PER_DAY;
        if days > 0 {
            let weight = (days * WEIGHTS.task_starvation_per_day).min(WEIGHTS.task_starvation_cap);
            contributions.push((weight, for_days("active", days)));
        }
    }

    if let Some(until) = task.snooze_until
        && until <= now
    {
        let elapsed = now.duration_since(until).as_secs();
        if elapsed < SECONDS_PER_DAY {
            contributions.push((
                WEIGHTS.snooze_recent,
                "snoozed less than a day ago".to_owned(),
            ));
        } else {
            contributions.push((WEIGHTS.snooze_old, "snoozed over a day ago".to_owned()));
        }
    }

    // The priority is always the first contribution and P4 weighs zero, so a
    // bare P4 is dropped whenever another reason explains the score.
    if task.priority == Priority::P4 && contributions.len() > 1 {
        contributions.remove(0);
    }

    let score = contributions.iter().map(|(weight, _)| weight).sum();
    // Stable sort: equal magnitudes keep the table order above.
    contributions.sort_by_key(|contribution| std::cmp::Reverse(contribution.0.unsigned_abs()));
    ScoredTask {
        task,
        score,
        reasons: contributions
            .into_iter()
            .map(|(_, reason)| reason)
            .collect(),
    }
}

/// Joins the three strongest reasons in `scored` with `" · "`.
#[must_use]
pub fn explain(scored: &ScoredTask<'_>) -> String {
    scored
        .reasons
        .iter()
        .take(3)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Returns the documented ordering key for `scored`.
///
/// The tuple is `(negated score, due_is_absent, due, created_at, id)`. The
/// score is negated so that a plain ascending sort by this key is
/// score-descending, which is the documented proposal order. `due_is_absent`
/// puts dated tasks before undated ones, and [`LocalDate::MAX`] stands in for
/// an absent due date so the date element stays comparable. The whole tuple is
/// unique per task, so sorting by it is total.
#[must_use]
pub const fn sort_key(scored: &ScoredTask<'_>) -> (i64, bool, LocalDate, Timestamp, TaskId) {
    let due = scored.task.due_on;
    let due_date = match due {
        Some(date) => date,
        None => LocalDate::MAX,
    };
    (
        -scored.score,
        due.is_none(),
        due_date,
        scored.task.created_at,
        scored.task.id,
    )
}

/// Orders proposals by score descending, then due date ascending with undated
/// tasks last, then creation instant ascending, then id ascending.
///
/// This is exactly [`sort_key`]'s derived ordering.
#[must_use]
pub fn compare(a: &ScoredTask<'_>, b: &ScoredTask<'_>) -> Ordering {
    sort_key(a).cmp(&sort_key(b))
}

/// One task in a [`BlockProposal`] or in [`DayProposal::unplanned`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposalItem {
    /// The task being placed, or left out of the plan.
    pub task_id: TaskId,
    /// Estimated minutes the task needs. An explicit `Some(0)` is a
    /// legitimate zero-minute item, not a missing estimate.
    pub minutes: u16,
    /// The strongest reasons for the task's planner position, as [`explain`]
    /// joins them.
    pub explanation: String,
}

/// The planner's fill of one block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockProposal {
    /// The block being filled.
    pub block_id: BlockId,
    /// Tasks placed in the block, in planner order.
    pub items: Vec<ProposalItem>,
    /// Minutes committed to the block, including occupancy supplied to
    /// [`propose`] before this proposal. For an empty supplied map this is the
    /// sum of [`BlockProposal::items`], never above
    /// [`BlockProposal::capacity_min`].
    pub used_min: u16,
    /// The block's whole length in minutes.
    pub capacity_min: u16,
    /// Tasks that could not enter this block because their estimate exceeds the
    /// block's whole capacity, with that estimate. Larger blocks later in the
    /// day may still take them.
    pub oversized: Vec<(TaskId, u16)>,
}

/// The planner's proposal for one day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayProposal {
    /// The day the proposal was built for.
    pub date: LocalDate,
    /// Filled blocks for [`DayProposal::date`], in start, end, and id order.
    pub blocks: Vec<BlockProposal>,
    /// Every candidate the blocks did not take, in planner order.
    pub unplanned: Vec<ProposalItem>,
}

/// Returns whether `task`'s kind may enter `block`.
///
/// A [`Flexibility::Flexible`] block accepts every kind. A
/// [`Flexibility::Committed`] block accepts only its own kind: `Deep` tasks in
/// `Deep` blocks, `Reactive` in `Reactive`, and `Admin` in `Admin`.
#[must_use]
pub const fn task_fits(task: &Task, block: &Block) -> bool {
    matches!(block.flexibility, Flexibility::Flexible)
        || matches!(
            (task.kind, block.kind),
            (Kind::Deep, BlockKind::Deep)
                | (Kind::Reactive, BlockKind::Reactive)
                | (Kind::Admin, BlockKind::Admin)
        )
}

/// Builds a proposal that fills `blocks` with `tasks` without exceeding any
/// block's capacity.
///
/// Every task in `tasks` is a candidate; callers are expected to pass the day's
/// candidate set already filtered (for example to [`State::Active`] tasks that
/// are not snoozed). `today` and `now` are forwarded to [`score_task`].
///
/// Only blocks on `today` are filled; a block on another date is ignored.
/// `used_min` supplies the minutes already committed to each block by tasks
/// the caller does not pass in `tasks` (for example tasks already planned).
/// Those minutes count against the block's capacity from the start and are
/// included in [`BlockProposal::used_min`].
///
/// Blocks are visited in start, end, and id order. For each block the remaining
/// compatible tasks are scored against that block and sorted by [`sort_key`];
/// the planner then walks that order and places each task whose estimate still
/// fits the remaining minutes. A task whose estimate exceeds the block's whole
/// capacity is recorded in [`BlockProposal::oversized`] and left available for
/// a later, larger block. Tasks are placed at most once, and duplicate ids in
/// `tasks` are collapsed at entry, keeping the first occurrence.
/// Everything not placed becomes [`DayProposal::unplanned`], ordered by
/// [`sort_key`] with no block. Estimates are
/// [`Task::estimate_min`] or, when absent, the kind's
/// [`Kind::default_estimate_min`]; an explicit `Some(0)` is a legitimate
/// zero-minute item, not a missing estimate.
///
/// The proposal is a pure function of its arguments. Sorting keys are total and
/// output order never depends on the input slice order; when the same id
/// appears with different contents, the first occurrence wins.
///
/// The WIP cap does not limit planning: it gates starting work through
/// [`crate::wip::can_start`], not proposing it.
#[must_use]
pub fn propose<S: BuildHasher>(
    tasks: &[&Task],
    blocks: &[Block],
    today: LocalDate,
    now: Timestamp,
    project_idle_days: &HashMap<ProjectId, u32, S>,
    used_min: &HashMap<BlockId, u16, S>,
) -> DayProposal {
    // One candidate per task id; the first occurrence wins.
    let mut seen: HashSet<TaskId> = HashSet::new();
    let candidates: Vec<&Task> = tasks
        .iter()
        .copied()
        .filter(|task| seen.insert(task.id))
        .collect();

    let mut ordered_blocks: Vec<&Block> =
        blocks.iter().filter(|block| block.date == today).collect();
    ordered_blocks.sort_by_key(|block| (block.start_min, block.end_min, block.id));

    let mut placed: HashSet<TaskId> = HashSet::new();
    let mut block_proposals = Vec::with_capacity(ordered_blocks.len());

    for block in ordered_blocks {
        let capacity_min = block.duration_min();
        let mut used_min = used_min.get(&block.id).copied().unwrap_or(0);
        let mut items = Vec::new();
        let mut oversized = Vec::new();
        let mut oversized_ids: HashSet<TaskId> = HashSet::new();

        let mut ranked: Vec<ScoredTask<'_>> = candidates
            .iter()
            .copied()
            .filter(|task| !placed.contains(&task.id) && task_fits(task, block))
            .map(|task| score_task(task, today, Some(block), project_idle_days, now))
            .collect();
        ranked.sort_by_key(|scored| sort_key(scored));

        for scored in ranked {
            if placed.contains(&scored.task.id) {
                continue;
            }
            let minutes = estimate_min(scored.task);
            if minutes > capacity_min {
                if oversized_ids.insert(scored.task.id) {
                    oversized.push((scored.task.id, minutes));
                }
                continue;
            }
            let Some(total) = used_min.checked_add(minutes) else {
                continue;
            };
            if total > capacity_min {
                continue;
            }
            used_min = total;
            placed.insert(scored.task.id);
            items.push(ProposalItem {
                task_id: scored.task.id,
                minutes,
                explanation: explain(&scored),
            });
        }

        block_proposals.push(BlockProposal {
            block_id: block.id,
            items,
            used_min,
            capacity_min,
            oversized,
        });
    }

    let mut unplanned_scored: Vec<ScoredTask<'_>> = candidates
        .iter()
        .copied()
        .filter(|task| !placed.contains(&task.id))
        .map(|task| score_task(task, today, None, project_idle_days, now))
        .collect();
    unplanned_scored.sort_by_key(|scored| sort_key(scored));
    let unplanned = unplanned_scored
        .into_iter()
        .map(|scored| ProposalItem {
            task_id: scored.task.id,
            minutes: estimate_min(scored.task),
            explanation: explain(&scored),
        })
        .collect();

    DayProposal {
        date: today,
        blocks: block_proposals,
        unplanned,
    }
}

/// Finds the earliest block that can take `task`, with the minutes it would
/// spend there.
///
/// Only blocks on `date` are considered; a block on another date never matches,
/// so callers pass the day's blocks. The first block in start, end, and id order
/// whose kind accepts the task and whose remaining minutes are at least the
/// task's estimate wins. `used_min` supplies the minutes already committed in
/// each block; a block missing from the map is empty, and an absent estimate
/// falls back to the kind's default. The map is the only source of occupancy,
/// so a task's current block is accounted for by the caller that supplied the
/// map.
#[must_use]
/// Returns the first compatible block on `date` with room for `task`.
///
/// Blocks are visited in start, end, and id order. When `after_min` is
/// [`Some`], only blocks ending after that local minute are considered, and the
/// block containing the minute is tried first, then the remaining later blocks.
/// A [`None`] `after_min` ignores the clock, which is what a future date needs.
/// Blocks whose committed minutes already reach their capacity are skipped.
pub fn next_fit<S: BuildHasher>(
    blocks: &[Block],
    task: &Task,
    date: LocalDate,
    used_min: &HashMap<BlockId, u16, S>,
    after_min: Option<u16>,
) -> Option<(BlockId, u16)> {
    let mut ordered_blocks: Vec<&Block> = blocks
        .iter()
        .filter(|block| block.date == date)
        .filter(|block| after_min.is_none_or(|minute| block.end_min > minute))
        .collect();
    ordered_blocks.sort_by_key(|block| (block.start_min, block.end_min, block.id));
    if let Some(minute) = after_min
        && let Some(index) = ordered_blocks
            .iter()
            .position(|block| block.contains(minute))
    {
        let current = ordered_blocks.remove(index);
        ordered_blocks.insert(0, current);
    }
    let minutes = estimate_min(task);
    ordered_blocks.into_iter().find_map(|block| {
        if !task_fits(task, block) {
            return None;
        }
        let used = used_min.get(&block.id).copied().unwrap_or(0);
        (used.checked_add(minutes)? <= block.duration_min()).then_some((block.id, minutes))
    })
}

/// Returns the earliest free interval of `duration` minutes on `date`.
///
/// Only blocks on `date` occupy time; a block on another date is ignored.
/// Occupied time is counted over the whole day, not just the planning window,
/// but a returned slot always lies within 07:00–21:00. Gaps are half-open, so a
/// block ending at 09:00 leaves 09:00 free. `duration` must be positive; a
/// zero-minute request has no representable block and returns [`None`].
///
/// The search is deterministic: occupied blocks are ordered by start, end, and
/// id, and the first gap that fits is returned. Callers moving one block should
/// omit that block from `blocks` so it does not occupy its own destination.
#[must_use]
pub fn find_slot(blocks: &[Block], duration: u16, date: LocalDate) -> Option<(u16, u16)> {
    const WINDOW_START: u16 = 7 * 60;
    const WINDOW_END: u16 = 21 * 60;

    if duration == 0 {
        return None;
    }
    let mut occupied: Vec<&Block> = blocks.iter().filter(|block| block.date == date).collect();
    occupied.sort_by_key(|block| (block.start_min, block.end_min, block.id));

    let mut candidate = WINDOW_START;
    for block in occupied {
        if block.end_min <= candidate {
            continue;
        }
        if block.start_min >= candidate {
            let end = candidate.checked_add(duration)?;
            if end <= block.start_min.min(WINDOW_END) {
                return Some((candidate, end));
            }
        }
        candidate = candidate.max(block.end_min);
        if candidate >= WINDOW_END {
            return None;
        }
    }
    let end = candidate.checked_add(duration)?;
    (end <= WINDOW_END).then_some((candidate, end))
}

/// Returns the minutes `task` is planned to take.
///
/// An explicit `Some(0)` counts as a zero-minute task; only `None` falls back
/// to the kind's default.
fn estimate_min(task: &Task) -> u16 {
    task.estimate_min
        .unwrap_or_else(|| task.kind.default_estimate_min())
}

/// Formats a whole-day reason such as `deadline in 3 days`.
fn in_days(prefix: &str, days: i64) -> String {
    if days == 1 {
        format!("{prefix} in 1 day")
    } else {
        format!("{prefix} in {days} days")
    }
}

/// Formats a whole-day reason such as `active for 3 days`.
fn for_days(prefix: &str, days: i64) -> String {
    if days == 1 {
        format!("{prefix} for 1 day")
    } else {
        format!("{prefix} for {days} days")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::day::{BlockKind, Flexibility};
    use crate::entities::ProjectId;
    use crate::task::{Kind, Priority, State, Task};
    use crate::test_support::{date, ts};
    use jiff::ToSpan;
    use proptest::prelude::*;

    const TODAY: LocalDate = date(2026, 12, 1);
    const DAY_MS: i64 = 86_400_000;
    /// The instant the default helpers score at: 100 days after the epoch.
    const NOW_MS: i64 = 100 * DAY_MS;

    fn empty_task() -> Task {
        let mut task = Task::new("task", ts(0)).unwrap();
        task.created_at = ts(0);
        task.updated_at = ts(0);
        task
    }

    fn task_with_id(encoded: &str) -> Task {
        let mut task = empty_task();
        task.id = encoded.parse().unwrap();
        task
    }

    fn block_targeting(project_id: Option<ProjectId>) -> Block {
        let mut block = Block::new(
            TODAY,
            540,
            600,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(0),
        )
        .unwrap();
        block.project_id = project_id;
        block
    }

    fn scored(task: &Task) -> ScoredTask<'_> {
        score_task(task, TODAY, None, &HashMap::new(), ts(NOW_MS))
    }

    #[test]
    fn weights_are_pinned() {
        assert_eq!(WEIGHTS.priority, [1_000, 300, 150, 0]);
        assert_eq!(WEIGHTS.deadline_overdue, 900);
        assert_eq!(WEIGHTS.deadline_today, 500);
        assert_eq!(WEIGHTS.deadline_soon, 200);
        assert_eq!(WEIGHTS.deadline_this_week, 60);
        assert_eq!(WEIGHTS.due_today, 200);
        assert_eq!(WEIGHTS.due_soon, 80);
        assert_eq!(WEIGHTS.due_past, 120);
        assert_eq!(WEIGHTS.project_focus, 150);
        assert_eq!(WEIGHTS.project_starvation_per_day, 40);
        assert_eq!(WEIGHTS.project_starvation_cap, 200);
        assert_eq!(WEIGHTS.task_starvation_per_day, 5);
        assert_eq!(WEIGHTS.task_starvation_cap, 100);
        assert_eq!(WEIGHTS.snooze_recent, -80);
        assert_eq!(WEIGHTS.snooze_old, -20);
    }

    #[test]
    fn priority_weights_are_exact() {
        for (priority, expected, label) in [
            (Priority::P1, 1_000, "P1"),
            (Priority::P2, 300, "P2"),
            (Priority::P3, 150, "P3"),
            (Priority::P4, 0, "P4"),
        ] {
            let mut task = empty_task();
            task.priority = priority;
            let result = scored(&task);
            assert_eq!(result.score, expected, "{label}");
            assert_eq!(result.reasons, vec![label], "{label}");
        }
    }

    #[test]
    fn deadline_weights_use_day_differences() {
        let cases = [
            (-1_i64, 900_i64, Some("deadline overdue")),
            (0, 500, Some("deadline today")),
            (1, 200, Some("deadline in 1 day")),
            (2, 200, Some("deadline in 2 days")),
            (3, 60, Some("deadline in 3 days")),
            (6, 60, Some("deadline in 6 days")),
            (7, 0, None),
            (30, 0, None),
        ];
        for (days, expected, reason) in cases {
            let mut task = empty_task();
            task.deadline_on = Some(TODAY.saturating_add(days.days()));
            let result = scored(&task);
            assert_eq!(result.score, expected, "deadline in {days} days");
            match reason {
                Some(reason) => assert!(
                    result.reasons.contains(&reason.to_owned()),
                    "missing {reason:?} in {:?}",
                    result.reasons
                ),
                None => assert!(
                    !result
                        .reasons
                        .iter()
                        .any(|reason| reason.starts_with("deadline")),
                    "unexpected deadline reason in {:?}",
                    result.reasons
                ),
            }
        }
    }

    #[test]
    fn due_weights_use_day_differences() {
        let cases = [
            (-1_i64, 120_i64, Some("due date passed")),
            (0, 200, Some("due today")),
            (1, 80, Some("due in 1 day")),
            (2, 80, Some("due in 2 days")),
            (3, 0, None),
            (7, 0, None),
        ];
        for (days, expected, reason) in cases {
            let mut task = empty_task();
            task.due_on = Some(TODAY.saturating_add(days.days()));
            let result = scored(&task);
            assert_eq!(result.score, expected, "due in {days} days");
            match reason {
                Some(reason) => assert!(
                    result.reasons.contains(&reason.to_owned()),
                    "missing {reason:?} in {:?}",
                    result.reasons
                ),
                None => assert!(
                    !result
                        .reasons
                        .iter()
                        .any(|reason| reason.starts_with("due")),
                    "unexpected due reason in {:?}",
                    result.reasons
                ),
            }
        }
    }

    #[test]
    fn priority_deadline_and_due_stack_and_order_by_weight() {
        let mut task = empty_task();
        task.priority = Priority::P2;
        task.deadline_on = Some(TODAY);
        task.due_on = Some(TODAY);
        let result = scored(&task);
        assert_eq!(result.score, 300 + 500 + 200);
        assert_eq!(result.reasons, vec!["deadline today", "P2", "due today"]);
    }

    #[test]
    fn project_focus_only_applies_to_the_target_project() {
        let project = ProjectId::new();
        let other = ProjectId::new();
        let mut task = empty_task();
        task.project_id = Some(project);

        let focused = block_targeting(Some(project));
        let elsewhere = block_targeting(Some(other));
        let unfocused = block_targeting(None);
        let map = HashMap::new();

        let with_focus = score_task(&task, TODAY, Some(&focused), &map, ts(NOW_MS));
        let without_focus = score_task(&task, TODAY, Some(&elsewhere), &map, ts(NOW_MS));
        let no_target = score_task(&task, TODAY, Some(&unfocused), &map, ts(NOW_MS));

        assert_eq!(with_focus.score, 150);
        assert_eq!(with_focus.score, without_focus.score + 150);
        assert_eq!(with_focus.score, no_target.score + 150);
        assert!(with_focus.reasons.contains(&"project focus".to_owned()));
        assert!(!without_focus.reasons.contains(&"project focus".to_owned()));
        assert!(!no_target.reasons.contains(&"project focus".to_owned()));
    }

    #[test]
    fn a_task_without_a_project_never_gets_project_focus() {
        let project = ProjectId::new();
        let task = empty_task();
        let focused = block_targeting(Some(project));
        let result = score_task(&task, TODAY, Some(&focused), &HashMap::new(), ts(NOW_MS));
        assert_eq!(result.score, 0);
        assert!(!result.reasons.contains(&"project focus".to_owned()));
    }

    #[test]
    fn project_starvation_is_per_day_and_capped() {
        let project = ProjectId::new();
        let mut task = empty_task();
        task.project_id = Some(project);
        let mut map = HashMap::new();

        map.insert(project, 3);
        let result = score_task(&task, TODAY, None, &map, ts(NOW_MS));
        assert_eq!(result.score, 120);
        assert!(
            result
                .reasons
                .contains(&"project idle for 3 days".to_owned())
        );

        map.insert(project, 4);
        assert_eq!(score_task(&task, TODAY, None, &map, ts(NOW_MS)).score, 160);

        map.insert(project, 5);
        assert_eq!(score_task(&task, TODAY, None, &map, ts(NOW_MS)).score, 200);

        map.insert(project, 30);
        assert_eq!(score_task(&task, TODAY, None, &map, ts(NOW_MS)).score, 200);
    }

    #[test]
    fn project_starvation_needs_a_project_and_a_nonzero_count() {
        let project = ProjectId::new();
        let mut task = empty_task();
        task.project_id = Some(project);

        let mut map = HashMap::new();
        map.insert(project, 0);
        assert_eq!(score_task(&task, TODAY, None, &map, ts(NOW_MS)).score, 0);

        let other = ProjectId::new();
        map.clear();
        map.insert(other, 9);
        assert_eq!(score_task(&task, TODAY, None, &map, ts(NOW_MS)).score, 0);

        let unassigned = empty_task();
        assert_eq!(
            score_task(&unassigned, TODAY, None, &map, ts(NOW_MS)).score,
            0
        );
    }

    #[test]
    fn task_starvation_counts_whole_days_since_activation_with_a_creation_fallback() {
        let now = ts(NOW_MS);

        let mut task = empty_task();
        task.state = State::Active;
        task.created_at = ts(NOW_MS - 3 * DAY_MS);
        let result = score_task(&task, TODAY, None, &HashMap::new(), now);
        assert_eq!(result.score, 15);
        assert!(result.reasons.contains(&"active for 3 days".to_owned()));

        // Three days plus almost one more: only whole days count.
        task.created_at = ts(NOW_MS - (4 * DAY_MS - 1_000));
        let result = score_task(&task, TODAY, None, &HashMap::new(), now);
        assert_eq!(result.score, 15);

        // One whole day reads in the singular.
        task.created_at = ts(NOW_MS - DAY_MS);
        let result = score_task(&task, TODAY, None, &HashMap::new(), now);
        assert_eq!(result.score, 5);
        assert!(result.reasons.contains(&"active for 1 day".to_owned()));

        // The cap is 100, reached after twenty whole days.
        task.created_at = ts(NOW_MS - 30 * DAY_MS);
        assert_eq!(
            score_task(&task, TODAY, None, &HashMap::new(), now).score,
            100
        );
    }

    #[test]
    fn task_starvation_prefers_the_activation_instant() {
        let now = ts(NOW_MS);
        let mut task = empty_task();
        task.state = State::Active;
        task.created_at = ts(NOW_MS - 10 * DAY_MS);
        task.activated_at = Some(ts(NOW_MS - 2 * DAY_MS));

        let result = score_task(&task, TODAY, None, &HashMap::new(), now);
        assert_eq!(result.score, 10);
        assert!(result.reasons.contains(&"active for 2 days".to_owned()));

        task.state = State::Inbox;
        assert_eq!(
            score_task(&task, TODAY, None, &HashMap::new(), now).score,
            0
        );
    }

    #[test]
    fn task_starvation_ignores_non_active_states_and_future_creation() {
        let now = ts(NOW_MS);

        let mut inbox = empty_task();
        inbox.created_at = ts(NOW_MS - 10 * DAY_MS);
        let result = score_task(&inbox, TODAY, None, &HashMap::new(), now);
        assert_eq!(result.score, 0);
        assert!(
            !result
                .reasons
                .iter()
                .any(|reason| reason.starts_with("active"))
        );

        let mut active = empty_task();
        active.state = State::Active;
        active.created_at = ts(NOW_MS + DAY_MS);
        assert_eq!(
            score_task(&active, TODAY, None, &HashMap::new(), now).score,
            0
        );
    }

    #[test]
    fn snooze_penalty_depends_on_how_long_ago_it_elapsed() {
        let map = HashMap::new();
        let now = ts(NOW_MS);
        let cases = [
            (-3_600_000_i64, -80_i64, Some("snoozed less than a day ago")),
            (0, -80, Some("snoozed less than a day ago")),
            (-DAY_MS, -20, Some("snoozed over a day ago")),
            (-25 * 3_600_000, -20, Some("snoozed over a day ago")),
            (3_600_000, 0, None),
        ];
        for (offset, expected, reason) in cases {
            let mut task = empty_task();
            task.snooze_until = Some(ts(NOW_MS + offset));
            let result = score_task(&task, TODAY, None, &map, now);
            assert_eq!(result.score, expected, "snooze offset {offset}ms");
            match reason {
                Some(reason) => assert!(
                    result.reasons.contains(&reason.to_owned()),
                    "missing {reason:?} in {:?}",
                    result.reasons
                ),
                None => assert!(
                    !result
                        .reasons
                        .iter()
                        .any(|reason| reason.starts_with("snooze")),
                    "unexpected snooze reason in {:?}",
                    result.reasons
                ),
            }
        }
    }

    #[test]
    fn every_contribution_orders_strongest_first() {
        let project = ProjectId::new();
        let mut task = empty_task();
        task.state = State::Active;
        task.priority = Priority::P2;
        task.deadline_on = Some(TODAY.saturating_add((-1).days()));
        task.due_on = Some(TODAY);
        task.project_id = Some(project);
        task.created_at = ts(NOW_MS - DAY_MS);
        task.snooze_until = Some(ts(NOW_MS - 25 * 3_600_000));

        let block = block_targeting(Some(project));
        let mut map = HashMap::new();
        map.insert(project, 2);

        let result = score_task(&task, TODAY, Some(&block), &map, ts(NOW_MS));
        assert_eq!(result.score, 900 + 300 + 200 + 150 + 80 + 5 - 20);
        assert_eq!(
            result.reasons,
            vec![
                "deadline overdue",
                "P2",
                "due today",
                "project focus",
                "project idle for 2 days",
                "snoozed over a day ago",
                "active for 1 day",
            ]
        );
        assert_eq!(explain(&result), "deadline overdue · P2 · due today");
    }

    #[test]
    fn a_snooze_penalty_outranks_a_weaker_positive_reason() {
        let mut task = empty_task();
        task.deadline_on = Some(TODAY.saturating_add(3.days()));
        task.snooze_until = Some(ts(NOW_MS - 3_600_000));

        let result = scored(&task);
        assert_eq!(result.score, 60 - 80);
        assert_eq!(
            result.reasons,
            vec!["snoozed less than a day ago", "deadline in 3 days"]
        );
        assert_eq!(
            explain(&result),
            "snoozed less than a day ago · deadline in 3 days"
        );
    }

    #[test]
    fn zero_weight_p4_is_omitted_when_another_reason_exists() {
        let mut task = empty_task();
        task.due_on = Some(TODAY);

        let result = scored(&task);
        assert_eq!(result.score, 200);
        assert_eq!(result.reasons, vec!["due today"]);
        assert_eq!(explain(&result), "due today");
    }

    #[test]
    fn explain_joins_up_to_the_three_strongest_reasons() {
        let mut task = empty_task();
        task.priority = Priority::P1;
        assert_eq!(explain(&scored(&task)), "P1");

        let empty = ScoredTask {
            task: &task,
            score: 0,
            reasons: Vec::new(),
        };
        assert_eq!(explain(&empty), "");
    }

    #[test]
    fn a_task_with_no_contribution_reports_only_its_priority() {
        let task = empty_task();
        let result = scored(&task);
        assert_eq!(result.score, 0);
        assert_eq!(result.reasons, vec!["P4"]);
    }

    #[test]
    fn sort_key_returns_the_task_components() {
        let mut task = empty_task();
        task.priority = Priority::P1;
        task.due_on = Some(TODAY);
        task.created_at = ts(7);
        let result = scored(&task);
        assert_eq!(sort_key(&result), (-1_200, false, TODAY, ts(7), task.id));
    }

    #[test]
    fn sort_key_orders_none_last_and_is_total() {
        let mut tasks = Vec::new();
        for (index, days) in [Some(5_i64), None, Some(3), None, Some(4)]
            .into_iter()
            .enumerate()
        {
            let mut task = empty_task();
            task.due_on = days.map(|days| TODAY.saturating_add(days.days()));
            task.created_at = ts(i64::try_from(index).unwrap());
            tasks.push(task);
        }

        let mut ordered: Vec<ScoredTask<'_>> = tasks.iter().map(|task| scored(task)).collect();
        ordered.sort_by_key(|item| sort_key(item));

        let due_dates: Vec<_> = ordered.iter().map(|item| item.task.due_on).collect();
        assert_eq!(
            due_dates,
            vec![
                Some(TODAY.saturating_add(3.days())),
                Some(TODAY.saturating_add(4.days())),
                Some(TODAY.saturating_add(5.days())),
                None,
                None,
            ]
        );
        assert!(
            ordered
                .windows(2)
                .all(|pair| sort_key(&pair[0]) < sort_key(&pair[1]))
        );
    }

    #[test]
    fn compare_orders_score_desc_then_due_then_created_then_id() {
        let mut high = empty_task();
        high.priority = Priority::P1;
        high.due_on = Some(TODAY.saturating_add(5.days()));
        let mut low = empty_task();
        low.due_on = Some(TODAY);
        assert_eq!(compare(&scored(&high), &scored(&low)), Ordering::Less);
        assert_eq!(compare(&scored(&low), &scored(&high)), Ordering::Greater);

        // Equal scores: due dates decide, earliest first, and undated tasks
        // last. Future dates beyond two days all score zero.
        let mut early = empty_task();
        early.due_on = Some(TODAY.saturating_add(3.days()));
        let mut late = empty_task();
        late.due_on = Some(TODAY.saturating_add(4.days()));
        assert_eq!(compare(&scored(&early), &scored(&late)), Ordering::Less);

        let undated = empty_task();
        assert_eq!(compare(&scored(&late), &scored(&undated)), Ordering::Less);
        assert_eq!(
            compare(&scored(&undated), &scored(&early)),
            Ordering::Greater
        );

        let mut older = empty_task();
        older.due_on = Some(TODAY.saturating_add(3.days()));
        older.created_at = ts(1);
        let mut newer = empty_task();
        newer.due_on = Some(TODAY.saturating_add(3.days()));
        newer.created_at = ts(2);
        assert_eq!(compare(&scored(&older), &scored(&newer)), Ordering::Less);

        let first = task_with_id("01ARZ3NDEKTSV4RRFFQ69G5FAV");
        let second = task_with_id("01ARZ3NDEKTSV4RRFFQ69G5FAW");
        assert_eq!(compare(&scored(&first), &scored(&second)), Ordering::Less);
        assert_eq!(
            compare(&scored(&second), &scored(&first)),
            Ordering::Greater
        );
        assert_eq!(compare(&scored(&first), &scored(&first)), Ordering::Equal);
    }

    fn block_at(start_min: u16, end_min: u16, kind: BlockKind) -> Block {
        Block::new(
            TODAY,
            start_min,
            end_min,
            kind,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap()
    }

    fn flexible_block_at(start_min: u16, end_min: u16, kind: BlockKind) -> Block {
        Block::new(
            TODAY,
            start_min,
            end_min,
            kind,
            Flexibility::Flexible,
            ts(1),
        )
        .unwrap()
    }

    fn task_of_kind(kind: Kind, estimate_min: Option<u16>) -> Task {
        let mut task = empty_task();
        task.kind = kind;
        task.estimate_min = estimate_min;
        task
    }

    fn deep_task(minutes: u16) -> Task {
        task_of_kind(Kind::Deep, Some(minutes))
    }

    fn prioritized(mut task: Task, priority: Priority) -> Task {
        task.priority = priority;
        task
    }

    fn refs(tasks: &[Task]) -> Vec<&Task> {
        tasks.iter().collect()
    }

    #[test]
    fn capacity_is_never_exceeded() {
        let block = block_at(540, 600, BlockKind::Deep);
        let tasks = vec![deep_task(90), deep_task(45), deep_task(15)];
        let proposal = propose(
            &refs(&tasks),
            &[block],
            TODAY,
            ts(1),
            &HashMap::new(),
            &HashMap::new(),
        );
        assert!(proposal.blocks[0].used_min <= 60);
        assert_eq!(proposal.blocks[0].used_min, 60);
        assert_eq!(proposal.blocks[0].capacity_min, 60);
        assert_eq!(proposal.blocks[0].oversized, vec![(tasks[0].id, 90)]);
        assert_eq!(proposal.blocks[0].items.len(), 2);
    }

    #[test]
    fn supplied_used_minutes_reduce_the_remaining_room() {
        let block = block_at(540, 600, BlockKind::Deep);
        let small = deep_task(15);
        let large = deep_task(30);
        let mut used = HashMap::new();
        used.insert(block.id, 45);

        let proposal = propose(
            &[&small, &large],
            std::slice::from_ref(&block),
            TODAY,
            ts(1),
            &HashMap::new(),
            &used,
        );
        assert_eq!(proposal.blocks[0].items.len(), 1);
        assert_eq!(proposal.blocks[0].items[0].task_id, small.id);
        assert_eq!(proposal.blocks[0].used_min, 60);
        assert_eq!(proposal.blocks[0].oversized.len(), 0);
        assert_eq!(proposal.unplanned.len(), 1);
        assert_eq!(proposal.unplanned[0].task_id, large.id);

        let only_large = propose(
            &[&large],
            std::slice::from_ref(&block),
            TODAY,
            ts(1),
            &HashMap::new(),
            &used,
        );
        assert_eq!(only_large.blocks[0].items.len(), 0);
        assert_eq!(only_large.blocks[0].used_min, 45);
        assert_eq!(only_large.unplanned.len(), 1);
        assert_eq!(only_large.unplanned[0].task_id, large.id);
    }

    #[test]
    fn deep_tasks_are_not_offered_to_reactive_blocks() {
        let reactive = block_at(660, 720, BlockKind::Reactive);
        let tasks = vec![deep_task(30)];
        let proposal = propose(
            &refs(&tasks),
            &[reactive],
            TODAY,
            ts(1),
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(proposal.blocks[0].items.len(), 0);
        assert_eq!(proposal.unplanned.len(), 1);
        assert_eq!(proposal.unplanned[0].task_id, tasks[0].id);
    }

    #[test]
    fn task_fit_matches_kind_except_in_flexible_blocks() {
        for flexibility in [Flexibility::Committed, Flexibility::Flexible] {
            for kind in [Kind::Deep, Kind::Reactive, Kind::Admin] {
                for block_kind in [BlockKind::Deep, BlockKind::Reactive, BlockKind::Admin] {
                    let block =
                        Block::new(TODAY, 540, 600, block_kind, flexibility, ts(1)).unwrap();
                    let task = task_of_kind(kind, Some(30));
                    let expected =
                        flexibility == Flexibility::Flexible || kind.as_u8() == block_kind.as_u8();
                    assert_eq!(
                        task_fits(&task, &block),
                        expected,
                        "{kind:?} in {flexibility:?} {block_kind:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_flexible_block_accepts_every_kind() {
        let block = flexible_block_at(540, 660, BlockKind::Deep);
        let tasks = vec![
            task_of_kind(Kind::Deep, Some(30)),
            task_of_kind(Kind::Reactive, Some(15)),
            task_of_kind(Kind::Admin, Some(30)),
        ];
        let proposal = propose(
            &refs(&tasks),
            &[block],
            TODAY,
            ts(1),
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(proposal.blocks[0].items.len(), 3);
        assert_eq!(proposal.blocks[0].used_min, 75);
        assert_eq!(proposal.unplanned.len(), 0);
    }

    #[test]
    fn only_tasks_larger_than_the_whole_block_are_oversized() {
        let block = block_at(540, 600, BlockKind::Deep);
        let tasks = vec![
            prioritized(deep_task(45), Priority::P1),
            prioritized(deep_task(30), Priority::P2),
            prioritized(deep_task(90), Priority::P3),
        ];
        let proposal = propose(
            &refs(&tasks),
            &[block],
            TODAY,
            ts(1),
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(proposal.blocks[0].used_min, 45);
        assert_eq!(proposal.blocks[0].items.len(), 1);
        assert_eq!(proposal.blocks[0].oversized, vec![(tasks[2].id, 90)]);

        let unplanned: Vec<_> = proposal.unplanned.iter().map(|item| item.task_id).collect();
        assert_eq!(unplanned, vec![tasks[1].id, tasks[2].id]);
    }

    #[test]
    fn unplanned_keeps_every_other_task_in_planner_order() {
        let block = block_at(540, 570, BlockKind::Deep);
        let tasks = vec![
            prioritized(deep_task(30), Priority::P4),
            prioritized(deep_task(30), Priority::P2),
            prioritized(deep_task(30), Priority::P1),
        ];
        let proposal = propose(
            &refs(&tasks),
            &[block],
            TODAY,
            ts(1),
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(proposal.blocks[0].items.len(), 1);
        assert_eq!(proposal.blocks[0].items[0].task_id, tasks[2].id);
        let unplanned: Vec<_> = proposal.unplanned.iter().map(|item| item.task_id).collect();
        assert_eq!(unplanned, vec![tasks[1].id, tasks[0].id]);
        assert_eq!(proposal.unplanned[0].explanation, "P2");
        assert_eq!(proposal.unplanned[1].explanation, "P4");
    }

    #[test]
    fn a_task_is_placed_at_most_once() {
        let first = block_at(540, 600, BlockKind::Deep);
        let second = Block::new(
            TODAY,
            600,
            660,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();
        let tasks = vec![deep_task(30)];
        let proposal = propose(
            &refs(&tasks),
            &[second, first.clone()],
            TODAY,
            ts(1),
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(proposal.blocks[0].block_id, first.id);
        assert_eq!(proposal.blocks[0].items.len(), 1);
        assert_eq!(proposal.blocks[1].items.len(), 0);
    }

    #[test]
    fn blocks_are_ordered_by_start() {
        let evening = block_at(900, 960, BlockKind::Deep);
        let morning = block_at(540, 600, BlockKind::Deep);
        let proposal = propose(
            &[],
            &[evening.clone(), morning.clone()],
            TODAY,
            ts(1),
            &HashMap::new(),
            &HashMap::new(),
        );
        let ids: Vec<_> = proposal.blocks.iter().map(|block| block.block_id).collect();
        assert_eq!(ids, vec![morning.id, evening.id]);
        assert_eq!(proposal.date, TODAY);
    }

    #[test]
    fn blocks_on_other_dates_are_ignored() {
        let tomorrow = Block::new(
            TODAY.saturating_add(1_i64.days()),
            540,
            600,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();
        let tasks = vec![deep_task(30)];
        let proposal = propose(
            &refs(&tasks),
            std::slice::from_ref(&tomorrow),
            TODAY,
            ts(1),
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(proposal.blocks.len(), 0);
        assert_eq!(proposal.unplanned.len(), 1);
        assert_eq!(proposal.unplanned[0].task_id, tasks[0].id);
    }

    #[test]
    fn duplicate_task_ids_are_planned_once() {
        let block = block_at(540, 600, BlockKind::Deep);

        let fitting = deep_task(30);
        let proposal = propose(
            &[&fitting, &fitting],
            std::slice::from_ref(&block),
            TODAY,
            ts(1),
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(proposal.blocks[0].items.len(), 1);
        assert_eq!(proposal.blocks[0].used_min, 30);
        assert_eq!(proposal.blocks[0].oversized.len(), 0);
        assert_eq!(proposal.unplanned.len(), 0);

        let large = deep_task(90);
        let proposal = propose(
            &[&large, &large],
            std::slice::from_ref(&block),
            TODAY,
            ts(1),
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(proposal.blocks[0].items.len(), 0);
        assert_eq!(proposal.blocks[0].oversized, vec![(large.id, 90)]);
        assert_eq!(proposal.unplanned.len(), 1);
    }

    #[test]
    fn a_task_that_misses_remaining_room_is_placed_in_a_later_block() {
        let first = block_at(540, 600, BlockKind::Deep);
        let second = Block::new(
            TODAY,
            600,
            660,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();
        let tasks = vec![
            prioritized(deep_task(45), Priority::P1),
            prioritized(deep_task(30), Priority::P2),
        ];
        let proposal = propose(
            &refs(&tasks),
            &[first, second],
            TODAY,
            ts(1),
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(proposal.blocks[0].items.len(), 1);
        assert_eq!(proposal.blocks[0].used_min, 45);
        assert_eq!(proposal.blocks[0].oversized.len(), 0);
        assert_eq!(proposal.blocks[1].items.len(), 1);
        assert_eq!(proposal.blocks[1].items[0].task_id, tasks[1].id);
        assert_eq!(proposal.unplanned.len(), 0);
    }

    #[test]
    fn an_explicit_zero_estimate_is_a_zero_minute_item() {
        let block = block_at(540, 560, BlockKind::Deep);
        let tasks = vec![deep_task(0)];
        let proposal = propose(
            &refs(&tasks),
            &[block],
            TODAY,
            ts(1),
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(proposal.blocks[0].items.len(), 1);
        assert_eq!(proposal.blocks[0].items[0].minutes, 0);
        assert_eq!(proposal.blocks[0].used_min, 0);
    }

    #[test]
    fn placed_items_carry_the_top_reasons() {
        let block = block_at(540, 600, BlockKind::Deep);
        let tasks = vec![prioritized(deep_task(30), Priority::P1)];
        let proposal = propose(
            &refs(&tasks),
            &[block],
            TODAY,
            ts(1),
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(proposal.blocks[0].items[0].minutes, 30);
        assert_eq!(proposal.blocks[0].items[0].explanation, "P1");
    }

    #[test]
    fn placed_explanations_score_against_their_block() {
        let project = ProjectId::new();
        let mut block = block_at(540, 660, BlockKind::Deep);
        block.project_id = Some(project);
        let mut task = deep_task(30);
        task.project_id = Some(project);
        let tasks = vec![task];
        let proposal = propose(
            &refs(&tasks),
            std::slice::from_ref(&block),
            TODAY,
            ts(1),
            &HashMap::new(),
            &HashMap::new(),
        );
        assert!(
            proposal.blocks[0].items[0]
                .explanation
                .contains("project focus")
        );
    }

    #[test]
    fn a_task_too_large_for_one_block_can_fill_a_later_one() {
        let small = block_at(540, 600, BlockKind::Deep);
        let large = Block::new(
            TODAY,
            600,
            720,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();
        let tasks = vec![deep_task(90)];
        let proposal = propose(
            &refs(&tasks),
            &[small, large],
            TODAY,
            ts(1),
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(proposal.blocks[0].oversized, vec![(tasks[0].id, 90)]);
        assert_eq!(proposal.blocks[1].items[0].task_id, tasks[0].id);
        assert_eq!(proposal.unplanned.len(), 0);
    }

    #[test]
    fn proposals_ignore_input_slice_order() {
        let morning = block_at(540, 600, BlockKind::Deep);
        let afternoon = block_at(780, 900, BlockKind::Deep);
        let tasks = vec![
            prioritized(deep_task(45), Priority::P2),
            prioritized(deep_task(30), Priority::P1),
            prioritized(deep_task(90), Priority::P3),
            task_of_kind(Kind::Admin, Some(30)),
        ];
        let forward = propose(
            &refs(&tasks),
            &[morning.clone(), afternoon.clone()],
            TODAY,
            ts(1),
            &HashMap::new(),
            &HashMap::new(),
        );
        let reversed_tasks: Vec<&Task> = tasks.iter().rev().collect();
        let backward = propose(
            &reversed_tasks,
            &[afternoon, morning],
            TODAY,
            ts(1),
            &HashMap::new(),
            &HashMap::new(),
        );
        assert_eq!(forward, backward);
    }

    #[test]
    fn next_fit_picks_the_earliest_compatible_block_with_room() {
        let full = block_at(540, 600, BlockKind::Deep);
        let reactive = block_at(600, 720, BlockKind::Reactive);
        let open = Block::new(
            TODAY,
            700,
            760,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();
        let mut used_min = HashMap::new();
        used_min.insert(full.id, 60_u16);
        assert_eq!(
            next_fit(
                &[open.clone(), reactive, full],
                &deep_task(15),
                TODAY,
                &used_min,
                None
            ),
            Some((open.id, 15))
        );
    }

    #[test]
    fn next_fit_reports_none_without_a_fitting_block() {
        let full = block_at(540, 600, BlockKind::Deep);
        let reactive = block_at(600, 720, BlockKind::Reactive);
        let mut used_min = HashMap::new();
        used_min.insert(full.id, 50_u16);
        assert_eq!(
            next_fit(&[full, reactive], &deep_task(15), TODAY, &used_min, None),
            None
        );
    }

    #[test]
    fn next_fit_uses_the_kind_default_when_the_estimate_is_absent() {
        let block = block_at(540, 560, BlockKind::Reactive);
        let task = task_of_kind(Kind::Reactive, None);
        assert_eq!(
            next_fit(
                std::slice::from_ref(&block),
                &task,
                TODAY,
                &HashMap::new(),
                None
            ),
            Some((block.id, 15))
        );
    }

    #[test]
    fn next_fit_ignores_blocks_on_other_dates() {
        let tomorrow = Block::new(
            TODAY.saturating_add(1_i64.days()),
            540,
            600,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();
        let today = block_at(540, 600, BlockKind::Deep);
        let task = deep_task(15);
        assert_eq!(
            next_fit(
                std::slice::from_ref(&tomorrow),
                &task,
                TODAY,
                &HashMap::new(),
                None
            ),
            None
        );
        assert_eq!(
            next_fit(
                &[tomorrow, today.clone()],
                &task,
                TODAY,
                &HashMap::new(),
                None
            ),
            Some((today.id, 15))
        );
    }

    #[test]
    fn next_fit_skips_blocks_that_ended_before_the_current_minute() {
        let morning = block_at(540, 660, BlockKind::Deep);
        let later = block_at(780, 840, BlockKind::Deep);
        let task = deep_task(30);
        let blocks = [morning, later];
        assert_eq!(
            next_fit(&blocks, &task, TODAY, &HashMap::new(), Some(750)),
            Some((blocks[1].id, 30))
        );
        assert_eq!(
            next_fit(&blocks, &task, TODAY, &HashMap::new(), Some(1080)),
            None,
            "both blocks ended before 18:00"
        );
        assert_eq!(
            next_fit(
                std::slice::from_ref(&blocks[0]),
                &task,
                TODAY,
                &HashMap::new(),
                None
            ),
            Some((blocks[0].id, 30)),
            "a future date has no current minute to skip"
        );
    }

    #[test]
    fn next_fit_ignores_an_overflowing_used_count() {
        let block = block_at(540, 600, BlockKind::Deep);
        let mut used_min = HashMap::new();
        used_min.insert(block.id, u16::MAX);
        assert_eq!(
            next_fit(&[block], &deep_task(1), TODAY, &used_min, None),
            None
        );
    }

    #[test]
    fn find_slot_skips_occupied_time() {
        let morning = block_at(540, 600, BlockKind::Deep);
        let late_morning = block_at(660, 720, BlockKind::Deep);
        assert_eq!(
            find_slot(&[morning, late_morning], 60, TODAY),
            Some((420, 480))
        );
    }

    #[test]
    fn find_slot_returns_the_earliest_gap_after_a_partial_block() {
        let early = block_at(400, 450, BlockKind::Deep);
        let later = block_at(480, 540, BlockKind::Deep);
        assert_eq!(find_slot(&[early, later], 30, TODAY), Some((450, 480)));
    }

    #[test]
    fn find_slot_stops_at_the_evening_boundary() {
        let full = block_at(420, 1260, BlockKind::Deep);
        assert_eq!(find_slot(&[full], 60, TODAY), None);

        let almost = block_at(420, 1200, BlockKind::Deep);
        assert_eq!(find_slot(&[almost], 60, TODAY), Some((1200, 1260)));
        assert_eq!(
            find_slot(&[block_at(420, 1201, BlockKind::Deep)], 60, TODAY),
            None
        );
    }

    #[test]
    fn find_slot_ignores_blocks_on_other_dates() {
        let tomorrow = Block::new(
            TODAY.saturating_add(1_i64.days()),
            420,
            1260,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();
        assert_eq!(find_slot(&[tomorrow], 60, TODAY), Some((420, 480)));
    }

    #[test]
    fn find_slot_returns_none_for_a_zero_length_request() {
        assert_eq!(find_slot(&[], 0, TODAY), None);
    }

    fn proposal_task_strategy() -> impl Strategy<Value = Task> {
        (
            prop::sample::select(vec![Kind::Deep, Kind::Reactive, Kind::Admin]),
            prop::option::of(1_u16..120),
            0_u8..4,
            0_i64..8,
        )
            .prop_map(|(kind, estimate_min, priority, created)| {
                let mut task = empty_task();
                task.kind = kind;
                task.estimate_min = estimate_min;
                task.priority = match priority {
                    0 => Priority::P1,
                    1 => Priority::P2,
                    2 => Priority::P3,
                    _ => Priority::P4,
                };
                task.created_at = ts(created);
                task
            })
    }

    fn task_vec_strategy() -> impl Strategy<Value = Vec<Task>> {
        prop::collection::vec(proposal_task_strategy(), 0..8)
    }

    fn block_strategy() -> impl Strategy<Value = Block> {
        (0_u16..1400, 1_u16..40, 0_u8..3, any::<bool>(), 0_i64..3).prop_map(
            |(start_min, length, kind, flexible, day_offset)| {
                let kind = match kind {
                    0 => BlockKind::Deep,
                    1 => BlockKind::Reactive,
                    _ => BlockKind::Admin,
                };
                let flexibility = if flexible {
                    Flexibility::Flexible
                } else {
                    Flexibility::Committed
                };
                Block::new(
                    TODAY.saturating_add(day_offset.days()),
                    start_min,
                    start_min + length,
                    kind,
                    flexibility,
                    ts(1),
                )
                .unwrap()
            },
        )
    }

    fn block_vec_strategy() -> impl Strategy<Value = Vec<Block>> {
        prop::collection::vec(block_strategy(), 0..5)
    }

    fn task_strategy() -> impl Strategy<Value = Task> {
        (
            0_u8..4,
            0_u8..5,
            prop::option::of(-6_i64..40),
            prop::option::of(-6_i64..40),
            prop::option::of(0_i64..30),
            prop::option::of(-3_i64..3),
            any::<bool>(),
        )
            .prop_map(
                |(priority, state, deadline, due, created_days, snooze_hours, has_project)| {
                    let mut task = empty_task();
                    task.priority = match priority {
                        0 => Priority::P1,
                        1 => Priority::P2,
                        2 => Priority::P3,
                        _ => Priority::P4,
                    };
                    task.state = match state {
                        0 => State::Inbox,
                        1 => State::Active,
                        2 => State::Waiting,
                        3 => State::Done,
                        _ => State::Dropped,
                    };
                    task.deadline_on = deadline.map(|days| TODAY.saturating_add(days.days()));
                    task.due_on = due.map(|days| TODAY.saturating_add(days.days()));
                    task.created_at = ts((100 - created_days.unwrap_or(0)) * DAY_MS);
                    task.snooze_until = snooze_hours.map(|hours| ts(NOW_MS + hours * 3_600_000));
                    if has_project {
                        task.project_id = Some(ProjectId::new());
                    }
                    task
                },
            )
    }

    proptest! {
        #[test]
        fn score_is_order_independent(a in task_strategy(), b in task_strategy()) {
            let map = HashMap::new();
            let forward = [a.clone(), b.clone()];
            let backward = [b, a];
            let score_of = |tasks: &[Task]| {
                tasks
                    .iter()
                    .map(|task| {
                        (
                            task.id,
                            score_task(task, TODAY, None, &map, ts(NOW_MS)).score,
                        )
                    })
                    .collect::<Vec<_>>()
            };
            let forward = score_of(&forward);
            let backward = score_of(&backward);
            for (id, score) in forward {
                let (_, mirror) = backward
                    .iter()
                    .find(|(candidate, _)| *candidate == id)
                    .unwrap();
                prop_assert_eq!(score, *mirror);
            }
        }

        #[test]
        fn compare_is_total(a in task_strategy(), b in task_strategy(), c in task_strategy()) {
            let map = HashMap::new();
            let scored_a = score_task(&a, TODAY, None, &map, ts(NOW_MS));
            let scored_b = score_task(&b, TODAY, None, &map, ts(NOW_MS));
            let scored_c = score_task(&c, TODAY, None, &map, ts(NOW_MS));

            let ab = compare(&scored_a, &scored_b);
            prop_assert_eq!(ab, compare(&scored_b, &scored_a).reverse());
            if ab == Ordering::Equal {
                prop_assert_eq!(sort_key(&scored_a), sort_key(&scored_b));
            }
            let bc = compare(&scored_b, &scored_c);
            let ac = compare(&scored_a, &scored_c);
            if ab != Ordering::Greater && bc != Ordering::Greater {
                prop_assert_ne!(ac, Ordering::Greater);
            }
        }

        #[test]
        fn sorting_is_independent_of_input_order(tasks in prop::collection::vec(task_strategy(), 0..12)) {
            let map = HashMap::new();
            let ordered_ids = |tasks: &[Task]| {
                let mut scored = tasks
                    .iter()
                    .map(|task| score_task(task, TODAY, None, &map, ts(NOW_MS)))
                    .collect::<Vec<_>>();
                scored.sort_by(|a, b| compare(a, b));
                scored.iter().map(|item| item.task.id).collect::<Vec<_>>()
            };
            let forward = tasks.clone();
            let mut backward = tasks;
            backward.reverse();
            prop_assert_eq!(ordered_ids(&forward), ordered_ids(&backward));
        }
    }

    proptest! {
        #[test]
        fn proposals_respect_capacity_and_kind(
            tasks in task_vec_strategy(),
            blocks in block_vec_strategy(),
        ) {
            let proposal = propose(&refs(&tasks), &blocks, TODAY, ts(NOW_MS), &HashMap::new(), &HashMap::new());
            for block in &proposal.blocks {
                prop_assert!(block.used_min <= block.capacity_min);
                let source = blocks
                    .iter()
                    .find(|candidate| candidate.id == block.block_id)
                    .unwrap();
                prop_assert_eq!(block.capacity_min, source.duration_min());

                let mut total = 0_u16;
                for item in &block.items {
                    let task = tasks
                        .iter()
                        .find(|candidate| candidate.id == item.task_id)
                        .unwrap();
                    prop_assert!(task_fits(task, source));
                    prop_assert_eq!(item.minutes, estimate_min(task));
                    prop_assert!(!item.explanation.is_empty());
                    total = total.checked_add(item.minutes).unwrap();
                }
                prop_assert_eq!(total, block.used_min);
                for &(_, minutes) in &block.oversized {
                    prop_assert!(minutes > block.capacity_min);
                }
                let mut oversized_ids: Vec<TaskId> =
                    block.oversized.iter().map(|&(task_id, _)| task_id).collect();
                let oversized_count = oversized_ids.len();
                oversized_ids.sort_unstable();
                oversized_ids.dedup();
                prop_assert_eq!(oversized_ids.len(), oversized_count);
            }

            let mut item_ids: Vec<TaskId> = proposal
                .blocks
                .iter()
                .flat_map(|block| block.items.iter().map(|item| item.task_id))
                .chain(proposal.unplanned.iter().map(|item| item.task_id))
                .collect();
            let placed_count = item_ids.len();
            item_ids.sort_unstable();
            let mut unique = item_ids.clone();
            unique.dedup();
            prop_assert_eq!(unique.len(), placed_count);
            let mut expected: Vec<TaskId> = tasks.iter().map(|task| task.id).collect();
            expected.sort_unstable();
            prop_assert_eq!(item_ids, expected);
        }

        #[test]
        fn proposals_ignore_input_order(
            tasks in task_vec_strategy(),
            blocks in block_vec_strategy(),
        ) {
            let forward = propose(&refs(&tasks), &blocks, TODAY, ts(NOW_MS), &HashMap::new(), &HashMap::new());
            let reversed_tasks: Vec<&Task> = tasks.iter().rev().collect();
            let reversed_blocks: Vec<Block> = blocks.iter().rev().cloned().collect();
            let backward = propose(
                &reversed_tasks,
                &reversed_blocks,
                TODAY,
                ts(NOW_MS),
                &HashMap::new(), &HashMap::new());
            prop_assert_eq!(forward, backward);
        }
    }
}

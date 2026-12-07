//! Planning a task into a block the person picks: the block picker's rows
//! (`b` in the list and triage), and the short label a list row shows for
//! the block its task is planned into ("Today 09:00").
//!
//! Each row says up front whether the block can take the task and, when it
//! cannot, why, using the same rules [`Command::PlanInto`] enforces, so the
//! picker never offers a choice the core will refuse.

use tally_core::{
    Block, BlockId, BlockKind, Command, Controller, Flexibility, LocalDate, State, Task, TaskId,
    TaskSink, planner,
};

use crate::i18n::{self, localized_error, t, tf};

/// Whether a block in the picker can take the task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockChoiceStatus {
    /// It has room and suits the task.
    Open,
    /// The task is already planned here.
    Current,
    /// It suits the task but its accepted work leaves no room.
    Full,
    /// It is committed to another kind of work.
    WrongKind,
}

impl BlockChoiceStatus {
    /// Whether choosing the block would plan the task.
    #[must_use]
    pub const fn selectable(self) -> bool {
        matches!(self, Self::Open | Self::Current)
    }
}

/// One block in the picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockChoice {
    /// The block.
    pub id: BlockId,
    /// First minute from local midnight.
    pub start_min: u16,
    /// One past the last minute.
    pub end_min: u16,
    /// The kind of work the block holds.
    pub kind: BlockKind,
    /// Whether a re-flow may move it.
    pub flexibility: Flexibility,
    /// Minutes accepted work already takes.
    pub used_min: u16,
    /// The block's length in minutes.
    pub capacity_min: u16,
    /// Whether it can take the task.
    pub status: BlockChoiceStatus,
    /// "09:00–11:00 · Deep".
    pub title: String,
    /// "30 of 120 min planned", "Full", "Planned here", "Deep work only".
    pub detail: String,
    /// The day is today and the block is already over.
    pub is_over: bool,
}

/// One day of blocks for the picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockChoices {
    /// The day shown.
    pub date: LocalDate,
    /// The day is before today: read-only.
    pub is_past: bool,
    /// The day's blocks, by start time.
    pub blocks: Vec<BlockChoice>,
    /// Where the task is planned now ("Today 09:00"), on any day.
    pub current_label: Option<String>,
}

/// The picker's rows for `task` on `date`.
#[must_use]
pub fn block_choices<S: TaskSink>(
    controller: &Controller<S>,
    task: TaskId,
    date: LocalDate,
) -> BlockChoices {
    let today = controller.today();
    let now_min = controller.local_minute_of_day();
    let task = controller.get(task);
    let blocks = controller
        .blocks(date)
        .into_iter()
        .map(|block| choice(controller, task.as_ref(), block, date == today, now_min))
        .collect();
    BlockChoices {
        date,
        is_past: date < today,
        blocks,
        current_label: task
            .as_ref()
            .and_then(|task| task_block(controller, task))
            .map(|block| short_label(block, today)),
    }
}

fn choice<S: TaskSink>(
    controller: &Controller<S>,
    task: Option<&Task>,
    block: &Block,
    is_today: bool,
    now_min: u16,
) -> BlockChoice {
    let used_min = controller.block_used_min(block.id);
    let capacity_min = block.duration_min();
    let status = task.map_or(BlockChoiceStatus::Full, |task| {
        let minutes = estimate(task);
        if task.block_id == Some(block.id) {
            BlockChoiceStatus::Current
        } else if !planner::task_fits(task, block) {
            BlockChoiceStatus::WrongKind
        } else if used_min.saturating_add(minutes) > capacity_min {
            BlockChoiceStatus::Full
        } else {
            BlockChoiceStatus::Open
        }
    });
    let detail = match status {
        BlockChoiceStatus::Current => t("Planned here").to_owned(),
        BlockChoiceStatus::WrongKind => tf("{} work only", &[&kind_label(block.kind)]),
        BlockChoiceStatus::Full => t("Full").to_owned(),
        BlockChoiceStatus::Open => tf("{} of {} min planned", &[&used_min, &capacity_min]),
    };
    BlockChoice {
        id: block.id,
        start_min: block.start_min,
        end_min: block.end_min,
        kind: block.kind,
        flexibility: block.flexibility,
        used_min,
        capacity_min,
        status,
        title: format!(
            "{}–{} · {}",
            clock(block.start_min),
            clock(block.end_min),
            kind_label(block.kind)
        ),
        detail,
        is_over: is_today && block.end_min <= now_min,
    }
}

/// The block `task` is planned into, when it is unfinished and the block exists.
#[must_use]
pub fn task_block<'a, S: TaskSink>(
    controller: &'a Controller<S>,
    task: &Task,
) -> Option<&'a Block> {
    if task.is_terminal() || task.state == State::Waiting {
        return None;
    }
    task.block_id.and_then(|id| controller.block(id))
}

/// "Today 09:00", "Tomorrow 14:00", "Wed 09:00", "12 Dec 09:00", "From
/// yesterday 09:00": a list row's block label.
#[must_use]
pub fn short_label(block: &Block, today: LocalDate) -> String {
    let lang = i18n::lang();
    let day = i18n::relative_date(lang, block.date, today);
    let mut chars = day.chars();
    let day = chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    });
    format!("{day} {}", clock(block.start_min))
}

/// Plans `task` into `block` (the picker's ↵, a drop on a Day block).
///
/// # Errors
///
/// The localized refusal: a full block, another kind, a past day, held work.
pub fn plan_into<S: TaskSink>(
    controller: &mut Controller<S>,
    task: TaskId,
    block: BlockId,
) -> Result<(), String> {
    controller
        .dispatch(Command::PlanInto { task, block })
        .map(|_| ())
        .map_err(|error| localized_error(&error))
}

/// Takes `task` out of its block (the picker's "Not planned").
///
/// # Errors
///
/// The localized refusal.
pub fn unplan<S: TaskSink>(controller: &mut Controller<S>, task: TaskId) -> Result<(), String> {
    controller
        .dispatch(Command::UnplanTask(task))
        .map(|_| ())
        .map_err(|error| localized_error(&error))
}

fn estimate(task: &Task) -> u16 {
    task.estimate_min
        .unwrap_or_else(|| task.kind.default_estimate_min())
}

fn clock(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

fn kind_label(kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Deep => t("Deep"),
        BlockKind::Reactive => t("Reactive"),
        BlockKind::Admin => t("Admin"),
    }
}

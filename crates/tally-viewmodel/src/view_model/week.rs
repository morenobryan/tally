//! The week strip above the day view: one cached read per refresh.

use jiff::ToSpan as _;
use tally_core::{
    Block, BlockKind, Controller, Flexibility, LocalDate, Query, Task, TaskSink, week_days,
    week_start as monday_of,
};

use super::shared::{OPEN_STATES, count};

/// One block bar in a week column, cached for rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeekBar {
    /// First minute of the block.
    pub start_min: u16,
    /// One past the last minute of the block.
    pub end_min: u16,
    /// Kind of work the block is meant to hold.
    pub kind: BlockKind,
    /// Whether the block may be moved by re-flow.
    pub flexibility: Flexibility,
}

/// One day of a week read, with its cached counts and block bars.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeekColumn {
    /// The civil date this column shows.
    pub date: LocalDate,
    /// Blocks on the date, ordered by start and end.
    pub blocks: Vec<WeekBar>,
    /// Blocks on the date.
    pub block_count: u32,
    /// Non-terminal tasks due on the date.
    pub open_count: u32,
    /// Whether this column is today.
    pub is_today: bool,
}

#[cfg(test)]
thread_local! {
    /// (open-task queries, block passes) made by [`read_week`] on this thread.
    pub(super) static WEEK_READS: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((0, 0)) };
}

/// The open, unsnoozed tasks: the one task query a week read makes.
fn week_open_tasks<S: TaskSink>(controller: &Controller<S>) -> Vec<&Task> {
    #[cfg(test)]
    WEEK_READS.with(|reads| reads.set((reads.get().0 + 1, reads.get().1)));
    controller.tasks(&Query {
        states: OPEN_STATES.to_vec(),
        include_snoozed: false,
        ..Query::new(controller.now())
    })
}

/// Every block of the week in one ordered pass: the one block read.
fn week_blocks<S: TaskSink>(
    controller: &Controller<S>,
    first: LocalDate,
    last: LocalDate,
) -> Vec<&Block> {
    #[cfg(test)]
    WEEK_READS.with(|reads| reads.set((reads.get().0, reads.get().1 + 1)));
    controller.blocks_between(first, last)
}

/// What one read of a week yields.
struct WeekRead {
    /// Seven days from the Monday, with block bars and open counts.
    days: Vec<WeekColumn>,
}

/// Reads the seven days from `first` (a Monday).
///
/// Reads per call, in total: one task query ([`week_open_tasks`]; it serves
/// the per-date due counts and the unscheduled count) and one pass over the
/// stored blocks ([`week_blocks`]). Nothing is scanned or sorted per date.
///
/// The Day screen's week strip reads the week through
/// this function, so the two never disagree.
fn read_week<S: TaskSink>(
    controller: &Controller<S>,
    first: LocalDate,
    today: LocalDate,
) -> WeekRead {
    let dates = week_days(first);
    let open = week_open_tasks(controller);
    let blocks = week_blocks(controller, first, first.saturating_add(6.days()));
    let mut due = [0_usize; 7];
    for task in &open {
        let slot = task
            .due_on
            .and_then(|date| usize::try_from((date - first).get_days()).ok());
        if let Some(count) = slot.and_then(|slot| due.get_mut(slot)) {
            *count += 1;
        }
    }
    let days = dates
        .into_iter()
        .zip(due)
        .map(|(date, open_count)| {
            let bars: Vec<WeekBar> = blocks
                .iter()
                .filter(|block| block.date == date)
                .map(|block| WeekBar {
                    start_min: block.start_min,
                    end_min: block.end_min,
                    kind: block.kind,
                    flexibility: block.flexibility,
                })
                .collect();
            WeekColumn {
                date,
                block_count: count(bars.len()),
                blocks: bars,
                open_count: count(open_count),
                is_today: date == today,
            }
        })
        .collect();
    WeekRead { days }
}

/// One cell of the Day screen's week strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StripDay {
    /// The civil date.
    pub date: LocalDate,
    /// Short weekday in the app language, sentence case ("Mon" / "seg").
    pub weekday_label: String,
    /// The day of the month ("25"); the first of a month adds its month ("1 Dec").
    pub day_label: String,
    /// Minutes in the date's committed blocks.
    pub committed_min: u32,
    /// Minutes in all of the date's blocks.
    pub capacity_min: u32,
    /// Open tasks due on the date.
    pub open_count: u32,
    /// Whether the date is today.
    pub is_today: bool,
    /// Whether Day is showing this date. Independent of `is_today`.
    pub is_shown: bool,
}

/// The week around the shown day, with its totals, cached by
/// [`DayViewModel::refresh`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WeekStrip {
    /// Monday through Sunday of the shown date's week.
    pub days: Vec<StripDay>,
    /// "Week: 5 h committed · 2.5 h flexible": the shown week's
    /// block hours, and the global count of active tasks without a block.
    pub totals_label: String,
}

impl WeekStrip {
    /// Builds the strip for the week holding `shown`.
    ///
    /// Two reads in all, both inside [`read_week`]: one task query and one
    /// pass over the blocks. The unscheduled count comes out of the same task
    /// query (the global count the overview shows).
    pub fn build<S: TaskSink>(
        controller: &Controller<S>,
        shown: LocalDate,
        today: LocalDate,
    ) -> Self {
        let lang = crate::i18n::lang();
        let week = read_week(controller, monday_of(shown), today);
        let days: Vec<StripDay> = week
            .days
            .into_iter()
            .map(|column| {
                let minutes = |keep: fn(Flexibility) -> bool| -> u32 {
                    column
                        .blocks
                        .iter()
                        .filter(|block| keep(block.flexibility))
                        .map(|block| u32::from(block.end_min.saturating_sub(block.start_min)))
                        .sum()
                };
                StripDay {
                    date: column.date,
                    weekday_label: crate::i18n::weekday_short(lang, column.date.weekday())
                        .to_owned(),
                    // The first of a month names its month ("1 Dec"), so a
                    // week that crosses one reads "30 · 1 Dec".
                    day_label: if column.date.day() == 1 {
                        crate::i18n::short_date(lang, column.date)
                    } else {
                        column.date.day().to_string()
                    },
                    committed_min: minutes(|flexibility| flexibility == Flexibility::Committed),
                    capacity_min: minutes(|_| true),
                    open_count: column.open_count,
                    is_today: column.is_today,
                    is_shown: column.date == shown,
                }
            })
            .collect();
        let committed: u32 = days.iter().map(|day| day.committed_min).sum();
        let capacity: u32 = days.iter().map(|day| day.capacity_min).sum();
        let totals_label =
            crate::i18n::week_totals_label(lang, committed, capacity.saturating_sub(committed));
        Self { days, totals_label }
    }
}

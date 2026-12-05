//! The bridge for the week calendar (`CalendarViewModel`, `Shell::calendar_key`).
//!
//! - [`calendar_snapshot`](TallySession::calendar_snapshot) reads the cached
//!   week (the shell rebuilds it on entry, wakes, undo and capture).
//! - [`calendar_send`](TallySession::calendar_send) is `on_calendar_key`:
//!   the repeat gate, the key, and dropping the list's own notice. It never
//!   navigates; the window applies the returned outcome with
//!   [`calendar_open_day`](TallySession::calendar_open_day) or
//!   `shell_show(List)`.
//! - [`calendar_refresh`](TallySession::calendar_refresh) rebuilds the week.
//!
//! Labels arrive formatted: the week range as numeric dates and the weekday
//! in the app language, the month-day in the system's regional format.
//!
//! [`PlanningBlockKind`] and [`PlanningFlexibility`] are shared with Focus.
//! They are named apart from Swift's `CalendarBlockKind` / Day's types so the
//! generated module never collides with `TallyUI`.

use tally_core::{BlockKind, Flexibility, LocalDate};
use tally_shell::screens::calendar::{calendar_month_day_label, calendar_weekday_label};
use tally_viewmodel::view_model::{CalendarAction, CalendarKey};

use crate::common::iso_date;
use crate::session::{SessionState, TallySession};

/// Kind of work a block holds (tally-core `BlockKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PlanningBlockKind {
    /// Focused, uninterrupted work.
    Deep,
    /// Messages, requests, interruptions.
    Reactive,
    /// Small chores.
    Admin,
}

impl From<BlockKind> for PlanningBlockKind {
    fn from(kind: BlockKind) -> Self {
        match kind {
            BlockKind::Deep => Self::Deep,
            BlockKind::Reactive => Self::Reactive,
            BlockKind::Admin => Self::Admin,
        }
    }
}

/// Whether the planner may move a block (tally-core `Flexibility`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PlanningFlexibility {
    /// Fixed.
    Committed,
    /// May move.
    Flexible,
}

impl From<Flexibility> for PlanningFlexibility {
    fn from(flexibility: Flexibility) -> Self {
        match flexibility {
            Flexibility::Committed => Self::Committed,
            Flexibility::Flexible => Self::Flexible,
        }
    }
}

/// One block bar in a column.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CalendarBar {
    /// First minute of the block.
    pub start_min: u16,
    /// One past the last minute.
    pub end_min: u16,
    /// Kind of work.
    pub kind: PlanningBlockKind,
    /// Committed or flexible.
    pub flexibility: PlanningFlexibility,
}

/// One day column.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CalendarColumn {
    /// `YYYY-MM-DD`.
    pub date: String,
    /// Short weekday in the app language ("Mon" / "seg"), not uppercased.
    pub weekday_label: String,
    /// Month and day in the system's regional format ("Dec 3").
    pub month_day_label: String,
    /// Blocks on the date, ordered by start and end.
    pub bars: Vec<CalendarBar>,
    /// Blocks on the date.
    pub block_count: u32,
    /// Open (non-terminal, unsnoozed) tasks due on the date.
    pub open_count: u32,
    /// Whether this column is today.
    pub is_today: bool,
}

/// Everything the calendar draws.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CalendarWeekSnapshot {
    /// Monday of the shown week, `YYYY-MM-DD`.
    pub week_start: String,
    /// "<start> – <end>" as numeric dates in the app language.
    pub week_label: String,
    /// Monday through Sunday.
    pub columns: Vec<CalendarColumn>,
    /// Whether the week stays anchored to today's week.
    pub following: bool,
    /// The selected day, `YYYY-MM-DD`.
    pub selected_date: String,
}

/// A key the calendar understands (`CalendarKey`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CalendarCommand {
    /// h / ←.
    PrevWeek,
    /// l / →.
    NextWeek,
    /// k / ↑.
    PrevDay,
    /// j / ↓.
    NextDay,
    /// t.
    Today,
    /// ↵.
    Open,
    /// esc.
    Escape,
}

impl From<CalendarCommand> for CalendarKey {
    fn from(command: CalendarCommand) -> Self {
        match command {
            CalendarCommand::PrevWeek => Self::PrevWeek,
            CalendarCommand::NextWeek => Self::NextWeek,
            CalendarCommand::PrevDay => Self::PrevDay,
            CalendarCommand::NextDay => Self::NextDay,
            CalendarCommand::Today => Self::Today,
            CalendarCommand::Open => Self::Open,
            CalendarCommand::Escape => Self::Escape,
        }
    }
}

/// What the window must do after a key.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CalendarOutcome {
    /// The week was rebuilt.
    Changed,
    /// Only the cursor moved.
    SelectionChanged,
    /// Open Day at `date` (`YYYY-MM-DD`) with `calendar_open_day`.
    OpenDay {
        /// The selected date.
        date: String,
    },
    /// Return to the list.
    Leave,
    /// A held key that does not repeat: nothing happened.
    Ignored,
}

/// Bridge-side state for this screen, kept in
/// [`Screens::calendar`](super::Screens::calendar). Empty: the shell holds it all.
#[derive(Debug, Default)]
pub struct CalendarBridge;

/// Builds the calendar snapshot from the shell's cache.
pub fn calendar_snapshot(state: &SessionState) -> CalendarWeekSnapshot {
    let shell = &state.shell;
    let calendar = &shell.calendar;
    CalendarWeekSnapshot {
        week_start: iso_date(calendar.week_start),
        week_label: shell.calendar_week_label(),
        columns: calendar
            .days
            .iter()
            .map(|day| CalendarColumn {
                date: iso_date(day.date),
                weekday_label: calendar_weekday_label(day.date),
                month_day_label: calendar_month_day_label(day.date),
                bars: day
                    .blocks
                    .iter()
                    .map(|block| CalendarBar {
                        start_min: block.start_min,
                        end_min: block.end_min,
                        kind: block.kind.into(),
                        flexibility: block.flexibility.into(),
                    })
                    .collect(),
                block_count: day.block_count,
                open_count: day.open_count,
                is_today: day.is_today,
            })
            .collect(),
        following: calendar.following,
        selected_date: iso_date(calendar.selected_date()),
    }
}

const fn empty_snapshot() -> CalendarWeekSnapshot {
    CalendarWeekSnapshot {
        week_start: String::new(),
        week_label: String::new(),
        columns: Vec::new(),
        following: true,
        selected_date: String::new(),
    }
}

fn outcome(action: Option<CalendarAction>) -> CalendarOutcome {
    match action {
        None => CalendarOutcome::Ignored,
        Some(CalendarAction::Changed) => CalendarOutcome::Changed,
        Some(CalendarAction::SelectionChanged) => CalendarOutcome::SelectionChanged,
        Some(CalendarAction::OpenDay(date)) => CalendarOutcome::OpenDay {
            date: iso_date(date),
        },
        Some(CalendarAction::Leave) => CalendarOutcome::Leave,
    }
}

// `UniFFI` passes strings by value; `#[must_use]` means nothing to Swift.
#[allow(clippy::needless_pass_by_value, clippy::must_use_candidate)]
#[uniffi::export]
impl TallySession {
    /// The cached week.
    pub fn calendar_snapshot(&self) -> CalendarWeekSnapshot {
        self.run(|state| calendar_snapshot(state))
            .unwrap_or_else(empty_snapshot)
    }

    /// Rebuilds the week for today (keeps a moved week; a following week
    /// re-anchors to today's Monday).
    pub fn calendar_refresh(&self) -> CalendarWeekSnapshot {
        self.run(|state| {
            if let Some(controller) = &state.shell.controller {
                state.shell.calendar.refresh(controller, controller.today());
            }
            calendar_snapshot(state)
        })
        .unwrap_or_else(empty_snapshot)
    }

    /// One calendar key. `repeat` is the key's auto-repeat flag: only the
    /// movement keys repeat. Never navigates; see [`CalendarOutcome`].
    pub fn calendar_send(&self, command: CalendarCommand, repeat: bool) -> CalendarOutcome {
        self.run(move |state| {
            let action = state.shell.calendar_key(command.into(), repeat);
            if action.is_some() {
                // `on_calendar_key` drops the list's own notice.
                state.screens.list.clear_notice();
            }
            outcome(action)
        })
        .unwrap_or(CalendarOutcome::Ignored)
    }

    /// Opens Day at `date` (`YYYY-MM-DD`): pinned when it is not today,
    /// following the clock when it is (`Shell::show_day_at`). An unreadable
    /// date opens today. The app notice is kept, as the former Rust UI's calendar ↵ did.
    pub fn calendar_open_day(&self, date: String) {
        let _ = self.run(move |state| {
            let shell = &mut state.shell;
            let date = date.parse::<LocalDate>().unwrap_or_else(|_| shell.today());
            shell.show_day_at(date);
        });
    }
}

#[cfg(test)]
#[path = "calendar_tests.rs"]
mod tests;

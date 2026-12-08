//! The bridge for the day plan: `shell.day` (`DayViewModel`) driven through
//! the Day orchestration in `tally_shell::screens::day`.
//!
//! - [`day_open`](TallySession::day_open) is `Shell::open_day_at` (the shell's
//!   `show_day_at`: template materialisation, pinning, the startup template
//!   notice, the mode switch).
//! - [`day_handle`](TallySession::day_handle) is `Shell::handle_day`
//!   (`apply_day`): `Leave` shows the list, a write also rebuilds the list
//!   rows and sidebar counts.
//! - [`day_resolve_held`](TallySession::day_resolve_held),
//!   [`day_refresh`](TallySession::day_refresh) and
//!   [`day_set_notice`](TallySession::day_set_notice) mirror the view model.
//!
//! Every string arrives translated: block labels, planner explanations
//! (`tally_viewmodel::explain::planning_explanation`), held action and cost
//! lines, the swap preview's text, and the header date
//! (`tally_platform::locale::format_weekday_date`).

use tally_core::{HeldResolution, LocalDate, ProposedAction};
use tally_shell::Shell;
use tally_shell::screens::day::{day_date_label, day_preview_text};
use tally_viewmodel::explain::planning_explanation;
use tally_viewmodel::i18n::t;
use tally_viewmodel::view_model::{
    DayAction as ViewDayAction, DayBlockRow as ViewBlockRow, DayEventRow as ViewEventRow,
    DayItemRow as ViewItemRow, DayKey as ViewDayKey, HeldCost, HeldRow, WeekStrip as ViewWeekStrip,
};

use crate::common::{BridgeSpan, bridge_spans, iso_date};
use crate::common::{PlanningBlockKind, PlanningFlexibility};
use crate::error::BridgeError;
use crate::screens::calendar::{CalendarEventInput, event as calendar_event};
use crate::screens::shell::BridgeNoticeKind;
use crate::session::{STOPPED, TallySession};

/// Whether a block in the picker can take the task (`BlockChoiceStatus`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BlockChoiceState {
    /// Room, and the right kind.
    Open,
    /// The task is planned here already.
    Current,
    /// No room left.
    Full,
    /// Committed to another kind of work.
    WrongKind,
}

/// One block in the picker.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BlockChoiceRow {
    /// The block's ULID.
    pub id: String,
    /// First minute from local midnight.
    pub start_min: u16,
    /// One past the last minute.
    pub end_min: u16,
    /// The kind of work it holds.
    pub kind: PlanningBlockKind,
    /// Committed or flexible.
    pub flexibility: PlanningFlexibility,
    /// Minutes accepted work takes.
    pub used_min: u16,
    /// The block's length.
    pub capacity_min: u16,
    /// Whether it can take the task.
    pub state: BlockChoiceState,
    /// "09:00–11:00 · Deep".
    pub title: String,
    /// "30 of 120 min planned", "Full", "Planned here".
    pub detail: String,
    /// Today, and already over.
    pub is_over: bool,
}

/// One day of blocks for the picker.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BlockChoiceDay {
    /// `YYYY-MM-DD`.
    pub date: String,
    /// The long date ("Today, Monday 7 December").
    pub date_label: String,
    /// Before today: read-only.
    pub is_past: bool,
    /// The day's blocks by start time.
    pub blocks: Vec<BlockChoiceRow>,
    /// Where the task is planned now ("Today 09:00"), on any day.
    pub current_label: Option<String>,
}

fn block_choice_day(
    choices: &tally_viewmodel::block_plan::BlockChoices,
    today: LocalDate,
) -> BlockChoiceDay {
    use tally_viewmodel::block_plan::BlockChoiceStatus;
    BlockChoiceDay {
        date: iso_date(choices.date),
        date_label: day_date_label(choices.date, today),
        is_past: choices.is_past,
        blocks: choices
            .blocks
            .iter()
            .map(|choice| BlockChoiceRow {
                id: choice.id.to_string(),
                start_min: choice.start_min,
                end_min: choice.end_min,
                kind: choice.kind.into(),
                flexibility: choice.flexibility.into(),
                used_min: choice.used_min,
                capacity_min: choice.capacity_min,
                state: match choice.status {
                    BlockChoiceStatus::Open => BlockChoiceState::Open,
                    BlockChoiceStatus::Current => BlockChoiceState::Current,
                    BlockChoiceStatus::Full => BlockChoiceState::Full,
                    BlockChoiceStatus::WrongKind => BlockChoiceState::WrongKind,
                },
                title: choice.title.clone(),
                detail: choice.detail.clone(),
                is_over: choice.is_over,
            })
            .collect(),
        current_label: choices.current_label.clone(),
    }
}

/// One task row inside a block or the unplanned column (`DayItemRow`).
#[allow(clippy::struct_excessive_bools, reason = "independent row flags")]
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DayItem {
    /// The task's ULID.
    pub task_id: String,
    /// The title as typed.
    pub title: String,
    /// The title parsed as inline markdown.
    pub title_spans: Vec<BridgeSpan>,
    /// Estimated minutes.
    pub minutes: u16,
    /// The planner's explanation, translated; empty for planned work.
    pub explanation: String,
    /// A proposal rather than accepted work.
    pub proposed: bool,
    /// The explanation cites a hard deadline (marked with a glyph).
    pub hard_deadline: bool,
    /// The hard deadline is before today (danger tone plus words).
    pub overdue: bool,
    /// Priority, 1 (P1) through 4 (P4), for the row's ring.
    pub priority: u8,
    /// The task is active and started (the ring's half-fill).
    pub started: bool,
    /// The repeat rule's short label ("every 3 days"); empty without a rule.
    pub repeat_label: String,
}

/// One block on the timeline (`DayBlockRow`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DayBlock {
    /// The block's ULID.
    pub id: String,
    /// First minute from local midnight.
    pub start_min: u16,
    /// One past the last minute.
    pub end_min: u16,
    /// `09:00–11:00 · Deep · Committed`, translated.
    pub label: String,
    /// What kind of work the block holds (the items' stripe colour).
    pub kind: PlanningBlockKind,
    /// The kind's one-letter glyph (D/R/A; P/R/A in pt-BR), so the kind is not colour alone.
    pub initial: String,
    /// Committed or Flexible (the block editor shows it).
    pub flexibility: PlanningFlexibility,
    /// Minutes already committed.
    pub used_min: u16,
    /// The block's length in minutes.
    pub capacity_min: u16,
    /// Planned work, then the proposal's items.
    pub items: Vec<DayItem>,
    /// Calendar events overlapping the block, to interleave with `items`.
    pub events: Vec<DayBlockEvent>,
}

/// One read-only calendar event row (`DayEventRow`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DayEvent {
    /// `10:00–10:30`, naming the weekday of a side on another day.
    pub time_label: String,
    /// The event's title.
    pub title: String,
    /// Its calendar's title.
    pub calendar_name: String,
    /// Its calendar's colour as `#RRGGBB`.
    pub calendar_color: String,
    /// "continued", "continues after", both, or empty; translated.
    pub note: String,
}

/// An event drawn among a block's items (`BlockEvent`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DayBlockEvent {
    /// The index in `items` the event is drawn before; `items.len()` puts it
    /// after the last one.
    pub before_item: u32,
    /// What the row shows.
    pub event: DayEvent,
}

/// An event that overlaps no block, drawn between blocks (`GapEvent`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DayGapEvent {
    /// The ULID of the block it follows; `None` puts it before the first
    /// block, or the day has no blocks.
    pub after_block: Option<String>,
    /// What the row shows.
    pub event: DayEvent,
}

/// `tally_core::ProposedAction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DayProposedAction {
    /// Swap into today's plan.
    Swap,
    /// Defer to the next fitting block.
    Defer,
}

/// `HeldCost`: what swapping the held task in would cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DayHeldCost {
    /// No block today can take it.
    NoFit,
    /// A block has room.
    FitsFree,
    /// Displaces this many planned minutes.
    Displaces {
        /// Planned minutes displaced.
        minutes: u16,
    },
}

/// One held interruption (`HeldRow`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DayHeld {
    /// The held item's ULID.
    pub id: String,
    /// The task's ULID.
    pub task_id: String,
    /// The title as typed.
    pub title: String,
    /// The title parsed as inline markdown.
    pub title_spans: Vec<BridgeSpan>,
    /// What the controller proposes.
    pub proposed_action: DayProposedAction,
    /// The swap cost.
    pub cost: DayHeldCost,
    /// `swap` / `defer`, translated.
    pub action_label: String,
    /// The cost line, translated.
    pub detail_label: String,
}

/// One displaced task in the swap preview (`HeldPreviewRow`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DayPreviewRow {
    /// The task's ULID.
    pub task_id: String,
    /// The title as typed.
    pub title: String,
    /// The title parsed as inline markdown.
    pub title_spans: Vec<BridgeSpan>,
    /// Minutes it would free.
    pub minutes: u16,
    /// The block it would move to, or `None` for no fit.
    pub next_fit: Option<String>,
    /// That block's label, or "no fit".
    pub next_label: String,
}

/// The open swap preview.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DayPreview {
    /// The held item it was built for.
    pub held_id: String,
    /// The block the arriving task would enter.
    pub block_id: String,
    /// Minutes the displaced tasks free.
    pub freed_min: u16,
    /// The target block's label, or "an open block".
    pub target_label: String,
    /// "Frees N min" or "fits without displacing".
    pub cost_label: String,
    /// The displaced tasks.
    pub rows: Vec<DayPreviewRow>,
}

/// One cell of the week strip (`StripDay`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DayStripDay {
    /// `YYYY-MM-DD`.
    pub date: String,
    /// Short weekday in the app language, sentence case ("Mon" / "seg").
    pub weekday_label: String,
    /// The day of the month ("25").
    pub day_label: String,
    /// Minutes in the date's committed blocks.
    pub committed_min: u32,
    /// Minutes in all of the date's blocks.
    pub capacity_min: u32,
    /// Open tasks due on the date.
    pub open_count: u32,
    /// The date is today.
    pub is_today: bool,
    /// Day is showing this date.
    pub is_shown: bool,
}

/// The week around the shown day (`WeekStrip`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DayWeekStrip {
    /// Monday through Sunday.
    pub days: Vec<DayStripDay>,
    /// "Week: 5 h committed · 2.5 h flexible", translated.
    pub totals_label: String,
}

/// Everything the Day screen paints: a copy of `DayViewModel`'s cache.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DaySnapshot {
    /// The open date, `YYYY-MM-DD`.
    pub date: String,
    /// The regional full date for the header.
    pub date_label: String,
    /// Whether the view moves to the new today at midnight.
    pub follows_today: bool,
    /// The selected block's ULID.
    pub selected_block: Option<String>,
    /// The planned task under the cursor.
    pub selected_task: Option<String>,
    /// Whether the Not planned lane owns the keys.
    pub unplanned_focused: bool,
    /// The Not planned row under the cursor.
    pub selected_unplanned: Option<String>,
    /// Held items.
    pub held_count: u32,
    /// Held rows, oldest first.
    pub held: Vec<DayHeld>,
    /// Whether the held panel owns the keys.
    pub held_focused: bool,
    /// The held selection.
    pub selected_held: Option<String>,
    /// The open swap preview.
    pub held_preview: Option<DayPreview>,
    /// The view's own notice (a refusal, the startup template notice).
    pub notice: Option<String>,
    /// The app notice (undo/redo feedback), which the banner prefers.
    pub app_notice: Option<String>,
    /// Whether `app_notice` is a confirmation or a refusal.
    pub app_notice_kind: BridgeNoticeKind,
    /// Blocks in start order.
    pub blocks: Vec<DayBlock>,
    /// Candidates no block could take.
    pub unplanned: Vec<DayItem>,
    /// Started tasks.
    pub wip_started: u32,
    /// The WIP cap.
    pub wip_cap: u8,
    /// The week strip between the header and the blocks.
    pub week: DayWeekStrip,
    /// The current local minute while the open date is today, else `None`:
    /// the screen tags the running block and dims the ones already over.
    pub now_min: Option<u16>,
    /// Calendar events between blocks, in time order.
    pub gap_events: Vec<DayGapEvent>,
    /// Titles of the shown all-day events, in start order.
    pub all_day: Vec<String>,
    /// "All day", translated: the all-day line's lead.
    pub all_day_label: String,
}

/// A Day key (`DayKey`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DayKey {
    /// `a`.
    AcceptAll,
    /// `↵`.
    AcceptBlock,
    /// `]` / `↓`.
    NextBlock,
    /// `[` / `↑`.
    PrevBlock,
    /// `j`.
    NextTask,
    /// `k`.
    PrevTask,
    /// `u`.
    UnplanTask,
    /// `n`.
    NewBlock,
    /// `t`.
    CycleKind,
    /// `c`.
    ToggleFlexibility,
    /// `d`.
    DeleteBlock,
    /// `h`.
    HoldSelected,
    /// `j` / `↓` in the held panel.
    NextHeld,
    /// `k` / `↑` in the held panel.
    PrevHeld,
    /// `s`.
    ResolveSwap,
    /// `f`.
    ResolveDefer,
    /// `x`.
    ResolveDismiss,
    /// `esc`.
    Escape,
    /// `←`: the day before.
    PrevDay,
    /// `→`: the day after.
    NextDay,
    /// `⌥←`: the same weekday a week earlier.
    PrevWeek,
    /// `⌥→`: the same weekday a week later.
    NextWeek,
    /// `p`: the Not planned lane takes the keys (or gives them back).
    FocusUnplanned,
    /// `j` / `↓` in the Not planned lane.
    NextUnplanned,
    /// `k` / `↑` in the Not planned lane.
    PrevUnplanned,
    /// `↵` in the Not planned lane: put the task into the first block it fits.
    PlaceTask,
    /// `⌥↑`: the selected block 15 minutes earlier.
    ShiftEarlier,
    /// `⌥↓`: the selected block 15 minutes later.
    ShiftLater,
    /// `⇧⌥↑`: end the selected block 15 minutes earlier.
    EndEarlier,
    /// `⇧⌥↓`: end the selected block 15 minutes later.
    EndLater,
}

impl From<DayKey> for ViewDayKey {
    fn from(key: DayKey) -> Self {
        match key {
            DayKey::AcceptAll => Self::AcceptAll,
            DayKey::AcceptBlock => Self::AcceptBlock,
            DayKey::NextBlock => Self::NextBlock,
            DayKey::PrevBlock => Self::PrevBlock,
            DayKey::NextTask => Self::NextTask,
            DayKey::PrevTask => Self::PrevTask,
            DayKey::UnplanTask => Self::UnplanTask,
            DayKey::NewBlock => Self::NewBlock,
            DayKey::CycleKind => Self::CycleKind,
            DayKey::ToggleFlexibility => Self::ToggleFlexibility,
            DayKey::DeleteBlock => Self::DeleteBlock,
            DayKey::HoldSelected => Self::HoldSelected,
            DayKey::NextHeld => Self::NextHeld,
            DayKey::PrevHeld => Self::PrevHeld,
            DayKey::ResolveSwap => Self::ResolveSwap,
            DayKey::ResolveDefer => Self::ResolveDefer,
            DayKey::ResolveDismiss => Self::ResolveDismiss,
            DayKey::Escape => Self::Escape,
            DayKey::PrevDay => Self::PrevDay,
            DayKey::NextDay => Self::NextDay,
            DayKey::PrevWeek => Self::PrevWeek,
            DayKey::NextWeek => Self::NextWeek,
            DayKey::FocusUnplanned => Self::FocusUnplanned,
            DayKey::NextUnplanned => Self::NextUnplanned,
            DayKey::PrevUnplanned => Self::PrevUnplanned,
            DayKey::PlaceTask => Self::PlaceTask,
            DayKey::ShiftEarlier => Self::ShiftEarlier,
            DayKey::ShiftLater => Self::ShiftLater,
            DayKey::EndEarlier => Self::EndEarlier,
            DayKey::EndLater => Self::EndLater,
        }
    }
}

/// `tally_core::HeldResolution`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DayHeldResolution {
    /// Swap into today's plan.
    Swap,
    /// Defer to the next fitting block.
    Defer,
    /// Dismiss without changing the plan.
    Dismiss,
}

impl From<DayHeldResolution> for HeldResolution {
    fn from(resolution: DayHeldResolution) -> Self {
        match resolution {
            DayHeldResolution::Swap => Self::Swap,
            DayHeldResolution::Defer => Self::Defer,
            DayHeldResolution::Dismiss => Self::Dismiss,
        }
    }
}

/// What the screen does after a key (`DayAction`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DayAction {
    /// The plan changed (data other screens show changed too).
    Changed,
    /// The shell now shows the list.
    Leave,
}

/// A key's answer and the snapshot after it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DayOutcome {
    /// What happened, or `None` for a move or a refusal.
    pub action: Option<DayAction>,
    /// The Day screen after the key.
    pub snapshot: DaySnapshot,
}

/// Bridge-side state for this screen, kept in
/// [`Screens::day`](super::Screens::day). The Day cache lives in the shell.
#[derive(Debug, Default)]
pub struct DayBridge;

fn item(row: &ViewItemRow) -> DayItem {
    DayItem {
        task_id: row.task_id.to_string(),
        title: row.title.clone(),
        title_spans: bridge_spans(&row.title_spans),
        minutes: row.minutes,
        explanation: planning_explanation(&row.explanation),
        proposed: row.proposed,
        hard_deadline: row.hard_deadline,
        overdue: row.overdue,
        priority: row.priority,
        started: row.started,
        repeat_label: row.repeat_label.clone(),
    }
}

fn block(row: &ViewBlockRow) -> DayBlock {
    DayBlock {
        id: row.id.to_string(),
        start_min: row.start_min,
        end_min: row.end_min,
        label: row.label.clone(),
        kind: row.kind.into(),
        initial: tally_viewmodel::i18n::block_initial(tally_viewmodel::i18n::lang(), row.kind)
            .to_owned(),
        flexibility: row.flexibility.into(),
        used_min: row.used_min,
        capacity_min: row.capacity_min,
        items: row.items.iter().map(item).collect(),
        events: row
            .events
            .iter()
            .map(|event| DayBlockEvent {
                before_item: u32::from(event.before_item),
                event: day_event(&event.row),
            })
            .collect(),
    }
}

fn day_event(row: &ViewEventRow) -> DayEvent {
    DayEvent {
        time_label: row.time_label.clone(),
        title: row.title.clone(),
        calendar_name: row.calendar_name.clone(),
        calendar_color: row.calendar_color.clone(),
        note: row.note.clone(),
    }
}

fn held(row: &HeldRow) -> DayHeld {
    DayHeld {
        id: row.id.to_string(),
        task_id: row.task_id.to_string(),
        title: row.title.clone(),
        title_spans: bridge_spans(&row.title_spans),
        proposed_action: match row.proposed_action {
            ProposedAction::Swap => DayProposedAction::Swap,
            ProposedAction::Defer => DayProposedAction::Defer,
        },
        cost: match row.cost {
            HeldCost::NoFit => DayHeldCost::NoFit,
            HeldCost::FitsFree => DayHeldCost::FitsFree,
            HeldCost::Displaces(minutes) => DayHeldCost::Displaces { minutes },
        },
        action_label: row.action_label.to_owned(),
        detail_label: row.detail_label.clone(),
    }
}

fn week(strip: &ViewWeekStrip) -> DayWeekStrip {
    DayWeekStrip {
        days: strip
            .days
            .iter()
            .map(|day| DayStripDay {
                date: iso_date(day.date),
                weekday_label: day.weekday_label.clone(),
                day_label: day.day_label.clone(),
                committed_min: day.committed_min,
                capacity_min: day.capacity_min,
                open_count: day.open_count,
                is_today: day.is_today,
                is_shown: day.is_shown,
            })
            .collect(),
        totals_label: strip.totals_label.clone(),
    }
}

/// The Day screen as the shell holds it.
fn snapshot(shell: &Shell) -> DaySnapshot {
    let day = &shell.day;
    let held_preview = day.held_preview.as_ref().and_then(|(held_id, preview)| {
        let text = day_preview_text(day)?;
        Some(DayPreview {
            held_id: held_id.to_string(),
            block_id: preview.block_id.to_string(),
            freed_min: preview.freed_min,
            target_label: text.target_label,
            cost_label: text.cost_label,
            rows: day
                .held_preview_rows
                .iter()
                .zip(text.next_labels)
                .map(|(row, next_label)| DayPreviewRow {
                    task_id: row.task_id.to_string(),
                    title: row.title.clone(),
                    title_spans: bridge_spans(&row.title_spans),
                    minutes: row.minutes,
                    next_fit: row.next_fit.map(|id| id.to_string()),
                    next_label,
                })
                .collect(),
        })
    });
    DaySnapshot {
        date: iso_date(day.date),
        // A brand-new view has no date yet (`LocalDate::MAX`).
        date_label: if day.date == LocalDate::MAX {
            String::new()
        } else {
            day_date_label(day.date, shell.today())
        },
        follows_today: day.follows_today,
        selected_block: day.selected_block.map(|id| id.to_string()),
        selected_task: day.selected_task.map(|id| id.to_string()),
        unplanned_focused: day.unplanned_focused,
        selected_unplanned: day.selected_unplanned.map(|id| id.to_string()),
        held_count: day.held_count,
        held: day.held.iter().map(held).collect(),
        held_focused: day.held_focused,
        selected_held: day.selected_held.map(|id| id.to_string()),
        held_preview,
        notice: day.notice.clone(),
        app_notice: shell.notice.clone(),
        app_notice_kind: shell.notice_kind.into(),
        blocks: day.timeline.blocks.iter().map(block).collect(),
        unplanned: day.timeline.unplanned.iter().map(item).collect(),
        wip_started: day.wip.0,
        wip_cap: day.wip.1,
        week: week(&day.week),
        now_min: day.now_min,
        gap_events: day
            .timeline
            .gap_events
            .iter()
            .map(|gap| DayGapEvent {
                after_block: gap.after_block.map(|id| id.to_string()),
                event: day_event(&gap.row),
            })
            .collect(),
        all_day: day.timeline.all_day.clone(),
        all_day_label: t("All day").to_owned(),
    }
}

const fn bridge_action(action: ViewDayAction) -> DayAction {
    match action {
        ViewDayAction::Changed => DayAction::Changed,
        ViewDayAction::Leave => DayAction::Leave,
    }
}

/// The snapshot returned when the worker has stopped.
fn stopped_snapshot() -> DaySnapshot {
    DaySnapshot {
        date: String::new(),
        date_label: String::new(),
        follows_today: false,
        selected_block: None,
        selected_task: None,
        unplanned_focused: false,
        selected_unplanned: None,
        held_count: 0,
        held: Vec::new(),
        held_focused: false,
        selected_held: None,
        held_preview: None,
        notice: Some(STOPPED.to_owned()),
        app_notice: None,
        app_notice_kind: BridgeNoticeKind::Error,
        blocks: Vec::new(),
        unplanned: Vec::new(),
        wip_started: 0,
        wip_cap: 0,
        week: DayWeekStrip {
            days: Vec::new(),
            totals_label: String::new(),
        },
        now_min: None,
        gap_events: Vec::new(),
        all_day: Vec::new(),
        all_day_label: t("All day").to_owned(),
    }
}

fn stopped_outcome() -> DayOutcome {
    DayOutcome {
        action: None,
        snapshot: stopped_snapshot(),
    }
}

// `UniFFI` passes strings by value; `#[must_use]` means nothing to Swift.
#[allow(clippy::needless_pass_by_value, clippy::must_use_candidate)]
#[uniffi::export]
impl TallySession {
    /// The Day screen as it stands.
    pub fn day_snapshot(&self) -> DaySnapshot {
        self.run(|state| snapshot(&state.shell))
            .unwrap_or_else(stopped_snapshot)
    }

    /// Opens the Day view at `date` (`YYYY-MM-DD`) and shows it: an empty
    /// today or future date gets its weekday template once, today follows
    /// the clock, any other date is pinned. Returns whether a template was
    /// applied.
    ///
    /// # Errors
    ///
    /// `Refused` with the translated notice when a template block could not
    /// be written (the banner shows it too) or `date` is malformed.
    pub fn day_open(&self, date: String) -> Result<bool, BridgeError> {
        let Ok(date) = date.parse::<LocalDate>() else {
            return Err(BridgeError::refused(format!("not a date: {date}")));
        };
        self.run(move |state| state.shell.open_day_at(date))
            .unwrap_or_else(|| Err(STOPPED.to_owned()))
            .map_err(BridgeError::refused)
    }

    /// Rebuilds the Day cache (clears the notice and any swap preview).
    pub fn day_refresh(&self) -> DaySnapshot {
        self.run(|state| {
            state.shell.refresh_day();
            snapshot(&state.shell)
        })
        .unwrap_or_else(stopped_snapshot)
    }

    /// Shows the calendar events read for `date` (`YYYY-MM-DD`) on the Day
    /// timeline, and returns the screen. A malformed date, or one the view
    /// has moved away from, changes nothing; an event with an out-of-range
    /// instant is skipped.
    pub fn day_set_calendar_events(
        &self,
        date: String,
        events: Vec<CalendarEventInput>,
    ) -> DaySnapshot {
        self.run(move |state| {
            if let Ok(date) = date.parse::<LocalDate>() {
                let events = events.into_iter().filter_map(calendar_event).collect();
                state.shell.set_day_calendar_events(date, events);
            }
            snapshot(&state.shell)
        })
        .unwrap_or_else(stopped_snapshot)
    }

    /// Applies one Day key. `Leave` means the shell now shows the list;
    /// `Changed` means the vault changed (refresh the sidebar and the list).
    pub fn day_handle(&self, key: DayKey) -> DayOutcome {
        self.run(move |state| {
            let action = state.shell.handle_day(key.into()).map(bridge_action);
            DayOutcome {
                action,
                snapshot: snapshot(&state.shell),
            }
        })
        .unwrap_or_else(stopped_outcome)
    }

    /// Resolves the selected held item directly (the held panel must be
    /// open), without the swap preview.
    pub fn day_resolve_held(&self, resolution: DayHeldResolution) -> DayOutcome {
        self.run(move |state| {
            let action = state
                .shell
                .resolve_day_held(resolution.into())
                .map(bridge_action);
            DayOutcome {
                action,
                snapshot: snapshot(&state.shell),
            }
        })
        .unwrap_or_else(stopped_outcome)
    }

    /// The WIP meter's `+` (1) and `−` (-1) on the Day screen. `Changed`
    /// when the cap moved; a refusal is the snapshot's `notice`.
    pub fn day_adjust_wip_cap(&self, delta: i8) -> DayOutcome {
        self.run(move |state| {
            let action = state.shell.day_adjust_wip_cap(delta).map(bridge_action);
            DayOutcome {
                action,
                snapshot: snapshot(&state.shell),
            }
        })
        .unwrap_or_else(stopped_outcome)
    }

    /// The block editor's ↵: new times, kind and flexibility for `block` in
    /// one undoable write. A refusal is the snapshot's `notice`.
    pub fn day_edit_block(
        &self,
        block: String,
        start_min: u16,
        end_min: u16,
        kind: PlanningBlockKind,
        flexibility: PlanningFlexibility,
    ) -> DayOutcome {
        self.run(move |state| {
            let action = block.parse().ok().and_then(|block| {
                let kind = match kind {
                    PlanningBlockKind::Deep => tally_core::BlockKind::Deep,
                    PlanningBlockKind::Reactive => tally_core::BlockKind::Reactive,
                    PlanningBlockKind::Admin => tally_core::BlockKind::Admin,
                };
                let flexibility = match flexibility {
                    PlanningFlexibility::Committed => tally_core::Flexibility::Committed,
                    PlanningFlexibility::Flexible => tally_core::Flexibility::Flexible,
                };
                state
                    .shell
                    .edit_day_block(block, start_min, end_min, kind, flexibility)
                    .map(bridge_action)
            });
            DayOutcome {
                action,
                snapshot: snapshot(&state.shell),
            }
        })
        .unwrap_or_else(stopped_outcome)
    }

    /// "Save as template": the shown day's blocks become the template for its
    /// weekday, or for Monday to Friday when `every_weekday`. The snapshot's
    /// `notice` confirms or refuses.
    pub fn day_save_template(&self, every_weekday: bool) -> DayOutcome {
        self.run(move |state| {
            let action = state
                .shell
                .save_day_template(every_weekday)
                .map(bridge_action);
            DayOutcome {
                action,
                snapshot: snapshot(&state.shell),
            }
        })
        .unwrap_or_else(stopped_outcome)
    }

    /// The block picker (`b` in the list and triage): `task`'s choices among
    /// the blocks on `date` (`YYYY-MM-DD`). Empty while quitting or for a
    /// malformed date.
    pub fn block_choices(&self, task: String, date: String) -> BlockChoiceDay {
        let empty = BlockChoiceDay {
            date: date.clone(),
            date_label: String::new(),
            is_past: false,
            blocks: Vec::new(),
            current_label: None,
        };
        let (Ok(task_id), Ok(day)) = (task.parse(), date.parse::<LocalDate>()) else {
            return empty;
        };
        self.run(move |state| {
            let today = state
                .shell
                .controller
                .as_ref()
                .map_or(day, tally_core::Controller::today);
            state
                .shell
                .block_choices(task_id, day)
                .map(|choices| block_choice_day(&choices, today))
        })
        .flatten()
        .unwrap_or(empty)
    }

    /// Plans `task` into `block` (the block picker's ↵, a drop on a Day
    /// block). Returns the refusal, if any.
    pub fn plan_task_into(&self, task: String, block: String) -> Option<String> {
        self.run(move |state| {
            let (Ok(task), Ok(block)) = (task.parse(), block.parse()) else {
                return Some("not a task or block id".to_owned());
            };
            state.shell.plan_task_into(task, block).err()
        })
        .unwrap_or_else(|| Some(STOPPED.to_owned()))
    }

    /// Takes `task` out of its block (the picker's "Not planned"). Returns
    /// the refusal, if any.
    pub fn unplan_task(&self, task: String) -> Option<String> {
        self.run(move |state| {
            let Ok(task) = task.parse() else {
                return Some("not a task id".to_owned());
            };
            state.shell.unplan_task(task).err()
        })
        .unwrap_or_else(|| Some(STOPPED.to_owned()))
    }

    /// Replaces the Day view's own notice.
    pub fn day_set_notice(&self, notice: Option<String>) -> DaySnapshot {
        self.run(move |state| {
            state.shell.set_day_notice(notice);
            snapshot(&state.shell)
        })
        .unwrap_or_else(stopped_snapshot)
    }
}

#[cfg(test)]
#[path = "day_tests.rs"]
mod tests;

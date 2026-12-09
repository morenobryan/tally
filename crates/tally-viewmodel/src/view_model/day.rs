//! The day view: the timeline, held items and unplanned work.

use jiff::ToSpan as _;
use jiff::civil::Weekday;
use tally_core::{
    Block, BlockId, BlockKind, Change, Command, Controller, DayProposal, Flexibility, HeldId,
    HeldResolution, LocalDate, ProposedAction, SwapPreview, Task, TaskId, TaskSink, TemplateBlock,
    find_slot,
};

use super::shared::{
    block_kind_label, block_label, clock_time, count, in_deadline_window, is_started, repeat_label,
};
use super::week::WeekStrip;
use crate::day_events::{BlockEvent, DayCalendar, GapEvent, PlacedEvents};
use crate::i18n::{localized_error, t, tf};
use crate::markdown::{InlineSpan, parse_title};

/// One keystroke the day view understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayKey {
    /// Accept the whole proposal for the day.
    AcceptAll,
    /// Accept the proposal for the selected block.
    AcceptBlock,
    /// Move the block selection down one row.
    NextBlock,
    /// Move the block selection up one row.
    PrevBlock,
    /// Move the task cursor down one planned task in the selected block.
    NextTask,
    /// Move the task cursor up one planned task in the selected block.
    PrevTask,
    /// Remove the highlighted task from its block without changing the block.
    UnplanTask,
    /// Create the default afternoon block.
    NewBlock,
    /// Cycle the selected block's kind Deep → Reactive → Admin.
    CycleKind,
    /// Toggle the selected block between Committed and Flexible.
    ToggleFlexibility,
    /// Delete the selected block when it holds no planned work.
    DeleteBlock,
    /// Reveal and focus the held lane, or hide it when it is already open.
    HoldSelected,
    /// Move the held selection down one row.
    NextHeld,
    /// Move the held selection up one row.
    PrevHeld,
    /// Preview the selected held item's swap; a second press confirms it.
    ResolveSwap,
    /// Defer the selected held item to its next fitting block.
    ResolveDefer,
    /// Dismiss the selected held item without changing the plan.
    ResolveDismiss,
    /// Return to the list, or close the held preview/panel first.
    Escape,
    /// Open the day before the shown one (←). The week strip never takes
    /// focus, so the day loads at once. A hop can write a weekday template,
    /// so none of the four hop keys auto-repeats: one press, one open.
    PrevDay,
    /// Open the day after the shown one (→).
    NextDay,
    /// Open the same weekday one week earlier (⌥←).
    PrevWeek,
    /// Open the same weekday one week later (⌥→).
    NextWeek,
    /// Give the Not planned lane the keys (`p`), or hand them back to the
    /// timeline when it already has them.
    FocusUnplanned,
    /// Move the Not planned cursor down one row.
    NextUnplanned,
    /// Move the Not planned cursor up one row.
    PrevUnplanned,
    /// Put the highlighted Not planned task into the first block it fits (↵).
    PlaceTask,
    /// Move the selected block 15 minutes earlier (⌥↑).
    ShiftEarlier,
    /// Move the selected block 15 minutes later (⌥↓).
    ShiftLater,
    /// End the selected block 15 minutes earlier (⇧⌥↑).
    EndEarlier,
    /// End the selected block 15 minutes later (⇧⌥↓).
    EndLater,
}

/// How far one nudge (⌥↑ / ⌥↓, with ⇧ for the end) moves a block.
pub const BLOCK_NUDGE_MIN: u16 = 15;

impl DayKey {
    /// Days the strip's keys move the shown date by; 0 for every other key.
    const fn day_step(self) -> i64 {
        match self {
            Self::PrevDay => -1,
            Self::NextDay => 1,
            Self::PrevWeek => -7,
            Self::NextWeek => 7,
            _ => 0,
        }
    }

    pub const fn accepts_repeat(self) -> bool {
        matches!(
            self,
            Self::NextBlock
                | Self::PrevBlock
                | Self::NextTask
                | Self::PrevTask
                | Self::NextHeld
                | Self::PrevHeld
                | Self::NextUnplanned
                | Self::PrevUnplanned
        )
    }
}

/// Legend shown at the bottom of the normal Day view.
pub const DAY_FOOTER_HINTS: [&str; 12] = [
    "a accept all",
    "↵ accept block",
    "[ ] block",
    "j k task",
    "u unplan",
    "t kind",
    "c commit",
    "n new block",
    "d delete",
    "h held",
    "⌘1 list",
    "esc list",
];

/// Legend shown instead of [`DAY_FOOTER_HINTS`] while the held panel owns keys.
pub const HELD_FOOTER_HINTS: [&str; 5] =
    ["j k move", "s swap", "f defer", "x dismiss", "esc close"];

/// Maps a keystroke to the Day action for the current focus mode.
///
/// `f` is the only defer key; `d` deletes a block and is deliberately unbound
/// while the held panel is focused. `t` cycles the selected block's kind, `u`
/// unplans the highlighted task, and `c` toggles flexibility; all three are
/// normal-mode keys only, so the held panel keeps `k` for moving its selection
/// and never unplans work.
///
/// Normal mode splits navigation: `[`/`]` (and the arrows) move the block
/// selection, while `j`/`k` move the task cursor inside the selected block.
pub fn day_key_for(held_focused: bool, key: &str) -> Option<DayKey> {
    // The week strip's keys work in both modes: they change the day, never
    // the focus. `alt-left` / `alt-right` are the ⌥ chords.
    match key {
        "left" => return Some(DayKey::PrevDay),
        "right" => return Some(DayKey::NextDay),
        "alt-left" => return Some(DayKey::PrevWeek),
        "alt-right" => return Some(DayKey::NextWeek),
        _ => {}
    }
    if held_focused {
        match key {
            "h" => Some(DayKey::HoldSelected),
            "j" | "down" => Some(DayKey::NextHeld),
            "k" | "up" => Some(DayKey::PrevHeld),
            "s" => Some(DayKey::ResolveSwap),
            "f" => Some(DayKey::ResolveDefer),
            "x" => Some(DayKey::ResolveDismiss),
            "escape" => Some(DayKey::Escape),
            _ => None,
        }
    } else {
        match key {
            "a" => Some(DayKey::AcceptAll),
            "enter" => Some(DayKey::AcceptBlock),
            "j" => Some(DayKey::NextTask),
            "k" => Some(DayKey::PrevTask),
            "down" | "]" => Some(DayKey::NextBlock),
            "up" | "[" => Some(DayKey::PrevBlock),
            "t" => Some(DayKey::CycleKind),
            "u" => Some(DayKey::UnplanTask),
            "c" => Some(DayKey::ToggleFlexibility),
            "h" => Some(DayKey::HoldSelected),
            "n" => Some(DayKey::NewBlock),
            "d" => Some(DayKey::DeleteBlock),
            "p" => Some(DayKey::FocusUnplanned),
            "escape" => Some(DayKey::Escape),
            _ => None,
        }
    }
}

/// Maps a keystroke while the Not planned lane owns the keys: its cursor,
/// `↵` place, `p` or `esc` back to the timeline, `h` for the held lane, and
/// the day-hop keys. The timeline's editing keys stay off.
pub fn day_key_for_unplanned(key: &str) -> Option<DayKey> {
    match key {
        "left" => Some(DayKey::PrevDay),
        "right" => Some(DayKey::NextDay),
        "alt-left" => Some(DayKey::PrevWeek),
        "alt-right" => Some(DayKey::NextWeek),
        "j" | "down" => Some(DayKey::NextUnplanned),
        "k" | "up" => Some(DayKey::PrevUnplanned),
        "enter" => Some(DayKey::PlaceTask),
        "p" => Some(DayKey::FocusUnplanned),
        "h" => Some(DayKey::HoldSelected),
        "escape" => Some(DayKey::Escape),
        _ => None,
    }
}

/// What the view should do after a day key was handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayAction {
    /// The plan or a block changed, and the view should repaint.
    Changed,
    /// Return to the task list.
    Leave,
}

/// One task row inside a block or the unplanned column.
///
/// Built once per [`DayViewModel::refresh`]; a frame only copies cached text.
#[allow(clippy::struct_excessive_bools, reason = "independent row flags")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayItemRow {
    /// Task this row represents.
    pub task_id: TaskId,
    /// Title, copied once per refresh.
    pub title: String,
    /// Title parsed once as inline markdown, for styled drawing.
    pub title_spans: Vec<InlineSpan>,
    /// Estimated minutes the task needs.
    pub minutes: u16,
    /// Planner explanation; empty for work that is already planned.
    pub explanation: String,
    /// Whether this row is a proposal rather than accepted work.
    pub proposed: bool,
    /// The task has a hard deadline inside the planner's window (drawn with a flag).
    pub hard_deadline: bool,
    /// The hard deadline is before today (drawn in the danger tone, with words).
    pub overdue: bool,
    /// Priority, 1 (P1) through 4 (P4), for the row's ring.
    pub priority: u8,
    /// The task is active and started, the same predicate the WIP meter counts.
    pub started: bool,
    /// The repeat rule's short label ("every 3 days"); empty without a rule.
    pub repeat_label: String,
}

/// One block on the day's timeline, with cached rows and usage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayBlockRow {
    /// Block this row represents.
    pub id: BlockId,
    /// First minute of the block, counted from local midnight.
    pub start_min: u16,
    /// One past the last minute of the block.
    pub end_min: u16,
    /// Display label such as `09:00–11:00 · Deep · Committed`.
    pub label: String,
    /// What kind of work the block holds, for its items' stripe.
    pub kind: BlockKind,
    /// Whether the planner may move the block (the editor shows it).
    pub flexibility: Flexibility,
    /// Minutes already committed to the block.
    pub used_min: u16,
    /// The block's whole length in minutes.
    pub capacity_min: u16,
    /// Planned work followed by the proposal's items, in plan order.
    pub items: Vec<DayItemRow>,
    /// Calendar events overlapping the block, in start order, each placed
    /// before one of [`DayBlockRow::items`].
    pub events: Vec<BlockEvent>,
}

/// The cached day timeline: blocks, their rows, and the work left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DayTimeline {
    /// Blocks on the day, in start order.
    pub blocks: Vec<DayBlockRow>,
    /// Candidate work no block could take, in planner order.
    pub unplanned: Vec<DayItemRow>,
    /// Calendar events overlapping no block, in start order.
    pub gap_events: Vec<GapEvent>,
    /// Titles of the day's all-day events, in start order.
    pub all_day: Vec<String>,
}

/// The cached cost of swapping a held task into today's plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeldCost {
    /// No block today can take the task by swapping.
    NoFit,
    /// A block has room without displacing planned work.
    FitsFree,
    /// The swap would displace this many planned minutes.
    Displaces(u16),
}

/// One interruption waiting in the held lane, with its cached display text.
///
/// Built once per [`DayViewModel::refresh`]; a frame only copies the fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldRow {
    /// Held item this row represents.
    pub id: HeldId,
    /// Task that arrived.
    pub task_id: TaskId,
    /// Title, copied once per refresh.
    pub title: String,
    /// Title parsed once as inline markdown, for styled drawing.
    pub title_spans: Vec<InlineSpan>,
    /// The action the controller proposes for this item.
    pub proposed_action: ProposedAction,
    /// Cached cost of swapping this task into today's plan.
    pub cost: HeldCost,
    /// Precomputed action label, so a frame does no formatting.
    pub action_label: &'static str,
    /// Precomputed cost line, so a frame does no formatting.
    pub detail_label: String,
}

impl HeldRow {
    fn new(
        id: HeldId,
        task_id: TaskId,
        title: String,
        proposed_action: ProposedAction,
        cost: HeldCost,
    ) -> Self {
        let action_label = match proposed_action {
            ProposedAction::Swap => t("swap"),
            ProposedAction::Defer => t("defer"),
        };
        let detail_label = match cost {
            HeldCost::NoFit => t("no swap fits — defer").to_owned(),
            HeldCost::FitsFree => t("fits without displacing").to_owned(),
            HeldCost::Displaces(minutes) => tf("displaces {} min", &[&minutes]),
        };
        Self {
            id,
            task_id,
            title_spans: parse_title(&title),
            title,
            proposed_action,
            cost,
            action_label,
            detail_label,
        }
    }
}

/// One displaced task inside the open swap preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldPreviewRow {
    /// Task that would leave its block.
    pub task_id: TaskId,
    /// Title, copied when the preview opens.
    pub title: String,
    /// Title parsed once as inline markdown, for styled drawing.
    pub title_spans: Vec<InlineSpan>,
    /// Minutes the task would free.
    pub minutes: u16,
    /// Block the task would fit into afterwards, or [`None`] for no fit.
    pub next_fit: Option<BlockId>,
}

/// The day plan screen, without any GUI types.
///
/// [`refresh`](Self::refresh) reads the controller once and caches every string
/// the timeline paints. Rendering then walks that cache, so a frame never scans
/// the controller or clones a task.
#[derive(Debug)]
pub struct DayViewModel {
    /// Day this plan covers.
    pub date: LocalDate,
    /// Whether the view should move to the new today at midnight.
    ///
    /// Opening today sets this; opening any other date clears it, so a pinned
    /// date survives any number of midnights.
    pub follows_today: bool,
    /// Current planner proposal for [`DayViewModel::date`].
    pub proposal: DayProposal,
    /// Block the keyboard cursor is on, when the day has blocks.
    pub selected_block: Option<BlockId>,
    /// Planned task the cursor is on inside [`DayViewModel::selected_block`].
    ///
    /// Only accepted work takes the task cursor; proposal rows are not
    /// planned yet and cannot be unplanned.
    pub selected_task: Option<TaskId>,
    /// Whether the Not planned lane owns the navigation keys.
    pub unplanned_focused: bool,
    /// Not planned row the cursor is on while the lane owns the keys.
    pub selected_unplanned: Option<TaskId>,
    /// Interruptions waiting in the held lane.
    pub held_count: u32,
    /// Cached held rows, oldest arrival first.
    pub held: Vec<HeldRow>,
    /// Whether the held panel is open and owns the navigation keys.
    pub held_focused: bool,
    /// Held item the held cursor is on.
    pub selected_held: Option<HeldId>,
    /// The open swap preview and the held item it was built for.
    pub held_preview: Option<(HeldId, SwapPreview)>,
    /// Displaced-task labels cached alongside [`DayViewModel::held_preview`].
    pub held_preview_rows: Vec<HeldPreviewRow>,
    /// Message from the most recent failed action.
    pub notice: Option<String>,
    /// Rows and labels cached for rendering.
    pub timeline: DayTimeline,
    /// Started task count and cap, for the footer meter.
    pub wip: (u32, u8),
    /// The week around [`DayViewModel::date`], rebuilt by every refresh.
    pub week: WeekStrip,
    /// The current local minute while the open date is today, so the screen can
    /// tag the block that is running and dim the ones already over. `None` on
    /// every other date.
    pub now_min: Option<u16>,
    /// Calendar events the shell read for [`DayViewModel::date`]; dropped
    /// whenever another date opens.
    calendar: Option<DayCalendar>,
}

impl DayViewModel {
    /// Builds an empty day view. Call [`refresh`](Self::refresh) to fill it.
    #[must_use]
    pub fn new() -> Self {
        Self {
            date: LocalDate::MAX,
            follows_today: false,
            proposal: DayProposal {
                date: LocalDate::MAX,
                blocks: Vec::new(),
                unplanned: Vec::new(),
            },
            selected_block: None,
            selected_task: None,
            unplanned_focused: false,
            selected_unplanned: None,
            held_count: 0,
            held: Vec::new(),
            held_focused: false,
            selected_held: None,
            held_preview: None,
            held_preview_rows: Vec::new(),
            notice: None,
            timeline: DayTimeline::default(),
            wip: (0, tally_core::WIP_CAP_DEFAULT),
            week: WeekStrip::default(),
            now_min: None,
            calendar: None,
        }
    }

    /// Stores the calendar events read for `date` in `zone`, to show from the
    /// next [`refresh`](Self::refresh) on.
    ///
    /// Returns `false` and changes nothing when `date` is not the open date,
    /// so a slow read for a day already left never lands on another one.
    pub fn set_calendar_events(
        &mut self,
        date: LocalDate,
        events: Vec<tally_core::CalendarEvent>,
        zone: jiff::tz::TimeZone,
    ) -> bool {
        if date != self.date {
            return false;
        }
        self.calendar = Some(DayCalendar { events, zone });
        true
    }

    /// Opens `date`, materialising its weekday template at most once.
    ///
    /// This is the app's path for changing the open date. Opening today makes
    /// the view follow today across midnights; opening any other date pins it
    /// there until the next open. Today and future dates apply the controller's
    /// empty-day rule: a date that already has a block is left alone, while an
    /// empty date receives its weekday template once. Past dates never
    /// materialise a template; they show only the blocks already stored.
    /// Materialisation is journal-suppressed, so opening a date never enables
    /// undo or evicts history.
    ///
    /// Returns `Ok(true)` when an empty date received its template (including
    /// the empty weekend template), `Ok(false)` when it already had blocks or
    /// is in the past.
    ///
    /// # Errors
    ///
    /// Returns the notice to show when a block write failed partway.
    pub fn open<S: TaskSink>(
        &mut self,
        date: LocalDate,
        controller: &mut Controller<S>,
    ) -> Result<bool, String> {
        if date != self.date {
            self.calendar = None;
        }
        self.date = date;
        let today = controller.today();
        self.follows_today = date == today;
        if date < today {
            // A past day is read-only: nothing there can be placed.
            self.unplanned_focused = false;
        }
        let outcome = if date < today || !controller.blocks(date).is_empty() {
            Ok(false)
        } else {
            controller.materialise_day(date).map(|_| true)
        };
        self.refresh(controller);
        if date == today {
            self.select_current_block(controller);
        }
        outcome.map_err(|error| {
            tf(
                "Could not create {}'s template blocks. {}",
                &[&date, &localized_error(&error)],
            )
        })
    }

    /// Puts the cursor on the block that is running now, or the next one to
    /// start when the clock is between blocks. After the last block it leaves
    /// the cursor where the refresh put it.
    fn select_current_block<S: TaskSink>(&mut self, controller: &Controller<S>) {
        let now_min = controller.local_minute_of_day();
        let current = self
            .timeline
            .blocks
            .iter()
            .find(|row| row.start_min <= now_min && now_min < row.end_min)
            .or_else(|| {
                self.timeline
                    .blocks
                    .iter()
                    .find(|row| row.start_min > now_min)
            })
            .map(|row| row.id);
        let Some(id) = current else { return };
        self.selected_task =
            task_selection_after_refresh(None, None, None, Some(id), &self.timeline.blocks);
        self.selected_block = Some(id);
    }

    /// Rebuilds the proposal and cached timeline for the open date.
    ///
    /// Once [`open`](Self::open) has set a date, every refresh stays on that
    /// date. A brand-new view still has [`LocalDate::MAX`] as its sentinel and
    /// adopts today's date on its first refresh, setting
    /// [`follows_today`](Self::follows_today) so the adopted view behaves like
    /// one opened today. This keeps the pre-calendar call sites and tests
    /// behaving as before.
    pub fn refresh<S: TaskSink>(&mut self, controller: &Controller<S>) {
        let unopened = self.date == LocalDate::MAX;
        let day = if unopened {
            controller.today()
        } else {
            self.date
        };
        if unopened {
            self.follows_today = true;
        }
        if day != self.date {
            self.calendar = None;
        }
        let proposal = controller.proposal(day);
        let blocks = controller.blocks(day);
        let previous = self.selected_block;
        let previous_task = self.selected_task;
        // Resolve the cursor's old position from the timeline being replaced.
        // Looking it up in the new blocks would always fail for a delete, and
        // every delete would fall back to the first row.
        let previous_index =
            previous.and_then(|id| self.timeline.blocks.iter().position(|row| row.id == id));
        let previous_task_index = previous.and_then(|id| {
            self.timeline
                .blocks
                .iter()
                .find(|row| row.id == id)
                .and_then(|row| {
                    planned_tasks(&row.items).position(|task_id| Some(task_id) == previous_task)
                })
        });

        let events = PlacedEvents::new(
            crate::i18n::lang(),
            self.calendar.as_ref(),
            controller.calendar_prefs(),
            &blocks,
            day,
        );
        let rows: Vec<DayBlockRow> = blocks
            .iter()
            .map(|block| day_block_row(block, &proposal, &events, controller))
            .collect();
        let unplanned = unplanned_rows(&proposal, &blocks, day, controller);
        self.selected_block = selection_after_refresh(previous, previous_index, &rows);
        self.selected_task = task_selection_after_refresh(
            previous,
            previous_task,
            previous_task_index,
            self.selected_block,
            &rows,
        );
        let previous_unplanned = self.selected_unplanned;
        let previous_unplanned_index = previous_unplanned.and_then(|id| {
            self.timeline
                .unplanned
                .iter()
                .position(|row| row.task_id == id)
        });
        self.proposal = proposal;
        self.timeline = DayTimeline {
            blocks: rows,
            unplanned,
            gap_events: events.gap_events(&blocks),
            all_day: events.all_day(),
        };
        self.reconcile_unplanned(previous_unplanned, previous_unplanned_index);
        self.date = day;
        let previous_held = self.selected_held;
        self.held = controller
            .held()
            .into_iter()
            .map(|item| {
                let title = controller
                    .get(item.task_id)
                    .map_or_else(|| t("Missing task").to_owned(), |task| task.title);
                let cost = match controller.hold_preview(item.id) {
                    None => HeldCost::NoFit,
                    Some(preview) if preview.freed_min == 0 => HeldCost::FitsFree,
                    Some(preview) => HeldCost::Displaces(preview.freed_min),
                };
                HeldRow::new(item.id, item.task_id, title, item.proposed_action, cost)
            })
            .collect();
        self.held_count = count(self.held.len());
        self.selected_held = previous_held
            .filter(|id| self.held.iter().any(|row| row.id == *id))
            .or_else(|| self.held.first().map(|row| row.id));
        // The open preview describes the plan being replaced; a refresh
        // always invalidates it.
        self.held_preview = None;
        self.held_preview_rows.clear();
        let (started, cap) = controller.wip();
        self.wip = (started, cap.get());
        self.week = WeekStrip::build(controller, day, controller.today());
        self.now_min = (day == controller.today()).then(|| controller.local_minute_of_day());
        self.notice = None;
    }

    /// Keeps the Not planned cursor on its task, or on the row that took its
    /// place; an empty lane hands the keys back to the timeline.
    fn reconcile_unplanned(&mut self, previous: Option<TaskId>, previous_index: Option<usize>) {
        let rows = &self.timeline.unplanned;
        self.selected_unplanned = if rows.is_empty() {
            None
        } else if let Some(id) = previous.filter(|id| rows.iter().any(|row| row.task_id == *id)) {
            Some(id)
        } else {
            let index = previous_index
                .unwrap_or(0)
                .min(rows.len().saturating_sub(1));
            rows.get(index).map(|row| row.task_id)
        };
        if self.selected_unplanned.is_none() {
            self.unplanned_focused = false;
        }
    }

    /// Opens the date `days` away from the shown one, as the strip's keys do.
    /// A failed template write becomes the notice, as it does on any open.
    fn step_day<S: TaskSink>(&mut self, days: i64, controller: &mut Controller<S>) {
        // An open swap preview describes this day's plan; a hop would discard
        // it silently, so the hop waits for esc or s.
        if self.held_preview.is_some() {
            return;
        }
        let target = self.date.saturating_add(days.days());
        if let Err(notice) = self.open(target, controller) {
            self.notice = Some(notice);
        }
    }

    /// Handles one day key.
    ///
    /// Successful writes refresh the cached timeline here. A refusal leaves the
    /// controller untouched and records the message in
    /// [`notice`](Self::notice).
    #[allow(
        clippy::too_many_lines,
        reason = "the match is the Day key table; splitting it would hide the surface"
    )]
    pub fn handle<S: TaskSink>(
        &mut self,
        key: DayKey,
        controller: &mut Controller<S>,
    ) -> Option<DayAction> {
        self.notice = None;
        if self.date < controller.today()
            && matches!(
                key,
                DayKey::AcceptAll
                    | DayKey::AcceptBlock
                    | DayKey::NewBlock
                    | DayKey::UnplanTask
                    | DayKey::PlaceTask
                    | DayKey::FocusUnplanned
                    | DayKey::CycleKind
                    | DayKey::ToggleFlexibility
                    | DayKey::DeleteBlock
                    | DayKey::ResolveSwap
                    | DayKey::ResolveDefer
                    | DayKey::ResolveDismiss
                    | DayKey::ShiftEarlier
                    | DayKey::ShiftLater
                    | DayKey::EndEarlier
                    | DayKey::EndLater
            )
        {
            self.notice = Some(t("Past days are read-only. Nothing was changed.").to_owned());
            return None;
        }
        match key {
            DayKey::NextBlock => {
                self.move_selection(1);
                None
            }
            DayKey::PrevBlock => {
                self.move_selection(-1);
                None
            }
            DayKey::NextTask => {
                self.move_task(1);
                None
            }
            DayKey::PrevTask => {
                self.move_task(-1);
                None
            }
            DayKey::UnplanTask => {
                if self.held_focused {
                    None
                } else {
                    self.unplan_selected(controller)
                }
            }
            DayKey::Escape => self.escape(),
            DayKey::PrevDay | DayKey::NextDay | DayKey::PrevWeek | DayKey::NextWeek => {
                self.step_day(key.day_step(), controller);
                None
            }
            DayKey::HoldSelected => {
                self.toggle_held();
                None
            }
            DayKey::FocusUnplanned => {
                self.toggle_unplanned_focus();
                None
            }
            DayKey::NextUnplanned => {
                self.move_unplanned(1);
                None
            }
            DayKey::PrevUnplanned => {
                self.move_unplanned(-1);
                None
            }
            DayKey::PlaceTask => self.place_selected(controller),
            DayKey::NextHeld => {
                self.move_held(1);
                None
            }
            DayKey::PrevHeld => {
                self.move_held(-1);
                None
            }
            DayKey::ResolveSwap => self.resolve_swap(controller),
            DayKey::ResolveDefer => self.resolve_held(HeldResolution::Defer, controller),
            DayKey::ResolveDismiss => self.resolve_held(HeldResolution::Dismiss, controller),
            DayKey::AcceptAll => self.apply(
                controller,
                t("Could not accept the plan."),
                Command::AcceptPlan { date: self.date },
            ),
            DayKey::AcceptBlock => {
                let block = self.selected_block?;
                self.apply(
                    controller,
                    t("Could not accept the block."),
                    Command::AcceptBlock(block),
                )
            }
            DayKey::NewBlock => self.create_default_block(controller),
            DayKey::CycleKind => {
                if self.held_focused {
                    None
                } else {
                    self.cycle_selected_kind(controller)
                }
            }
            DayKey::ToggleFlexibility => {
                if self.held_focused {
                    None
                } else {
                    self.toggle_selected_flexibility(controller)
                }
            }
            DayKey::DeleteBlock => {
                let block = self.selected_block?;
                self.apply(
                    controller,
                    t("Could not delete the block."),
                    Command::DeleteBlock(block),
                )
            }
            DayKey::ShiftEarlier | DayKey::ShiftLater | DayKey::EndEarlier | DayKey::EndLater => {
                if self.held_focused {
                    None
                } else {
                    self.nudge_selected(controller, key)
                }
            }
        }
    }

    /// Moves the block selection by `delta`, clamped to the timeline.
    ///
    /// The task cursor restarts on the first planned task of the newly
    /// selected block. An empty block has no task cursor.
    fn move_selection(&mut self, delta: isize) {
        if self.timeline.blocks.is_empty() {
            self.selected_block = None;
            self.selected_task = None;
            return;
        }
        let index = match self
            .selected_block
            .and_then(|id| self.timeline.blocks.iter().position(|row| row.id == id))
        {
            Some(current) => {
                let last = self.timeline.blocks.len().saturating_sub(1);
                current.saturating_add_signed(delta).min(last)
            }
            None if delta < 0 => self.timeline.blocks.len().saturating_sub(1),
            None => 0,
        };
        let row = self.timeline.blocks.get(index);
        self.selected_block = row.map(|row| row.id);
        self.selected_task = row.and_then(|row| planned_tasks(&row.items).next());
    }

    /// Moves the task cursor by `delta`, clamped inside the selected block.
    ///
    /// Only accepted work participates. An empty block, or a block showing
    /// only proposals, has no task cursor.
    fn move_task(&mut self, delta: isize) {
        let Some(row) = self
            .selected_block
            .and_then(|id| self.timeline.blocks.iter().find(|row| row.id == id))
        else {
            self.selected_task = None;
            return;
        };
        let tasks: Vec<TaskId> = planned_tasks(&row.items).collect();
        if tasks.is_empty() {
            self.selected_task = None;
            return;
        }
        let last = tasks.len().saturating_sub(1);
        let next = match self
            .selected_task
            .and_then(|id| tasks.iter().position(|task| *task == id))
        {
            Some(current) => current.saturating_add_signed(delta).min(last),
            None if delta < 0 => last,
            None => 0,
        };
        self.selected_task = tasks.get(next).copied();
    }

    /// Unplans the highlighted task, leaving the block and its other work.
    fn unplan_selected<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
    ) -> Option<DayAction> {
        let task = self.selected_task?;
        self.apply(
            controller,
            t("Could not unplan the task."),
            Command::UnplanTask(task),
        )
    }

    /// Gives the Not planned lane the keys, or hands them back. An empty lane
    /// has nothing to place, so the keys stay where they are.
    fn toggle_unplanned_focus(&mut self) {
        if self.held_focused {
            return;
        }
        if self.unplanned_focused {
            self.unplanned_focused = false;
            return;
        }
        if self.timeline.unplanned.is_empty() {
            return;
        }
        if self.selected_unplanned.is_none() {
            self.selected_unplanned = self.timeline.unplanned.first().map(|row| row.task_id);
        }
        self.unplanned_focused = true;
    }

    /// Moves the Not planned cursor by `delta`, clamped to the lane.
    fn move_unplanned(&mut self, delta: isize) {
        if !self.unplanned_focused || self.timeline.unplanned.is_empty() {
            return;
        }
        let rows = &self.timeline.unplanned;
        let last = rows.len().saturating_sub(1);
        let next = match self
            .selected_unplanned
            .and_then(|id| rows.iter().position(|row| row.task_id == id))
        {
            Some(current) => current.saturating_add_signed(delta).min(last),
            None if delta < 0 => last,
            None => 0,
        };
        self.selected_unplanned = rows.get(next).map(|row| row.task_id);
    }

    /// Puts the highlighted Not planned task into the first block it fits.
    /// One command, so one undo reverses it; a refusal says why.
    fn place_selected<S: TaskSink>(&mut self, controller: &mut Controller<S>) -> Option<DayAction> {
        if !self.unplanned_focused {
            return None;
        }
        let task = self.selected_unplanned?;
        // The cursor moves to the row after the placed one (or the one before
        // it at the end of the lane).
        let rows = &self.timeline.unplanned;
        let index = rows.iter().position(|row| row.task_id == task);
        let neighbour = index.and_then(|index| {
            rows.get(index + 1)
                .or_else(|| index.checked_sub(1).and_then(|before| rows.get(before)))
                .map(|row| row.task_id)
        });
        let action = self.apply(
            controller,
            t("Could not place the task."),
            Command::PlaceTask {
                task,
                date: self.date,
            },
        );
        if action.is_some()
            && let Some(next) =
                neighbour.filter(|id| self.timeline.unplanned.iter().any(|row| row.task_id == *id))
        {
            self.selected_unplanned = Some(next);
        }
        action
    }

    /// Reveals the held lane, or hides it when it already owns the keys.
    fn toggle_held(&mut self) {
        self.clear_held_preview();
        self.unplanned_focused = false;
        if self.held_focused {
            self.held_focused = false;
            return;
        }
        self.held_focused = true;
        if self.selected_held.is_none() {
            self.selected_held = self.held.first().map(|row| row.id);
        }
    }

    /// Moves the held selection by `delta`, clamped to the lane.
    fn move_held(&mut self, delta: isize) {
        if !self.held_focused {
            return;
        }
        self.clear_held_preview();
        if self.held.is_empty() {
            self.selected_held = None;
            return;
        }
        let last = self.held.len().saturating_sub(1);
        let Some(current) = self
            .selected_held
            .and_then(|id| self.held.iter().position(|row| row.id == id))
        else {
            let index = if delta < 0 { last } else { 0 };
            self.selected_held = self.held.get(index).map(|row| row.id);
            return;
        };
        let next = current.saturating_add_signed(delta).min(last);
        self.selected_held = self.held.get(next).map(|row| row.id);
    }

    /// Handles Escape: cancel a preview, then close the panel, then leave.
    fn escape(&mut self) -> Option<DayAction> {
        if self.held_preview.is_some() {
            self.clear_held_preview();
            return None;
        }
        if self.held_focused {
            self.held_focused = false;
            return None;
        }
        if self.unplanned_focused {
            self.unplanned_focused = false;
            return None;
        }
        Some(DayAction::Leave)
    }

    fn clear_held_preview(&mut self) {
        self.held_preview = None;
        self.held_preview_rows.clear();
    }

    /// Opens the swap preview for the selected item, or confirms an open one.
    fn resolve_swap<S: TaskSink>(&mut self, controller: &mut Controller<S>) -> Option<DayAction> {
        if !self.held_focused {
            return None;
        }
        let id = self.selected_held?;
        if let Some((preview_id, _)) = self.held_preview.as_ref() {
            if *preview_id == id {
                return self.resolve_held(HeldResolution::Swap, controller);
            }
            self.clear_held_preview();
            return None;
        }
        let Some(preview) = controller.hold_preview(id) else {
            self.notice = Some(t("No swap fits today. Defer instead.").to_owned());
            return None;
        };
        self.held_preview_rows = preview
            .displaced
            .iter()
            .map(|(task_id, minutes)| {
                let title = controller
                    .get(*task_id)
                    .map_or_else(|| t("Missing task").to_owned(), |task| task.title);
                HeldPreviewRow {
                    task_id: *task_id,
                    title_spans: parse_title(&title),
                    title,
                    minutes: *minutes,
                    next_fit: preview
                        .next_fit
                        .iter()
                        .find(|(candidate, _)| candidate == task_id)
                        .and_then(|(_, block)| *block),
                }
            })
            .collect();
        self.held_preview = Some((id, preview));
        None
    }

    /// Resolves the selected held item and refreshes.
    ///
    /// The controller re-flows the day inside the same command for a defer or
    /// swap, so the resolution and the moves are one undo entry. Dismiss never
    /// re-flows: it changes no plan.
    ///
    /// Failures leave the item and its selection in place so the person can
    /// retry or choose a different action.
    pub fn resolve_held<S: TaskSink>(
        &mut self,
        action: HeldResolution,
        controller: &mut Controller<S>,
    ) -> Option<DayAction> {
        if !self.held_focused {
            return None;
        }
        let id = self.selected_held?;
        let mut notice = None;
        match controller.dispatch(Command::ResolveHeld { id, action }) {
            Ok(change) => {
                if let Change::HeldResolved {
                    notice: Some(message),
                    ..
                } = change
                {
                    notice = Some(
                        match message {
                            "no compatible block today or tomorrow; left unplanned" => {
                                t("No compatible block today or tomorrow. Left unplanned.")
                            }
                            _ => message,
                        }
                        .to_owned(),
                    );
                }
                self.refresh(controller);
                self.notice = notice;
                Some(DayAction::Changed)
            }
            Err(error) => {
                self.clear_held_preview();
                self.notice = Some(tf(
                    "Could not resolve the held item. {}",
                    &[&localized_error(&error)],
                ));
                None
            }
        }
    }

    fn apply<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
        message: &str,
        command: Command,
    ) -> Option<DayAction> {
        match controller.dispatch(command) {
            Ok(_) => {
                self.refresh(controller);
                Some(DayAction::Changed)
            }
            Err(error) => {
                self.notice = Some(format!("{message} {}", localized_error(&error)));
                None
            }
        }
    }

    fn create_default_block<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
    ) -> Option<DayAction> {
        const NEW_BLOCK_MINUTES: u16 = 60;
        let blocks: Vec<Block> = controller.blocks(self.date).into_iter().cloned().collect();
        let Some((start_min, end_min)) = find_slot(&blocks, NEW_BLOCK_MINUTES, self.date) else {
            self.notice = Some(t("No free 60-minute slot left today.").to_owned());
            return None;
        };
        let created = controller.dispatch(Command::CreateBlock {
            date: self.date,
            start_min,
            end_min,
            kind: BlockKind::Admin,
            flexibility: Flexibility::Flexible,
            project: None,
            section: None,
        });
        match created {
            Ok(Change::BlockCreated(id)) => {
                self.refresh(controller);
                self.selected_block = Some(id);
                Some(DayAction::Changed)
            }
            Ok(_) => {
                self.refresh(controller);
                Some(DayAction::Changed)
            }
            Err(error) => {
                self.notice = Some(tf(
                    "Could not create the block. {}",
                    &[&localized_error(&error)],
                ));
                None
            }
        }
    }

    /// Cycles the selected block's kind Deep → Reactive → Admin.
    fn cycle_selected_kind<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
    ) -> Option<DayAction> {
        let block = self.selected_block?;
        let kind = controller
            .blocks(self.date)
            .into_iter()
            .find(|candidate| candidate.id == block)?
            .kind;
        let kind = match kind {
            BlockKind::Deep => BlockKind::Reactive,
            BlockKind::Reactive => BlockKind::Admin,
            BlockKind::Admin => BlockKind::Deep,
        };
        self.apply(
            controller,
            t("Could not change the block kind."),
            Command::SetBlockKind { block, kind },
        )
    }

    /// ⌥↑ / ⌥↓ move the selected block by [`BLOCK_NUDGE_MIN`]; with ⇧ only its
    /// end moves. A nudge past midnight at either end does nothing.
    fn nudge_selected<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
        key: DayKey,
    ) -> Option<DayAction> {
        let block = self.selected_block?;
        let current = controller
            .blocks(self.date)
            .into_iter()
            .find(|candidate| candidate.id == block)?;
        let (start, end) = (current.start_min, current.end_min);
        let step = BLOCK_NUDGE_MIN;
        let (start_min, end_min) = match key {
            DayKey::ShiftEarlier => (start.checked_sub(step)?, end.checked_sub(step)?),
            DayKey::ShiftLater => (start.checked_add(step)?, end.checked_add(step)?),
            DayKey::EndEarlier => (start, end.checked_sub(step)?),
            DayKey::EndLater => (start, end.checked_add(step)?),
            _ => return None,
        };
        if end_min > 24 * 60 || start_min >= end_min {
            return None;
        }
        self.apply(
            controller,
            t("Could not move the block."),
            Command::MoveBlock {
                block,
                start_min,
                end_min,
            },
        )
    }

    /// The block editor (`e` on a block): new times, kind and flexibility in
    /// one write. Past days are read-only.
    pub fn edit_block<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
        block: BlockId,
        start_min: u16,
        end_min: u16,
        kind: BlockKind,
        flexibility: Flexibility,
    ) -> Option<DayAction> {
        self.notice = None;
        if self.date < controller.today() {
            self.notice = Some(t("Past days are read-only. Nothing was changed.").to_owned());
            return None;
        }
        self.apply(
            controller,
            t("Could not change the block."),
            Command::EditBlock {
                block,
                start_min,
                end_min,
                kind,
                flexibility,
            },
        )
    }

    /// "Save as template": the shown day's blocks become the template for its
    /// weekday, or for Monday through Friday when `every_weekday`. Days
    /// already planned keep their blocks; the template applies to days that
    /// have none yet.
    pub fn save_template<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
        every_weekday: bool,
    ) -> Option<DayAction> {
        self.notice = None;
        let blocks: Vec<TemplateBlock> = controller
            .blocks(self.date)
            .into_iter()
            .map(|block| TemplateBlock {
                start_min: block.start_min,
                end_min: block.end_min,
                kind: block.kind,
                flexibility: block.flexibility,
                position: 0,
            })
            .collect();
        let weekdays = if every_weekday {
            vec![
                Weekday::Monday,
                Weekday::Tuesday,
                Weekday::Wednesday,
                Weekday::Thursday,
                Weekday::Friday,
            ]
        } else {
            vec![self.date.weekday()]
        };
        let action = self.apply(
            controller,
            t("Could not save the template."),
            Command::SetTemplate { weekdays, blocks },
        )?;
        self.notice = Some(if every_weekday {
            t("Saved as the template for every weekday.").to_owned()
        } else {
            tf(
                "Saved as the template for every {}.",
                &[&crate::i18n::weekday_long(
                    crate::i18n::lang(),
                    self.date.weekday(),
                )],
            )
        });
        Some(action)
    }

    /// Toggles the selected block between Committed and Flexible.
    fn toggle_selected_flexibility<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
    ) -> Option<DayAction> {
        let block = self.selected_block?;
        let flexibility = controller
            .blocks(self.date)
            .into_iter()
            .find(|candidate| candidate.id == block)?
            .flexibility;
        let flexibility = match flexibility {
            Flexibility::Committed => Flexibility::Flexible,
            Flexibility::Flexible => Flexibility::Committed,
        };
        self.apply(
            controller,
            t("Could not change the block flexibility."),
            Command::SetBlockFlexibility { block, flexibility },
        )
    }
}

impl Default for DayViewModel {
    fn default() -> Self {
        Self::new()
    }
}

/// Resolves the block selection after a refresh.
fn selection_after_refresh(
    previous: Option<BlockId>,
    previous_index: Option<usize>,
    rows: &[DayBlockRow],
) -> Option<BlockId> {
    if rows.is_empty() {
        return None;
    }
    if let Some(id) = previous.filter(|id| rows.iter().any(|row| row.id == *id)) {
        return Some(id);
    }
    let index = previous_index
        .unwrap_or(0)
        .min(rows.len().saturating_sub(1));
    rows.get(index).map(|row| row.id)
}

/// Resolves the task cursor after a refresh.
///
/// The cursor stays on its task while that task is still planned in the same
/// block. When the task leaves the block (for example after `u` unplans it),
/// the cursor takes the row that moved into its place and clamps at the end.
/// A block change restarts the cursor on the block's first planned task, and
/// an empty block clears it.
fn task_selection_after_refresh(
    previous_block: Option<BlockId>,
    previous_task: Option<TaskId>,
    previous_task_index: Option<usize>,
    selected_block: Option<BlockId>,
    rows: &[DayBlockRow],
) -> Option<TaskId> {
    let block_id = selected_block?;
    let row = rows.iter().find(|row| row.id == block_id)?;
    let tasks: Vec<TaskId> = planned_tasks(&row.items).collect();
    if tasks.is_empty() {
        return None;
    }
    if previous_block == selected_block
        && let Some(task) = previous_task.filter(|task| tasks.contains(task))
    {
        return Some(task);
    }
    if previous_block == selected_block && previous_task.is_some() {
        let index = previous_task_index
            .unwrap_or(0)
            .min(tasks.len().saturating_sub(1));
        return tasks.get(index).copied();
    }
    tasks.first().copied()
}

/// Iterates the accepted (planned) task ids in a block's cached row list.
fn planned_tasks(items: &[DayItemRow]) -> impl Iterator<Item = TaskId> + '_ {
    items
        .iter()
        .filter(|item| !item.proposed)
        .map(|item| item.task_id)
}

/// One block's cached row: its planned work, then the proposal's items, with
/// the calendar events that overlap it.
fn day_block_row<S: TaskSink>(
    block: &Block,
    proposal: &tally_core::DayProposal,
    events: &PlacedEvents,
    controller: &Controller<S>,
) -> DayBlockRow {
    let proposed = proposal
        .blocks
        .iter()
        .find(|candidate| candidate.block_id == block.id);
    let (used_min, capacity_min) = proposed.map_or_else(
        || (0, block.duration_min()),
        |candidate| (candidate.used_min, candidate.capacity_min),
    );
    let mut items: Vec<DayItemRow> = controller
        .tasks_in_block(block.id)
        .into_iter()
        .map(|task| item_from_task(task, controller.today()))
        .collect();
    if let Some(proposed) = proposed {
        items.extend(
            proposed
                .items
                .iter()
                .map(|item| item_from_proposal(item, controller)),
        );
    }
    let item_minutes: Vec<u16> = items.iter().map(|item| item.minutes).collect();
    DayBlockRow {
        id: block.id,
        start_min: block.start_min,
        end_min: block.end_min,
        label: block_label(block),
        kind: block.kind,
        flexibility: block.flexibility,
        used_min,
        capacity_min,
        events: events.block_events(block, &item_minutes),
        items,
    }
}

/// Every task not yet in a block, for the Day's Not planned lane: the ones
/// the proposal suggests for a block (in block order, saying where), then
/// the ones it could not fit. A recurring copy due by `day` whose preferred
/// block is missing or cannot take it says so first.
fn unplanned_rows<S: TaskSink>(
    proposal: &tally_core::DayProposal,
    blocks: &[&Block],
    day: LocalDate,
    controller: &Controller<S>,
) -> Vec<DayItemRow> {
    proposal
        .blocks
        .iter()
        .flat_map(|block| {
            let start = blocks
                .iter()
                .find(|candidate| candidate.id == block.block_id)
                .map(|candidate| candidate.start_min);
            block.items.iter().map(move |item| (item, start))
        })
        .map(|(item, start)| {
            let mut row = item_from_proposal(item, controller);
            if let Some(start) = start {
                let suggested = tf("Suggested for {}", &[&clock_time(start)]);
                row.explanation = if row.explanation.is_empty() {
                    suggested
                } else {
                    format!("{suggested} · {}", row.explanation)
                };
            }
            row
        })
        .chain(
            proposal
                .unplanned
                .iter()
                .map(|item| item_from_proposal(item, controller)),
        )
        .map(|mut row| {
            let reason = controller
                .get(row.task_id)
                .and_then(|task| preferred_block_reason(&task, day, controller));
            if let Some(reason) = reason {
                row.explanation = if row.explanation.is_empty() {
                    reason
                } else {
                    format!("{reason} · {}", row.explanation)
                };
            }
            row
        })
        .collect()
}

/// Why an unplanned copy due by `day` is not in its preferred block, naming
/// `day` ("today", "tomorrow", "on Fri"): "no 15:00 Admin block today" when
/// nothing starts then, "the 15:00 block today is Deep, not Admin" when the
/// block there is of another kind, "its 15:00 Admin block today does not take
/// Deep tasks" when it is committed to its kind, "its 15:00 Admin block is
/// full today" when it has no room, and "its 15:00 Admin block already ended"
/// when it ended earlier today. `None` for a task without a preferred block,
/// one not yet due, one already planned, or one the block could still take.
fn preferred_block_reason<S: TaskSink>(
    task: &Task,
    day: LocalDate,
    controller: &Controller<S>,
) -> Option<String> {
    use tally_core::PreferredBlockFit;
    let pref = task.pref_block?;
    if task.block_id.is_some() || task.due_on.is_none_or(|due| due > day) {
        return None;
    }
    let lang = crate::i18n::lang();
    let label = crate::i18n::pref_block_label(lang, pref);
    let on = crate::i18n::day_phrase(lang, day, controller.today());
    match controller.preferred_block_fit(task, day)? {
        PreferredBlockFit::Takes(_) => None,
        PreferredBlockFit::Missing => Some(tf("no {} block {}", &[&label, &on])),
        PreferredBlockFit::OtherKind(kind) => Some(tf(
            "the {} block {} is {}, not {}",
            &[
                &clock_time(pref.start_min),
                &on,
                &block_kind_label(kind),
                &block_kind_label(pref.kind),
            ],
        )),
        PreferredBlockFit::Refuses => Some(tf(
            "its {} block {} does not take {} tasks",
            &[&label, &on, &task_kind_label(task.kind)],
        )),
        PreferredBlockFit::Full => Some(tf("its {} block is full {}", &[&label, &on])),
        PreferredBlockFit::Ended => Some(tf("its {} block already ended", &[&label])),
    }
}

/// A task kind on its own: "Deep" / "Reactive" / "Admin".
fn task_kind_label(kind: tally_core::Kind) -> &'static str {
    match kind {
        tally_core::Kind::Deep => t("Deep"),
        tally_core::Kind::Reactive => t("Reactive"),
        tally_core::Kind::Admin => t("Admin"),
    }
}

fn item_from_task(task: &Task, today: LocalDate) -> DayItemRow {
    DayItemRow {
        task_id: task.id,
        title_spans: parse_title(&task.title),
        title: task.title.clone(),
        minutes: task
            .estimate_min
            .unwrap_or_else(|| task.kind.default_estimate_min()),
        explanation: String::new(),
        proposed: false,
        hard_deadline: false,
        overdue: deadline_overdue(task.deadline_on, today),
        priority: task.priority as u8,
        started: is_started(task),
        repeat_label: repeat_label(task),
    }
}

/// The hard deadline has passed (strictly before today).
fn deadline_overdue(deadline_on: Option<LocalDate>, today: LocalDate) -> bool {
    deadline_on.is_some_and(|deadline| deadline < today)
}

fn item_from_proposal<S: TaskSink>(
    item: &tally_core::ProposalItem,
    controller: &Controller<S>,
) -> DayItemRow {
    let task = controller.get(item.task_id);
    let hard_deadline = task
        .as_ref()
        .is_some_and(|task| in_deadline_window(task.deadline_on, controller.today()));
    let overdue = task
        .as_ref()
        .is_some_and(|task| deadline_overdue(task.deadline_on, controller.today()));
    let priority = task.as_ref().map_or(4, |task| task.priority as u8);
    let started = task.as_ref().is_some_and(is_started);
    let repeat_label = task.as_ref().map_or_else(String::new, repeat_label);
    let title = task.map_or_else(|| t("Missing task").to_owned(), |task| task.title);
    DayItemRow {
        task_id: item.task_id,
        title_spans: parse_title(&title),
        title,
        minutes: item.minutes,
        explanation: item.explanation.clone(),
        proposed: true,
        hard_deadline,
        overdue,
        priority,
        started,
        repeat_label,
    }
}

#[cfg(test)]
#[path = "day_tests.rs"]
mod tests;

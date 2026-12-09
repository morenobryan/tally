//! The focus screen: one project, its current block and next work.

use std::collections::HashMap;

use tally_core::{
    Block, BlockId, BlockKind, Controller, Flexibility, LocalDate, ProjectId, Query, SectionId,
    TaskId, TaskSink, Timestamp,
};
use unicode_segmentation::UnicodeSegmentation as _;

use super::shared::{OPEN_STATES, filtered_projects, in_deadline_window, is_started, repeat_label};
use crate::i18n::t;
use crate::markdown::{InlineSpan, parse_title};

/// One task in the Focus view's next-priorities list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusItem {
    /// Task this row represents.
    pub task_id: TaskId,
    /// Title, copied once per refresh.
    pub title: String,
    /// Title parsed once as inline markdown, for styled drawing.
    pub title_spans: Vec<InlineSpan>,
    /// Planner explanation; empty for work that is already planned.
    pub explanation: String,
    /// The task has a hard deadline inside the planner's window (drawn with a flag).
    pub hard_deadline: bool,
    /// Priority, 1 (P1) through 4 (P4), for the row's ring.
    pub priority: u8,
    /// The task is active and started, the same predicate the WIP meter counts.
    pub started: bool,
    /// Relative due wording ("due Fri"); empty when the task has no due date.
    pub due_label: String,
    /// The repeat rule's short label ("every 3 days"); empty when the task
    /// does not repeat.
    pub repeat_label: String,
}

/// The block containing now, or the next block today.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusBlock {
    /// Block identifier, cached for navigation.
    pub id: BlockId,
    /// First minute of the block.
    pub start_min: u16,
    /// One past the last minute of the block.
    pub end_min: u16,
    /// Kind of work the block is meant to hold.
    pub kind: BlockKind,
    /// Whether the planner may move the block.
    pub flexibility: Flexibility,
}

/// Planned work for one section of the focused project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusSection {
    /// Section id, or [`None`] for work with no section.
    pub section: Option<SectionId>,
    /// Section name, or `No section`.
    pub name: String,
    /// Planned tasks in day order.
    pub tasks: Vec<FocusItem>,
}

/// One project row in the open Focus picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusProjectRow {
    /// Project id.
    pub id: ProjectId,
    /// Project name.
    pub name: String,
    /// Open tasks in the project.
    pub open_count: u32,
    /// Open tasks of the project planned into today's blocks.
    pub planned_today: u32,
}

/// A type-to-filter project picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectPicker {
    /// Text typed into the filter.
    pub query: String,
    /// Index of the highlighted match.
    pub selected: usize,
}

impl ProjectPicker {
    const fn new() -> Self {
        Self {
            query: String::new(),
            selected: 0,
        }
    }

    fn push_char(&mut self, ch: char) {
        self.query.push(ch);
        self.selected = 0;
    }

    fn backspace(&mut self) {
        if let Some((offset, _)) = self.query.grapheme_indices(true).next_back() {
            self.query.truncate(offset);
        }
        self.selected = 0;
    }
}

/// One project's current focus, without any GUI types.
#[derive(Debug)]
pub struct FocusViewModel {
    /// Project being focused, or [`None`] when the list has no project filter.
    pub project: Option<ProjectId>,
    /// Cached project name for the header.
    pub project_name: Option<String>,
    /// Open tasks in the focused project.
    pub open_count: u32,
    /// Open tasks of the focused project planned into today's blocks.
    pub planned_count: u32,
    /// Open project picker, if any.
    pub picker: Option<ProjectPicker>,
    /// Cached rows for the open picker.
    pub picker_rows: Vec<FocusProjectRow>,
    /// Block containing now, or the next block today.
    pub current_block: Option<FocusBlock>,
    /// Up to three next priorities from the day's proposal.
    pub next: Vec<FocusItem>,
    /// Planned work grouped by section position.
    pub sections: Vec<FocusSection>,
    /// Started task count and cap, for the WIP meter.
    pub wip: (u32, u8),
    /// The date the cache was built for.
    refreshed_on: LocalDate,
    /// Next block start or end that changes the current/next block.
    next_boundary: Option<Timestamp>,
}

impl Default for FocusViewModel {
    fn default() -> Self {
        Self {
            project: None,
            project_name: None,
            open_count: 0,
            planned_count: 0,
            picker: None,
            picker_rows: Vec::new(),
            current_block: None,
            next: Vec::new(),
            sections: Vec::new(),
            wip: (0, tally_core::WIP_CAP_DEFAULT),
            refreshed_on: LocalDate::MAX,
            next_boundary: None,
        }
    }
}

impl FocusViewModel {
    /// Builds an empty focus view. Call [`refresh`](Self::refresh) to fill it.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Points the view at `project` and closes any picker.
    pub fn show(&mut self, project: Option<ProjectId>) {
        self.project = project;
        self.picker = None;
        self.picker_rows.clear();
    }

    /// Rebuilds the current block, next priorities, and section groups.
    ///
    /// The proposal already respects kind fit, so no block/task pairing is
    /// recomputed here. Planned work is read from today's blocks in day order;
    /// the next list continues through the proposal's unplanned order, so a
    /// task never appears in either list for a different project.
    pub fn refresh<S: TaskSink>(&mut self, controller: &Controller<S>, today: LocalDate) {
        self.refreshed_on = today;
        self.wip = {
            let (started, cap) = controller.wip();
            (started, cap.get())
        };
        self.project_name = self.project.and_then(|id| {
            controller
                .projects()
                .into_iter()
                .find(|project| project.id == id && !project.is_archived())
                .map(|project| project.name.clone())
        });
        // A retained picker project can be archived (or vanish) between
        // refreshes. Focus must not keep showing its work behind a stale id;
        // clearing it puts the screen back on the choose-a-project prompt.
        if self.project.is_some() && self.project_name.is_none() {
            self.project = None;
        }
        if self.picker.is_some() {
            self.rebuild_picker_rows(controller);
        } else {
            self.picker_rows.clear();
        }
        let counts = project_counts(controller, today);
        let (open, planned) = self
            .project
            .and_then(|id| counts.get(&id).copied())
            .unwrap_or((0, 0));
        self.open_count = open;
        self.planned_count = planned;

        let Some(project) = self.project else {
            self.current_block = None;
            self.next.clear();
            self.sections.clear();
            self.next_boundary = None;
            return;
        };

        let blocks = controller.blocks(today);
        let now_min = controller.local_minute_of_day();
        self.current_block = focus_block(&blocks, now_min);
        self.next_boundary = focus_boundary(&blocks, now_min, today, controller);
        self.next = focus_next(controller, project, today);
        self.sections = focus_sections(controller, project, &blocks, today);
    }

    /// Returns whether the clock crossed the cached current/next block boundary.
    ///
    /// The app checks this on its one-second wake tick, so Focus updates at
    /// 09:00, 11:00, and every other block start or end without rebuilding the
    /// proposal on every tick.
    #[must_use]
    pub fn needs_refresh(&self, now: Timestamp, today: LocalDate) -> bool {
        today != self.refreshed_on || self.next_boundary.is_some_and(|boundary| now >= boundary)
    }

    /// Handles one focus key, returning the screen change the app must apply.
    pub fn handle<S: TaskSink>(
        &mut self,
        key: FocusKey,
        controller: &Controller<S>,
        today: LocalDate,
    ) -> FocusAction {
        if self.picker.is_some() {
            return self.handle_picker(key, controller, today);
        }
        match key {
            FocusKey::OpenPicker => {
                self.picker = Some(ProjectPicker::new());
                self.rebuild_picker_rows(controller);
                FocusAction::Changed
            }
            FocusKey::Confirm => {
                if self.project.is_some() {
                    FocusAction::OpenDay
                } else {
                    FocusAction::Changed
                }
            }
            FocusKey::Escape => FocusAction::Leave,
            FocusKey::PickerDown | FocusKey::PickerUp | FocusKey::Backspace | FocusKey::Char(_) => {
                FocusAction::Changed
            }
        }
    }

    fn handle_picker<S: TaskSink>(
        &mut self,
        key: FocusKey,
        controller: &Controller<S>,
        today: LocalDate,
    ) -> FocusAction {
        match key {
            FocusKey::Escape => {
                self.picker = None;
                self.picker_rows.clear();
                FocusAction::Changed
            }
            FocusKey::Confirm => {
                let chosen = self
                    .picker
                    .as_ref()
                    .and_then(|picker| {
                        self.picker_rows.get(
                            picker
                                .selected
                                .min(self.picker_rows.len().saturating_sub(1)),
                        )
                    })
                    .map(|row| row.id);
                if let Some(project) = chosen {
                    self.project = Some(project);
                    self.picker = None;
                    self.picker_rows.clear();
                    self.refresh(controller, today);
                }
                FocusAction::Changed
            }
            FocusKey::PickerDown | FocusKey::PickerUp => {
                if let Some(picker) = self.picker.as_mut() {
                    let last = self.picker_rows.len().saturating_sub(1);
                    let delta = if key == FocusKey::PickerDown { 1 } else { -1 };
                    picker.selected = picker.selected.saturating_add_signed(delta).min(last);
                }
                FocusAction::Changed
            }
            FocusKey::Backspace => {
                if let Some(picker) = self.picker.as_mut() {
                    picker.backspace();
                }
                self.rebuild_picker_rows(controller);
                FocusAction::Changed
            }
            FocusKey::Char(ch) => {
                if let Some(picker) = self.picker.as_mut() {
                    picker.push_char(ch);
                }
                self.rebuild_picker_rows(controller);
                FocusAction::Changed
            }
            FocusKey::OpenPicker => FocusAction::Changed,
        }
    }

    fn rebuild_picker_rows<S: TaskSink>(&mut self, controller: &Controller<S>) {
        let query = self
            .picker
            .as_ref()
            .map_or("", |picker| picker.query.as_str());
        let counts = project_counts(controller, controller.today());
        self.picker_rows = filtered_projects(controller, query)
            .into_iter()
            .map(|project| {
                let (open_count, planned_today) =
                    counts.get(&project.id).copied().unwrap_or((0, 0));
                FocusProjectRow {
                    id: project.id,
                    name: project.name.clone(),
                    open_count,
                    planned_today,
                }
            })
            .collect();
        if let Some(picker) = self.picker.as_mut() {
            picker.selected = picker
                .selected
                .min(self.picker_rows.len().saturating_sub(1));
        }
    }
}

/// Per project: its open tasks, and how many of them sit in `today`'s blocks.
fn project_counts<S: TaskSink>(
    controller: &Controller<S>,
    today: LocalDate,
) -> HashMap<ProjectId, (u32, u32)> {
    let todays: std::collections::HashSet<BlockId> = controller
        .blocks(today)
        .into_iter()
        .map(|block| block.id)
        .collect();
    let mut counts: HashMap<ProjectId, (u32, u32)> = HashMap::new();
    for task in controller.tasks(&Query {
        states: OPEN_STATES.to_vec(),
        include_snoozed: false,
        ..Query::new(controller.now())
    }) {
        let Some(project) = task.project_id else {
            continue;
        };
        let entry = counts.entry(project).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(1);
        if task.block_id.is_some_and(|block| todays.contains(&block)) {
            entry.1 = entry.1.saturating_add(1);
        }
    }
    counts
}

/// Returns the block containing `now_min`, else the next block today.
fn focus_block(blocks: &[&Block], now_min: u16) -> Option<FocusBlock> {
    crate::now_strip::current_or_next(blocks, now_min).map(|block| FocusBlock {
        id: block.id,
        start_min: block.start_min,
        end_min: block.end_min,
        kind: block.kind,
        flexibility: block.flexibility,
    })
}

/// Returns the instant that changes the cached current/next block.
fn focus_boundary<S: TaskSink>(
    blocks: &[&Block],
    now_min: u16,
    today: LocalDate,
    controller: &Controller<S>,
) -> Option<Timestamp> {
    let minute = blocks
        .iter()
        .find(|block| block.contains(now_min))
        .map(|block| block.end_min)
        .or_else(|| {
            blocks
                .iter()
                .find(|block| block.start_min > now_min)
                .map(|block| block.start_min)
        })?;
    controller.local_instant_at(today, minute)
}

/// Returns up to three proposal items for `project`, in day order.
fn focus_next<S: TaskSink>(
    controller: &Controller<S>,
    project: ProjectId,
    today: LocalDate,
) -> Vec<FocusItem> {
    let proposal = controller.proposal(today);
    let mut next = Vec::with_capacity(3);
    for item in proposal
        .blocks
        .iter()
        .flat_map(|block| block.items.iter())
        .chain(proposal.unplanned.iter())
    {
        let Some(task) = controller.get(item.task_id) else {
            continue;
        };
        if task.project_id != Some(project) {
            continue;
        }
        let started = is_started(&task);
        let repeat_label = repeat_label(&task);
        next.push(FocusItem {
            task_id: item.task_id,
            title_spans: parse_title(&task.title),
            title: task.title,
            explanation: item.explanation.clone(),
            hard_deadline: in_deadline_window(task.deadline_on, today),
            priority: task.priority as u8,
            started,
            due_label: focus_due_label(task.due_on, today),
            repeat_label,
        });
        if next.len() == 3 {
            break;
        }
    }
    next
}

/// The row's relative due wording, empty without a due date.
fn focus_due_label(due_on: Option<LocalDate>, today: LocalDate) -> String {
    due_on.map_or_else(String::new, |due| {
        crate::i18n::due_label(crate::i18n::lang(), due, today)
    })
}

/// Groups planned work for `project` by section position, unsectioned last.
fn focus_sections<S: TaskSink>(
    controller: &Controller<S>,
    project: ProjectId,
    blocks: &[&Block],
    today: LocalDate,
) -> Vec<FocusSection> {
    let mut grouped: HashMap<Option<SectionId>, Vec<FocusItem>> = HashMap::new();
    for block in blocks {
        for task in controller.tasks_in_block(block.id) {
            if task.project_id != Some(project) {
                continue;
            }
            grouped.entry(task.section_id).or_default().push(FocusItem {
                task_id: task.id,
                title_spans: parse_title(&task.title),
                title: task.title.clone(),
                explanation: String::new(),
                hard_deadline: in_deadline_window(task.deadline_on, today),
                priority: task.priority as u8,
                started: is_started(task),
                due_label: focus_due_label(task.due_on, today),
                repeat_label: repeat_label(task),
            });
        }
    }
    let mut ordered = controller
        .sections()
        .into_iter()
        .filter(|section| section.project_id == project)
        .collect::<Vec<_>>();
    ordered.sort_by(|a, b| {
        a.position
            .cmp(&b.position)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut sections = Vec::with_capacity(ordered.len().saturating_add(1));
    for section in ordered {
        if let Some(tasks) = grouped.remove(&Some(section.id)) {
            sections.push(FocusSection {
                section: Some(section.id),
                name: section.name.clone(),
                tasks,
            });
        }
    }
    if let Some(tasks) = grouped.remove(&None) {
        sections.push(FocusSection {
            section: None,
            name: t("No section").to_owned(),
            tasks,
        });
    }
    sections
}

/// One keystroke the Focus view understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusKey {
    /// Move the picker highlight down.
    PickerDown,
    /// Move the picker highlight up.
    PickerUp,
    /// Open the project picker, or confirm the highlighted project.
    OpenPicker,
    /// Confirm the picker or open the Day view.
    Confirm,
    /// Close the picker or return to the list.
    Escape,
    /// Delete one grapheme from the picker filter.
    Backspace,
    /// Append a character to the picker filter.
    Char(char),
}

impl FocusKey {
    pub const fn accepts_repeat(self) -> bool {
        matches!(self, Self::PickerDown | Self::PickerUp)
    }
}

/// What the app should do after the focus view handled a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusAction {
    /// The Focus cache or picker changed.
    Changed,
    /// Open today's Day view without changing the list filter.
    OpenDay,
    /// Return to the list.
    Leave,
}

/// Maps a keystroke to a Focus action.
///
/// Text is handled separately by the view so printable characters filter the picker instead of triggering shortcuts.
/// Control and Alt chords belong to the system, not to Focus.
pub fn focus_key_for(picker_open: bool, key: &str, control: bool, alt: bool) -> Option<FocusKey> {
    if control || alt {
        return None;
    }
    if picker_open {
        match key {
            "enter" => Some(FocusKey::Confirm),
            "escape" => Some(FocusKey::Escape),
            "down" => Some(FocusKey::PickerDown),
            "up" => Some(FocusKey::PickerUp),
            "backspace" => Some(FocusKey::Backspace),
            _ => None,
        }
    } else {
        match key {
            "p" => Some(FocusKey::OpenPicker),
            // `d` opens the Day; ↵ belongs to Details, so it maps to nothing here.
            "d" => Some(FocusKey::Confirm),
            "escape" => Some(FocusKey::Escape),
            _ => None,
        }
    }
}

/// Legend shown at the bottom of the focus screen.
pub const FOCUS_FOOTER_HINTS: [&str; 3] = ["p project", "d day", "esc list"];

#[cfg(test)]
#[path = "focus_tests.rs"]
mod tests;

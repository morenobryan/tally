//! The task list's testable behaviour: filtering, selection, and commands.
//!
//! The window owns widgets and keystrokes; everything that decides *what*
//! happens lives here so it can be tested without a window.

use std::{collections::HashMap, rc::Rc, time::Duration};

use jiff::ToSpan as _;
use jiff::civil::Weekday;
use tally_core::{
    Block, BlockId, BlockKind, Change, Command, Controller, DayProposal, DomainError, Flexibility,
    FolderId, HeldId, HeldResolution, IconTarget, LocalDate, Person, PersonId, Priority, Project,
    ProjectId, ProjectMeta, ProposedAction, Query, Section, SectionId, State, SwapPreview, Task,
    TaskId, TaskSink, TemplateBlock, Timestamp, find_slot, week_days, week_start as monday_of,
};
use unicode_segmentation::UnicodeSegmentation as _;

pub use crate::day_events::{BlockEvent, DayEventRow, GapEvent};
use crate::day_events::{DayCalendar, PlacedEvents};
use crate::i18n::{localized_error, t, tf};
use crate::markdown::{InlineSpan, parse_title};

/// The task states a fast list shows: everything still open.
const OPEN_STATES: [State; 3] = [State::Inbox, State::Active, State::Waiting];
/// Bound the delay after a sleep or wall-clock jump regardless of the next
/// snooze deadline. Each poll between deadlines is two instant comparisons.
const CLOCK_RECHECK: Duration = Duration::from_secs(1);

/// One row's display data, built once per [`refresh`](TaskListViewModel::refresh).
///
/// Rendering only slices this cache for the visible range, so a frame never
/// clones tasks or formats every title.
#[derive(Clone, PartialEq, Eq)]
pub struct TaskListRow {
    /// Task this row represents.
    pub id: TaskId,
    /// Title, copied once per data change. The bridge parses its markdown
    /// only for rows it sends, so a refilter never parses every title.
    pub title: String,
    /// Priority and date hint, formatted once per data change.
    pub meta: String,
    /// Priority label (`P1` through `P4`), for the row colour.
    pub priority: &'static str,
    /// The task is active and started, the same predicate the WIP meter counts.
    pub started: bool,
    /// Relative due wording ("due Fri"); empty when the task has no due date.
    pub due_label: String,
    /// How the due label is toned.
    pub due_tone: DueTone,
    /// "snoozed until Mon 09:00" for a task snoozed into the future; empty
    /// when the task is awake.
    pub snoozed_label: String,
    /// "Today 09:00": the block the task is planned into; empty when none.
    pub block_label: String,
    /// The kind of that block, for its colour.
    pub block_kind: Option<BlockKind>,
    /// The repeat rule's short label ("every 3 days"); empty without a rule.
    pub repeat_label: String,
}

/// How urgent a row's due date is, for colouring its label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DueTone {
    /// No due date, or one after today.
    None,
    /// Due today.
    Today,
    /// Due before today.
    Overdue,
}

impl core::fmt::Debug for TaskListRow {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TaskListRow")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl TaskListRow {
    fn from_task(
        task: &Task,
        project: Option<&str>,
        section: Option<&str>,
        person: Option<&str>,
        today: LocalDate,
        snoozed_label: String,
    ) -> Self {
        Self {
            id: task.id,
            title: task.title.clone(),
            meta: meta_line(task, project, section, person, today),
            priority: priority_label(task.priority),
            started: is_started(task),
            due_label: task.due_on.map_or_else(String::new, |due| {
                crate::i18n::list_due_label(crate::i18n::lang(), due, today)
            }),
            due_tone: match task.due_on {
                Some(due) if due < today => DueTone::Overdue,
                Some(due) if due == today => DueTone::Today,
                _ => DueTone::None,
            },
            snoozed_label,
            block_label: String::new(),
            block_kind: None,
            repeat_label: repeat_label(task),
        }
    }
}

/// One keystroke the list understands, independent of the GUI toolkit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewKey {
    /// Move the selection up one row.
    Up,
    /// Move the selection down one row.
    Down,
    /// Complete the selected task.
    Enter,
    /// Move keyboard focus to the search field.
    CmdK,
    /// Clear the search and return focus to the list.
    Escape,
    /// Start the selected task, counting it against the WIP cap.
    Start,
    /// Hide the selected task until tomorrow at 09:00.
    Snooze,
    /// Drop the selected task.
    Drop,
    /// Delegate the selected task to a person.
    Delegate,
    /// Set the selected task's priority (the 1 to 4 keys).
    Priority(Priority),
}

impl ViewKey {
    pub const fn accepts_repeat(self) -> bool {
        !matches!(
            self,
            Self::Enter
                | Self::Snooze
                | Self::Start
                | Self::Drop
                | Self::Delegate
                | Self::Priority(_)
        )
    }
}

/// One keystroke while the list's delegate person picker is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DelegatePickerKey {
    /// Move the highlight to the next person.
    Next,
    /// Move the highlight to the previous person.
    Prev,
    /// Delegate to the highlighted person.
    Confirm,
    /// Close the picker without delegating.
    Cancel,
    /// Remove one grapheme from the filter.
    Backspace,
    /// Append filter text.
    Char(char),
}

/// What the view should do after a key was handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewAction {
    /// The task with this id was completed.
    Complete(TaskId),
    /// Keyboard focus belongs in the search field.
    FocusSearch,
    /// The search was cleared; focus belongs back on the list.
    ClearSearch,
    /// Start the task with this id, counting it against the WIP cap.
    Start(TaskId),
    /// Keep only the tasks this filter selects.
    Filter(ViewFilter),
    /// Snooze the task with this id until tomorrow at 09:00.
    Snooze(TaskId),
    /// Drop the task with this id.
    Drop(TaskId),
    /// Enter was pressed while searching: return focus to the list.
    FocusList,
}

/// Which tasks the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewFilter {
    /// Every non-terminal task.
    All,
    /// Tasks waiting in the triage queue.
    Inbox,
    /// Non-terminal tasks due today or earlier, plus started work; other
    /// undated tasks are excluded.
    Today,
    /// Tasks delegated to people and waiting on them.
    Waiting,
    /// Non-terminal tasks in one project.
    Project(ProjectId),
}

/// One row in the sidebar, rebuilt on every refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarKind {
    /// The triage queue.
    Inbox,
    /// Tasks due today or earlier, plus started work.
    Today,
    /// Tasks delegated to people.
    Waiting,
    /// Every open task, with no project filter.
    All,
    /// One non-archived project.
    Project(ProjectId),
    /// One folder; choosing it toggles its projects.
    Folder(FolderId),
    /// A non-clickable heading above unfiled projects.
    Heading,
}

impl SidebarKind {
    /// Returns the list filter this row chooses, if it chooses one.
    #[must_use]
    pub const fn filter(self) -> Option<ViewFilter> {
        match self {
            Self::Inbox => Some(ViewFilter::Inbox),
            Self::Today => Some(ViewFilter::Today),
            Self::Waiting => Some(ViewFilter::Waiting),
            Self::All => Some(ViewFilter::All),
            Self::Project(id) => Some(ViewFilter::Project(id)),
            Self::Folder(_) | Self::Heading => None,
        }
    }
}

/// Resolves a project's icon from the controller's metadata map.
fn theme_icon(meta: &HashMap<ProjectId, ProjectMeta>, project: ProjectId) -> Option<String> {
    meta.get(&project).and_then(|meta| meta.icon.clone())
}

/// What the sidebar counts for one project's open tasks.
#[derive(Debug, Clone, Copy, Default)]
struct ProjectHealth {
    open: u32,
    overdue: u32,
    waiting: u32,
}

/// Builds one project row, nested under a folder or the unfiled heading.
fn project_item(
    icon: Option<String>,
    project: &Project,
    counts: &HashMap<ProjectId, ProjectHealth>,
) -> SidebarItem {
    let health = counts.get(&project.id).copied().unwrap_or_default();
    SidebarItem {
        kind: SidebarKind::Project(project.id),
        label: project.name.clone(),
        count: health.open,
        due: 0,
        overdue: health.overdue,
        waiting: health.waiting,
        icon,
        depth: 1,
        collapsed: false,
        color: project.color.clone(),
    }
}

/// A section heading interleaved into the task list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadingRow {
    /// Index into `rows` this heading appears before.
    pub at: usize,
    /// Section the heading names; `None` is the "No section" heading that
    /// introduces a project's unsectioned tasks.
    pub section: Option<SectionId>,
    /// Display name.
    pub name: String,
    /// Optional icon reference.
    pub icon: Option<String>,
}

/// The label and open-task count shown for one sidebar row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidebarItem {
    /// What choosing this row does.
    pub kind: SidebarKind,
    /// Display name.
    pub label: String,
    /// Non-terminal tasks this row covers.
    pub count: u32,
    /// Chases due today or earlier; only the Waiting row uses it.
    pub due: u32,
    /// Open tasks whose due date or deadline is before today; only project
    /// rows carry it.
    pub overdue: u32,
    /// Open tasks waiting on someone else; only project rows carry it.
    pub waiting: u32,
    /// Icon reference, or `None` for no glyph.
    pub icon: Option<String>,
    /// Indentation depth: 0 for fixed rows and folders, 1 for projects.
    pub depth: u8,
    /// Whether this folder's projects are hidden.
    pub collapsed: bool,
    /// Optional project colour, `#RRGGBB`.
    pub color: Option<String>,
}

/// The ordered, filtered list and its selection, without any GUI types.
pub struct TaskListViewModel {
    /// Current search text.
    pub query: String,
    /// Task the keyboard cursor is on, when the list is not empty.
    pub selected: Option<TaskId>,
    /// Visible task ids, in the controller's order.
    pub rows: Vec<TaskId>,
    /// Display data for `rows`, rebuilt only by [`refresh`](Self::refresh).
    pub display_rows: Rc<Vec<TaskListRow>>,
    /// Section headings interleaved into a project view, by task index.
    pub headings: Vec<HeadingRow>,
    /// Which tasks the list currently shows.
    pub view_filter: ViewFilter,
    /// Whether tasks snoozed into the future are listed (per session).
    show_snoozed: bool,
    /// Snoozed tasks this view would list with the toggle on, counted whether or not it is on.
    pub snoozed_count: u32,
    /// Tasks waiting in the triage queue.
    pub inbox_count: u32,
    /// Open, awake tasks whose due date or hard due date has passed: the
    /// Dock badge.
    pub overdue_count: u32,
    /// Started tasks and the configured cap, for the WIP meter.
    pub wip: (u32, u8),
    /// Sidebar rows, rebuilt with the counts on every refresh.
    pub sidebar: Rc<Vec<SidebarItem>>,
    /// Open person picker for delegating the selected list task.
    pub delegate_picker: Option<Picker>,
    /// Folders whose projects are hidden in the sidebar.
    collapsed: Vec<FolderId>,
    /// Rows playing their completion animation, oldest first. Each commits
    /// when its animation ends, or earlier when [`take_completing`] drains it.
    ///
    /// [`take_completing`]: Self::take_completing
    completing: Vec<TaskId>,
    error: Option<String>,
    /// Informational feedback from the last key ("Completed … · next on …"),
    /// for the caller to post as the app notice; see [`take_notice`](Self::take_notice).
    notice: Option<String>,
    refreshed_at: Option<Timestamp>,
    /// Local date the rows and badges were last built for.
    refreshed_on: Option<LocalDate>,
    next_wake: Option<Timestamp>,
}

impl core::fmt::Debug for TaskListViewModel {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TaskListViewModel")
            .field("row_count", &self.rows.len())
            .finish_non_exhaustive()
    }
}

impl TaskListViewModel {
    /// Builds an empty view model on Today. Call [`refresh`](Self::refresh) to fill it.
    #[must_use]
    pub fn new() -> Self {
        Self {
            query: String::new(),
            selected: None,
            rows: Vec::new(),
            display_rows: Rc::new(Vec::new()),
            headings: Vec::new(),
            view_filter: ViewFilter::Today,
            show_snoozed: false,
            snoozed_count: 0,
            inbox_count: 0,
            overdue_count: 0,
            wip: (0, tally_core::WIP_CAP_DEFAULT),
            sidebar: Rc::new(Vec::new()),
            collapsed: Vec::new(),
            completing: Vec::new(),
            delegate_picker: None,
            error: None,
            notice: None,
            refreshed_at: None,
            refreshed_on: None,
            next_wake: None,
        }
    }

    /// Builds an empty view model that starts on `filter` instead of Today.
    #[must_use]
    pub fn showing(filter: ViewFilter) -> Self {
        Self {
            view_filter: filter,
            ..Self::new()
        }
    }

    #[cfg(test)]
    fn on_all() -> Self {
        Self::showing(ViewFilter::All)
    }

    /// Whether snoozed tasks are listed after the awake ones.
    #[must_use]
    pub const fn show_snoozed(&self) -> bool {
        self.show_snoozed
    }

    /// Turns the snoozed rows on or off. Call [`refresh`](Self::refresh) after.
    pub const fn set_show_snoozed(&mut self, on: bool) {
        self.show_snoozed = on;
    }

    /// Rebuilds `rows`, the sidebar and the counts from the controller, and
    /// keeps the selection sensible.
    ///
    /// The previously selected task stays selected when it is still visible.
    /// Otherwise the row that moved into its place is selected, so completing
    /// a task leaves the cursor on the next one. An empty list clears it.
    pub fn refresh<S: TaskSink>(&mut self, controller: &Controller<S>, now: Timestamp) {
        self.refresh_rows(controller, now);
        self.refresh_summaries(controller, now);
    }

    /// Rebuilds the rows after the search text changed.
    ///
    /// The sidebar and the counts never depend on the search, so they are
    /// kept, unless a snooze expired or the day turned since they were built
    /// (the same test as [`refresh_for_time`](Self::refresh_for_time)): then
    /// everything is rebuilt, as rows built now must not sit beside counts
    /// from before the boundary.
    pub fn refresh_for_query<S: TaskSink>(&mut self, controller: &Controller<S>, now: Timestamp) {
        if self.crossed_boundary(controller, now) {
            self.refresh(controller, now);
        } else {
            self.refresh_rows(controller, now);
        }
    }

    /// Rebuilds `rows`, their display cache, the headings and the snoozed
    /// count; the sidebar is [`refresh_summaries`](Self::refresh_summaries).
    fn refresh_rows<S: TaskSink>(&mut self, controller: &Controller<S>, now: Timestamp) {
        let previous = self.selected;
        let previous_index = previous.and_then(|id| self.rows.iter().position(|row| *row == id));
        let text = self.query.trim();
        let mut query = Query {
            states: OPEN_STATES.to_vec(),
            text: (!text.is_empty()).then(|| text.to_owned()),
            ..Query::new(now)
        };
        match self.view_filter {
            ViewFilter::Inbox => query.states = vec![State::Inbox],
            ViewFilter::Waiting => query.states = vec![State::Waiting],
            ViewFilter::Project(id) => query.project = Some(id),
            ViewFilter::All | ViewFilter::Today => {}
        }
        // Inbox and Waiting never list snoozed work: waiting tasks cannot be
        // snoozed (R18), and the inbox is the triage queue. The other views
        // always ask for their snoozed rows, so one pass both counts them
        // (the header says they exist with the toggle off) and lists them.
        query.include_snoozed = matches!(
            self.view_filter,
            ViewFilter::All | ViewFilter::Today | ViewFilter::Project(_)
        );
        let mut tasks = controller.tasks(&query);
        let today = controller.today();
        if self.view_filter == ViewFilter::Today {
            // The index has no due-date filter; Today is due today or earlier
            // or already started, and other undated work never belongs there.
            tasks.retain(|task| in_today(task, today));
        }
        // The index hides exactly these rows when it is not asked for them.
        let snoozed = tasks
            .iter()
            .filter(|task| is_snoozed(task, now, today))
            .count();
        self.snoozed_count = count(snoozed);
        if !self.show_snoozed && snoozed > 0 {
            tasks.retain(|task| !is_snoozed(task, now, today));
        }
        self.order_tasks(controller, &mut tasks, now, today);
        // Resolve display names once per rebuild, never per frame.
        let (project_names, section_names, person_names) = display_names(controller);
        // A project view already says the project and, in its headings, the
        // section: meta repeats neither.
        let in_project_view = matches!(self.view_filter, ViewFilter::Project(_));
        self.refreshed_at = Some(now);
        self.refreshed_on = Some(today);
        self.rows = tasks.iter().map(|task| task.id).collect();
        self.display_rows = Rc::new(
            tasks
                .iter()
                .map(|task| {
                    with_block(
                        controller,
                        task,
                        today,
                        TaskListRow::from_task(
                            task,
                            task.project_id
                                .filter(|_| !in_project_view)
                                .and_then(|project| project_names.get(&project))
                                .map(String::as_str),
                            task.section_id
                                .filter(|_| !in_project_view)
                                .and_then(|section| section_names.get(&section))
                                .map(String::as_str),
                            task.assignee_id
                                .and_then(|person| person_names.get(&person))
                                .map(String::as_str),
                            today,
                            snoozed_label(controller, task, now, today),
                        ),
                    )
                })
                .collect(),
        );
        self.headings = self.section_headings(controller);
        self.selected = self.selection_after_refresh(previous, previous_index);
        if self.delegate_picker.is_some() && self.selected.is_none_or(|id| !self.rows.contains(&id))
        {
            self.delegate_picker = None;
        }
        self.error = None;
    }

    /// Whether a snooze expired, the clock went back, or the local date
    /// changed since the last rebuild.
    fn crossed_boundary<S: TaskSink>(&self, controller: &Controller<S>, now: Timestamp) -> bool {
        self.refreshed_at.is_none_or(|previous| now < previous)
            || self.next_wake.is_some_and(|wake| now >= wake)
            || self
                .refreshed_on
                .is_none_or(|day| day != controller.today())
    }

    /// Orders the rows for the current filter. Snoozed rows are the outermost
    /// key, so they follow every awake row; the sorts are stable, so the index
    /// order holds inside each group.
    fn order_tasks<S: TaskSink>(
        &self,
        controller: &Controller<S>,
        tasks: &mut Vec<&Task>,
        now: Timestamp,
        today: LocalDate,
    ) {
        if matches!(self.view_filter, ViewFilter::All | ViewFilter::Today) {
            // Started work first, then overdue work; the sort is stable, so the
            // index order holds inside each group.
            // Snoozed rows are the outermost key: they follow every awake row.
            tasks.sort_by_key(|task| {
                (
                    is_snoozed(task, now, today),
                    !is_started(task),
                    !is_overdue(task, today),
                )
            });
        }
        if self.view_filter == ViewFilter::Waiting {
            // A chase that is due comes first, then the oldest chase, then the
            // title. The cache is rebuilt with the rows, never per frame.
            tasks.sort_by_cached_key(|task| {
                (
                    !task.is_chase_due(today),
                    task.chase_on.unwrap_or(LocalDate::MAX),
                    task.title.to_lowercase(),
                    task.id,
                )
            });
        }
        if let ViewFilter::Project(id) = self.view_filter {
            // Group by the project's section order, keeping the index order
            // inside each section. Unsectioned work comes last. The sort is
            // stable, so no second ordering key is needed.
            let positions: HashMap<SectionId, u32> = controller
                .sections()
                .into_iter()
                .filter(|section| section.project_id == id)
                .map(|section| (section.id, section.position))
                .collect();
            // Snoozed rows go last inside their own section, so a heading
            // always lands on its section's first row.
            tasks.sort_by_key(|task| {
                (
                    task.section_id
                        .and_then(|section| positions.get(&section).copied())
                        .unwrap_or(u32::MAX),
                    is_snoozed(task, now, today),
                    !is_started(task),
                    !is_overdue(task, today),
                )
            });
        }
    }

    /// Recomputes the counts the sidebar and WIP meter show.
    ///
    /// These come from the controller, never from the list index in a widget.
    #[allow(
        clippy::too_many_lines,
        reason = "the summaries are one pass over the same task set"
    )]
    fn refresh_summaries<S: TaskSink>(&mut self, controller: &Controller<S>, now: Timestamp) {
        self.inbox_count = count(controller.inbox_queue().len());
        let (started, cap) = controller.wip();
        self.wip = (started, cap.get());

        // Counts must match what the corresponding filter renders: future
        // snoozes are hidden in every list, so they are hidden here too.
        // The soonest of them to expire schedules the next rebuild: it covers
        // every open task, so whatever any list or count shows wakes on time.
        let (open, next_wake) = controller.tasks_with_next_wake(&Query {
            states: OPEN_STATES.to_vec(),
            include_snoozed: false,
            ..Query::new(now)
        });
        self.next_wake = next_wake;
        let all_count = count(open.len());
        let today = controller.today();
        let today_count = count(open.iter().filter(|task| in_today(task, today)).count());
        let waiting_count = count(
            open.iter()
                .filter(|task| task.state == State::Waiting)
                .count(),
        );
        let waiting_due = count(
            open.iter()
                .filter(|task| task.state == State::Waiting && task.is_chase_due(today))
                .count(),
        );
        self.overdue_count = count(open.iter().filter(|task| is_past_due(task, today)).count());
        let mut project_counts: HashMap<ProjectId, ProjectHealth> = HashMap::new();
        for task in &open {
            if let Some(project) = task.project_id {
                let health = project_counts.entry(project).or_default();
                health.open = health.open.saturating_add(1);
                if task.state == State::Waiting {
                    health.waiting = health.waiting.saturating_add(1);
                }
                if is_past_due(task, today) {
                    health.overdue = health.overdue.saturating_add(1);
                }
            }
        }

        let mut projects: Vec<_> = controller
            .projects()
            .into_iter()
            .filter(|project| !project.is_archived())
            .collect();
        // Manual order is the dragged order (`MoveProject`); a new vault's
        // projects start in name order.
        let meta = controller.project_meta();
        // Each name is lowercased once, not once per comparison.
        projects.sort_by_cached_key(|project| {
            (
                meta.get(&project.id).map_or(0, |meta| meta.position),
                project.name.to_lowercase(),
                project.id,
            )
        });

        let mut by_folder: HashMap<Option<FolderId>, Vec<&Project>> = HashMap::new();
        for project in &projects {
            let folder = meta.get(&project.id).and_then(|meta| meta.folder);
            by_folder.entry(folder).or_default().push(project);
        }
        let mut sidebar: Vec<SidebarItem> =
            Vec::with_capacity(4 + projects.len() + controller.folders().len() + 1);
        let fixed = |kind, label: &str, count, due, icon: Option<String>| SidebarItem {
            kind,
            label: label.to_owned(),
            count,
            due,
            overdue: 0,
            waiting: 0,
            icon,
            depth: 0,
            collapsed: false,
            color: None,
        };
        // The Day and Focus rows sit between All and Waiting; the Swift
        // sidebar adds them, so the fixed rows here keep their relative order.
        sidebar.push(fixed(
            SidebarKind::Today,
            t("Today"),
            today_count,
            0,
            Some("tabler:sun".to_owned()),
        ));
        sidebar.push(fixed(
            SidebarKind::Inbox,
            t("Inbox"),
            self.inbox_count,
            0,
            Some("tabler:inbox".to_owned()),
        ));
        sidebar.push(fixed(
            SidebarKind::All,
            t("All tasks"),
            all_count,
            0,
            Some("tabler:list-check".to_owned()),
        ));
        sidebar.push(fixed(
            SidebarKind::Waiting,
            t("Waiting"),
            waiting_count,
            waiting_due,
            Some("tabler:hourglass".to_owned()),
        ));
        // One heading above the tree, then folders with their projects.
        sidebar.push(fixed(SidebarKind::Heading, t("Projects"), 0, 0, None));
        for folder in controller.folders() {
            let folder_projects = by_folder.remove(&Some(folder.id)).unwrap_or_default();
            let total = folder_projects.iter().fold(0_u32, |sum, project| {
                sum.saturating_add(
                    project_counts
                        .get(&project.id)
                        .map_or(0, |health| health.open),
                )
            });
            let collapsed = self.collapsed.contains(&folder.id);
            // A collapsed folder hides its projects' overdue: it carries it.
            let overdue = if collapsed {
                folder_projects.iter().fold(0_u32, |sum, project| {
                    sum.saturating_add(
                        project_counts
                            .get(&project.id)
                            .map_or(0, |health| health.overdue),
                    )
                })
            } else {
                0
            };
            sidebar.push(SidebarItem {
                kind: SidebarKind::Folder(folder.id),
                label: folder.name.clone(),
                count: total,
                due: 0,
                overdue,
                waiting: 0,
                icon: folder.icon.clone(),
                depth: 0,
                collapsed,
                color: None,
            });
            if collapsed {
                continue;
            }
            for project in folder_projects {
                sidebar.push(project_item(
                    theme_icon(meta, project.id),
                    project,
                    &project_counts,
                ));
            }
        }
        if let Some(unfiled) = by_folder.remove(&None)
            && !unfiled.is_empty()
        {
            // With folders above them, the loose projects get a label of
            // their own; without folders there is nothing to separate from.
            if !controller.folders().is_empty() {
                sidebar.push(fixed(SidebarKind::Heading, t("Ungrouped"), 0, 0, None));
            }
            for project in unfiled {
                sidebar.push(project_item(
                    theme_icon(meta, project.id),
                    project,
                    &project_counts,
                ));
            }
        }
        self.sidebar = Rc::new(sidebar);
    }

    /// Builds the section headings a project view interleaves with its tasks.
    ///
    /// Headings appear only in a project filter and follow section position.
    /// A section with no visible task still gets its heading, anchored where
    /// its tasks would start (so a section added from the list shows at once),
    /// except while searching, when only sections with matches are named.
    fn section_headings<S: TaskSink>(&self, controller: &Controller<S>) -> Vec<HeadingRow> {
        let ViewFilter::Project(project) = self.view_filter else {
            return Vec::new();
        };
        let mut sections: Vec<Section> = controller
            .sections()
            .into_iter()
            .filter(|section| section.project_id == project)
            .cloned()
            .collect();
        sections.sort_by_key(|section| (section.position, section.id));
        let mut first_row: HashMap<SectionId, usize> = HashMap::new();
        let mut first_loose = None;
        for (index, id) in self.rows.iter().enumerate() {
            let section = controller
                .get(*id)
                .and_then(|task| task.section_id)
                .filter(|section| sections.iter().any(|candidate| candidate.id == *section));
            match section {
                Some(section) => {
                    first_row.entry(section).or_insert(index);
                }
                None => {
                    first_loose.get_or_insert(index);
                }
            }
        }
        let show_empty = self.query.trim().is_empty();
        // Walk from the end so an empty section anchors on the next section's
        // first row (or the unsectioned rows, or the end of the list).
        let mut next_anchor = first_loose.unwrap_or(self.rows.len());
        let mut headings = Vec::new();
        for section in sections.iter().rev() {
            let at = match first_row.get(&section.id) {
                Some(&at) => at,
                None if show_empty => next_anchor,
                None => continue,
            };
            next_anchor = at;
            headings.push(HeadingRow {
                at,
                section: Some(section.id),
                name: section.name.clone(),
                icon: controller.section_icon(section.id).map(str::to_owned),
            });
        }
        headings.reverse();
        // Unsectioned work sorts last; without its own heading it would read
        // as part of the final section.
        if let Some(at) = first_loose.filter(|_| !headings.is_empty()) {
            headings.push(HeadingRow {
                at,
                section: None,
                name: t("No section").to_owned(),
                icon: None,
            });
        }
        headings
    }

    /// Returns the visual row index of the selected task, counting headings.
    #[must_use]
    pub fn visual_index(&self, task_index: usize) -> usize {
        let before = self
            .headings
            .iter()
            .filter(|heading| heading.at <= task_index)
            .count();
        task_index.saturating_add(before)
    }

    /// Expands or collapses a folder in the sidebar.
    pub fn toggle_folder(&mut self, id: FolderId) {
        if let Some(index) = self.collapsed.iter().position(|folder| *folder == id) {
            self.collapsed.remove(index);
        } else {
            self.collapsed.push(id);
        }
    }

    /// Returns whether a folder's projects are hidden.
    #[cfg(test)]
    #[must_use]
    pub fn folder_collapsed(&self, id: FolderId) -> bool {
        self.collapsed.contains(&id)
    }

    /// Checks time without rebuilding rows unless a boundary was crossed.
    pub fn refresh_for_time<S: TaskSink>(
        &mut self,
        controller: &Controller<S>,
        now: Timestamp,
    ) -> bool {
        if self.crossed_boundary(controller, now) {
            let notice = self.error.take();
            self.refresh(controller, now);
            self.error = notice;
            return true;
        }
        false
    }

    pub fn delay_until_recheck(&self, now: Timestamp) -> Duration {
        self.next_wake
            .and_then(|wake| Duration::try_from(wake.duration_since(now)).ok())
            .map_or(CLOCK_RECHECK, |delay| delay.min(CLOCK_RECHECK))
    }

    /// Handles one key. Completion is dispatched here, not in the view.
    ///
    /// Returns the action the view still has to take, or `None` when the key
    /// only changed the selection or could not be applied.
    pub fn handle_key<S: TaskSink>(
        &mut self,
        key: ViewKey,
        controller: &mut Controller<S>,
    ) -> Option<ViewAction> {
        self.error = None;
        match key {
            ViewKey::Up => {
                self.move_by(-1);
                None
            }
            ViewKey::Down => {
                self.move_by(1);
                None
            }
            ViewKey::Enter => self.complete_selected(controller),
            ViewKey::Drop => self.drop_selected(controller),
            ViewKey::Start => self.start_selected(controller),
            ViewKey::CmdK => Some(ViewAction::FocusSearch),
            ViewKey::Escape => {
                self.query.clear();
                Some(ViewAction::ClearSearch)
            }
            ViewKey::Snooze => self.snooze_or_wake_selected(controller),
            ViewKey::Delegate => {
                self.open_delegate_picker(controller);
                None
            }
            ViewKey::Priority(priority) => {
                self.set_priority_selected(priority, controller);
                None
            }
        }
    }

    /// Appends a typed character to the search text.
    pub fn type_char(&mut self, ch: char) {
        self.query.push(ch);
    }

    /// Handles a key according to whether the search field has focus.
    ///
    /// This is the view's entry point. With search focused, `Enter` only
    /// returns focus to the list (R26) and never completes a row; `Escape`
    /// clears the query. Arrows and `CmdK` fall through to the list handling.
    pub fn handle_key_in_mode<S: TaskSink>(
        &mut self,
        key: ViewKey,
        search_focused: bool,
        controller: &mut Controller<S>,
    ) -> Option<ViewAction> {
        if search_focused {
            self.error = None;
            match key {
                ViewKey::Enter => return Some(ViewAction::FocusList),
                ViewKey::Escape => {
                    self.query.clear();
                    return Some(ViewAction::ClearSearch);
                }
                _ => {}
            }
        }
        self.handle_key(key, controller)
    }

    /// Closes the list's delegate person picker, if it is open.
    pub fn close_delegate_picker(&mut self) {
        self.delegate_picker = None;
    }

    /// Opens the person picker for the selected Inbox or Active task.
    ///
    /// Waiting and finished work cannot be delegated again; the refusal is
    /// recorded for the list notice.
    pub fn open_delegate_picker<S: TaskSink>(&mut self, controller: &Controller<S>) {
        self.error = None;
        let Some(id) = self.selected else {
            self.error = Some(t("Select a task first.").to_owned());
            return;
        };
        let Some(task) = controller.get(id) else {
            self.error = Some(localized_error(&DomainError::NotFound(id)));
            return;
        };
        match task.state {
            State::Inbox | State::Active => {}
            State::Waiting => {
                self.error = Some(localized_error(&DomainError::AlreadyWaiting));
                return;
            }
            State::Done | State::Dropped => {
                self.error = Some(localized_error(&DomainError::InvalidTransition {
                    action: "delegate",
                    state: task.state,
                }));
                return;
            }
        }
        if controller.persons().is_empty() {
            self.error =
                Some(t("There is no one to delegate to. Add someone in People first.").to_owned());
            return;
        }
        self.delegate_picker = Some(Picker::person());
    }

    /// Returns the people matching the open delegate picker's filter.
    #[must_use]
    pub fn delegate_matches<'a, S: TaskSink>(
        &self,
        controller: &'a Controller<S>,
    ) -> Vec<&'a Person> {
        self.delegate_picker
            .as_ref()
            .map_or_else(Vec::new, |picker| {
                filtered_persons(controller, picker.query())
            })
    }

    /// Applies one key to the delegate picker, returning whether a task was
    /// delegated.
    pub fn handle_delegate_picker<S: TaskSink>(
        &mut self,
        key: DelegatePickerKey,
        controller: &mut Controller<S>,
    ) -> bool {
        self.error = None;
        match key {
            DelegatePickerKey::Cancel => {
                self.delegate_picker = None;
                false
            }
            DelegatePickerKey::Next | DelegatePickerKey::Prev => {
                self.move_delegate_picker(controller, key == DelegatePickerKey::Next);
                false
            }
            DelegatePickerKey::Backspace => {
                if let Some(picker) = self.delegate_picker.as_mut() {
                    picker.backspace();
                }
                false
            }
            DelegatePickerKey::Char(ch) => {
                if let Some(picker) = self.delegate_picker.as_mut() {
                    picker.push_char(ch);
                }
                false
            }
            DelegatePickerKey::Confirm => {
                let Some(id) = self.selected else {
                    self.delegate_picker = None;
                    return false;
                };
                let chosen = {
                    let query = self
                        .delegate_picker
                        .as_ref()
                        .map_or("", |picker| picker.query());
                    let matches = filtered_persons(controller, query);
                    let index = self
                        .delegate_picker
                        .as_ref()
                        .map_or(0, Picker::selected)
                        .min(matches.len().saturating_sub(1));
                    matches.get(index).map(|person| person.id)
                };
                let Some(person) = chosen else {
                    return false;
                };
                match controller.dispatch(Command::Delegate {
                    id,
                    person,
                    chase_on: None,
                }) {
                    Ok(_) => {
                        self.delegate_picker = None;
                        self.refresh(controller, controller.now());
                        true
                    }
                    Err(error) => {
                        self.error = Some(tf(
                            "Could not delegate the task. {}",
                            &[&localized_error(&error)],
                        ));
                        false
                    }
                }
            }
        }
    }

    fn move_delegate_picker<S: TaskSink>(&mut self, controller: &Controller<S>, forward: bool) {
        let len = self.delegate_matches(controller).len();
        let last = len.saturating_sub(1);
        if let Some(picker) = self.delegate_picker.as_mut() {
            let selected = if forward {
                picker.selected().saturating_add(1).min(last)
            } else {
                picker.selected().saturating_sub(1)
            };
            picker.set_selected(selected);
        }
    }

    /// Removes the last grapheme from the search text, if any.
    pub fn backspace(&mut self) {
        if let Some((offset, _)) = self.query.grapheme_indices(true).next_back() {
            self.query.truncate(offset);
        }
    }

    /// Returns the message from the most recent failed action, if any.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Takes the informational notice the last key left, if any: the
    /// next-on notice after completing or dropping a recurring copy.
    pub const fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }

    /// Handles a click on one sidebar row by changing the list filter.
    ///
    /// Choosing the current filter again changes nothing. A filter change
    /// clears the selection so a destructive key cannot act on a task the
    /// person did not pick in the new view; the next arrow or click selects.
    pub fn handle_sidebar<S: TaskSink>(
        &mut self,
        kind: SidebarKind,
        controller: &Controller<S>,
    ) -> Option<ViewAction> {
        if let SidebarKind::Folder(id) = kind {
            self.toggle_folder(id);
            self.refresh(controller, controller.now());
            return None;
        }
        let filter = kind.filter()?;
        if self.view_filter == filter {
            return None;
        }
        self.view_filter = filter;
        self.refresh(controller, controller.now());
        self.selected = None;
        Some(ViewAction::Filter(filter))
    }

    /// Leaves a project view when that project is no longer available.
    ///
    /// Returns whether the filter changed. Archiving the project currently
    /// being shown falls back to All, where its tasks remain visible.
    pub fn clear_filter_if_project<S: TaskSink>(
        &mut self,
        project: ProjectId,
        controller: &Controller<S>,
    ) -> bool {
        if self.view_filter != ViewFilter::Project(project) {
            return false;
        }
        self.view_filter = ViewFilter::All;
        self.refresh(controller, controller.now());
        self.selected = None;
        true
    }

    /// Leaves a project view whose project is archived or gone, as undo and
    /// redo of an archive can leave it. Returns whether the filter changed.
    pub fn clear_filter_if_project_unavailable<S: TaskSink>(
        &mut self,
        controller: &Controller<S>,
    ) -> bool {
        let ViewFilter::Project(project) = self.view_filter else {
            return false;
        };
        let available = controller
            .projects()
            .into_iter()
            .any(|candidate| candidate.id == project && !candidate.is_archived());
        if available {
            return false;
        }
        self.clear_filter_if_project(project, controller)
    }

    /// Moves the WIP cap by `delta` steps, clamped to the supported range.
    ///
    /// Returns whether the cap changed. A refused write leaves the meter and
    /// the stored setting untouched and records the error for the notice.
    pub fn adjust_wip_cap<S: TaskSink>(
        &mut self,
        delta: i8,
        controller: &mut Controller<S>,
    ) -> bool {
        // A clamped no-op must not leave an older refusal on show.
        self.error = None;
        let (_, cap) = self.wip;
        let step = delta.unsigned_abs();
        let target = if delta < 0 {
            cap.saturating_sub(step)
        } else {
            cap.saturating_add(step)
        }
        .clamp(1, 32);
        if target == cap {
            return false;
        }
        match controller.dispatch(Command::SetWipCap(target)) {
            Ok(_) => {
                self.refresh(controller, controller.now());
                true
            }
            Err(error) => {
                self.error = Some(tf(
                    "Could not change the WIP cap. {}",
                    &[&localized_error(&error)],
                ));
                false
            }
        }
    }

    fn selection_after_refresh(
        &self,
        previous: Option<TaskId>,
        previous_index: Option<usize>,
    ) -> Option<TaskId> {
        if self.rows.is_empty() {
            return None;
        }
        if let Some(id) = previous.filter(|id| self.rows.contains(id)) {
            return Some(id);
        }
        let index = previous_index
            .unwrap_or(0)
            .min(self.rows.len().saturating_sub(1));
        self.rows.get(index).copied()
    }

    fn move_by(&mut self, delta: isize) {
        if self.rows.is_empty() {
            self.selected = None;
            return;
        }
        let Some(current) = self
            .selected
            .and_then(|id| self.rows.iter().position(|row| *row == id))
        else {
            // Nothing is selected (a filter change clears it). The first move
            // establishes the cursor at the near end; it must not also apply
            // the delta and skip the first row.
            let index = if delta < 0 {
                self.rows.len().saturating_sub(1)
            } else {
                0
            };
            self.selected = self.rows.get(index).copied();
            return;
        };
        let last = self.rows.len().saturating_sub(1);
        let next = current.saturating_add_signed(delta).min(last);
        self.selected = self.rows.get(next).copied();
    }

    /// Starts a completion animation for `id`, without committing it yet.
    ///
    /// The row stays visible so the strike can play, but the cursor moves on
    /// at once, the way [`ViewKey::Enter`] does, so a run of presses completes
    /// a run of tasks. Returns `false` for a row that is not visible or is
    /// already completing.
    pub fn begin_complete(&mut self, id: TaskId) -> bool {
        if self.completing.contains(&id) || !self.rows.contains(&id) {
            return false;
        }
        self.completing.push(id);
        if self.selected == Some(id) {
            let position = self.rows.iter().position(|row| *row == id);
            let open = |row: &&TaskId| !self.completing.contains(*row);
            self.selected = position
                .and_then(|index| self.rows.get(index.saturating_add(1)..))
                .and_then(|after| after.iter().find(open))
                .or_else(|| {
                    position
                        .and_then(|index| self.rows.get(..index))
                        .and_then(|before| before.iter().rev().find(open))
                })
                .copied();
        }
        true
    }

    /// The rows playing their completion animation, oldest first.
    pub fn completing(&self) -> &[TaskId] {
        &self.completing
    }

    /// Removes `id` from the pending completions; `true` when it was pending.
    pub fn take_completing(&mut self, id: TaskId) -> bool {
        let before = self.completing.len();
        self.completing.retain(|pending| *pending != id);
        self.completing.len() != before
    }

    /// Drains every pending completion, oldest first.
    pub fn take_all_completing(&mut self) -> Vec<TaskId> {
        std::mem::take(&mut self.completing)
    }

    fn complete_selected<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
    ) -> Option<ViewAction> {
        let id = self.selected?;
        match controller.dispatch(Command::Complete(id)) {
            Ok(change) => {
                self.notice = recurred_notice(&change, controller);
                let position = self.rows.iter().position(|row| *row == id);
                self.rows.retain(|row| *row != id);
                self.selected = if self.rows.is_empty() {
                    None
                } else {
                    position
                        .and_then(|index| self.rows.get(index).copied())
                        .or_else(|| self.rows.last().copied())
                };
                Some(ViewAction::Complete(id))
            }
            Err(error) => {
                self.error = Some(tf(
                    "Could not complete the task. {}",
                    &[&localized_error(&error)],
                ));
                None
            }
        }
    }

    fn drop_selected<S: TaskSink>(&mut self, controller: &mut Controller<S>) -> Option<ViewAction> {
        let id = self.selected?;
        match controller.dispatch(Command::Drop(id)) {
            Ok(change) => {
                self.notice = recurred_notice(&change, controller);
                // Dropping lowers WIP and every sidebar count, so rebuild the
                // list rather than only removing the row.
                self.refresh(controller, controller.now());
                Some(ViewAction::Drop(id))
            }
            Err(error) => {
                self.error = Some(tf(
                    "Could not drop the task. {}",
                    &[&localized_error(&error)],
                ));
                None
            }
        }
    }

    /// Sets the selected task's priority. The rows are rebuilt so the task
    /// re-sorts, and the selection stays on it by id. A no-op without a
    /// selection.
    fn set_priority_selected<S: TaskSink>(
        &mut self,
        priority: Priority,
        controller: &mut Controller<S>,
    ) {
        let Some(id) = self.selected else { return };
        if controller
            .get(id)
            .is_some_and(|task| task.priority == priority)
        {
            return;
        }
        match controller.dispatch(Command::SetPriority { id, priority }) {
            Ok(_) => self.refresh(controller, controller.now()),
            Err(error) => {
                self.error = Some(tf(
                    "Could not change the priority. {}",
                    &[&localized_error(&error)],
                ));
            }
        }
    }

    /// `s`: wakes a snoozed row, otherwise asks the caller to snooze it.
    fn snooze_or_wake_selected<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
    ) -> Option<ViewAction> {
        let id = self.selected?;
        // An upcoming copy is labelled like a snoozed row but has no snooze to
        // wake, so the row must also carry a snooze that has not elapsed.
        let now = controller.now();
        let snoozed = self
            .rows
            .iter()
            .position(|row| *row == id)
            .and_then(|index| self.display_rows.get(index))
            .is_some_and(|row| !row.snoozed_label.is_empty())
            && controller
                .get(id)
                .is_some_and(|task| task.snooze_until.is_some_and(|until| until > now));
        if !snoozed {
            return Some(ViewAction::Snooze(id));
        }
        match controller.dispatch(Command::Wake(id)) {
            // The row is now plain and moves up with the awake rows.
            Ok(_) => self.refresh(controller, controller.now()),
            Err(error) => {
                self.error = Some(tf(
                    "Could not wake the task. {}",
                    &[&localized_error(&error)],
                ));
            }
        }
        None
    }

    fn start_selected<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
    ) -> Option<ViewAction> {
        let id = self.selected?;
        match controller.dispatch(Command::Start(id)) {
            Ok(_) => {
                // Starting moves the task to Active and may reorder the list.
                self.refresh(controller, controller.now());
                Some(ViewAction::Start(id))
            }
            Err(error) => {
                self.error = Some(tf(
                    "Could not start the task. {}",
                    &[&localized_error(&error)],
                ));
                None
            }
        }
    }
}

impl Default for TaskListViewModel {
    fn default() -> Self {
        Self::new()
    }
}

/// Returns the text a management keystroke may insert.
///
/// The modal is not a general editor: modified keys such as `Cmd+V` and `Cmd+K`
/// must not append their bare letter to the name. Only unmodified printable
/// text is accepted.
#[cfg(test)]
pub fn management_text(
    key_char: Option<&str>,
    command: bool,
    control: bool,
    alt: bool,
) -> Option<&str> {
    if command || control || alt {
        return None;
    }
    key_char.filter(|text| text.chars().any(|ch| !ch.is_control()))
}

/// Which management panel is open, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagementMode {
    /// No management panel is showing.
    Closed,
    /// Create a project, or a section when a target project is set.
    Projects,
    /// List and create people.
    People,
    /// Create and manage folders.
    Folders,
    /// List sections grouped by project.
    Sections,
}

/// A project waiting for the person to confirm archiving it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Confirm {
    /// Project that would be archived.
    pub project: ProjectId,
}

/// One keystroke the management panel understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagementKey {
    /// Submit the input. While a confirmation is open it cancels instead:
    /// confirmations default to Cancel, so a bare return never destroys.
    Enter,
    /// The confirm button: carries out the pending archive.
    Confirm,
    /// Close the panel, or cancel a pending archive.
    Escape,
    /// Remove the last grapheme from the input.
    Backspace,
}

/// An entity that a successful submit created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagementCreated {
    /// A project was created.
    Project(ProjectId),
    /// A section was created.
    Section(SectionId),
    /// A person was created.
    Person(PersonId),
    /// A folder was created.
    Folder(FolderId),
}

/// What the view should do after a management key was handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagementAction {
    /// An entity was created.
    Created(ManagementCreated),
    /// The named project was archived.
    Archived(ProjectId),
    /// The panel was dismissed.
    Closed,
    /// A pending archive was dismissed without changing anything.
    Cancelled,
    /// Panel state changed without creating or archiving.
    Changed,
}

/// The project, section, and people modal, without any GUI types.
///
/// Project creation opens from the sidebar; [`open_section`](Self::open_section)
/// narrows the same panel to one project. A failed submit leaves the panel
/// open with the input intact so the person can correct the name.
pub struct ManagementViewModel {
    /// Which panel is showing.
    pub mode: ManagementMode,
    /// New project, section, or person name.
    pub input: String,
    /// Message from the most recent refusal.
    pub error: Option<String>,
    /// Project waiting for an archive confirmation.
    pub confirm: Option<Confirm>,
    /// Folder waiting for a delete confirmation.
    pub folder_confirm: Option<FolderId>,
    /// Folder whose name is loaded into the input.
    pub renaming: Option<FolderId>,
    /// Project whose name is loaded into the input.
    pub renaming_project: Option<ProjectId>,
    /// Person whose name is loaded into the input.
    pub renaming_person: Option<PersonId>,
    /// Section whose name is loaded into the input.
    pub renaming_section: Option<SectionId>,
    /// Person waiting for a delete confirmation.
    pub person_confirm: Option<PersonId>,
    /// Section waiting for a delete confirmation.
    pub section_confirm: Option<SectionId>,
    /// Project whose folder chooser is open.
    pub folder_picker: Option<ProjectId>,
    /// Open icon picker, when one is showing over the panel.
    pub icon_picker: Option<IconPicker>,
    /// Icons assigned in this session, newest first.
    pub recents: Vec<String>,
    target: Option<ProjectId>,
    created: Option<ManagementCreated>,
}

/// The icon picker's transient state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconPicker {
    /// Entity receiving the icon.
    pub target: IconTarget,
    /// Search text.
    pub query: String,
    /// Index into the current results.
    pub selected: usize,
    /// Optional category filter.
    pub category: Option<String>,
}

impl IconPicker {
    const fn new(target: IconTarget) -> Self {
        Self {
            target,
            query: String::new(),
            selected: 0,
            category: None,
        }
    }
}

impl core::fmt::Debug for ManagementViewModel {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ManagementViewModel")
            .field("mode", &self.mode)
            .field("confirm", &self.confirm)
            .finish_non_exhaustive()
    }
}

impl ManagementViewModel {
    /// Builds a closed panel.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            mode: ManagementMode::Closed,
            input: String::new(),
            error: None,
            confirm: None,
            folder_confirm: None,
            renaming: None,
            renaming_project: None,
            renaming_person: None,
            renaming_section: None,
            person_confirm: None,
            section_confirm: None,
            folder_picker: None,
            icon_picker: None,
            recents: Vec::new(),
            target: None,
            created: None,
        }
    }

    /// Opens the panel on project creation.
    #[cfg(test)]
    #[must_use]
    pub fn projects() -> Self {
        let mut panel = Self::new();
        panel.open_projects();
        panel
    }

    /// Opens the panel on the people list.
    #[cfg(test)]
    #[must_use]
    pub fn people() -> Self {
        let mut panel = Self::new();
        panel.open_people();
        panel
    }

    /// Shows the project tab with a blank new-project input.
    ///
    /// Like every other tab switch, it drops a pending rename (folder or
    /// project), the folder and icon choosers and a folder delete
    /// confirmation, so Enter on the fresh tab can only create.
    pub fn open_projects(&mut self) {
        self.mode = ManagementMode::Projects;
        self.input.clear();
        self.error = None;
        self.confirm = None;
        self.folder_confirm = None;
        self.renaming = None;
        self.renaming_project = None;
        self.clear_pending_entity_actions();
        self.folder_picker = None;
        self.icon_picker = None;
        self.target = None;
        self.created = None;
    }

    /// Shows the section input for `project`.
    pub fn open_section(&mut self, project: ProjectId) {
        self.open_projects();
        self.target = Some(project);
    }

    /// Shows the people tab with a blank new-person input.
    pub fn open_people(&mut self) {
        self.mode = ManagementMode::People;
        self.input.clear();
        self.error = None;
        self.confirm = None;
        self.folder_confirm = None;
        self.renaming = None;
        self.renaming_project = None;
        self.clear_pending_entity_actions();
        self.folder_picker = None;
        self.icon_picker = None;
        self.target = None;
        self.created = None;
    }

    /// Shows the folder list with a blank new-folder input.
    pub fn open_folders(&mut self) {
        self.mode = ManagementMode::Folders;
        self.input.clear();
        self.error = None;
        self.confirm = None;
        self.folder_confirm = None;
        self.renaming = None;
        self.renaming_project = None;
        self.clear_pending_entity_actions();
        self.folder_picker = None;
        self.icon_picker = None;
        self.target = None;
        self.created = None;
    }

    /// Shows every section, grouped by project.
    pub fn open_sections(&mut self) {
        self.mode = ManagementMode::Sections;
        self.input.clear();
        self.error = None;
        self.confirm = None;
        self.folder_confirm = None;
        self.renaming = None;
        self.renaming_project = None;
        self.clear_pending_entity_actions();
        self.folder_picker = None;
        self.icon_picker = None;
        self.target = None;
        self.created = None;
    }

    /// Opens the icon picker for `target`.
    pub fn open_icon_picker(&mut self, target: IconTarget) {
        self.icon_picker = Some(IconPicker::new(target));
        self.folder_picker = None;
    }

    /// Closes the icon picker without assigning.
    pub fn close_icon_picker(&mut self) {
        self.icon_picker = None;
    }

    /// Appends a character to the icon search and resets the cursor.
    pub fn icon_query_char(&mut self, ch: char) {
        if let Some(picker) = self.icon_picker.as_mut()
            && !ch.is_control()
        {
            picker.query.push(ch);
            picker.selected = 0;
        }
    }

    /// Removes the last character from the icon search.
    pub fn icon_query_backspace(&mut self) {
        if let Some(picker) = self.icon_picker.as_mut() {
            picker.query.pop();
            picker.selected = 0;
        }
    }

    /// Moves the picker cursor by grid cells.
    pub fn icon_move(&mut self, dx: i32, dy: i32, columns: usize, results: usize) {
        if let Some(picker) = self.icon_picker.as_mut()
            && results > 0
        {
            let columns = i32::try_from(columns.max(1)).unwrap_or(1);
            let index = i32::try_from(picker.selected).unwrap_or(0);
            let moved = (index + dx + dy.saturating_mul(columns)).max(0);
            picker.selected = usize::try_from(moved).unwrap_or(0).min(results - 1);
        }
    }

    /// Sets or clears the category filter.
    pub fn set_icon_category(&mut self, category: Option<&str>) {
        if let Some(picker) = self.icon_picker.as_mut() {
            picker.category = category.map(str::to_owned);
            picker.selected = 0;
        }
    }

    /// Records an assigned icon in the recents row.
    pub fn remember_icon(&mut self, icon: &str) {
        self.recents.retain(|known| known != icon);
        self.recents.insert(0, icon.to_owned());
        self.recents.truncate(12);
    }

    /// Opens the project tab with `id`'s name ready to rename.
    pub fn open_project_rename(&mut self, id: ProjectId, name: &str) {
        self.open_projects();
        self.renaming_project = Some(id);
        name.clone_into(&mut self.input);
    }

    /// Starts renaming `id` with `name` in the input.
    pub fn start_rename(&mut self, id: FolderId, name: &str) {
        self.renaming = Some(id);
        name.clone_into(&mut self.input);
        self.error = None;
    }

    /// Starts renaming person `id` with `name` in the input.
    pub fn start_rename_person(&mut self, id: PersonId, name: &str) {
        self.renaming_person = Some(id);
        self.person_confirm = None;
        name.clone_into(&mut self.input);
        self.error = None;
    }

    /// Starts renaming section `id` with `name` in the input.
    pub fn start_rename_section(&mut self, id: SectionId, name: &str) {
        self.renaming_section = Some(id);
        self.section_confirm = None;
        name.clone_into(&mut self.input);
        self.error = None;
    }

    /// Abandons a person or section rename, so Escape on a fresh delete
    /// confirmation cancels the confirmation and nothing else.
    fn drop_entity_rename(&mut self) {
        let person = self.renaming_person.take().is_some();
        let section = self.renaming_section.take().is_some();
        if person || section {
            self.input.clear();
        }
    }

    /// Drops the person and section rename and delete states, which every tab
    /// switch and a close discard together.
    const fn clear_pending_entity_actions(&mut self) {
        self.renaming_person = None;
        self.renaming_section = None;
        self.person_confirm = None;
        self.section_confirm = None;
    }

    /// Returns whether any rename (folder, project, person or section) is
    /// loaded into the input.
    #[must_use]
    pub const fn is_renaming(&self) -> bool {
        self.renaming.is_some()
            || self.renaming_project.is_some()
            || self.renaming_person.is_some()
            || self.renaming_section.is_some()
    }

    /// Cancels a pending rename and clears the input.
    pub fn cancel_rename(&mut self) {
        self.renaming = None;
        self.renaming_person = None;
        self.renaming_section = None;
        self.input.clear();
    }

    /// Opens the folder chooser for `project`.
    pub fn open_folder_picker(&mut self, project: ProjectId) {
        self.folder_picker = Some(project);
        self.icon_picker = None;
    }

    /// Closes the folder chooser.
    pub const fn close_folder_picker(&mut self) {
        self.folder_picker = None;
    }

    /// Returns the project a section is being added to, if any.
    #[must_use]
    pub const fn target(&self) -> Option<ProjectId> {
        self.target
    }

    /// Closes the panel and discards the draft, including a pending rename.
    pub fn close(&mut self) {
        self.mode = ManagementMode::Closed;
        self.input.clear();
        self.error = None;
        self.confirm = None;
        self.folder_confirm = None;
        self.renaming = None;
        self.renaming_project = None;
        self.clear_pending_entity_actions();
        self.folder_picker = None;
        self.icon_picker = None;
        self.target = None;
        self.created = None;
    }

    /// Returns whether the panel or an archive confirmation is showing.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.confirm.is_some()
            || self.icon_picker.is_some()
            || !matches!(self.mode, ManagementMode::Closed)
    }

    /// Dispatches the create command for the current tab and input.
    ///
    /// On success the panel closes and [`created`](Self::created) names the new
    /// entity. On failure the controller's message is shown inline and the
    /// input is kept, so a duplicate or invalid name can be corrected.
    ///
    /// # Errors
    ///
    /// Returns the inline message when the controller refuses the command.
    #[allow(
        clippy::too_many_lines,
        reason = "one submit path keeps create, rename, and their errors consistent"
    )]
    pub fn submit<S: TaskSink>(&mut self, controller: &mut Controller<S>) -> Result<(), String> {
        if let Some(id) = self.renaming_project {
            return match controller.dispatch(Command::RenameProject {
                id,
                name: self.input.clone(),
            }) {
                Ok(_) => {
                    self.renaming_project = None;
                    self.input.clear();
                    self.error = None;
                    Ok(())
                }
                Err(error) => {
                    let message = tf(
                        "Could not rename the project. {}",
                        &[&localized_error(&error)],
                    );
                    self.error = Some(message.clone());
                    Err(message)
                }
            };
        }
        if let Some(id) = self.renaming_person {
            return match controller.dispatch(Command::RenamePerson {
                id,
                name: self.input.clone(),
            }) {
                Ok(_) => {
                    self.renaming_person = None;
                    self.input.clear();
                    self.error = None;
                    Ok(())
                }
                Err(error) => {
                    let message = tf(
                        "Could not rename the person. {}",
                        &[&localized_error(&error)],
                    );
                    self.error = Some(message.clone());
                    Err(message)
                }
            };
        }
        if let Some(id) = self.renaming_section {
            return match controller.dispatch(Command::RenameSection {
                id,
                name: self.input.clone(),
            }) {
                Ok(_) => {
                    self.renaming_section = None;
                    self.input.clear();
                    self.error = None;
                    Ok(())
                }
                Err(error) => {
                    let message = tf(
                        "Could not rename the section. {}",
                        &[&localized_error(&error)],
                    );
                    self.error = Some(message.clone());
                    Err(message)
                }
            };
        }
        if let Some(id) = self.renaming {
            return match controller.dispatch(Command::RenameFolder {
                id,
                name: self.input.clone(),
            }) {
                Ok(_) => {
                    self.renaming = None;
                    self.input.clear();
                    self.error = None;
                    Ok(())
                }
                Err(error) => {
                    let message = tf(
                        "Could not rename the folder. {}",
                        &[&localized_error(&error)],
                    );
                    self.error = Some(message.clone());
                    Err(message)
                }
            };
        }
        let (entity, command) = match self.mode {
            ManagementMode::Closed => {
                return Err(t("No management panel is open. Open one first.").to_owned());
            }
            ManagementMode::People => (
                "person",
                Command::CreatePerson {
                    name: self.input.clone(),
                    handle: None,
                },
            ),
            ManagementMode::Folders => (
                "folder",
                Command::CreateFolder {
                    name: self.input.clone(),
                },
            ),
            ManagementMode::Sections => match self.target {
                Some(project) => (
                    "section",
                    Command::CreateSection {
                        project,
                        name: self.input.clone(),
                    },
                ),
                None => return Err(t("Choose a project for the section.").to_owned()),
            },
            ManagementMode::Projects => match self.target {
                Some(project) => (
                    "section",
                    Command::CreateSection {
                        project,
                        name: self.input.clone(),
                    },
                ),
                None => (
                    "project",
                    Command::CreateProject {
                        name: self.input.clone(),
                    },
                ),
            },
        };
        match controller.dispatch(command) {
            Ok(change) => {
                let created = match change {
                    Change::ProjectCreated(id) => ManagementCreated::Project(id),
                    Change::SectionCreated(id) => ManagementCreated::Section(id),
                    Change::PersonCreated(id) => ManagementCreated::Person(id),
                    Change::FolderCreated(id) => ManagementCreated::Folder(id),
                    _ => {
                        let message = match entity {
                            "person" => t("Unexpected change while creating a person."),
                            "folder" => t("Unexpected change while creating a folder."),
                            "section" => t("Unexpected change while creating a section."),
                            _ => t("Unexpected change while creating a project."),
                        }
                        .to_owned();
                        self.error = Some(message.clone());
                        return Err(message);
                    }
                };
                self.created = Some(created);
                self.mode = ManagementMode::Closed;
                self.input.clear();
                self.error = None;
                self.target = None;
                Ok(())
            }
            Err(error) => {
                let message = create_failure(entity, &error);
                self.error = Some(message.clone());
                Err(message)
            }
        }
    }

    /// Asks for confirmation before archiving `project`.
    pub fn request_archive(&mut self, project: ProjectId) {
        self.confirm = Some(Confirm { project });
        self.error = None;
    }

    /// Archives the confirmed project, keeping its tasks attached.
    ///
    /// # Errors
    ///
    /// Returns the inline message and keeps the confirmation open when the
    /// controller refuses the write.
    pub fn archive<S: TaskSink>(&mut self, controller: &mut Controller<S>) -> Result<(), String> {
        let Some(confirm) = self.confirm else {
            return Err(t("No project is waiting to be archived.").to_owned());
        };
        match controller.dispatch(Command::ArchiveProject(confirm.project)) {
            Ok(_) => {
                self.confirm = None;
                self.error = None;
                Ok(())
            }
            Err(error) => {
                let message = tf(
                    "Could not archive the project. {}",
                    &[&localized_error(&error)],
                );
                self.error = Some(message.clone());
                Err(message)
            }
        }
    }

    /// Asks for confirmation before deleting person `id`.
    ///
    /// A person with waiting tasks cannot be deleted, so the refusal shows at
    /// once and no confirmation opens for a delete that would only fail.
    pub fn request_person_delete<S: TaskSink>(&mut self, id: PersonId, controller: &Controller<S>) {
        self.error = None;
        self.drop_entity_rename();
        let waiting = controller.waiting_on(id);
        if waiting > 0 {
            let name = controller
                .persons()
                .into_iter()
                .find(|person| person.id == id)
                .map_or_else(String::new, |person| person.name.clone());
            self.person_confirm = None;
            self.error = Some(localized_error(&DomainError::PersonHasWaiting {
                name,
                count: waiting,
            }));
            return;
        }
        self.person_confirm = Some(id);
    }

    /// Asks for confirmation before deleting section `id`.
    pub fn request_section_delete(&mut self, id: SectionId) {
        self.error = None;
        self.drop_entity_rename();
        self.section_confirm = Some(id);
    }

    /// Dispatches a confirmed person or section delete. The refusal, if any,
    /// shows inline unprefixed, like a refused row action.
    fn delete_entity<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
        command: Command,
    ) -> Option<ManagementAction> {
        match controller.dispatch(command) {
            Ok(_) => {
                self.error = None;
                Some(ManagementAction::Changed)
            }
            Err(error) => {
                self.error = Some(localized_error(&error));
                None
            }
        }
    }

    /// Handles one key and reports what the view should do next.
    pub fn handle_key<S: TaskSink>(
        &mut self,
        key: ManagementKey,
        controller: &mut Controller<S>,
    ) -> Option<ManagementAction> {
        match key {
            ManagementKey::Enter => {
                if self.confirm.take().is_some() {
                    self.error = None;
                    Some(ManagementAction::Cancelled)
                } else if self.folder_confirm.take().is_some()
                    || self.person_confirm.take().is_some()
                    || self.section_confirm.take().is_some()
                {
                    self.error = None;
                    Some(ManagementAction::Changed)
                } else {
                    self.submit(controller)
                        .ok()
                        .and_then(|()| self.created.map(ManagementAction::Created))
                }
            }
            ManagementKey::Confirm => {
                if let Some(confirm) = self.confirm {
                    return self
                        .archive(controller)
                        .ok()
                        .map(|()| ManagementAction::Archived(confirm.project));
                }
                if let Some(id) = self.folder_confirm.take() {
                    return self.delete_entity(controller, Command::DeleteFolder(id));
                }
                if let Some(id) = self.person_confirm.take() {
                    return self.delete_entity(controller, Command::DeletePerson(id));
                }
                let id = self.section_confirm.take()?;
                self.delete_entity(controller, Command::DeleteSection(id))
            }
            ManagementKey::Escape => {
                if self.renaming.is_some()
                    || self.renaming_person.is_some()
                    || self.renaming_section.is_some()
                {
                    self.cancel_rename();
                    return Some(ManagementAction::Changed);
                }
                if self.icon_picker.take().is_some()
                    || self.folder_picker.take().is_some()
                    || self.folder_confirm.take().is_some()
                    || self.person_confirm.take().is_some()
                    || self.section_confirm.take().is_some()
                {
                    return Some(ManagementAction::Changed);
                }
                if self.confirm.take().is_some() {
                    self.error = None;
                    Some(ManagementAction::Cancelled)
                } else if self.mode == ManagementMode::Closed {
                    None
                } else {
                    self.close();
                    Some(ManagementAction::Closed)
                }
            }
            ManagementKey::Backspace => {
                self.backspace();
                None
            }
        }
    }

    /// Replaces the input (a native text field's edit) and drops a stale error.
    pub fn set_input(&mut self, text: &str) {
        text.clone_into(&mut self.input);
        self.error = None;
    }

    /// Appends a typed character to the input and drops a stale error.
    pub fn type_char(&mut self, ch: char) {
        self.input.push(ch);
        self.error = None;
    }

    /// Removes the last grapheme from the input and drops a stale error.
    pub fn backspace(&mut self) {
        if let Some((offset, _)) = self.input.grapheme_indices(true).next_back() {
            self.input.truncate(offset);
        }
        self.error = None;
    }

    /// Returns the message from the most recent failed action, if any.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

impl Default for ManagementViewModel {
    fn default() -> Self {
        Self::new()
    }
}

/// Formats a refused create. A rule the person broke by typing (duplicate,
/// empty, too long, spaces) reads bare, as a sentence under the field; anything
/// else is wrapped.
fn create_failure(entity: &str, error: &DomainError) -> String {
    if matches!(
        error,
        DomainError::DuplicateName { .. }
            | DomainError::EmptyName
            | DomainError::NameTooLong { .. }
    ) {
        localized_error(error)
    } else {
        let detail = localized_error(error);
        match entity {
            "person" => tf("Could not create the person. {}", &[&detail]),
            "folder" => tf("Could not create the folder. {}", &[&detail]),
            "section" => tf("Could not create the section. {}", &[&detail]),
            _ => tf("Could not create the project. {}", &[&detail]),
        }
    }
}

/// One keystroke the triage screen understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriageKey {
    /// Accept the current inbox task into the active list.
    Accept,
    /// Drop the current inbox task.
    Drop,
    /// Snooze the current task until tomorrow at 09:00.
    Snooze,
    /// Set the current task's due date to today.
    DueToday,
    /// Set the current task's priority.
    Priority(Priority),
    /// Open the project picker.
    Project,
    /// Open the section picker for the task's project.
    Section,
    /// Open the person picker and delegate the task.
    Delegate,
    /// Move the picker highlight down one match, clamped at the last row.
    PickerDown,
    /// Move the picker highlight up one match, clamped at the first row.
    PickerUp,
    /// Close a picker, or leave triage when no picker is open.
    Escape,
}

/// What a triage keystroke should do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriageInput<'a> {
    /// Run a triage command.
    Command(TriageKey),
    /// Delete the last grapheme from an open picker's filter.
    Backspace,
    /// Append printable text to an open picker's filter.
    Text(&'a str),
    /// The key means nothing in the current screen state.
    Idle,
}

/// Routes one triage keystroke.
///
/// While a picker is open, printable characters always belong to its filter,
/// even when the same character is a triage shortcut with the picker closed.
/// `Enter`, `Escape`, `Up`, `Down`, and `Backspace` remain picker controls.
/// Otherwise the usual triage shortcuts apply and printable text does nothing.
pub fn route_triage_key<'a>(
    key: &str,
    key_char: Option<&'a str>,
    picker_open: bool,
) -> TriageInput<'a> {
    if picker_open {
        if key == "backspace" {
            return TriageInput::Backspace;
        }
        if let Some(text) = key_char.filter(|text| text.chars().any(|ch| !ch.is_control())) {
            return TriageInput::Text(text);
        }
        return match key {
            "enter" => TriageInput::Command(TriageKey::Accept),
            "escape" => TriageInput::Command(TriageKey::Escape),
            "down" => TriageInput::Command(TriageKey::PickerDown),
            "up" => TriageInput::Command(TriageKey::PickerUp),
            _ => TriageInput::Idle,
        };
    }
    match key {
        "enter" => TriageInput::Command(TriageKey::Accept),
        "escape" => TriageInput::Command(TriageKey::Escape),
        "1" => TriageInput::Command(TriageKey::Priority(Priority::P1)),
        "2" => TriageInput::Command(TriageKey::Priority(Priority::P2)),
        "3" => TriageInput::Command(TriageKey::Priority(Priority::P3)),
        "4" => TriageInput::Command(TriageKey::Priority(Priority::P4)),
        "t" => TriageInput::Command(TriageKey::DueToday),
        "s" => TriageInput::Command(TriageKey::Snooze),
        "x" => TriageInput::Command(TriageKey::Drop),
        "p" => TriageInput::Command(TriageKey::Project),
        "g" => TriageInput::Command(TriageKey::Section),
        "d" => TriageInput::Command(TriageKey::Delegate),
        _ => TriageInput::Idle,
    }
}

/// What the view should do after a triage key was handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriageAction {
    /// The current task or the queue changed.
    Changed,
    /// Leave triage and return to the list.
    Exit,
    /// Snooze the task with this id until tomorrow at 09:00.
    Snooze(TaskId),
}

/// A keyboard-driven picker over projects, the current task's sections, or
/// people to delegate to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picker {
    /// Choose one non-archived project.
    Project {
        /// Text typed into the filter.
        query: String,
        /// Index of the highlighted match.
        selected: usize,
    },
    /// Choose one section of the task's current project.
    Section {
        /// Text typed into the filter.
        query: String,
        /// Index of the highlighted match.
        selected: usize,
    },
    /// Choose one person to delegate the task to.
    Person {
        /// Text typed into the filter.
        query: String,
        /// Index of the highlighted match.
        selected: usize,
    },
}

impl Picker {
    pub const fn project() -> Self {
        Self::Project {
            query: String::new(),
            selected: 0,
        }
    }

    pub const fn section() -> Self {
        Self::Section {
            query: String::new(),
            selected: 0,
        }
    }

    pub const fn person() -> Self {
        Self::Person {
            query: String::new(),
            selected: 0,
        }
    }

    /// Returns the text typed into the filter.
    #[must_use]
    pub fn query(&self) -> &str {
        match self {
            Self::Project { query, .. }
            | Self::Section { query, .. }
            | Self::Person { query, .. } => query,
        }
    }

    /// Returns the highlighted match index.
    #[must_use]
    pub const fn selected(&self) -> usize {
        match self {
            Self::Project { selected, .. }
            | Self::Section { selected, .. }
            | Self::Person { selected, .. } => *selected,
        }
    }

    pub const fn set_selected(&mut self, index: usize) {
        match self {
            Self::Project { selected, .. }
            | Self::Section { selected, .. }
            | Self::Person { selected, .. } => {
                *selected = index;
            }
        }
    }

    pub fn push_char(&mut self, ch: char) {
        match self {
            Self::Project { query, selected }
            | Self::Section { query, selected }
            | Self::Person { query, selected } => {
                query.push(ch);
                *selected = 0;
            }
        }
    }

    pub fn backspace(&mut self) {
        match self {
            Self::Project { query, selected }
            | Self::Section { query, selected }
            | Self::Person { query, selected } => {
                if let Some((offset, _)) = query.grapheme_indices(true).next_back() {
                    query.truncate(offset);
                }
                *selected = 0;
            }
        }
    }
}

/// The one-task-at-a-time triage screen, without any GUI types.
///
/// The queue comes from [`Controller::inbox_queue`], so it is oldest first
/// and already hides future snoozes. Commands are dispatched through the
/// controller; a refused write leaves the current task in place and records
/// the error for the notice.
pub struct TriageViewModel {
    /// Task currently on screen, if the inbox is not empty.
    pub current: Option<TaskId>,
    /// Tasks still waiting in the inbox, including the current one.
    pub remaining: u32,
    /// Open project or section picker, if any.
    pub picker: Option<Picker>,
    error: Option<String>,
    /// "Dropped “…” · next on …" after a recurring task left the queue,
    /// until [`take_notice`](Self::take_notice) hands it to the app notice.
    notice: Option<String>,
}

impl core::fmt::Debug for TriageViewModel {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TriageViewModel")
            .field("current", &self.current)
            .field("remaining", &self.remaining)
            .field("picker", &self.picker)
            .finish_non_exhaustive()
    }
}

impl TriageViewModel {
    /// Builds an empty triage view. Call [`refresh`](Self::refresh) to fill it.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            current: None,
            remaining: 0,
            picker: None,
            error: None,
            notice: None,
        }
    }

    /// Takes the informational notice the last command left, if any: the
    /// "next on" line after a recurring task was dropped.
    pub const fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }

    /// Rebuilds the queue from the controller and shows its oldest task.
    ///
    /// The task on screen is always the first task in the inbox queue. A
    /// refresh that moves to a different task closes any open picker, which
    /// belonged to the previous task.
    pub fn refresh<S: TaskSink>(&mut self, controller: &Controller<S>) {
        let queue = controller.inbox_queue();
        let next = queue.first().map(|task| task.id);
        if next != self.current {
            self.picker = None;
        }
        self.current = next;
        self.remaining = count(queue.len());
        self.error = None;
    }

    /// Handles one triage key.
    ///
    /// Returns the action the view still has to take. Most keys change the
    /// controller and refresh the queue here; `Snooze` is returned for the
    /// view to dispatch through the list's existing tomorrow-09:00 path.
    pub fn handle<S: TaskSink>(
        &mut self,
        key: TriageKey,
        controller: &mut Controller<S>,
    ) -> Option<TriageAction> {
        self.error = None;
        if self.picker.is_some() {
            return self.handle_picker(key, controller);
        }
        match key {
            TriageKey::Accept => {
                self.apply(controller, t("Could not keep the task."), Command::Accept)
            }
            TriageKey::Drop => self.apply(controller, t("Could not drop the task."), Command::Drop),
            TriageKey::Snooze => self.current.map(TriageAction::Snooze),
            TriageKey::DueToday => self.apply(
                controller,
                t("Could not set the due date."),
                Command::SetDueToday,
            ),
            TriageKey::Priority(priority) => {
                self.apply(controller, t("Could not set the priority."), |id| {
                    Command::SetPriority { id, priority }
                })
            }
            TriageKey::Project => {
                self.picker = Some(Picker::project());
                Some(TriageAction::Changed)
            }
            TriageKey::Section => self.open_section_picker(controller),
            TriageKey::Delegate => self.open_person_picker(controller),
            TriageKey::PickerDown | TriageKey::PickerUp => None,
            TriageKey::Escape => Some(TriageAction::Exit),
        }
    }

    /// Appends a typed character to an open picker's filter.
    pub fn type_char(&mut self, ch: char) {
        self.error = None;
        if let Some(picker) = self.picker.as_mut() {
            picker.push_char(ch);
        }
    }

    /// Removes the last grapheme from an open picker's filter.
    pub fn backspace(&mut self) {
        if let Some(picker) = self.picker.as_mut() {
            picker.backspace();
        }
    }

    /// Returns the message from the most recent failed action, if any.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Returns a copy of the task on screen, for the rendered card.
    #[must_use]
    pub fn current_task<S: TaskSink>(&self, controller: &Controller<S>) -> Option<Task> {
        self.current.and_then(|id| controller.get(id))
    }

    /// Returns the projects matching the open project picker.
    #[must_use]
    pub fn project_matches<'a, S: TaskSink>(
        &self,
        controller: &'a Controller<S>,
    ) -> Vec<&'a Project> {
        let Some(Picker::Project { query, .. }) = &self.picker else {
            return Vec::new();
        };
        filtered_projects(controller, query)
    }

    /// Returns the sections matching the open section picker.
    #[must_use]
    pub fn section_matches<'a, S: TaskSink>(
        &self,
        controller: &'a Controller<S>,
    ) -> Vec<&'a Section> {
        let Some(Picker::Section { query, .. }) = &self.picker else {
            return Vec::new();
        };
        let Some(id) = self.current else {
            return Vec::new();
        };
        let Some(project) = controller.get(id).and_then(|task| task.project_id) else {
            return Vec::new();
        };
        filtered_sections(controller, project, query)
    }

    /// Returns the people matching the open person picker.
    #[must_use]
    pub fn person_matches<'a, S: TaskSink>(
        &self,
        controller: &'a Controller<S>,
    ) -> Vec<&'a Person> {
        let Some(Picker::Person { query, .. }) = &self.picker else {
            return Vec::new();
        };
        filtered_persons(controller, query)
    }

    fn apply<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
        message: &str,
        command: impl FnOnce(TaskId) -> Command,
    ) -> Option<TriageAction> {
        let id = self.current?;
        match controller.dispatch(command(id)) {
            Ok(change) => {
                self.notice = recurred_notice(&change, controller);
                self.refresh(controller);
                Some(TriageAction::Changed)
            }
            Err(error) => {
                self.error = Some(format!("{message} {}", localized_error(&error)));
                None
            }
        }
    }

    fn open_section_picker<S: TaskSink>(
        &mut self,
        controller: &Controller<S>,
    ) -> Option<TriageAction> {
        let id = self.current?;
        let task = controller.get(id)?;
        if task.project_id.is_none() {
            self.error = Some(t("Pick a project first, then press return.").to_owned());
            return None;
        }
        self.picker = Some(Picker::section());
        Some(TriageAction::Changed)
    }

    fn open_person_picker<S: TaskSink>(
        &mut self,
        controller: &Controller<S>,
    ) -> Option<TriageAction> {
        self.current?;
        if controller.persons().is_empty() {
            self.error =
                Some(t("There is no one to delegate to. Add someone in People first.").to_owned());
            return None;
        }
        self.picker = Some(Picker::person());
        Some(TriageAction::Changed)
    }

    fn handle_picker<S: TaskSink>(
        &mut self,
        key: TriageKey,
        controller: &mut Controller<S>,
    ) -> Option<TriageAction> {
        match key {
            TriageKey::Escape => {
                self.picker = None;
                Some(TriageAction::Changed)
            }
            TriageKey::Accept => self.confirm_picker(controller),
            TriageKey::PickerDown => {
                self.move_picker(controller, 1);
                Some(TriageAction::Changed)
            }
            TriageKey::PickerUp => {
                self.move_picker(controller, -1);
                Some(TriageAction::Changed)
            }
            _ => None,
        }
    }

    /// Moves the picker highlight by `delta`, clamped to the matching rows.
    fn move_picker<S: TaskSink>(&mut self, controller: &Controller<S>, delta: isize) {
        let Some(picker) = self.picker.as_ref() else {
            return;
        };
        let len = match picker {
            Picker::Project { query, .. } => filtered_projects(controller, query).len(),
            Picker::Section { query, .. } => {
                let Some(id) = self.current else {
                    return;
                };
                let Some(project) = controller.get(id).and_then(|task| task.project_id) else {
                    return;
                };
                filtered_sections(controller, project, query).len()
            }
            Picker::Person { query, .. } => filtered_persons(controller, query).len(),
        };
        let last = len.saturating_sub(1);
        let selected = picker.selected().saturating_add_signed(delta).min(last);
        if let Some(picker) = self.picker.as_mut() {
            picker.set_selected(selected);
        }
    }

    fn confirm_picker<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
    ) -> Option<TriageAction> {
        let picker = self.picker.clone()?;
        let id = self.current?;
        match picker {
            Picker::Project { query, selected } => {
                let chosen = {
                    let matches = filtered_projects(controller, &query);
                    let index = selected.min(matches.len().saturating_sub(1));
                    matches.get(index).map(|project| project.id)
                };
                let project = chosen?;
                match controller.dispatch(Command::AssignProject {
                    id,
                    project: Some(project),
                }) {
                    Ok(_) => {
                        self.picker = None;
                        self.refresh(controller);
                        Some(TriageAction::Changed)
                    }
                    Err(error) => {
                        self.error = Some(tf(
                            "Could not assign the project. {}",
                            &[&localized_error(&error)],
                        ));
                        None
                    }
                }
            }
            Picker::Section { query, selected } => {
                let chosen = {
                    let project = controller.get(id).and_then(|task| task.project_id);
                    let Some(project) = project else {
                        self.error = Some(t("Pick a project first, then press return.").to_owned());
                        self.picker = None;
                        return None;
                    };
                    let matches = filtered_sections(controller, project, &query);
                    let index = selected.min(matches.len().saturating_sub(1));
                    matches.get(index).map(|section| section.id)
                };
                let section = chosen?;
                match controller.dispatch(Command::AssignSection {
                    id,
                    section: Some(section),
                }) {
                    Ok(_) => {
                        self.picker = None;
                        self.refresh(controller);
                        Some(TriageAction::Changed)
                    }
                    Err(error) => {
                        self.error = Some(tf(
                            "Could not assign the section. {}",
                            &[&localized_error(&error)],
                        ));
                        None
                    }
                }
            }
            Picker::Person { query, selected } => {
                let chosen = {
                    let matches = filtered_persons(controller, &query);
                    let index = selected.min(matches.len().saturating_sub(1));
                    matches.get(index).map(|person| person.id)
                };
                let person = chosen?;
                match controller.dispatch(Command::Delegate {
                    id,
                    person,
                    chase_on: None,
                }) {
                    Ok(_) => {
                        self.picker = None;
                        self.refresh(controller);
                        Some(TriageAction::Changed)
                    }
                    Err(error) => {
                        self.error = Some(tf(
                            "Could not delegate the task. {}",
                            &[&localized_error(&error)],
                        ));
                        None
                    }
                }
            }
        }
    }
}

impl Default for TriageViewModel {
    fn default() -> Self {
        Self::new()
    }
}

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
    static WEEK_READS: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((0, 0)) };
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

/// One waiting task as the Waiting screen shows it.
///
/// Built once per refresh; rendering reads the cache rather than the
/// controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingRow {
    /// Task this row represents.
    pub task_id: TaskId,
    /// Title, copied once per refresh.
    pub title: String,
    /// Title parsed once as inline markdown, for styled drawing.
    pub title_spans: Vec<InlineSpan>,
    /// Name of the person the task waits on.
    pub person: String,
    /// Whole local days since delegation, never negative.
    pub days_waiting: u32,
    /// The date the task is next chased, or `None` for a legacy row without one.
    pub chase_on: Option<LocalDate>,
    /// Whether `chase_on` is today or earlier.
    pub due: bool,
    /// Priority, 1 (P1) through 4 (P4), for the row's ring.
    pub priority: u8,
    /// The task was started before it was delegated (`started_at` is kept
    /// while waiting): resuming it takes a WIP slot.
    pub started: bool,
    /// The task's project name; empty for Inbox work.
    pub project_name: String,
    /// The repeat rule's short label ("every 3 days"); empty when the task
    /// does not repeat.
    pub repeat_label: String,
}

/// Cached per-person totals for the Waiting screen's headers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WaitingPersonCount {
    /// Tasks waiting on this person.
    pub total: u32,
    /// Chases due today or earlier.
    pub due: u32,
}

/// The Waiting screen's rows and selection, without any GUI types.
///
/// Rows are grouped by person; groups are ordered by their earliest chase and
/// rows within a group by chase, then title.
pub struct WaitingViewModel {
    /// Waiting tasks, in person-group display order.
    pub rows: Vec<WaitingRow>,
    /// Task the keyboard cursor is on, when the list is not empty.
    pub selected: Option<TaskId>,
    /// Per-person totals, built with the rows so headers never rescan.
    counts: HashMap<String, WaitingPersonCount>,
    error: Option<String>,
}

impl core::fmt::Debug for WaitingViewModel {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("WaitingViewModel")
            .field("row_count", &self.rows.len())
            .finish_non_exhaustive()
    }
}

impl Default for WaitingViewModel {
    fn default() -> Self {
        Self::new()
    }
}

impl WaitingViewModel {
    /// Builds an empty Waiting view. Call [`refresh`](Self::refresh) to fill it.
    #[must_use]
    pub fn new() -> Self {
        Self {
            rows: Vec::new(),
            selected: None,
            counts: HashMap::new(),
            error: None,
        }
    }

    /// Clears the last refusal; used when the screen is left.
    pub fn clear_error(&mut self) {
        self.error = None;
    }

    /// Returns the cached total and due count for one person.
    #[must_use]
    pub fn person_count(&self, person: &str) -> WaitingPersonCount {
        self.counts.get(person).copied().unwrap_or_default()
    }

    /// Rebuilds the rows from the controller, keeping a still-visible selection.
    ///
    /// A resumed task leaves the list, so the selection clamps to the row that
    /// moved into its place. Pushing a chase keeps the row and moves it in the
    /// order, with the same task still selected.
    pub fn refresh<S: TaskSink>(&mut self, controller: &Controller<S>, today: LocalDate) {
        let previous = self.selected;
        let previous_index =
            previous.and_then(|id| self.rows.iter().position(|row| row.task_id == id));
        let names: HashMap<PersonId, String> = controller
            .persons()
            .into_iter()
            .map(|person| (person.id, person.name.clone()))
            .collect();
        let project_names: HashMap<ProjectId, String> = controller
            .projects()
            .into_iter()
            .map(|project| (project.id, project.name.clone()))
            .collect();
        let tasks = controller.tasks(&Query {
            states: vec![State::Waiting],
            include_snoozed: false,
            ..Query::new(controller.now())
        });
        let mut rows: Vec<WaitingRow> = tasks
            .into_iter()
            .map(|task| {
                let person = task
                    .assignee_id
                    .and_then(|id| names.get(&id))
                    .cloned()
                    .unwrap_or_default();
                let chase_on = task.chase_on;
                let delegated_date = task.delegated_at.map_or(today, local_date_of);
                let days = (today - delegated_date).get_days().max(0);
                WaitingRow {
                    task_id: task.id,
                    title_spans: parse_title(&task.title),
                    title: task.title.clone(),
                    person,
                    days_waiting: u32::try_from(days).unwrap_or(u32::MAX),
                    chase_on,
                    due: chase_on.is_some_and(|chase_on| chase_on <= today),
                    priority: task.priority as u8,
                    started: task.started_at.is_some(),
                    project_name: task
                        .project_id
                        .and_then(|id| project_names.get(&id))
                        .cloned()
                        .unwrap_or_default(),
                    repeat_label: repeat_label(task),
                }
            })
            .collect();
        // Person groups by their earliest chase, then name; rows inside a group
        // by chase and title. Cached keys lowercase each name and title once,
        // not once per comparison, and the flat list stays ready for headers.
        let earliest = earliest_chase_by_person(&rows);
        rows.sort_by_cached_key(|row| {
            (
                earliest.get(&row.person).copied().unwrap_or(LocalDate::MAX),
                row.person.to_lowercase(),
                row.chase_on.unwrap_or(LocalDate::MAX),
                row.title.to_lowercase(),
                row.task_id,
            )
        });
        let mut counts: HashMap<String, WaitingPersonCount> = HashMap::new();
        for row in &rows {
            let count = counts.entry(row.person.clone()).or_default();
            count.total = count.total.saturating_add(1);
            if row.due {
                count.due = count.due.saturating_add(1);
            }
        }
        self.rows = rows;
        self.counts = counts;
        self.selected = self.selection_after_refresh(previous, previous_index);
    }

    /// Handles one Waiting key, dispatching resume or push-chase through the
    /// controller and returning whether to leave the screen.
    ///
    /// Refusals leave the rows untouched and record the error for the notice.
    pub fn handle<S: TaskSink>(
        &mut self,
        key: WaitingKey,
        controller: &mut Controller<S>,
        today: LocalDate,
    ) -> WaitingAction {
        self.error = None;
        match key {
            WaitingKey::Next => {
                self.move_by(1);
                WaitingAction::Changed
            }
            WaitingKey::Prev => {
                self.move_by(-1);
                WaitingAction::Changed
            }
            WaitingKey::Resume => {
                let Some(id) = self.selected else {
                    return WaitingAction::Changed;
                };
                match controller.dispatch(Command::ResumeWaiting(id)) {
                    Ok(_) => self.refresh(controller, today),
                    Err(error) => {
                        let mut message =
                            tf("Could not resume the task. {}", &[&localized_error(&error)]);
                        if matches!(error, DomainError::WipLimit { .. }) {
                            // T-10: say where the started tasks are.
                            message.push(' ');
                            message.push_str(t(
                                "Press esc for the List: started tasks have a half-filled ring.",
                            ));
                        }
                        self.error = Some(message);
                    }
                }
                WaitingAction::Changed
            }
            WaitingKey::Push | WaitingKey::PushWeek => {
                let Some(id) = self.selected else {
                    return WaitingAction::Changed;
                };
                // `p` takes the default (two working days); `⇧p` chases in a week.
                let chase_on =
                    (key == WaitingKey::PushWeek).then(|| today.saturating_add(7.days()));
                match controller.dispatch(Command::PushChase { id, chase_on }) {
                    Ok(_) => self.refresh(controller, today),
                    Err(error) => {
                        self.error = Some(tf(
                            "Could not push the chase. {}",
                            &[&localized_error(&error)],
                        ));
                    }
                }
                WaitingAction::Changed
            }
            WaitingKey::Escape => {
                self.error = None;
                WaitingAction::Leave
            }
        }
    }

    /// Returns the message from the most recent failed action, if any.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Returns the render index of the selected row, including person headers.
    #[must_use]
    pub fn selected_display_index(&self) -> Option<usize> {
        let selected = self.selected?;
        let mut headers = 0_usize;
        let mut previous_person: Option<&str> = None;
        for (index, row) in self.rows.iter().enumerate() {
            if previous_person != Some(row.person.as_str()) {
                headers += 1;
                previous_person = Some(row.person.as_str());
            }
            if row.task_id == selected {
                return Some(index + headers);
            }
        }
        None
    }

    fn selection_after_refresh(
        &self,
        previous: Option<TaskId>,
        previous_index: Option<usize>,
    ) -> Option<TaskId> {
        if self.rows.is_empty() {
            return None;
        }
        if let Some(id) = previous.filter(|id| self.rows.iter().any(|row| row.task_id == *id)) {
            return Some(id);
        }
        let index = previous_index
            .unwrap_or(0)
            .min(self.rows.len().saturating_sub(1));
        self.rows.get(index).map(|row| row.task_id)
    }

    fn move_by(&mut self, delta: isize) {
        if self.rows.is_empty() {
            self.selected = None;
            return;
        }
        let Some(current) = self
            .selected
            .and_then(|id| self.rows.iter().position(|row| row.task_id == id))
        else {
            let index = if delta < 0 {
                self.rows.len().saturating_sub(1)
            } else {
                0
            };
            self.selected = self.rows.get(index).map(|row| row.task_id);
            return;
        };
        let last = self.rows.len().saturating_sub(1);
        let index = current.saturating_add_signed(delta).min(last);
        self.selected = self.rows.get(index).map(|row| row.task_id);
    }
}

/// Returns the earliest chase date for each person in `rows`.
fn earliest_chase_by_person(rows: &[WaitingRow]) -> HashMap<String, LocalDate> {
    let mut earliest: HashMap<String, LocalDate> = HashMap::new();
    for row in rows {
        let Some(chase_on) = row.chase_on else {
            continue;
        };
        earliest
            .entry(row.person.clone())
            .and_modify(|date| *date = (*date).min(chase_on))
            .or_insert(chase_on);
    }
    earliest
}

/// Returns the local civil date of `instant`.
fn local_date_of(instant: Timestamp) -> LocalDate {
    instant
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .date()
}

/// One keystroke the Waiting screen understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitingKey {
    /// Select the next waiting row.
    Next,
    /// Select the previous waiting row.
    Prev,
    /// Resume the selected task as active work.
    Resume,
    /// Push the selected task's chase by the default two working days.
    Push,
    /// Push the selected task's chase one week ahead (⇧p).
    PushWeek,
    /// Return to the list.
    Escape,
}

impl WaitingKey {
    pub const fn accepts_repeat(self) -> bool {
        matches!(self, Self::Next | Self::Prev)
    }
}

/// What the app must do after a Waiting key was handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitingAction {
    /// The screen changed; repaint it.
    Changed,
    /// Return to the task list.
    Leave,
}

/// Maps a keystroke to a Waiting action.
pub fn waiting_key_for(key: &str, control: bool, alt: bool) -> Option<WaitingKey> {
    if control || alt {
        return None;
    }
    match key {
        "j" | "down" => Some(WaitingKey::Next),
        "k" | "up" => Some(WaitingKey::Prev),
        "r" => Some(WaitingKey::Resume),
        "p" => Some(WaitingKey::Push),
        "shift-p" => Some(WaitingKey::PushWeek),
        "escape" => Some(WaitingKey::Escape),
        _ => None,
    }
}

/// Legend shown at the bottom of the Waiting screen.
pub const WAITING_FOOTER_HINTS: [&str; 5] = [
    "j / k move",
    "r resume",
    "p chase later",
    "↵ details",
    "esc list",
];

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

/// Project, section and person names by id, resolved once per list rebuild.
type DisplayNames = (
    HashMap<ProjectId, String>,
    HashMap<SectionId, String>,
    HashMap<PersonId, String>,
);

fn display_names<S: TaskSink>(controller: &Controller<S>) -> DisplayNames {
    (
        controller
            .projects()
            .into_iter()
            .map(|project| (project.id, project.name.clone()))
            .collect(),
        controller
            .sections()
            .into_iter()
            .map(|section| (section.id, section.name.clone()))
            .collect(),
        controller
            .persons()
            .into_iter()
            .map(|person| (person.id, person.name.clone()))
            .collect(),
    )
}

/// Adds the block a task is planned into to its list row ("Today 09:00").
fn with_block<S: TaskSink>(
    controller: &Controller<S>,
    task: &Task,
    today: LocalDate,
    mut row: TaskListRow,
) -> TaskListRow {
    if let Some(block) = crate::block_plan::task_block(controller, task) {
        row.block_label = crate::block_plan::short_label(block, today);
        row.block_kind = Some(block.kind);
    }
    row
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

/// Whether a hard deadline is close enough for the planner to cite it
/// (overdue, today, or within six days: `score_task`'s deadline buckets).
fn in_deadline_window(deadline_on: Option<LocalDate>, today: LocalDate) -> bool {
    deadline_on.is_some_and(|deadline| (deadline - today).get_days() <= 6)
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

/// The task's repeat rule as a short label; empty without a rule.
fn repeat_label(task: &Task) -> String {
    task.recurrence.map_or_else(String::new, |rule| {
        crate::i18n::rule_label(crate::i18n::lang(), rule)
    })
}

fn block_label(block: &Block) -> String {
    format!(
        "{}–{} · {} · {}",
        clock_time(block.start_min),
        clock_time(block.end_min),
        block_kind_label(block.kind),
        flexibility_label(block.flexibility),
    )
}

fn clock_time(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

fn block_kind_label(kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Deep => t("Deep"),
        BlockKind::Reactive => t("Reactive"),
        BlockKind::Admin => t("Admin"),
    }
}

fn flexibility_label(flexibility: Flexibility) -> &'static str {
    match flexibility {
        Flexibility::Committed => t("Committed"),
        Flexibility::Flexible => t("Flexible"),
    }
}

/// Returns non-archived projects whose names contain `query`, folded with
/// Unicode lowercase and sorted by name.
pub fn filtered_projects<'a, S: TaskSink>(
    controller: &'a Controller<S>,
    query: &str,
) -> Vec<&'a Project> {
    let folded = query.to_lowercase();
    let mut matches: Vec<&Project> = controller
        .projects()
        .into_iter()
        .filter(|project| !project.is_archived() && project.name.to_lowercase().contains(&folded))
        .collect();
    matches.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    matches
}

/// Returns sections of `project` whose names contain `query`, folded with
/// Unicode lowercase and ordered by their position in the project.
pub fn filtered_sections<'a, S: TaskSink>(
    controller: &'a Controller<S>,
    project: ProjectId,
    query: &str,
) -> Vec<&'a Section> {
    let folded = query.to_lowercase();
    let mut matches: Vec<&Section> = controller
        .sections()
        .into_iter()
        .filter(|section| {
            section.project_id == project && section.name.to_lowercase().contains(&folded)
        })
        .collect();
    matches.sort_by(|a, b| {
        a.position
            .cmp(&b.position)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    matches
}

/// Returns people whose names contain `query`, folded with Unicode lowercase
/// and sorted by name.
pub fn filtered_persons<'a, S: TaskSink>(
    controller: &'a Controller<S>,
    query: &str,
) -> Vec<&'a Person> {
    let folded = query.to_lowercase();
    let mut matches: Vec<&Person> = controller
        .persons()
        .into_iter()
        .filter(|person| person.name.to_lowercase().contains(&folded))
        .collect();
    matches.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    matches
}

pub const fn priority_label(priority: Priority) -> &'static str {
    match priority {
        Priority::P1 => "P1",
        Priority::P2 => "P2",
        Priority::P3 => "P3",
        Priority::P4 => "P4",
    }
}

/// The one-line preview of what a capture line would file.
///
/// Built from the capture parser: "P2 · due Fri · Work". Only what the parser recognised is
/// named (default priority and kind are not), a line that names a project says
/// which, and any other recognised token says it files to the Inbox. Tokens
/// the parser leaves in the title are not previewed. Empty when nothing was
/// recognised, or while the line has no title yet.
pub fn capture_preview<S: TaskSink>(controller: &Controller<S>, input: &str) -> String {
    let Ok(draft) = controller.capture_preview(input, None) else {
        return String::new();
    };
    let today = controller.today();
    let lang = crate::i18n::lang();
    let mut parts: Vec<String> = Vec::new();
    if draft.priority != Priority::P4 {
        parts.push(priority_label(draft.priority).to_owned());
    }
    match draft.kind {
        tally_core::Kind::Admin => {}
        tally_core::Kind::Deep => parts.push(t("Deep").to_owned()),
        tally_core::Kind::Reactive => parts.push(t("Reactive").to_owned()),
    }
    if let Some(due) = draft.due_on {
        parts.push(crate::i18n::due_label(lang, due, today));
    }
    if let Some(deadline) = draft.deadline_on {
        parts.push(crate::i18n::hard_due_label(lang, deadline, today));
    }
    if let Some(rule) = draft.recurrence {
        parts.push(crate::i18n::rule_label(lang, rule));
    }
    if let Some(person) = draft
        .assignee_id
        .and_then(|id| controller.persons().into_iter().find(|p| p.id == id))
    {
        parts.push(format!("→ {}", person.name));
    }
    let project = draft
        .project_id
        .and_then(|id| controller.projects().into_iter().find(|p| p.id == id));
    let section = draft
        .section_id
        .and_then(|id| controller.sections().into_iter().find(|s| s.id == id));
    if parts.is_empty() && project.is_none() && section.is_none() {
        return String::new();
    }
    parts.push(project.map_or_else(|| t("Inbox").to_owned(), |p| p.name.clone()));
    if let Some(section) = section {
        parts.push(section.name.clone());
    }
    parts.join(" · ")
}

/// The notice after a recurring copy was completed or dropped.
///
/// "Completed “Water the plants” · next on Sunday, 13 December", plus
/// " (skipped dates already passed)" when late completion passed grid dates.
/// `None` for any other change, so finishing a plain task says nothing new.
pub fn recurred_notice<S: TaskSink>(change: &Change, controller: &Controller<S>) -> Option<String> {
    let &Change::Recurred {
        id,
        next_due,
        skipped,
        dropped,
        ..
    } = change
    else {
        return None;
    };
    let title = controller.get(id)?.title;
    let next = crate::i18n::long_date(crate::i18n::lang(), next_due);
    let mut notice = if dropped {
        tf("Dropped “{}” · next on {}", &[&title, &next])
    } else {
        tf("Completed “{}” · next on {}", &[&title, &next])
    };
    if skipped {
        notice.push_str(t(" (skipped dates already passed)"));
    }
    Some(notice)
}

/// Whether the WIP meter counts the task as started.
fn is_started(task: &Task) -> bool {
    task.state == State::Active && task.started_at.is_some()
}

/// Whether the task is dated before today. Undated work is never overdue.
fn is_overdue(task: &Task, today: LocalDate) -> bool {
    task.due_on.is_some_and(|due| due < today)
}

/// Whether the task is out of sight at `now`: snoozed into the future, or an
/// upcoming recurring copy. The snoozed list and its count include both.
fn is_snoozed(task: &Task, now: Timestamp, today: LocalDate) -> bool {
    task.snooze_until.is_some_and(|until| until > now) || task.is_upcoming(today)
}

/// "snoozed until Mon 09:00" for a task snoozed at `now`; "next on Friday,
/// 11 December · 09:00 Admin" for an upcoming copy; else empty.
fn snoozed_label<S: TaskSink>(
    controller: &Controller<S>,
    task: &Task,
    now: Timestamp,
    today: LocalDate,
) -> String {
    let Some(until) = task.snooze_until.filter(|&until| until > now) else {
        return upcoming_label(task, today);
    };
    let at = controller.local_datetime(until);
    let day = crate::i18n::relative_date(crate::i18n::lang(), at.date(), today);
    let time = format!("{:02}:{:02}", at.hour(), at.minute());
    tf("snoozed until {} {}", &[&day, &time])
}

/// "next on Friday, 11 December", plus " · 09:00 Admin" when the series has a
/// preferred block, for an upcoming copy; else empty.
fn upcoming_label(task: &Task, today: LocalDate) -> String {
    let Some(due) = task.due_on.filter(|_| task.is_upcoming(today)) else {
        return String::new();
    };
    let day = crate::i18n::long_date(crate::i18n::lang(), due);
    let label = tf("next on {}", &[&day]);
    match task.pref_block {
        Some(block) => format!(
            "{label} · {}",
            crate::i18n::pref_block_label(crate::i18n::lang(), block)
        ),
        None => label,
    }
}

/// Whether the Today filter and its sidebar count include the task: due today
/// or earlier, or started.
fn in_today(task: &Task, today: LocalDate) -> bool {
    is_started(task) || task.due_on.is_some_and(|due| due <= today)
}

/// Whether an open task is past its due date or its hard deadline: the
/// sidebar's overdue count.
fn is_past_due(task: &Task, today: LocalDate) -> bool {
    task.deadline_on.is_some_and(|deadline| deadline < today)
        || task.due_on.is_some_and(|due| due < today)
}

/// Converts a collection length to the `u32` the badges use.
fn count(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

fn meta_line(
    task: &Task,
    project: Option<&str>,
    section: Option<&str>,
    person: Option<&str>,
    today: LocalDate,
) -> String {
    // The priority is the ring's job: the meta starts with the deadline, else the project.
    let mut meta = String::new();
    let mut push = |text: &str| {
        if !meta.is_empty() {
            meta.push_str(" · ");
        }
        meta.push_str(text);
    };
    if let Some(deadline) = task.deadline_on {
        let when = crate::i18n::relative_date(crate::i18n::lang(), deadline, today);
        push(&tf("by {}", &[&when]));
    }
    if let Some(project) = project {
        push(project);
    }
    if let Some(section) = section {
        push(section);
    }
    if task.state == State::Waiting {
        if let Some(person) = person {
            push(&format!("→ {person}"));
        }
        // The table entries keep their " · " lead; `push` supplies the separator.
        match task.chase_on {
            Some(chase_on) if chase_on < today => push(t(" · to chase").trim_start_matches(" · ")),
            Some(chase_on) if chase_on == today => {
                push(t(" · chase today").trim_start_matches(" · "));
            }
            _ => {}
        }
    }
    meta
}

#[cfg(test)]
mod tests {
    #[test]
    fn sidebar_and_held_labels_have_portuguese_translations() {
        use crate::i18n::{Lang, t_in};

        assert_eq!(t_in(Lang::PtBr, "Projects"), "Projetos");
        assert_eq!(t_in(Lang::PtBr, "No section"), "Sem seção");
        assert_eq!(
            t_in(Lang::PtBr, "no swap fits — defer"),
            "nenhuma troca cabe — adie"
        );
    }
    use super::*;
    use tally_core::test_support::{
        FixedClock, MemSink, controller_with, date, started_task, ts, ts_within,
    };
    use tally_core::{
        Block, BlockKind, Change, Clock, ControllerSeed, Event, Flexibility, HeldId, HeldItem,
        HeldResolution, Kind, LocalDate, Person, Project, ProposedAction, Section, SinkError,
        State, Task, TaskSink, WipCap, default_template,
    };

    /// A stable ULID for the first fixture task.
    const FIRST: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
    /// A stable ULID for the second fixture task.
    const SECOND: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAW";
    /// A stable ULID for the third fixture task.
    const THIRD: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAX";

    /// A clock a test can move while the controller holds a shared handle.
    #[derive(Debug, Clone)]
    struct MovableClock(std::sync::Arc<std::sync::Mutex<FixedClock>>);

    impl MovableClock {
        fn at(day: LocalDate) -> Self {
            Self(std::sync::Arc::new(std::sync::Mutex::new(FixedClock::at(
                day,
            ))))
        }

        fn advance(&self, to: Timestamp, day: LocalDate) {
            *self.0.lock().unwrap() = FixedClock { now: to, date: day };
        }
    }

    impl Clock for MovableClock {
        fn now_utc(&self) -> Timestamp {
            self.0.lock().unwrap().now
        }

        fn local_calendar(&self, _instant: Timestamp) -> (LocalDate, jiff::tz::TimeZone) {
            (self.0.lock().unwrap().date, jiff::tz::TimeZone::UTC)
        }
    }

    fn badge(vm: &TaskListViewModel, kind: SidebarKind) -> u32 {
        vm.sidebar
            .iter()
            .find(|item| item.kind == kind)
            .map_or(0, |item| item.count)
    }

    fn now() -> tally_core::Timestamp {
        ts_within(date(2026, 11, 25), 9, 0)
    }

    #[test]
    fn destructive_keys_ignore_repeat_but_navigation_does_not() {
        assert!(!ViewKey::Enter.accepts_repeat());
        assert!(!ViewKey::Snooze.accepts_repeat());
        assert!(!ViewKey::Start.accepts_repeat());
        assert!(!ViewKey::Drop.accepts_repeat());
        assert!(ViewKey::Down.accepts_repeat());
        assert!(ViewKey::Up.accepts_repeat());
    }

    #[test]
    fn digit_keys_set_priority_and_keep_the_selection() {
        let tasks: Vec<Task> = (0..8)
            .map(|n| {
                let mut task = Task::new(&format!("task {n}"), ts(10 + n)).unwrap();
                task.priority = Priority::P4;
                task
            })
            .collect();
        let mut controller = controller_with(tasks, FixedClock::at(date(2026, 11, 25)));
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        let id = vm.rows[5];
        vm.selected = Some(id);

        assert!(!ViewKey::Priority(Priority::P1).accepts_repeat());
        let action = vm.handle_key(ViewKey::Priority(Priority::P1), &mut controller);

        assert_eq!(action, None);
        assert_eq!(controller.get(id).unwrap().priority, Priority::P1);
        assert_eq!(vm.selected, Some(id));
        assert_eq!(vm.rows[0], id, "the task re-sorts to the top");
        controller.undo().unwrap();
        assert_eq!(controller.get(id).unwrap().priority, Priority::P4);

        vm.selected = None;
        vm.handle_key(ViewKey::Priority(Priority::P2), &mut controller);
        assert!(vm.error().is_none());
    }

    #[test]
    fn pressing_the_current_priority_again_writes_nothing() {
        let mut task = Task::new("only", ts(10)).unwrap();
        task.priority = Priority::P4;
        let mut controller = controller_with(vec![task], FixedClock::at(date(2026, 11, 25)));
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        let id = vm.rows[0];
        vm.selected = Some(id);

        vm.handle_key(ViewKey::Priority(Priority::P1), &mut controller);
        let events = controller.sink().events().len();
        vm.handle_key(ViewKey::Priority(Priority::P1), &mut controller);

        assert_eq!(controller.sink().events().len(), events, "no second event");
        controller.undo().unwrap();
        assert_eq!(controller.get(id).unwrap().priority, Priority::P4);
        assert!(!controller.can_undo(), "one press, one undo step");
    }

    #[test]
    fn space_on_a_snoozed_row_starts_it_as_a_plain_started_row() {
        let mut controller = snoozed_controller();
        let mut vm = TaskListViewModel::on_all();
        vm.set_show_snoozed(true);
        vm.refresh(&controller, controller.now());
        let napping: TaskId = FIRST.parse().unwrap();
        vm.selected = Some(napping);

        let action = vm.handle_key(ViewKey::Start, &mut controller);

        assert_eq!(action, Some(ViewAction::Start(napping)));
        assert_eq!(controller.get(napping).unwrap().snooze_until, None);
        assert_eq!(vm.snoozed_count, 0);
        assert!(vm.display_rows.iter().all(|r| r.snoozed_label.is_empty()));
        let started: TaskId = THIRD.parse().unwrap();
        let awake: TaskId = SECOND.parse().unwrap();
        let position = |id| vm.rows.iter().position(|row| *row == id).unwrap();
        assert!(
            position(napping) < position(awake),
            "sorted with started rows"
        );
        assert!(position(started) < position(awake));
    }

    #[test]
    fn query_backspace_removes_a_whole_grapheme() {
        let mut vm = TaskListViewModel::on_all();
        vm.query = "a👨‍👩‍👧‍👦".into();
        vm.backspace();
        assert_eq!(vm.query, "a");
    }

    fn three_row_list() -> (TaskListViewModel, [TaskId; 3]) {
        let tasks = [FIRST, SECOND, THIRD].map(|id| fixture_task(id, id));
        let ids = [tasks[0].id, tasks[1].id, tasks[2].id];
        let controller = controller_with(tasks.to_vec(), FixedClock::at(date(2026, 11, 25)));
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        assert_eq!(vm.rows, ids);
        (vm, ids)
    }

    #[test]
    fn begin_complete_keeps_the_row_but_moves_the_cursor_to_the_next_open_row() {
        let (mut vm, [first, second, third]) = three_row_list();
        vm.selected = Some(first);

        assert!(vm.begin_complete(first));
        assert_eq!(vm.rows, [first, second, third], "the row stays to animate");
        assert!(vm.completing().contains(&first));
        assert_eq!(vm.selected, Some(second));

        assert!(vm.begin_complete(second));
        assert_eq!(vm.selected, Some(third));
        assert!(vm.begin_complete(third));
        assert_eq!(vm.selected, None, "every row is on its way out");
    }

    #[test]
    fn begin_complete_on_the_last_row_steps_back_past_completing_rows() {
        let (mut vm, [first, second, third]) = three_row_list();
        assert!(vm.begin_complete(second));
        vm.selected = Some(third);
        assert!(vm.begin_complete(third));
        assert_eq!(vm.selected, Some(first));
    }

    #[test]
    fn begin_complete_ignores_repeats_and_hidden_rows_and_leaves_other_selections() {
        let (mut vm, [first, second, _]) = three_row_list();
        vm.selected = Some(first);
        assert!(vm.begin_complete(second));
        assert_eq!(
            vm.selected,
            Some(first),
            "completing another row keeps the cursor"
        );
        assert!(!vm.begin_complete(second));
        assert!(!vm.begin_complete(TaskId::new()));
    }

    #[test]
    fn pending_completions_drain_once_in_order() {
        let (mut vm, [first, second, third]) = three_row_list();
        vm.begin_complete(third);
        vm.begin_complete(first);
        vm.begin_complete(second);
        assert!(vm.take_completing(first));
        assert!(!vm.take_completing(first));
        assert_eq!(vm.take_all_completing(), [third, second]);
        assert_eq!(vm.take_all_completing(), []);
        assert!(!vm.completing().contains(&third));
    }

    #[test]
    fn idle_wake_refreshes_at_the_deadline_without_losing_query_or_selection() {
        let day = date(2026, 11, 25);
        let until = ts_within(day, 10, 0);
        let mut waking = fixture_task(FIRST, "matching, hidden until ten");
        waking.snooze_until = Some(until);
        let selected = fixture_task(SECOND, "matching, always visible");
        let id = selected.id;
        let controller = controller_with(vec![waking, selected], FixedClock::at(day));
        let mut vm = TaskListViewModel::on_all();
        vm.query = "matching".into();
        vm.refresh(&controller, ts(100));
        let initial = Rc::clone(&vm.display_rows);

        assert!(!vm.refresh_for_time(&controller, ts_within(day, 9, 59)));
        assert!(Rc::ptr_eq(&vm.display_rows, &initial));
        assert_eq!(vm.rows, [id]);
        assert!(vm.refresh_for_time(&controller, until));
        assert_eq!(vm.rows, [FIRST.parse().unwrap(), id]);
        assert_eq!(vm.selected, Some(id));
        assert_eq!(vm.query, "matching");
        assert!(!vm.refresh_for_time(&controller, ts_within(day, 12, 0)));
    }

    #[test]
    fn time_refresh_after_resume_catches_up_and_after_clock_rewind_hides_again() {
        let day = date(2026, 11, 25);
        let mut waking = fixture_task(FIRST, "wake later");
        waking.snooze_until = Some(ts_within(day, 10, 0));
        let controller = controller_with(vec![waking], FixedClock::at(day));
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        assert_eq!(vm.rows, [] as [TaskId; 0]);
        assert!(vm.refresh_for_time(&controller, ts_within(day, 18, 0)));
        assert_eq!(vm.rows, [FIRST.parse().unwrap()]);
        assert!(vm.refresh_for_time(&controller, now()));
        assert_eq!(vm.rows, [] as [TaskId; 0]);
    }

    fn fixture_task(id: &str, title: &str) -> Task {
        let mut task = Task::new(title, ts(10)).unwrap();
        task.id = id.parse().unwrap();
        task
    }

    #[test]
    fn hard_deadline_window_matches_real_planner_output() {
        let today = date(2026, 11, 25);
        for offset in -3_i32..=10 {
            let mut task = fixture_task(FIRST, "t");
            task.deadline_on = Some(today.saturating_add(jiff::Span::new().days(offset)));
            let scored = tally_core::score_task(
                &task,
                today,
                None,
                &std::collections::HashMap::new(),
                ts(10),
            );
            let cited = tally_core::explain(&scored).contains("deadline ");
            assert_eq!(
                in_deadline_window(task.deadline_on, today),
                cited,
                "deadline {offset} days out"
            );
        }
        assert!(!in_deadline_window(None, today));
    }

    #[test]
    fn deadline_overdue_is_strictly_before_today() {
        let today = date(2026, 11, 25);
        assert!(deadline_overdue(Some(date(2026, 11, 24)), today));
        assert!(!deadline_overdue(Some(today), today));
        assert!(!deadline_overdue(Some(date(2026, 11, 26)), today));
        assert!(!deadline_overdue(None, today));
    }

    fn controller() -> Controller<MemSink> {
        controller_with(
            vec![fixture_task(FIRST, "first"), fixture_task(SECOND, "second")],
            FixedClock::at(date(2026, 11, 25)),
        )
    }

    fn vm_with_two_tasks() -> TaskListViewModel {
        let controller = controller();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        vm
    }

    fn vm_with_one_active_task() -> TaskListViewModel {
        let mut task = fixture_task(FIRST, "first");
        task.state = State::Active;
        let controller = controller_with(vec![task], FixedClock::at(date(2026, 11, 25)));
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        vm
    }

    fn controller_with_started(count: usize, cap: u8) -> Controller<MemSink> {
        Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: (0..count).map(|_| started_task()).collect(),
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::new(cap).unwrap(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        )
    }

    /// Three projects, one archived, with one open task in each live project and
    /// one unassigned inbox task. The "Zed" project's task is its count.
    fn controller_with_projects() -> (Controller<MemSink>, ProjectId, ProjectId, ProjectId) {
        let alpha = Project::new("Alpha", ts(1)).unwrap();
        let beta = Project::new("beta", ts(2)).unwrap();
        let mut archived = Project::new("Zed", ts(3)).unwrap();
        archived.archive(ts(4));

        let mut in_alpha = fixture_task(FIRST, "alpha task");
        in_alpha.project_id = Some(alpha.id);
        in_alpha.state = State::Active;
        let mut in_beta = fixture_task(SECOND, "beta task");
        in_beta.project_id = Some(beta.id);
        in_beta.state = State::Waiting;
        let mut in_archived = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAX", "old task");
        in_archived.project_id = Some(archived.id);
        in_archived.state = State::Active;
        let loose = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAY", "loose task");

        let alpha_id = alpha.id;
        let beta_id = beta.id;
        let archived_id = archived.id;
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![in_alpha, in_beta, in_archived, loose],
                projects: vec![alpha, beta, archived],
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        (controller, alpha_id, beta_id, archived_id)
    }

    /// Overdue, due today, later, undated, and a completed task due today.
    fn controller_with_due_dates() -> Controller<MemSink> {
        let day = date(2026, 11, 25);
        let mut overdue = fixture_task(FIRST, "overdue");
        overdue.due_on = Some(date(2026, 11, 20));
        let mut today = fixture_task(SECOND, "today");
        today.due_on = Some(day);
        let mut later = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAX", "later");
        later.due_on = Some(date(2026, 12, 30));
        let undated = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAZ", "undated");
        let mut done = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAY", "done today");
        done.due_on = Some(day);
        done.complete(ts(20)).unwrap();
        controller_with(
            vec![overdue, today, later, undated, done],
            FixedClock::at(day),
        )
    }

    #[test]
    fn space_starts_the_selected_task() {
        let mut vm = vm_with_one_active_task();
        let id = vm.rows.first().copied().unwrap();
        vm.selected = Some(id);
        let mut controller = controller();

        let action = vm.handle_key(ViewKey::Start, &mut controller);

        assert_eq!(action, Some(ViewAction::Start(id)));
        let task = controller.get(id).unwrap();
        assert_eq!(task.state, State::Active);
        assert!(task.started_at.is_some());
    }

    #[test]
    fn space_refuses_to_start_waiting_work_and_keeps_its_delegation() {
        let mut task = fixture_task(FIRST, "waiting on priya");
        task.state = State::Waiting;
        let assignee = PersonId::new();
        task.assignee_id = Some(assignee);
        task.delegated_at = Some(ts(15));
        task.chase_on = Some(date(2026, 11, 27));
        let mut controller = controller_with(vec![task], FixedClock::at(date(2026, 11, 25)));
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        let id = vm.rows.first().copied().unwrap();
        vm.selected = Some(id);

        let action = vm.handle_key(ViewKey::Start, &mut controller);

        assert_eq!(action, None);
        let task = controller.get(id).unwrap();
        assert_eq!(task.state, State::Waiting);
        assert_eq!(task.assignee_id, Some(assignee));
        assert_eq!(task.chase_on, Some(date(2026, 11, 27)));
        assert_eq!(controller.wip().0, 0);
        let message = vm.error().unwrap();
        assert!(
            message.contains("Cannot start a task in the Waiting state"),
            "unexpected notice: {message}"
        );
    }

    #[test]
    fn a_refused_start_keeps_the_task_unstarted_and_reports_the_cap() {
        let mut tasks = controller_with_started(8, 8);
        let Change::Captured(id) = tasks.dispatch(Command::Capture("ninth".into())).unwrap() else {
            unreachable!()
        };
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&tasks, now());
        // Started work leads the list, so the new capture is not first.
        vm.selected = Some(id);

        let action = vm.handle_key(ViewKey::Start, &mut tasks);

        assert_eq!(action, None);
        assert_eq!(tasks.get(id).unwrap().state, State::Inbox);
        assert!(tasks.get(id).unwrap().started_at.is_none());
        let message = vm.error().unwrap();
        assert!(message.contains("cap is 8"), "unexpected notice: {message}");
        assert_eq!(vm.wip, (8, 8));
    }

    #[test]
    fn wip_meter_reflects_cap_and_count() {
        let controller = controller_with_started(3, 8);
        let mut vm = TaskListViewModel::on_all();

        vm.refresh(&controller, ts(100));

        assert_eq!(vm.wip, (3, 8));
    }

    #[test]
    fn a_clamped_cap_change_clears_a_stale_error() {
        let mut controller = controller();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, controller.now());
        vm.error = Some("Could not change the WIP cap. old".to_owned());
        controller.dispatch(Command::SetWipCap(32)).unwrap();
        vm.refresh(&controller, controller.now());
        vm.error = Some("stale".to_owned());
        assert!(!vm.adjust_wip_cap(1, &mut controller), "clamped");
        assert_eq!(vm.error(), None);
    }

    #[test]
    fn the_wip_meter_buttons_change_the_cap_within_bounds() {
        let mut controller = controller_with_started(0, 8);
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));

        assert!(vm.adjust_wip_cap(1, &mut controller));
        assert_eq!(vm.wip, (0, 9));
        for _ in 0..40 {
            vm.adjust_wip_cap(1, &mut controller);
        }
        assert_eq!(vm.wip, (0, 32), "the cap saturates at 32");
        for _ in 0..40 {
            vm.adjust_wip_cap(-1, &mut controller);
        }
        assert_eq!(vm.wip, (0, 1), "the cap saturates at 1");
    }

    #[test]
    fn adjusting_the_cap_at_a_bound_changes_nothing() {
        let mut controller = controller_with_started(0, 32);
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));

        assert!(!vm.adjust_wip_cap(1, &mut controller));
        assert_eq!(vm.wip, (0, 32));
        assert!(vm.error().is_none());
    }

    #[test]
    fn sidebar_lists_live_projects_by_name_with_counts_and_omits_archived_ones() {
        let (controller, alpha, beta, archived) = controller_with_projects();
        let mut vm = TaskListViewModel::on_all();

        vm.refresh(&controller, ts(100));

        let labels: Vec<&str> = vm.sidebar.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Today",
                "Inbox",
                "All tasks",
                "Waiting",
                "Projects",
                "Alpha",
                "beta"
            ]
        );
        assert_eq!(vm.sidebar[0].kind, SidebarKind::Today);
        assert_eq!(vm.sidebar[1].kind, SidebarKind::Inbox);
        assert_eq!(vm.sidebar[1].count, 1);
        assert_eq!(vm.sidebar[2].kind, SidebarKind::All);
        assert_eq!(vm.sidebar[2].count, 4, "every non-terminal task");
        assert_eq!(vm.sidebar[3].kind, SidebarKind::Waiting);
        assert_eq!(vm.sidebar[3].count, 1);
        assert_eq!(vm.sidebar[4].kind, SidebarKind::Heading);
        assert_eq!(vm.sidebar[5].kind, SidebarKind::Project(alpha));
        assert_eq!(vm.sidebar[5].count, 1);
        assert_eq!(vm.sidebar[6].kind, SidebarKind::Project(beta));
        assert_eq!(vm.sidebar[6].count, 1);
        assert!(
            !vm.sidebar
                .iter()
                .any(|item| item.kind == SidebarKind::Project(archived))
        );
        assert_eq!(vm.inbox_count, 1);
    }

    #[test]
    fn inbox_count_covers_the_triage_queue() {
        let (controller, _, _, _) = controller_with_projects();
        let mut vm = TaskListViewModel::on_all();

        vm.refresh(&controller, ts(100));

        let inbox = vm
            .sidebar
            .iter()
            .find(|item| item.kind == SidebarKind::Inbox)
            .unwrap();
        assert_eq!(vm.inbox_count, 1);
        assert_eq!(inbox.count, 1);
    }

    #[test]
    fn today_counts_tasks_due_today_or_earlier_and_still_open() {
        let controller = controller_with_due_dates();
        let mut vm = TaskListViewModel::on_all();

        vm.refresh(&controller, ts(100));

        let row = vm
            .sidebar
            .iter()
            .find(|item| item.kind == SidebarKind::Today)
            .unwrap();
        assert_eq!(row.count, 2);
    }

    #[test]
    fn sidebar_badges_match_the_visible_rows_when_work_is_snoozed() {
        let day = date(2026, 11, 25);
        let alpha = Project::new("Alpha", ts(1)).unwrap();
        let alpha_id = alpha.id;
        let mut hidden = fixture_task(FIRST, "hidden today");
        hidden.project_id = Some(alpha_id);
        hidden.due_on = Some(day);
        hidden
            .snooze(ts(10), ts_within(date(2026, 11, 26), 9, 0))
            .unwrap();
        let mut visible = fixture_task(SECOND, "visible today");
        visible.project_id = Some(alpha_id);
        visible.due_on = Some(day);
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![hidden, visible],
                projects: vec![alpha],
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(day)),
        );
        let mut vm = TaskListViewModel::on_all();

        vm.refresh(&controller, ts(100));

        let all = badge(&vm, SidebarKind::All);
        let today = badge(&vm, SidebarKind::Today);
        let project = badge(&vm, SidebarKind::Project(alpha_id));
        assert_eq!(all, 1, "the snoozed task is not visible under All");
        assert_eq!(today, 1, "the snoozed task is not visible under Today");
        assert_eq!(project, 1, "the snoozed task is not visible in its project");

        vm.handle_sidebar(SidebarKind::Today, &controller);
        assert_eq!(u32::try_from(vm.rows.len()).unwrap(), today);
        assert_eq!(vm.rows, [SECOND.parse().unwrap()]);

        vm.handle_sidebar(SidebarKind::Project(alpha_id), &controller);
        assert_eq!(u32::try_from(vm.rows.len()).unwrap(), project);
        assert_eq!(vm.rows, [SECOND.parse().unwrap()]);
    }

    #[test]
    fn today_rolls_over_at_local_midnight() {
        let day = date(2026, 11, 25);
        let next = date(2026, 11, 26);
        let clock = MovableClock::at(day);
        let mut first = fixture_task(FIRST, "due first day");
        first.due_on = Some(day);
        let mut second = fixture_task(SECOND, "due second day");
        second.due_on = Some(next);
        let mut third = fixture_task(THIRD, "also due second day");
        third.due_on = Some(next);
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![first, second, third],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(clock.clone()),
        );
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts_within(day, 9, 0));
        vm.handle_sidebar(SidebarKind::Today, &controller);
        assert_eq!(vm.rows, [FIRST.parse().unwrap()]);
        assert_eq!(badge(&vm, SidebarKind::Today), 1);
        assert!(
            !vm.refresh_for_time(&controller, ts_within(day, 12, 0)),
            "the same local day needs no rebuild"
        );

        clock.advance(ts_within(next, 9, 0), next);

        assert!(
            vm.refresh_for_time(&controller, ts_within(next, 9, 0)),
            "a new local date must rebuild the list"
        );
        assert_eq!(vm.view_filter, ViewFilter::Today);
        assert_eq!(
            vm.rows,
            [
                FIRST.parse().unwrap(),
                SECOND.parse().unwrap(),
                THIRD.parse().unwrap()
            ],
            "the first task is now overdue and the next day's tasks join Today"
        );
        assert_eq!(badge(&vm, SidebarKind::Today), 3);
        assert_eq!(badge(&vm, SidebarKind::All), 3);
    }

    #[test]
    fn inbox_row_shows_only_tasks_waiting_to_be_triaged() {
        let (controller, _, _, _) = controller_with_projects();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        let loose: TaskId = "01ARZ3NDEKTSV4RRFFQ69G5FAY".parse().unwrap();
        let count = vm
            .sidebar
            .iter()
            .find(|item| item.kind == SidebarKind::Inbox)
            .unwrap()
            .count;

        let action = vm.handle_sidebar(SidebarKind::Inbox, &controller);

        assert_eq!(action, Some(ViewAction::Filter(ViewFilter::Inbox)));
        assert_eq!(vm.view_filter, ViewFilter::Inbox);
        assert_eq!(vm.rows, [loose]);
        assert_eq!(u32::try_from(vm.rows.len()).unwrap(), count);
    }

    #[test]
    fn today_row_shows_overdue_and_due_today_but_not_later_or_undated() {
        let controller = controller_with_due_dates();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        let today_count = vm
            .sidebar
            .iter()
            .find(|item| item.kind == SidebarKind::Today)
            .unwrap()
            .count;

        let action = vm.handle_sidebar(SidebarKind::Today, &controller);

        assert_eq!(action, Some(ViewAction::Filter(ViewFilter::Today)));
        assert_eq!(vm.view_filter, ViewFilter::Today);
        assert_eq!(
            vm.rows,
            [FIRST.parse().unwrap(), SECOND.parse().unwrap()],
            "overdue first, then due today; later, undated, and done stay out"
        );
        assert_eq!(u32::try_from(vm.rows.len()).unwrap(), today_count);

        let action = vm.handle_sidebar(SidebarKind::All, &controller);

        assert_eq!(action, Some(ViewAction::Filter(ViewFilter::All)));
        assert_eq!(vm.view_filter, ViewFilter::All);
        assert_eq!(vm.rows.len(), 4, "the four non-terminal tasks");
    }

    #[test]
    fn choosing_a_project_filters_the_rows_and_choosing_all_clears_it() {
        let (controller, alpha, _, _) = controller_with_projects();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        assert_eq!(vm.rows.len(), 4);

        let action = vm.handle_sidebar(SidebarKind::Project(alpha), &controller);

        assert_eq!(action, Some(ViewAction::Filter(ViewFilter::Project(alpha))));
        assert_eq!(vm.view_filter, ViewFilter::Project(alpha));
        assert_eq!(vm.rows, [FIRST.parse().unwrap()]);

        let action = vm.handle_sidebar(SidebarKind::All, &controller);

        assert_eq!(action, Some(ViewAction::Filter(ViewFilter::All)));
        assert_eq!(vm.view_filter, ViewFilter::All);
        assert_eq!(vm.rows.len(), 4);
        assert_eq!(
            vm.handle_sidebar(SidebarKind::All, &controller),
            None,
            "re-choosing the current view is a no-op"
        );
    }

    #[test]
    fn switching_filters_clears_the_selection() {
        let (mut controller, alpha, beta, _) = controller_with_projects();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        vm.handle_sidebar(SidebarKind::Project(alpha), &controller);
        assert_eq!(vm.rows, [FIRST.parse().unwrap()]);

        // The old task is still in All, but a view change drops the cursor so a
        // stray Enter cannot act on something the person did not pick here.
        vm.handle_sidebar(SidebarKind::All, &controller);
        assert_eq!(vm.selected, None);

        vm.handle_sidebar(SidebarKind::Project(beta), &controller);
        assert_eq!(vm.rows, [SECOND.parse().unwrap()]);
        assert_eq!(vm.selected, None);

        // The next arrow re-establishes a selection inside the new view.
        vm.handle_key(ViewKey::Down, &mut controller);
        assert_eq!(vm.selected, Some(SECOND.parse().unwrap()));
    }

    #[test]
    fn a_move_after_a_filter_change_lands_on_the_near_row_not_the_second_one() {
        let alpha = Project::new("Alpha", ts(1)).unwrap();
        let alpha_id = alpha.id;
        let mut first = fixture_task(FIRST, "first alpha");
        first.project_id = Some(alpha_id);
        let mut second = fixture_task(SECOND, "second alpha");
        second.project_id = Some(alpha_id);
        let mut loose = fixture_task(THIRD, "loose");
        loose.state = State::Waiting;
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![first, second, loose],
                projects: vec![alpha],
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        assert_eq!(vm.selected, Some(FIRST.parse().unwrap()));

        vm.handle_sidebar(SidebarKind::Project(alpha_id), &controller);
        assert_eq!(vm.selected, None);

        // Up from no selection lands on the last row. Down then applies a
        // delta from there, but neither may skip the near row on first press.
        vm.handle_key(ViewKey::Up, &mut controller);
        assert_eq!(vm.selected, Some(SECOND.parse().unwrap()));

        vm.selected = None;
        vm.handle_key(ViewKey::Down, &mut controller);
        assert_eq!(
            vm.selected,
            Some(FIRST.parse().unwrap()),
            "Down must establish the cursor on the first row"
        );

        let action = vm.handle_key(ViewKey::Enter, &mut controller);

        assert_eq!(action, Some(ViewAction::Complete(FIRST.parse().unwrap())));
        assert_eq!(
            controller.get(FIRST.parse().unwrap()).unwrap().state,
            State::Done
        );
        assert_eq!(
            controller.get(SECOND.parse().unwrap()).unwrap().state,
            State::Inbox,
            "Enter must not act on the row below"
        );
    }

    #[test]
    fn x_drops_a_started_active_task_and_lowers_wip() {
        let task = started_task();
        let id = task.id;
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![task],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        assert_eq!(vm.selected, Some(id));
        assert_eq!(vm.wip, (1, 8));

        let action = vm.handle_key(ViewKey::Drop, &mut controller);

        assert_eq!(action, Some(ViewAction::Drop(id)));
        assert_eq!(controller.get(id).unwrap().state, State::Dropped);
        assert_eq!(vm.wip, (0, 8));
        assert_eq!(vm.rows, [] as [TaskId; 0]);
    }

    #[test]
    fn project_rows_show_section_names_and_follow_section_position() {
        let project = Project::new("Work", ts(1)).unwrap();
        let project_id = project.id;
        let later = Section::new(project_id, "Later", 1).unwrap();
        let now_section = Section::new(project_id, "Now", 0).unwrap();
        let mut first = fixture_task(FIRST, "first");
        first
            .assign_section(Some(later.id), Some(project_id), ts(11))
            .unwrap();
        let mut second = fixture_task(SECOND, "second");
        second
            .assign_section(Some(now_section.id), Some(project_id), ts(11))
            .unwrap();
        let mut third = fixture_task(THIRD, "third");
        third
            .assign_section(Some(later.id), Some(project_id), ts(11))
            .unwrap();
        let mut loose = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAZ", "loose");
        loose.project_id = Some(project_id);
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![first, second, third, loose],
                projects: vec![project],
                sections: vec![later, now_section],
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));

        vm.handle_sidebar(SidebarKind::Project(project_id), &controller);

        assert_eq!(
            vm.rows,
            [
                SECOND.parse().unwrap(),
                FIRST.parse().unwrap(),
                THIRD.parse().unwrap(),
                "01ARZ3NDEKTSV4RRFFQ69G5FAZ".parse().unwrap(),
            ],
            "Now, then Later in existing order, then leftover work"
        );
        let meta = |id: &str| {
            vm.display_rows
                .iter()
                .find(|row| row.id == id.parse().unwrap())
                .map(|row| row.meta.clone())
                .unwrap()
        };
        // The project view drops the project and the section: the title and the
        // headings say them.
        assert_eq!(meta(SECOND), "");
        assert_eq!(meta(FIRST), "");
        assert_eq!(meta("01ARZ3NDEKTSV4RRFFQ69G5FAZ"), "");
        assert_eq!(
            vm.headings
                .iter()
                .map(|heading| (heading.at, heading.section.is_some()))
                .collect::<Vec<_>>(),
            [(0, true), (1, true), (3, false)],
            "two sections, then a No section heading before the leftover work"
        );
        assert_eq!(vm.headings[2].name, "No section");
    }

    #[test]
    fn management_input_ignores_command_control_and_alt_keystrokes() {
        assert_eq!(management_text(Some("v"), true, false, false), None);
        assert_eq!(management_text(Some("k"), false, true, false), None);
        assert_eq!(management_text(Some("n"), false, false, true), None);
        assert_eq!(management_text(Some("v"), false, false, false), Some("v"));
        assert_eq!(management_text(Some("\u{7}"), false, false, false), None);
        assert_eq!(management_text(None, false, false, false), None);
    }

    /// A sink whose updates fail, to exercise the command error path.
    #[derive(Debug, Default)]
    struct UpdateFails {
        inner: MemSink,
    }

    impl TaskSink for UpdateFails {
        fn commit_insert(&mut self, task: &Task, event: &Event) -> Result<(), SinkError> {
            self.inner.commit_insert(task, event)
        }

        fn commit_update(&mut self, _task: &Task, _event: &Event) -> Result<(), SinkError> {
            Err(SinkError::Backend("injected update failure".into()))
        }

        fn commit_update_unhold(
            &mut self,
            _task: &Task,
            _held: Option<tally_core::HeldId>,
            _event: &Event,
        ) -> Result<(), SinkError> {
            Err(SinkError::Backend("injected update failure".into()))
        }

        fn commit_project(
            &mut self,
            project: &tally_core::Project,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_project(project, event)
        }

        fn commit_section(
            &mut self,
            section: &tally_core::Section,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_section(section, event)
        }

        fn commit_person(
            &mut self,
            person: &tally_core::Person,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_person(person, event)
        }

        fn delete_person(
            &mut self,
            id: tally_core::PersonId,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.delete_person(id, event)
        }

        fn commit_sections(
            &mut self,
            sections: &[tally_core::Section],
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_sections(sections, event)
        }

        fn delete_section(
            &mut self,
            id: tally_core::SectionId,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.delete_section(id, event)
        }

        fn commit_folders(
            &mut self,
            folders: &[tally_core::Folder],
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_folders(folders, event)
        }

        fn delete_folder(
            &mut self,
            id: tally_core::FolderId,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.delete_folder(id, event)
        }

        fn set_project_folder(
            &mut self,
            project: tally_core::ProjectId,
            folder: Option<tally_core::FolderId>,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.set_project_folder(project, folder, event)
        }

        fn set_icon(
            &mut self,
            target: tally_core::IconTarget,
            icon: Option<&str>,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.set_icon(target, icon, event)
        }

        fn set_setting(&mut self, key: &str, value: &str, event: &Event) -> Result<(), SinkError> {
            self.inner.set_setting(key, value, event)
        }

        fn commit_plan(
            &mut self,
            assignments: &[(TaskId, tally_core::BlockId, u16)],
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_plan(assignments, event)
        }

        fn commit_block(
            &mut self,
            block: &tally_core::Block,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_block(block, event)
        }

        fn delete_block(
            &mut self,
            id: tally_core::BlockId,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.delete_block(id, event)
        }

        fn commit_hold(
            &mut self,
            item: &tally_core::HeldItem,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_hold(item, event)
        }

        fn commit_held_resolution(
            &mut self,
            id: tally_core::HeldId,
            unplan: &[TaskId],
            assignments: &[(TaskId, tally_core::BlockId, u16)],
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner
                .commit_held_resolution(id, unplan, assignments, event)
        }

        fn push_undo(
            &mut self,
            entry: &tally_core::UndoEntry,
        ) -> Result<tally_core::UndoEntry, SinkError> {
            self.inner.push_undo(entry)
        }

        fn clear_redo(&mut self) -> Result<(), SinkError> {
            self.inner.clear_redo()
        }

        fn commit_undo(
            &mut self,
            entry: &tally_core::UndoEntry,
            event: &Event,
        ) -> Result<tally_core::UndoEntry, SinkError> {
            self.inner.commit_undo(entry, event)
        }

        fn apply_undo(
            &mut self,
            id: tally_core::UndoId,
            undone: bool,
            ops: &[tally_core::UndoOp],
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.apply_undo(id, undone, ops, event)
        }
    }

    #[test]
    fn enter_completes_the_selected_row_and_advances() {
        let mut vm = vm_with_two_tasks();
        vm.selected = vm.rows.first().copied();
        let action = vm.handle_key(ViewKey::Enter, &mut controller());
        assert!(matches!(action, Some(ViewAction::Complete(_))));
    }

    #[test]
    fn selection_stops_at_the_ends() {
        let mut vm = vm_with_two_tasks();
        vm.selected = vm.rows.first().copied();
        vm.handle_key(ViewKey::Up, &mut controller());
        assert_eq!(vm.selected, vm.rows.first().copied());
    }

    #[test]
    fn enter_persists_the_completion_and_selects_the_next_row() {
        let mut controller = controller();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        let first = vm.rows.first().copied().unwrap();
        let second = vm.rows.get(1).copied().unwrap();
        assert_eq!(vm.selected, Some(first));

        let action = vm.handle_key(ViewKey::Enter, &mut controller);

        assert_eq!(action, Some(ViewAction::Complete(first)));
        assert_eq!(vm.selected, Some(second));
        assert!(!vm.rows.contains(&first));
        assert_eq!(controller.get(first).unwrap().state, State::Done);
    }

    #[test]
    fn a_failed_completion_keeps_the_row_and_reports_the_error() {
        let tasks = vec![fixture_task(FIRST, "first"), fixture_task(SECOND, "second")];
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks,
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: tally_core::WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            UpdateFails::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        let first = vm.selected.unwrap();

        let action = vm.handle_key(ViewKey::Enter, &mut controller);

        assert_eq!(action, None);
        assert_eq!(
            vm.rows.len(),
            2,
            "the row stays because nothing was written"
        );
        assert_eq!(vm.selected, Some(first));
        assert!(vm.error().is_some());
    }

    #[test]
    fn refresh_builds_the_display_rows() {
        let controller = controller();
        let mut vm = TaskListViewModel::on_all();
        assert_eq!(vm.display_rows.len(), 0);

        vm.refresh(&controller, ts(100));

        let rows = vm.display_rows.as_slice();
        assert_eq!(rows.len(), 2);
        let first = rows.first().unwrap();
        assert_eq!(first.id, FIRST.parse().unwrap());
        assert_eq!(first.title, "first");
        assert_eq!(first.priority, "P4");
    }

    #[test]
    fn a_new_view_model_opens_on_today() {
        assert_eq!(TaskListViewModel::new().view_filter, ViewFilter::Today);
    }

    #[test]
    fn started_rows_lead_the_all_and_today_lists() {
        let day = date(2026, 11, 25);
        let mut plain = fixture_task(FIRST, "plain");
        plain.state = State::Active;
        plain.due_on = Some(day);
        let mut started = fixture_task(SECOND, "started");
        started.state = State::Active;
        started.started_at = Some(ts(20));
        started.due_on = Some(day);
        let mut inbox = fixture_task(THIRD, "inbox with a stamp");
        inbox.started_at = Some(ts(20));
        inbox.due_on = Some(day);
        let controller = controller_with(vec![plain, started, inbox], FixedClock::at(day));

        for filter in [ViewFilter::All, ViewFilter::Today] {
            let mut vm = TaskListViewModel::showing(filter);
            vm.refresh(&controller, ts(100));
            let flags: Vec<bool> = vm.display_rows.iter().map(|row| row.started).collect();
            assert_eq!(flags, [true, false, false], "{filter:?}");
            assert_eq!(vm.display_rows[0].id, SECOND.parse().unwrap(), "{filter:?}");
        }
    }

    #[test]
    fn overdue_rows_follow_started_rows() {
        let day = date(2026, 11, 25);
        let mut plain = fixture_task(FIRST, "plain");
        plain.priority = Priority::P1;
        let mut overdue = fixture_task(SECOND, "overdue");
        overdue.priority = Priority::P2;
        overdue.due_on = Some(date(2026, 11, 24));
        let mut started = fixture_task(THIRD, "started");
        started.priority = Priority::P3;
        started.state = State::Active;
        started.started_at = Some(ts(20));
        let mut due_today = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAZ", "due today");
        due_today.priority = Priority::P1;
        due_today.due_on = Some(day);
        let ids =
            [FIRST, SECOND, THIRD, "01ARZ3NDEKTSV4RRFFQ69G5FAZ"].map(|id| id.parse().unwrap());

        let all = controller_with(
            vec![
                plain.clone(),
                overdue.clone(),
                started.clone(),
                due_today.clone(),
            ],
            FixedClock::at(day),
        );
        let mut vm = TaskListViewModel::showing(ViewFilter::All);
        vm.refresh(&all, ts(100));
        // Started, then overdue, then the index order for the rest.
        assert_eq!(vm.rows, [ids[2], ids[1], ids[3], ids[0]], "All");

        let mut vm = TaskListViewModel::showing(ViewFilter::Today);
        vm.refresh(&all, ts(100));
        assert_eq!(vm.rows, [ids[2], ids[1], ids[3]], "Today");

        let project = Project::new("Work", ts(1)).unwrap();
        let project_id = project.id;
        let now_section = Section::new(project_id, "Now", 0).unwrap();
        let later = Section::new(project_id, "Later", 1).unwrap();
        for (task, section) in [
            (&mut plain, &now_section),
            (&mut overdue, &now_section),
            (&mut started, &now_section),
            (&mut due_today, &later),
        ] {
            task.assign_section(Some(section.id), Some(project_id), ts(11))
                .unwrap();
        }
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![plain, overdue, started, due_today],
                projects: vec![project],
                sections: vec![now_section, later],
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(day)),
        );
        let mut vm = TaskListViewModel::showing(ViewFilter::Project(project_id));
        vm.refresh(&controller, ts(100));
        assert_eq!(vm.rows, [ids[2], ids[1], ids[0], ids[3]], "project");
    }

    #[test]
    fn today_includes_started_undated_and_future_work_and_counts_it() {
        let day = date(2026, 11, 25);
        let mut due = fixture_task(FIRST, "due today");
        due.due_on = Some(day);
        let mut started_undated = fixture_task(SECOND, "started undated");
        started_undated.state = State::Active;
        started_undated.started_at = Some(ts(20));
        let mut started_later = fixture_task(THIRD, "started later");
        started_later.state = State::Active;
        started_later.started_at = Some(ts(20));
        started_later.due_on = Some(date(2026, 12, 30));
        let mut later = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAY", "later, not started");
        later.due_on = Some(date(2026, 12, 30));
        let undated = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAZ", "undated");
        let controller = controller_with(
            vec![due, started_undated, started_later, later, undated],
            FixedClock::at(day),
        );

        let mut vm = TaskListViewModel::showing(ViewFilter::Today);
        vm.refresh(&controller, ts(100));

        let titles: Vec<&str> = vm.display_rows.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(titles.len(), 3, "{titles:?}");
        assert!(titles.contains(&"started undated"));
        assert!(titles.contains(&"started later"));
        assert!(titles.contains(&"due today"));
        let badge = vm
            .sidebar
            .iter()
            .find(|item| item.kind == SidebarKind::Today)
            .unwrap()
            .count;
        assert_eq!(badge, 3, "the badge uses the same predicate as the rows");
    }

    #[test]
    fn rows_carry_the_due_label_and_tone_and_meta_omits_the_date() {
        let day = date(2026, 11, 25);
        let mut overdue = fixture_task(FIRST, "overdue");
        overdue.due_on = Some(date(2026, 11, 24));
        let mut today = fixture_task(SECOND, "today");
        today.due_on = Some(day);
        today.deadline_on = Some(date(2026, 11, 27));
        let mut later = fixture_task(THIRD, "later");
        later.due_on = Some(date(2026, 12, 12));
        later.deadline_on = Some(date(2026, 12, 20));
        let undated = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FAZ", "undated");

        let row = |task: &Task| {
            TaskListRow::from_task(task, Some("Work"), None, None, day, String::new())
        };
        let overdue = row(&overdue);
        assert_eq!(overdue.due_label, "From yesterday");
        assert_eq!(overdue.due_tone, DueTone::Overdue);
        assert_eq!(overdue.meta, "Work");
        let today = row(&today);
        assert_eq!(today.due_label, "Today");
        assert_eq!(today.due_tone, DueTone::Today);
        assert_eq!(today.meta, "by Fri · Work");
        let later = row(&later);
        assert_eq!(later.due_label, "12 Dec");
        assert_eq!(later.due_tone, DueTone::None);
        assert_eq!(later.meta, "by 20 Dec · Work");
        let undated = row(&undated);
        assert_eq!(undated.due_label, "");
        assert_eq!(undated.due_tone, DueTone::None);
        assert!(!undated.started);
    }

    #[test]
    fn meta_line_starts_with_the_deadline_then_the_project_without_a_priority() {
        let day = date(2026, 11, 25);
        let mut task = fixture_task(FIRST, "ship");
        task.priority = Priority::P2;
        task.deadline_on = Some(date(2026, 11, 27));
        let row = TaskListRow::from_task(&task, Some("Launch"), None, None, day, String::new());
        assert_eq!(row.meta, "by Fri · Launch");
        let row = TaskListRow::from_task(&task, None, None, None, day, String::new());
        assert_eq!(row.meta, "by Fri");
    }

    #[test]
    fn waiting_meta_says_to_chase_once_the_chase_date_has_passed() {
        let day = date(2026, 11, 25);
        let mut task = fixture_task(FIRST, "ask");
        task.state = State::Waiting;
        task.chase_on = Some(date(2026, 11, 24));
        let row =
            TaskListRow::from_task(&task, Some("Launch"), None, Some("Ana"), day, String::new());
        assert_eq!(row.meta, "Launch · → Ana · to chase");
        let row = TaskListRow::from_task(&task, None, None, Some("Ana"), day, String::new());
        assert_eq!(row.meta, "→ Ana · to chase", "no leading separator");
        task.chase_on = Some(day);
        let row = TaskListRow::from_task(&task, None, None, None, day, String::new());
        assert_eq!(row.meta, "chase today");
    }

    #[test]
    fn only_refresh_rebuilds_the_cached_display_rows() {
        let mut controller = controller();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        let cached = Rc::clone(&vm.display_rows);

        for key in [
            ViewKey::Down,
            ViewKey::Up,
            ViewKey::CmdK,
            ViewKey::Escape,
            ViewKey::Snooze,
        ] {
            vm.handle_key(key, &mut controller);
            assert!(
                Rc::ptr_eq(&vm.display_rows, &cached),
                "{key:?} rebuilt the display rows"
            );
        }
        vm.handle_key(ViewKey::Enter, &mut controller);
        assert!(
            Rc::ptr_eq(&vm.display_rows, &cached),
            "Enter rebuilt the display rows outside refresh"
        );

        vm.handle_key_in_mode(ViewKey::Enter, true, &mut controller);
        assert!(
            Rc::ptr_eq(&vm.display_rows, &cached),
            "search-mode Enter rebuilt the display rows"
        );

        vm.refresh(&controller, ts(100));
        assert!(
            !Rc::ptr_eq(&vm.display_rows, &cached),
            "refresh must replace the cache"
        );
    }

    #[test]
    fn enter_in_list_mode_completes_and_enter_in_search_mode_only_focuses_the_list() {
        let mut list_controller = controller();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&list_controller, now());
        let first = vm.selected.unwrap();

        let action = vm.handle_key_in_mode(ViewKey::Enter, false, &mut list_controller);

        assert_eq!(action, Some(ViewAction::Complete(first)));
        assert_eq!(list_controller.get(first).unwrap().state, State::Done);

        let mut search_controller = controller();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&search_controller, now());
        let selected = vm.selected;
        let rows = vm.rows.clone();

        let action = vm.handle_key_in_mode(ViewKey::Enter, true, &mut search_controller);

        assert_eq!(action, Some(ViewAction::FocusList));
        assert_eq!(
            search_controller.get(first).unwrap().state,
            State::Inbox,
            "Enter in search mode must not complete anything"
        );
        assert_eq!(vm.rows, rows);
        assert_eq!(vm.selected, selected);
    }

    #[test]
    fn escape_in_search_mode_clears_the_query() {
        let mut vm = vm_with_two_tasks();
        vm.query = "first".into();

        let action = vm.handle_key_in_mode(ViewKey::Escape, true, &mut controller());

        assert_eq!(action, Some(ViewAction::ClearSearch));
        assert_eq!(vm.query, "");
    }

    #[test]
    fn a_snoozed_task_leaves_the_list_after_refresh() {
        let mut controller = controller();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        let first = vm.selected.unwrap();
        let second = vm.rows.get(1).copied().unwrap();
        let until = ts_within(date(2026, 11, 26), 9, 0);
        controller
            .dispatch(Command::Snooze { id: first, until })
            .unwrap();

        vm.refresh(&controller, ts(100));

        assert!(!vm.rows.contains(&first));
        assert_eq!(vm.selected, Some(second));
    }

    #[test]
    fn down_and_up_move_one_row_and_clamp_at_the_ends() {
        let mut vm = vm_with_two_tasks();
        let first = vm.rows.first().copied().unwrap();
        let second = vm.rows.get(1).copied().unwrap();
        assert_eq!(vm.selected, Some(first), "the first row starts selected");

        vm.handle_key(ViewKey::Down, &mut controller());
        assert_eq!(vm.selected, Some(second));

        vm.handle_key(ViewKey::Down, &mut controller());
        assert_eq!(vm.selected, Some(second), "down stops at the last row");

        vm.handle_key(ViewKey::Up, &mut controller());
        assert_eq!(vm.selected, Some(first));
    }

    #[test]
    fn refresh_keeps_the_selected_task_when_it_is_still_visible() {
        let controller = controller();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        let second = vm.rows.get(1).copied().unwrap();
        vm.selected = Some(second);

        vm.refresh(&controller, ts(100));

        assert_eq!(vm.selected, Some(second));
    }

    #[test]
    fn refresh_selects_the_row_that_took_the_removed_row_s_place() {
        let mut controller = controller();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        let first = vm.rows.first().copied().unwrap();
        let second = vm.rows.get(1).copied().unwrap();
        controller
            .dispatch(tally_core::Command::Complete(first))
            .unwrap();

        vm.refresh(&controller, ts(100));

        assert_eq!(vm.rows, vec![second]);
        assert_eq!(vm.selected, Some(second));
    }

    #[test]
    fn refresh_clamps_the_selection_when_the_last_row_disappears() {
        let mut controller = controller();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        let first = vm.rows.first().copied().unwrap();
        let second = vm.rows.get(1).copied().unwrap();
        vm.selected = Some(second);
        controller
            .dispatch(tally_core::Command::Complete(second))
            .unwrap();

        vm.refresh(&controller, ts(100));

        assert_eq!(vm.rows, vec![first]);
        assert_eq!(vm.selected, Some(first));
    }

    #[test]
    fn refresh_of_an_empty_list_clears_the_selection() {
        let empty = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        let mut vm = TaskListViewModel::on_all();

        vm.refresh(&empty, now());

        assert_eq!(vm.rows.len(), 0);
        assert_eq!(vm.selected, None);
        assert_eq!(vm.handle_key(ViewKey::Enter, &mut controller()), None);
    }

    #[test]
    fn refresh_uses_the_query_to_filter_rows() {
        let controller = controller();
        let mut vm = TaskListViewModel::on_all();
        vm.query = "second".into();

        vm.refresh(&controller, ts(100));

        assert_eq!(vm.rows, vec![SECOND.parse().unwrap()]);
    }

    #[test]
    fn refresh_hides_completed_tasks() {
        let mut controller = controller();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        let first = vm.rows.first().copied().unwrap();
        controller
            .dispatch(tally_core::Command::Complete(first))
            .unwrap();

        vm.refresh(&controller, ts(100));

        assert!(!vm.rows.contains(&first));
    }

    #[test]
    fn refresh_hides_tasks_snoozed_into_the_future() {
        let mut snoozed = fixture_task(SECOND, "later");
        snoozed
            .snooze(ts(10), ts_within(date(2026, 11, 26), 9, 0))
            .unwrap();
        let controller = controller_with(
            vec![fixture_task(FIRST, "first"), snoozed],
            FixedClock::at(date(2026, 11, 25)),
        );
        let mut vm = TaskListViewModel::on_all();

        vm.refresh(&controller, ts(100));

        assert_eq!(vm.rows, vec![FIRST.parse().unwrap()]);
    }

    #[test]
    fn cmd_k_asks_the_view_to_focus_search_without_changing_the_query() {
        let mut vm = vm_with_two_tasks();
        vm.query = "keep".into();

        let action = vm.handle_key(ViewKey::CmdK, &mut controller());

        assert_eq!(action, Some(ViewAction::FocusSearch));
        assert_eq!(vm.query, "keep");
    }

    #[test]
    fn snooze_asks_the_view_to_snooze_the_selected_row_and_keeps_it_selected() {
        let mut vm = vm_with_two_tasks();
        let selected = vm.selected.unwrap();

        let action = vm.handle_key(ViewKey::Snooze, &mut controller());

        assert_eq!(action, Some(ViewAction::Snooze(selected)));
        assert_eq!(vm.selected, Some(selected));
        assert_eq!(vm.rows.len(), 2, "the view model does not dispatch snooze");
    }

    fn snoozed_fixture(id: &str, title: &str, until: Timestamp) -> Task {
        let mut task = fixture_task(id, title);
        task.state = State::Active;
        task.snooze_until = Some(until);
        task
    }

    fn monday_nine() -> Timestamp {
        ts_within(date(2026, 11, 30), 9, 0)
    }

    fn snoozed_controller() -> Controller<MemSink> {
        controller_with(
            vec![
                snoozed_fixture(FIRST, "napping", monday_nine()),
                {
                    let mut task = fixture_task(SECOND, "awake");
                    task.state = State::Active;
                    task
                },
                {
                    let mut task = fixture_task(THIRD, "started");
                    task.state = State::Active;
                    task.started_at = Some(ts(20));
                    task
                },
            ],
            FixedClock::at(date(2026, 11, 25)),
        )
    }

    #[test]
    fn show_snoozed_lists_snoozed_rows_last_with_a_label() {
        let controller = snoozed_controller();
        let now = controller.now();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, now);
        let awake_order = vm.rows.clone();
        assert_eq!(awake_order.len(), 2);
        assert_eq!(vm.snoozed_count, 1);

        vm.set_show_snoozed(true);
        vm.refresh(&controller, now);
        let napping: TaskId = FIRST.parse().unwrap();
        assert_eq!(vm.rows.len(), 3);
        assert_eq!(vm.rows[..2], awake_order[..], "awake order is unchanged");
        assert_eq!(vm.rows[2], napping);
        assert_eq!(vm.display_rows[2].snoozed_label, "snoozed until Mon 09:00");
        assert!(
            vm.display_rows[..2]
                .iter()
                .all(|r| r.snoozed_label.is_empty())
        );
        assert_eq!(vm.snoozed_count, 1);

        vm.set_show_snoozed(false);
        vm.refresh(&controller, now);
        assert_eq!(vm.rows, awake_order);
        assert_eq!(vm.snoozed_count, 1);
    }

    /// An active copy repeating every three days, due on 2026-12-11.
    fn upcoming_fixture(id: &str, title: &str) -> Task {
        let mut task = fixture_task(id, title);
        task.state = State::Active;
        task.due_on = Some(date(2026, 12, 11));
        task.recurrence = Some(tally_core::Recurrence::EveryDays(3));
        task.recur_anchor = task.due_on;
        task.series_id = Some(task.id);
        task
    }

    #[test]
    fn snoozed_count_includes_upcoming_copies() {
        let mut later = fixture_task(SECOND, "file the taxes");
        later.state = State::Active;
        later.due_on = Some(date(2026, 12, 11));
        let controller = controller_with(
            vec![upcoming_fixture(FIRST, "water the plants"), later],
            FixedClock::at(date(2026, 12, 8)),
        );
        let now = controller.now();
        let upcoming: TaskId = FIRST.parse().unwrap();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, now);
        assert_eq!(
            vm.rows,
            [SECOND.parse::<TaskId>().unwrap()],
            "a plain task due later stays visible; the upcoming copy is hidden"
        );
        assert_eq!(vm.snoozed_count, 1);
        assert_eq!(
            badge(&vm, SidebarKind::All),
            1,
            "the sidebar counts what the list shows"
        );

        vm.set_show_snoozed(true);
        vm.refresh(&controller, now);
        assert_eq!(vm.rows.len(), 2);
        assert_eq!(vm.rows[1], upcoming, "upcoming rows sort last");
        let expected = format!(
            "next on {}",
            crate::i18n::long_date(crate::i18n::Lang::En, date(2026, 12, 11))
        );
        assert_eq!(expected, "next on Friday, 11 December");
        assert_eq!(vm.display_rows[1].snoozed_label, expected);
        assert_eq!(vm.display_rows[0].snoozed_label, "");
        assert_eq!(vm.snoozed_count, 1);
    }

    #[test]
    fn upcoming_label_names_the_preferred_block() {
        let mut copy = upcoming_fixture(FIRST, "water the plants");
        copy.pref_block = Some(tally_core::PreferredBlock {
            start_min: 9 * 60,
            kind: BlockKind::Admin,
        });
        let controller = controller_with(vec![copy], FixedClock::at(date(2026, 12, 8)));
        let mut vm = TaskListViewModel::on_all();
        vm.set_show_snoozed(true);
        vm.refresh(&controller, controller.now());
        assert_eq!(
            vm.display_rows[0].snoozed_label,
            "next on Friday, 11 December · 09:00 Admin"
        );
    }

    /// An active copy repeating every three days, due and anchored on `due`.
    fn recurring_due(id: &str, title: &str, due: LocalDate) -> Task {
        let mut task = upcoming_fixture(id, title);
        task.due_on = Some(due);
        task.recur_anchor = Some(due);
        task
    }

    #[test]
    fn list_row_shows_repeat_label() {
        let day = date(2026, 12, 8);
        let copy = recurring_due(FIRST, "water the plants", day);
        let row = TaskListRow::from_task(&copy, Some("Home"), None, None, day, String::new());
        assert_eq!(row.repeat_label, "every 3 days");
    }

    #[test]
    fn a_plain_row_is_unchanged_by_repeat_labels() {
        let day = date(2026, 12, 8);
        let mut plain = fixture_task(FIRST, "water the plants");
        plain.state = State::Active;
        plain.due_on = Some(day);
        plain.deadline_on = Some(date(2026, 12, 10));
        let row = TaskListRow::from_task(&plain, Some("Home"), None, None, day, String::new());
        assert_eq!(row.repeat_label, "");
        assert_eq!(row.meta, "by Thu · Home");
        assert_eq!(row.due_label, "Today");
        assert_eq!(row.snoozed_label, "");
        let mut copy = plain;
        copy.recurrence = Some(tally_core::Recurrence::EveryDays(3));
        copy.recur_anchor = Some(day);
        copy.series_id = Some(copy.id);
        let repeating = TaskListRow::from_task(&copy, Some("Home"), None, None, day, String::new());
        assert_eq!(repeating.meta, row.meta, "the rule has its own field");
        assert_eq!(repeating.due_label, row.due_label);
    }

    fn list_over(task: Task) -> (Controller<MemSink>, TaskListViewModel) {
        let controller = controller_with(vec![task], FixedClock::at(date(2026, 12, 8)));
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, controller.now());
        (controller, vm)
    }

    #[test]
    fn completing_recurring_row_sets_next_on_notice() {
        let (mut controller, mut vm) =
            list_over(recurring_due(FIRST, "water the plants", date(2026, 12, 8)));
        assert_eq!(vm.selected, Some(FIRST.parse().unwrap()));
        let action = vm.handle_key(ViewKey::Enter, &mut controller);
        assert_eq!(action, Some(ViewAction::Complete(FIRST.parse().unwrap())));
        assert_eq!(vm.error(), None);
        assert_eq!(
            vm.take_notice().as_deref(),
            Some("Completed “water the plants” · next on Friday, 11 December")
        );
        assert_eq!(vm.take_notice(), None, "taken once");
    }

    #[test]
    fn completing_a_late_recurring_row_says_dates_were_skipped() {
        let (mut controller, mut vm) =
            list_over(recurring_due(FIRST, "water the plants", date(2026, 12, 1)));
        vm.handle_key(ViewKey::Enter, &mut controller);
        assert_eq!(
            vm.take_notice().as_deref(),
            Some(
                "Completed “water the plants” · next on Thursday, 10 December \
                 (skipped dates already passed)"
            )
        );
    }

    #[test]
    fn dropping_a_recurring_row_sets_next_on_notice() {
        let (mut controller, mut vm) =
            list_over(recurring_due(FIRST, "water the plants", date(2026, 12, 8)));
        let action = vm.handle_key(ViewKey::Drop, &mut controller);
        assert_eq!(action, Some(ViewAction::Drop(FIRST.parse().unwrap())));
        assert_eq!(
            vm.take_notice().as_deref(),
            Some("Dropped “water the plants” · next on Friday, 11 December")
        );
    }

    #[test]
    fn completing_or_dropping_a_plain_row_sets_no_notice() {
        let mut plain = fixture_task(FIRST, "file the taxes");
        plain.state = State::Active;
        plain.due_on = Some(date(2026, 12, 8));
        let mut other = plain.clone();
        other.id = SECOND.parse().unwrap();
        let mut controller = controller_with(vec![plain, other], FixedClock::at(date(2026, 12, 8)));
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, controller.now());
        assert!(vm.handle_key(ViewKey::Enter, &mut controller).is_some());
        assert_eq!(vm.take_notice(), None);
        assert!(vm.handle_key(ViewKey::Drop, &mut controller).is_some());
        assert_eq!(vm.take_notice(), None);
    }

    #[test]
    fn snooze_key_on_an_upcoming_copy_asks_to_snooze_it() {
        let mut controller = controller_with(
            vec![upcoming_fixture(FIRST, "water the plants")],
            FixedClock::at(date(2026, 12, 8)),
        );
        let mut vm = TaskListViewModel::on_all();
        vm.set_show_snoozed(true);
        vm.refresh(&controller, controller.now());
        let upcoming: TaskId = FIRST.parse().unwrap();
        vm.selected = Some(upcoming);
        assert_eq!(
            vm.handle_key(ViewKey::Snooze, &mut controller),
            Some(ViewAction::Snooze(upcoming)),
            "there is no snooze to wake"
        );
    }

    #[test]
    fn snooze_key_on_an_upcoming_copy_with_an_elapsed_snooze_asks_to_snooze_it() {
        let mut copy = upcoming_fixture(FIRST, "water the plants");
        copy.snooze_until = Some(FixedClock::at(date(2026, 12, 1)).now);
        let mut controller = controller_with(vec![copy], FixedClock::at(date(2026, 12, 8)));
        let mut vm = TaskListViewModel::on_all();
        vm.set_show_snoozed(true);
        vm.refresh(&controller, controller.now());
        let upcoming: TaskId = FIRST.parse().unwrap();
        vm.selected = Some(upcoming);
        assert_eq!(
            vm.handle_key(ViewKey::Snooze, &mut controller),
            Some(ViewAction::Snooze(upcoming)),
            "an elapsed snooze is nothing to wake"
        );
        assert_eq!(vm.error, None);
    }

    #[test]
    fn snooze_key_on_an_upcoming_copy_whose_snooze_ends_now_asks_to_snooze_it() {
        let mut copy = upcoming_fixture(FIRST, "water the plants");
        let clock = FixedClock::at(date(2026, 12, 8));
        copy.snooze_until = Some(clock.now);
        let mut controller = controller_with(vec![copy], clock);
        let mut vm = TaskListViewModel::on_all();
        vm.set_show_snoozed(true);
        vm.refresh(&controller, controller.now());
        let upcoming: TaskId = FIRST.parse().unwrap();
        vm.selected = Some(upcoming);
        assert_eq!(
            vm.handle_key(ViewKey::Snooze, &mut controller),
            Some(ViewAction::Snooze(upcoming)),
            "a snooze ending now has elapsed"
        );
    }

    #[test]
    fn snoozed_count_computed_when_toggle_off() {
        let controller = snoozed_controller();
        let now = controller.now();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, now);
        assert_eq!(vm.rows.len(), 2, "the snoozed row stays hidden");
        assert_eq!(
            vm.snoozed_count, 1,
            "but it is counted, so the header can say so"
        );

        vm.set_show_snoozed(true);
        vm.refresh(&controller, now);
        assert_eq!(
            vm.snoozed_count, 1,
            "showing them does not change the count"
        );

        // Inbox and Waiting never list snoozed work, so they never count it.
        let mut inbox = TaskListViewModel::showing(ViewFilter::Inbox);
        inbox.refresh(&controller, now);
        assert_eq!(inbox.snoozed_count, 0);
    }

    #[test]
    fn today_shows_a_snoozed_task_only_if_it_would_qualify_awake() {
        let day = date(2026, 11, 25);
        let mut due = snoozed_fixture(FIRST, "due today", monday_nine());
        due.due_on = Some(day);
        let undated = snoozed_fixture(SECOND, "undated", monday_nine());
        let mut future = snoozed_fixture(THIRD, "due later", monday_nine());
        future.due_on = Some(date(2026, 12, 20));
        let controller = controller_with(vec![due, undated, future], FixedClock::at(day));
        let mut vm = TaskListViewModel::showing(ViewFilter::Today);
        vm.set_show_snoozed(true);
        vm.refresh(&controller, controller.now());

        assert_eq!(vm.rows, [FIRST.parse::<TaskId>().unwrap()]);
        assert_eq!(vm.snoozed_count, 1);
    }

    #[test]
    fn snooze_key_wakes_a_snoozed_row() {
        let mut controller = snoozed_controller();
        let mut vm = TaskListViewModel::on_all();
        vm.set_show_snoozed(true);
        vm.refresh(&controller, controller.now());
        let napping: TaskId = FIRST.parse().unwrap();
        vm.selected = Some(napping);

        assert_eq!(vm.handle_key(ViewKey::Snooze, &mut controller), None);

        assert_eq!(controller.get(napping).unwrap().snooze_until, None);
        assert_eq!(vm.snoozed_count, 0);
        assert!(vm.display_rows.iter().all(|r| r.snoozed_label.is_empty()));
        assert_eq!(vm.selected, Some(napping));

        // An awake started row still hands `s` to the caller, whose dispatch
        // refuses it (R17).
        let started: TaskId = THIRD.parse().unwrap();
        vm.selected = Some(started);
        assert_eq!(
            vm.handle_key(ViewKey::Snooze, &mut controller),
            Some(ViewAction::Snooze(started))
        );
        assert_eq!(
            controller.dispatch(Command::SnoozeTomorrow(started)),
            Err(DomainError::SnoozeStarted)
        );
    }

    #[test]
    fn turning_show_snoozed_off_moves_the_selection_to_a_visible_row() {
        let controller = snoozed_controller();
        let now = controller.now();
        let mut vm = TaskListViewModel::on_all();
        vm.set_show_snoozed(true);
        vm.refresh(&controller, now);
        let napping: TaskId = FIRST.parse().unwrap();
        vm.selected = Some(napping);

        vm.set_show_snoozed(false);
        vm.refresh(&controller, now);

        let selected = vm.selected.expect("a row is selected");
        assert_ne!(selected, napping);
        assert!(vm.rows.contains(&selected));
    }

    #[test]
    fn an_expired_snooze_becomes_a_plain_row_on_rebuild() {
        let day = date(2026, 11, 25);
        let until = ts_within(day, 12, 0);
        let controller = controller_with(
            vec![snoozed_fixture(FIRST, "napping", until)],
            FixedClock::at(day),
        );
        let mut vm = TaskListViewModel::on_all();
        vm.set_show_snoozed(true);
        vm.refresh(&controller, ts_within(day, 11, 0));
        assert_eq!(vm.snoozed_count, 1);
        assert_eq!(vm.next_wake, Some(until), "the expiry schedules a rebuild");

        vm.refresh(&controller, ts_within(day, 12, 30));
        assert_eq!(vm.snoozed_count, 0);
        assert_eq!(vm.rows.len(), 1);
        assert_eq!(vm.display_rows[0].snoozed_label, "");
    }

    #[test]
    fn a_new_query_rebuilds_the_rows_and_keeps_the_sidebar() {
        let day = date(2026, 11, 25);
        let controller = controller_with(
            vec![
                fixture_task(FIRST, "buy milk"),
                snoozed_fixture(SECOND, "buy bread", ts_within(day, 12, 0)),
            ],
            FixedClock::at(day),
        );
        let now = ts_within(day, 11, 0);
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, now);
        let sidebar = Rc::clone(&vm.sidebar);
        let rows = Rc::clone(&vm.display_rows);

        vm.query = "milk".to_owned();
        vm.refresh_for_query(&controller, now);
        assert!(!Rc::ptr_eq(&vm.display_rows, &rows), "the rows refilter");
        assert!(Rc::ptr_eq(&vm.sidebar, &sidebar), "the sidebar is kept");
        assert_eq!(vm.rows, vec![FIRST.parse::<TaskId>().unwrap()]);
        assert_eq!(vm.snoozed_count, 0, "the snoozed count follows the query");

        vm.query = "bread".to_owned();
        vm.refresh_for_query(&controller, now);
        assert_eq!(vm.rows, Vec::<TaskId>::new());
        assert_eq!(vm.snoozed_count, 1);
        assert!(Rc::ptr_eq(&vm.sidebar, &sidebar));
    }

    #[test]
    fn a_new_query_after_a_snooze_expired_rebuilds_the_sidebar_too() {
        let day = date(2026, 11, 25);
        let until = ts_within(day, 12, 0);
        let controller = controller_with(
            vec![
                fixture_task(FIRST, "buy milk"),
                snoozed_fixture(SECOND, "buy bread", until),
            ],
            FixedClock::at(day),
        );
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts_within(day, 11, 0));
        let all = |vm: &TaskListViewModel| {
            vm.sidebar
                .iter()
                .find(|item| item.kind == SidebarKind::All)
                .map(|item| item.count)
        };
        assert_eq!(all(&vm), Some(1));

        vm.query = "buy".to_owned();
        vm.refresh_for_query(&controller, ts_within(day, 12, 30));
        assert_eq!(vm.rows.len(), 2, "the woken task is listed");
        assert_eq!(all(&vm), Some(2), "and counted");
        assert_eq!(vm.next_wake, None);
    }

    #[test]
    fn the_wake_covers_snoozes_outside_the_current_view() {
        let day = date(2026, 11, 25);
        let until = ts_within(day, 12, 0);
        let mut inbox = fixture_task(FIRST, "triage me");
        inbox.state = State::Inbox;
        let controller = controller_with(
            vec![inbox, snoozed_fixture(SECOND, "napping", until)],
            FixedClock::at(day),
        );
        let mut vm = TaskListViewModel::showing(ViewFilter::Inbox);
        vm.query = "triage".to_owned();
        vm.refresh(&controller, ts_within(day, 11, 0));
        assert_eq!(
            vm.next_wake,
            Some(until),
            "an active snooze expiring changes the sidebar counts"
        );
    }

    #[test]
    fn escape_clears_the_query_and_asks_the_view_to_clear_search() {
        let mut vm = vm_with_two_tasks();
        vm.query = "first".into();

        let action = vm.handle_key(ViewKey::Escape, &mut controller());

        assert_eq!(action, Some(ViewAction::ClearSearch));
        assert_eq!(vm.query, "");
    }

    #[test]
    fn refreshing_after_clearing_the_search_brings_every_row_back() {
        let mut controller = controller();
        let mut vm = TaskListViewModel::on_all();
        vm.query = "second".into();
        vm.refresh(&controller, ts(100));
        assert_eq!(vm.rows.len(), 1);

        vm.handle_key(ViewKey::Escape, &mut controller);
        vm.refresh(&controller, ts(100));

        assert_eq!(vm.rows.len(), 2);
    }

    #[test]
    fn typed_characters_append_to_the_query_and_backspace_removes_one() {
        let mut vm = TaskListViewModel::on_all();
        vm.type_char('a');
        vm.type_char('b');

        assert_eq!(vm.query, "ab");

        vm.backspace();

        assert_eq!(vm.query, "a");
    }

    #[test]
    fn backspace_on_an_empty_query_is_a_no_op() {
        let mut vm = TaskListViewModel::on_all();
        vm.backspace();
        assert_eq!(vm.query, "");
    }

    // Triage screen.

    fn triage_with<S: TaskSink>(controller: &Controller<S>) -> TriageViewModel {
        let mut triage = TriageViewModel::new();
        triage.refresh(controller);
        triage
    }

    fn triage_project_controller(projects: Vec<Project>) -> Controller<MemSink> {
        Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![fixture_task(FIRST, "first")],
                projects,
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        )
    }

    fn triage_person_controller(persons: Vec<Person>) -> Controller<MemSink> {
        Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![fixture_task(FIRST, "first"), fixture_task(SECOND, "second")],
                projects: Vec::new(),
                sections: Vec::new(),
                persons,
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        )
    }

    #[test]
    fn accept_advances_to_the_next_inbox_task() {
        let mut controller = controller();
        let mut triage = triage_with(&controller);
        let first = triage.current.unwrap();
        assert_eq!(first, FIRST.parse().unwrap());

        let action = triage.handle(TriageKey::Accept, &mut controller);

        assert_eq!(action, Some(TriageAction::Changed));
        assert_eq!(controller.get(first).unwrap().state, State::Active);
        assert_ne!(triage.current, Some(first));
        assert_eq!(triage.current, Some(SECOND.parse().unwrap()));
        assert_eq!(triage.remaining, 1);
    }

    #[test]
    fn drop_advances_without_accepting() {
        let mut controller = controller();
        let mut triage = triage_with(&controller);
        let first = triage.current.unwrap();

        let action = triage.handle(TriageKey::Drop, &mut controller);

        assert_eq!(action, Some(TriageAction::Changed));
        let dropped = controller.get(first).unwrap();
        assert_eq!(dropped.state, State::Dropped);
        assert_eq!(triage.current, Some(SECOND.parse().unwrap()));
        assert_eq!(triage.remaining, 1);
    }

    #[test]
    fn dropping_a_recurring_task_leaves_the_next_on_notice() {
        let mut controller = controller();
        let mut triage = triage_with(&controller);
        let first = triage.current.unwrap();
        controller
            .dispatch(Command::SetRecurrence {
                id: first,
                rule: Some(tally_core::Recurrence::EveryDays(3)),
                block: None,
            })
            .unwrap();
        assert_eq!(triage.take_notice(), None);

        triage.handle(TriageKey::Drop, &mut controller);

        let notice = triage.take_notice().unwrap();
        assert!(notice.starts_with("Dropped “"), "{notice}");
        assert!(notice.contains(" · next on "), "{notice}");
        assert_eq!(triage.take_notice(), None, "taken once");

        triage.handle(TriageKey::Drop, &mut controller);
        assert_eq!(triage.take_notice(), None, "a plain drop says nothing");
    }

    #[test]
    fn picker_routes_printable_shortcut_letters_to_the_filter() {
        let personal = Project::new("Personal", ts(1)).unwrap();
        let work = Project::new("Work", ts(2)).unwrap();
        let mut controller = triage_project_controller(vec![work, personal]);
        let mut triage = triage_with(&controller);
        assert_eq!(
            triage.handle(TriageKey::Project, &mut controller),
            Some(TriageAction::Changed)
        );

        // `p`, `s`, and `n` are triage shortcuts with no picker, but they are
        // ordinary filter text while the project picker is open.
        assert_eq!(
            route_triage_key("p", Some("p"), false),
            TriageInput::Command(TriageKey::Project)
        );
        let mut typed = String::new();
        for ch in "personal".chars() {
            let key = ch.to_string();
            let key_char = ch.to_string();
            match route_triage_key(&key, Some(&key_char), true) {
                TriageInput::Text(text) => {
                    typed.push_str(text);
                    for typed_char in text.chars() {
                        triage.type_char(typed_char);
                    }
                }
                other => panic!("expected picker text for {ch:?}, got {other:?}"),
            }
        }

        assert_eq!(typed, "personal");
        let names: Vec<&str> = triage
            .project_matches(&controller)
            .iter()
            .map(|project| project.name.as_str())
            .collect();
        assert_eq!(names, ["Personal"]);
    }

    #[test]
    fn picker_filters_projects_case_insensitively() {
        let work = Project::new("Work", ts(1)).unwrap();
        let home = Project::new("Home", ts(2)).unwrap();
        let work_id = work.id;
        let mut controller = triage_project_controller(vec![work, home]);
        let mut triage = triage_with(&controller);
        assert_eq!(
            triage.handle(TriageKey::Project, &mut controller),
            Some(TriageAction::Changed)
        );
        assert!(matches!(triage.picker, Some(Picker::Project { .. })));

        triage.type_char('w');
        triage.type_char('o');
        let names: Vec<&str> = triage
            .project_matches(&controller)
            .iter()
            .map(|project| project.name.as_str())
            .collect();
        assert_eq!(names, ["Work"]);

        let action = triage.handle(TriageKey::Accept, &mut controller);

        assert_eq!(action, Some(TriageAction::Changed));
        assert!(triage.picker.is_none());
        let task = controller.get(FIRST.parse().unwrap()).unwrap();
        assert_eq!(task.project_id, Some(work_id));
        assert_eq!(
            task.state,
            State::Inbox,
            "Enter in the picker must not accept the task"
        );
        assert_eq!(triage.remaining, 1);
    }

    #[test]
    fn picker_down_selects_the_next_match_and_enter_assigns_it() {
        let work = Project::new("Work", ts(1)).unwrap();
        let workshop = Project::new("Workshop", ts(2)).unwrap();
        let workshop_id = workshop.id;
        let mut controller = triage_project_controller(vec![work, workshop]);
        let mut triage = triage_with(&controller);
        triage.handle(TriageKey::Project, &mut controller);
        for ch in "work".chars() {
            triage.type_char(ch);
        }
        assert_eq!(
            triage.project_matches(&controller).len(),
            2,
            "both names contain the query"
        );
        assert_eq!(triage.picker.as_ref().unwrap().selected(), 0);

        assert_eq!(
            triage.handle(TriageKey::PickerDown, &mut controller),
            Some(TriageAction::Changed)
        );
        assert_eq!(triage.picker.as_ref().unwrap().selected(), 1);

        assert_eq!(
            triage.handle(TriageKey::Accept, &mut controller),
            Some(TriageAction::Changed)
        );
        assert!(triage.picker.is_none());
        assert_eq!(
            controller.get(FIRST.parse().unwrap()).unwrap().project_id,
            Some(workshop_id)
        );
    }

    #[test]
    fn picker_up_at_the_top_stays_on_the_first_match() {
        let work = Project::new("Work", ts(1)).unwrap();
        let workshop = Project::new("Workshop", ts(2)).unwrap();
        let mut controller = triage_project_controller(vec![work, workshop]);
        let mut triage = triage_with(&controller);
        triage.handle(TriageKey::Project, &mut controller);
        for ch in "work".chars() {
            triage.type_char(ch);
        }

        assert_eq!(
            triage.handle(TriageKey::PickerUp, &mut controller),
            Some(TriageAction::Changed)
        );
        assert_eq!(triage.picker.as_ref().unwrap().selected(), 0);

        triage.handle(TriageKey::PickerDown, &mut controller);
        triage.handle(TriageKey::PickerDown, &mut controller);
        assert_eq!(
            triage.picker.as_ref().unwrap().selected(),
            1,
            "down stops at the last match"
        );

        triage.handle(TriageKey::PickerUp, &mut controller);
        assert_eq!(triage.picker.as_ref().unwrap().selected(), 0);
    }

    #[test]
    fn changing_the_picker_query_resets_the_highlight() {
        let work = Project::new("Work", ts(1)).unwrap();
        let workshop = Project::new("Workshop", ts(2)).unwrap();
        let mut controller = triage_project_controller(vec![work, workshop]);
        let mut triage = triage_with(&controller);
        triage.handle(TriageKey::Project, &mut controller);
        for ch in "work".chars() {
            triage.type_char(ch);
        }
        triage.handle(TriageKey::PickerDown, &mut controller);
        assert_eq!(triage.picker.as_ref().unwrap().selected(), 1);

        triage.type_char('s');

        assert_eq!(
            triage.picker.as_ref().unwrap().selected(),
            0,
            "a longer query restarts at the first match"
        );
        triage.backspace();
        assert_eq!(
            triage.picker.as_ref().unwrap().selected(),
            0,
            "backspace also restarts at the first match"
        );
    }

    #[test]
    fn escape_cancels_a_picker_without_assigning() {
        let work = Project::new("Work", ts(1)).unwrap();
        let home = Project::new("Home", ts(2)).unwrap();
        let mut controller = triage_project_controller(vec![work, home]);
        let mut triage = triage_with(&controller);
        triage.handle(TriageKey::Project, &mut controller);
        triage.handle(TriageKey::PickerDown, &mut controller);

        assert_eq!(
            triage.handle(TriageKey::Escape, &mut controller),
            Some(TriageAction::Changed)
        );

        assert!(triage.picker.is_none());
        assert_eq!(
            controller.get(FIRST.parse().unwrap()).unwrap().project_id,
            None,
            "Esc must not assign the highlighted project"
        );
    }

    #[test]
    fn section_picker_down_selects_the_next_section() {
        let work = Project::new("Work", ts(1)).unwrap();
        let work_id = work.id;
        let ops = Section::new(work_id, "Ops", 0).unwrap();
        let admin = Section::new(work_id, "Admin", 1).unwrap();
        let admin_id = admin.id;
        let mut task = fixture_task(FIRST, "first");
        task.project_id = Some(work_id);
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![task],
                projects: vec![work],
                sections: vec![ops, admin],
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        let mut triage = triage_with(&controller);
        triage.handle(TriageKey::Section, &mut controller);

        triage.handle(TriageKey::PickerDown, &mut controller);
        triage.handle(TriageKey::Accept, &mut controller);

        assert_eq!(
            controller.get(FIRST.parse().unwrap()).unwrap().section_id,
            Some(admin_id)
        );
    }

    #[test]
    fn picker_navigation_is_ignored_without_a_picker() {
        let mut controller = controller();
        let mut triage = triage_with(&controller);
        let first = triage.current.unwrap();

        assert_eq!(triage.handle(TriageKey::PickerDown, &mut controller), None);
        assert_eq!(triage.handle(TriageKey::PickerUp, &mut controller), None);
        assert!(triage.picker.is_none());
        assert_eq!(triage.current, Some(first));
    }

    #[test]
    fn project_picker_omits_archived_projects() {
        let live = Project::new("Live", ts(1)).unwrap();
        let mut archived = Project::new("Archive", ts(2)).unwrap();
        archived.archive(ts(3));
        let mut controller = triage_project_controller(vec![live, archived]);
        let mut triage = triage_with(&controller);

        triage.handle(TriageKey::Project, &mut controller);

        let names: Vec<&str> = triage
            .project_matches(&controller)
            .iter()
            .map(|project| project.name.as_str())
            .collect();
        assert_eq!(names, ["Live"]);
    }

    #[test]
    fn escape_closes_the_picker_then_leaves_triage() {
        let mut controller = controller();
        let mut triage = triage_with(&controller);
        let first = triage.current.unwrap();
        triage.handle(TriageKey::Project, &mut controller);
        assert!(triage.picker.is_some());

        assert_eq!(
            triage.handle(TriageKey::Escape, &mut controller),
            Some(TriageAction::Changed)
        );
        assert!(triage.picker.is_none());
        assert_eq!(triage.current, Some(first));

        assert_eq!(
            triage.handle(TriageKey::Escape, &mut controller),
            Some(TriageAction::Exit)
        );
    }

    #[test]
    fn section_picker_without_a_project_asks_for_a_project_first() {
        let mut controller = controller();
        let mut triage = triage_with(&controller);

        let action = triage.handle(TriageKey::Section, &mut controller);

        assert_eq!(action, None);
        assert!(triage.picker.is_none());
        assert_eq!(
            triage.error(),
            Some("Pick a project first, then press return.")
        );
    }

    #[test]
    fn section_picker_lists_only_the_current_project_s_sections() {
        let work = Project::new("Work", ts(1)).unwrap();
        let other = Project::new("Other", ts(2)).unwrap();
        let work_id = work.id;
        let ops = Section::new(work_id, "Ops", 0).unwrap();
        let ops_id = ops.id;
        let admin = Section::new(work_id, "Admin", 1).unwrap();
        let elsewhere = Section::new(other.id, "Review", 0).unwrap();
        let mut task = fixture_task(FIRST, "first");
        task.project_id = Some(work_id);
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![task],
                projects: vec![work, other],
                sections: vec![ops, admin, elsewhere],
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        let mut triage = triage_with(&controller);

        assert_eq!(
            triage.handle(TriageKey::Section, &mut controller),
            Some(TriageAction::Changed)
        );
        let names: Vec<&str> = triage
            .section_matches(&controller)
            .iter()
            .map(|section| section.name.as_str())
            .collect();
        assert_eq!(names, ["Ops", "Admin"], "only this project's sections");

        triage.type_char('o');
        assert_eq!(
            triage.handle(TriageKey::Accept, &mut controller),
            Some(TriageAction::Changed)
        );
        assert!(triage.picker.is_none());
        assert_eq!(
            controller.get(FIRST.parse().unwrap()).unwrap().section_id,
            Some(ops_id)
        );
    }

    #[test]
    fn priority_and_due_today_change_one_field_without_advancing() {
        let mut controller = controller();
        let mut triage = triage_with(&controller);
        let first = triage.current.unwrap();

        assert_eq!(
            triage.handle(TriageKey::Priority(Priority::P2), &mut controller),
            Some(TriageAction::Changed)
        );
        assert_eq!(controller.get(first).unwrap().priority, Priority::P2);
        assert_eq!(triage.current, Some(first));
        assert_eq!(triage.remaining, 2);

        assert_eq!(
            triage.handle(TriageKey::DueToday, &mut controller),
            Some(TriageAction::Changed)
        );
        assert_eq!(
            controller.get(first).unwrap().due_on,
            Some(date(2026, 11, 25))
        );
        assert_eq!(triage.current, Some(first));
    }

    #[test]
    fn snooze_asks_the_view_to_snooze_and_then_the_queue_advances() {
        let mut controller = controller();
        let mut triage = triage_with(&controller);
        let first = triage.current.unwrap();

        assert_eq!(
            triage.handle(TriageKey::Snooze, &mut controller),
            Some(TriageAction::Snooze(first))
        );
        assert_eq!(
            controller.get(first).unwrap().snooze_until,
            None,
            "the view model must not dispatch snooze"
        );

        controller.dispatch(Command::SnoozeTomorrow(first)).unwrap();
        triage.refresh(&controller);

        assert_eq!(triage.current, Some(SECOND.parse().unwrap()));
        assert_eq!(triage.remaining, 1);
    }

    #[test]
    fn a_failed_triage_command_keeps_the_task_and_reports_the_error() {
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![fixture_task(FIRST, "first")],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            UpdateFails::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        let mut triage = triage_with(&controller);
        let first = triage.current.unwrap();

        assert_eq!(triage.handle(TriageKey::Accept, &mut controller), None);

        assert_eq!(triage.current, Some(first));
        assert_eq!(triage.remaining, 1);
        assert_eq!(controller.get(first).unwrap().state, State::Inbox);
        let message = triage.error().unwrap();
        assert!(
            message.contains("Could not keep the task"),
            "unexpected: {message}"
        );
    }

    #[test]
    fn a_failed_drop_keeps_the_task_and_does_not_advance() {
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![fixture_task(FIRST, "first"), fixture_task(SECOND, "second")],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            UpdateFails::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        let mut triage = triage_with(&controller);
        let first = triage.current.unwrap();

        assert_eq!(triage.handle(TriageKey::Drop, &mut controller), None);

        assert_eq!(triage.current, Some(first));
        assert_eq!(triage.remaining, 2);
        assert_eq!(controller.get(first).unwrap().state, State::Inbox);
        let message = triage.error().unwrap();
        assert!(message.contains("Could not drop"), "unexpected: {message}");
    }

    #[test]
    fn a_failed_picker_assign_keeps_the_picker_and_highlight() {
        let work = Project::new("Work", ts(1)).unwrap();
        let workshop = Project::new("Workshop", ts(2)).unwrap();
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![fixture_task(FIRST, "first")],
                projects: vec![work, workshop],
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            UpdateFails::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        let mut triage = triage_with(&controller);
        triage.handle(TriageKey::Project, &mut controller);
        for ch in "work".chars() {
            triage.type_char(ch);
        }
        triage.handle(TriageKey::PickerDown, &mut controller);
        assert_eq!(triage.picker.as_ref().unwrap().selected(), 1);

        assert_eq!(triage.handle(TriageKey::Accept, &mut controller), None);

        assert!(triage.picker.is_some(), "the picker stays open");
        assert_eq!(triage.picker.as_ref().unwrap().selected(), 1);
        assert_eq!(
            controller.get(FIRST.parse().unwrap()).unwrap().project_id,
            None
        );
        let message = triage.error().unwrap();
        assert!(
            message.contains("Could not assign the project"),
            "unexpected: {message}"
        );
    }

    #[test]
    fn triage_starts_at_the_oldest_visible_inbox_task() {
        let mut newer = fixture_task(FIRST, "newer");
        newer.created_at = ts(20);
        let mut hidden = fixture_task(SECOND, "hidden");
        hidden
            .snooze(ts(10), ts_within(date(2026, 11, 26), 9, 0))
            .unwrap();
        let mut oldest = fixture_task(THIRD, "oldest");
        oldest.created_at = ts(5);
        let controller = controller_with(
            vec![newer, hidden, oldest],
            FixedClock::at(date(2026, 11, 25)),
        );

        let triage = triage_with(&controller);

        assert_eq!(triage.current, Some(THIRD.parse().unwrap()));
        assert_eq!(triage.remaining, 2, "the future snooze is hidden");
    }

    #[test]
    fn project_picker_folds_unicode_case() {
        let project = Project::new("Équipe", ts(1)).unwrap();
        let mut controller = triage_project_controller(vec![project]);
        let mut triage = triage_with(&controller);
        triage.handle(TriageKey::Project, &mut controller);

        for ch in "éq".chars() {
            triage.type_char(ch);
        }

        let names: Vec<&str> = triage
            .project_matches(&controller)
            .iter()
            .map(|project| project.name.as_str())
            .collect();
        assert_eq!(names, ["Équipe"]);
    }

    #[test]
    fn delegate_key_opens_a_person_picker_and_delegates_with_the_default_chase() {
        let priya = Person::new("Priya", None, ts(1)).unwrap();
        let priya_id = priya.id;
        let sam = Person::new("Sam", None, ts(2)).unwrap();
        let mut controller = triage_person_controller(vec![priya, sam]);
        let mut triage = triage_with(&controller);

        assert_eq!(
            triage.handle(TriageKey::Delegate, &mut controller),
            Some(TriageAction::Changed)
        );
        assert!(matches!(triage.picker, Some(Picker::Person { .. })));
        let names: Vec<&str> = triage
            .person_matches(&controller)
            .iter()
            .map(|person| person.name.as_str())
            .collect();
        assert_eq!(names, ["Priya", "Sam"]);

        triage.type_char('p');
        let names: Vec<&str> = triage
            .person_matches(&controller)
            .iter()
            .map(|person| person.name.as_str())
            .collect();
        assert_eq!(names, ["Priya"]);

        assert_eq!(
            triage.handle(TriageKey::Accept, &mut controller),
            Some(TriageAction::Changed)
        );
        assert!(triage.picker.is_none());
        let task = controller.get(FIRST.parse().unwrap()).unwrap();
        assert_eq!(task.state, State::Waiting);
        assert_eq!(task.assignee_id, Some(priya_id));
        assert_eq!(
            task.chase_on,
            Some(tally_core::default_chase_date(date(2026, 11, 25)))
        );
        assert_eq!(triage.current, Some(SECOND.parse().unwrap()));
        assert_eq!(triage.remaining, 1);
    }

    #[test]
    fn delegate_without_people_prompts_to_add_someone() {
        let mut controller = triage_person_controller(Vec::new());
        let mut triage = triage_with(&controller);
        let first = triage.current.unwrap();

        assert_eq!(triage.handle(TriageKey::Delegate, &mut controller), None);

        assert!(triage.picker.is_none());
        assert_eq!(
            triage.error(),
            Some("There is no one to delegate to. Add someone in People first.")
        );
        assert_eq!(controller.get(first).unwrap().state, State::Inbox);
        assert_eq!(triage.current, Some(first));
    }

    #[test]
    fn person_picker_filters_navigates_and_escape_cancels() {
        let priya = Person::new("Priya", None, ts(1)).unwrap();
        let sam = Person::new("Sam", None, ts(2)).unwrap();
        let mut controller = triage_person_controller(vec![priya, sam]);
        let mut triage = triage_with(&controller);
        let first = triage.current.unwrap();
        triage.handle(TriageKey::Delegate, &mut controller);

        triage.type_char('s');
        let names: Vec<&str> = triage
            .person_matches(&controller)
            .iter()
            .map(|person| person.name.as_str())
            .collect();
        assert_eq!(names, ["Sam"]);
        triage.backspace();
        assert_eq!(triage.person_matches(&controller).len(), 2);

        assert_eq!(
            triage.handle(TriageKey::PickerDown, &mut controller),
            Some(TriageAction::Changed)
        );
        assert_eq!(triage.picker.as_ref().unwrap().selected(), 1);
        assert_eq!(
            triage.handle(TriageKey::PickerUp, &mut controller),
            Some(TriageAction::Changed)
        );
        assert_eq!(triage.picker.as_ref().unwrap().selected(), 0);

        assert_eq!(
            triage.handle(TriageKey::Escape, &mut controller),
            Some(TriageAction::Changed)
        );
        assert!(triage.picker.is_none());
        assert_eq!(controller.get(first).unwrap().state, State::Inbox);
        assert_eq!(controller.get(first).unwrap().assignee_id, None);
    }

    #[test]
    fn d_is_bound_to_delegate_without_colliding_with_existing_triage_keys() {
        assert_eq!(
            route_triage_key("d", Some("d"), false),
            TriageInput::Command(TriageKey::Delegate)
        );
        for (key, expected) in [
            ("p", TriageKey::Project),
            ("g", TriageKey::Section),
            ("t", TriageKey::DueToday),
            ("s", TriageKey::Snooze),
            ("x", TriageKey::Drop),
        ] {
            assert_eq!(
                route_triage_key(key, Some(key), false),
                TriageInput::Command(expected)
            );
        }
        assert_eq!(
            route_triage_key("d", Some("d"), true),
            TriageInput::Text("d")
        );
    }

    #[test]
    fn triage_s_snoozes_g_section_n_unbound() {
        assert_eq!(
            route_triage_key("s", Some("s"), false),
            TriageInput::Command(TriageKey::Snooze)
        );
        assert_eq!(
            route_triage_key("g", Some("g"), false),
            TriageInput::Command(TriageKey::Section)
        );
        assert_eq!(route_triage_key("n", Some("n"), false), TriageInput::Idle);
        // An open picker still owns every printable letter.
        assert_eq!(
            route_triage_key("g", Some("g"), true),
            TriageInput::Text("g")
        );
    }

    #[test]
    fn empty_triage_has_no_current_task() {
        let controller = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));

        let triage = triage_with(&controller);

        assert_eq!(triage.current, None);
        assert_eq!(triage.remaining, 0);
    }

    // Management modal.

    fn management_controller() -> Controller<MemSink> {
        controller_with(Vec::new(), FixedClock::at(date(2026, 11, 25)))
    }

    fn controller_with_project(name: &str) -> (Controller<MemSink>, ProjectId) {
        let project = Project::new(name, ts(1)).unwrap();
        let id = project.id;
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects: vec![project],
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        (controller, id)
    }

    #[test]
    fn creating_a_project_adds_it_to_the_sidebar_and_selects_it() {
        let mut controller = management_controller();
        let mut list = TaskListViewModel::on_all();
        list.refresh(&controller, now());
        let mut management = ManagementViewModel::projects();
        management.input = "Work".into();

        management.submit(&mut controller).unwrap();

        let project = controller
            .projects()
            .into_iter()
            .find(|project| project.name == "Work")
            .map(|project| project.id)
            .unwrap();
        assert_eq!(management.mode, ManagementMode::Closed);
        assert_eq!(
            management.created,
            Some(ManagementCreated::Project(project))
        );
        list.refresh(&controller, now());
        assert!(
            list.sidebar
                .iter()
                .any(|item| item.kind == SidebarKind::Project(project))
        );
        assert_eq!(
            list.handle_sidebar(SidebarKind::Project(project), &controller),
            Some(ViewAction::Filter(ViewFilter::Project(project)))
        );
        assert_eq!(list.view_filter, ViewFilter::Project(project));
    }

    #[test]
    fn duplicate_project_name_shows_an_error_and_keeps_input() {
        let mut controller = management_controller();
        let mut management = ManagementViewModel::projects();
        management.input = "Work".into();
        management.submit(&mut controller).unwrap();

        management.open_projects();
        management.input = "work".into();
        let error = management.submit(&mut controller).unwrap_err();

        assert!(
            error.contains("already exists"),
            "expected the duplicate-name message, got {error}"
        );
        let inline = management.error().unwrap();
        assert!(
            inline.contains("already exists"),
            "expected the duplicate-name message inline, got {inline}"
        );
        assert_eq!(management.input, "work");
        assert_eq!(management.mode, ManagementMode::Projects);
        assert_eq!(controller.projects().len(), 1);
    }

    #[test]
    fn editing_the_management_input_clears_the_inline_error() {
        let mut controller = management_controller();
        let mut management = ManagementViewModel::projects();
        management.input = "Work".into();
        management.submit(&mut controller).unwrap();

        management.open_projects();
        management.input = "work".into();
        management.submit(&mut controller).unwrap_err();
        assert!(management.error().is_some());

        management.type_char('s');

        assert!(
            management.error().is_none(),
            "typing must clear the stale duplicate message"
        );
        assert_eq!(management.input, "works");

        management.input = "work".into();
        management.submit(&mut controller).unwrap_err();
        assert!(management.error().is_some());

        management.backspace();

        assert!(
            management.error().is_none(),
            "backspace must clear the stale duplicate message"
        );
        assert_eq!(management.input, "wor");
    }

    #[test]
    fn empty_and_oversized_names_surface_the_controller_error_and_keep_input() {
        let mut controller = management_controller();
        let mut management = ManagementViewModel::projects();
        management.input = "   ".into();

        let error = management.submit(&mut controller).unwrap_err();

        assert!(
            error.contains("Add a name, then try again."),
            "unexpected: {error}"
        );
        assert_eq!(management.input, "   ");
        assert_eq!(management.mode, ManagementMode::Projects);

        management.input = "é".repeat(101);
        let error = management.submit(&mut controller).unwrap_err();

        assert!(
            error.contains("limit 100"),
            "unexpected oversized-name message: {error}"
        );
        assert_eq!(management.input, "é".repeat(101));
        assert_eq!(management.mode, ManagementMode::Projects);
        assert_eq!(controller.projects().len(), 0);
    }

    #[test]
    fn creating_a_section_targets_the_filtered_project() {
        let (mut controller, project) = controller_with_project("Work");
        let mut management = ManagementViewModel::projects();

        management.open_section(project);
        assert_eq!(management.mode, ManagementMode::Projects);
        assert_eq!(management.target(), Some(project));
        management.input = "Ops".into();
        management.submit(&mut controller).unwrap();

        let section = controller
            .sections()
            .into_iter()
            .find(|section| section.name == "Ops")
            .unwrap();
        assert_eq!(section.project_id, project);
        assert_eq!(
            management.created,
            Some(ManagementCreated::Section(section.id))
        );
        assert_eq!(management.mode, ManagementMode::Closed);

        management.open_section(project);
        management.input = "ops".into();
        let error = management.submit(&mut controller).unwrap_err();

        assert!(error.contains("already exists"), "unexpected: {error}");
        assert_eq!(management.input, "ops");
        assert_eq!(controller.sections().len(), 1);
    }

    #[test]
    fn a_section_for_an_archived_project_reports_the_domain_error_inline() {
        let (mut controller, project) = controller_with_project("Work");
        let mut management = ManagementViewModel::projects();
        management.open_section(project);
        controller
            .dispatch(Command::ArchiveProject(project))
            .unwrap();
        management.input = "Ops".into();

        let error = management.submit(&mut controller).unwrap_err();

        assert!(
            error.contains("archived"),
            "expected the ArchivedProject message, got {error}"
        );
        assert!(management.error().unwrap().contains("archived"));
        assert_eq!(management.input, "Ops");
        assert_eq!(management.mode, ManagementMode::Projects);
        assert_eq!(management.target(), Some(project));
        assert_eq!(controller.sections().len(), 0);
    }

    #[test]
    fn creating_a_person_lists_it_and_rejects_a_duplicate() {
        let mut controller = management_controller();
        let mut management = ManagementViewModel::people();
        management.input = "Priya".into();

        management.submit(&mut controller).unwrap();

        let person = controller
            .persons()
            .into_iter()
            .find(|person| person.name == "Priya")
            .unwrap();
        assert_eq!(
            management.created,
            Some(ManagementCreated::Person(person.id))
        );
        assert_eq!(management.mode, ManagementMode::Closed);

        management.open_people();
        management.input = "priya".into();
        let error = management.submit(&mut controller).unwrap_err();

        assert!(error.contains("already exists"), "unexpected: {error}");
        assert_eq!(management.input, "priya");
        assert_eq!(controller.persons().len(), 1);
    }

    #[test]
    fn enter_submits_and_escape_closes_the_management_modal() {
        let mut controller = management_controller();
        let mut management = ManagementViewModel::projects();
        management.input = "Work".into();

        let action = management.handle_key(ManagementKey::Enter, &mut controller);

        assert!(matches!(
            action,
            Some(ManagementAction::Created(ManagementCreated::Project(_)))
        ));
        assert_eq!(management.mode, ManagementMode::Closed);

        management.open_people();
        assert_eq!(
            management.handle_key(ManagementKey::Escape, &mut controller),
            Some(ManagementAction::Closed)
        );
        assert_eq!(management.mode, ManagementMode::Closed);
        assert_eq!(management.input, "");
    }

    #[test]
    fn enter_cancels_an_open_confirmation_and_only_confirm_archives() {
        let (mut controller, project) = controller_with_project("Work");
        let mut management = ManagementViewModel::new();

        management.request_archive(project);
        assert_eq!(
            management.handle_key(ManagementKey::Enter, &mut controller),
            Some(ManagementAction::Cancelled)
        );
        assert_eq!(management.confirm, None);
        assert!(!controller.projects()[0].is_archived());

        management.request_archive(project);
        assert_eq!(
            management.handle_key(ManagementKey::Confirm, &mut controller),
            Some(ManagementAction::Archived(project))
        );
        assert!(controller.projects()[0].is_archived());
        assert_eq!(
            management.handle_key(ManagementKey::Confirm, &mut controller),
            None,
            "Confirm with nothing pending does nothing"
        );

        let folder = FolderId::new();
        management.folder_confirm = Some(folder);
        assert_eq!(
            management.handle_key(ManagementKey::Enter, &mut controller),
            Some(ManagementAction::Changed)
        );
        assert_eq!(management.folder_confirm, None);
    }

    #[test]
    fn confirm_key_deletes_a_folder_and_enter_only_cancels() {
        let mut controller = management_controller();
        controller
            .dispatch(Command::CreateFolder {
                name: "Life".into(),
            })
            .unwrap();
        let folder = controller.folders()[0].id;
        let mut management = ManagementViewModel::new();

        management.folder_confirm = Some(folder);
        assert_eq!(
            management.handle_key(ManagementKey::Enter, &mut controller),
            Some(ManagementAction::Changed)
        );
        assert_eq!(controller.folders().len(), 1, "enter cancels");

        management.folder_confirm = Some(folder);
        assert_eq!(
            management.handle_key(ManagementKey::Confirm, &mut controller),
            Some(ManagementAction::Changed)
        );
        assert_eq!(controller.folders(), []);
        assert_eq!(management.folder_confirm, None);
        assert_eq!(
            management.handle_key(ManagementKey::Confirm, &mut controller),
            None,
            "Confirm with nothing pending does nothing"
        );
    }

    fn people_and_sections_controller() -> (Controller<MemSink>, PersonId, SectionId) {
        let mut controller = management_controller();
        let Change::PersonCreated(person) = controller
            .dispatch(Command::CreatePerson {
                name: "Priya".into(),
                handle: None,
            })
            .unwrap()
        else {
            unreachable!()
        };
        let Change::ProjectCreated(project) = controller
            .dispatch(Command::CreateProject {
                name: "Work".into(),
            })
            .unwrap()
        else {
            unreachable!()
        };
        let Change::SectionCreated(section) = controller
            .dispatch(Command::CreateSection {
                project,
                name: "Ops".into(),
            })
            .unwrap()
        else {
            unreachable!()
        };
        (controller, person, section)
    }

    #[test]
    fn enter_cancels_a_person_or_section_delete_and_only_confirm_deletes() {
        let (mut controller, person, section) = people_and_sections_controller();
        let mut management = ManagementViewModel::new();

        management.request_person_delete(person, &controller);
        assert_eq!(management.person_confirm, Some(person));
        assert_eq!(
            management.handle_key(ManagementKey::Enter, &mut controller),
            Some(ManagementAction::Changed),
            "a bare return cancels"
        );
        assert_eq!(management.person_confirm, None);
        assert_eq!(controller.persons().len(), 1);

        management.request_person_delete(person, &controller);
        assert_eq!(
            management.handle_key(ManagementKey::Confirm, &mut controller),
            Some(ManagementAction::Changed)
        );
        assert_eq!(controller.persons(), [] as [&Person; 0]);

        management.request_section_delete(section);
        assert_eq!(
            management.handle_key(ManagementKey::Enter, &mut controller),
            Some(ManagementAction::Changed)
        );
        assert_eq!(management.section_confirm, None);
        assert_eq!(controller.sections().len(), 1);

        management.request_section_delete(section);
        assert_eq!(
            management.handle_key(ManagementKey::Escape, &mut controller),
            Some(ManagementAction::Changed)
        );
        assert_eq!(controller.sections().len(), 1);

        management.request_section_delete(section);
        assert_eq!(
            management.handle_key(ManagementKey::Confirm, &mut controller),
            Some(ManagementAction::Changed)
        );
        assert_eq!(controller.sections(), [] as [&Section; 0]);
        assert_eq!(
            management.handle_key(ManagementKey::Confirm, &mut controller),
            None,
            "Confirm with nothing pending does nothing"
        );
    }

    #[test]
    fn deleting_a_person_with_waiting_tasks_refuses_inline_and_opens_no_confirmation() {
        let (mut controller, person, _) = people_and_sections_controller();
        let Change::Captured(task) = controller
            .dispatch(Command::Capture("send the deck".into()))
            .unwrap()
        else {
            unreachable!()
        };
        controller
            .dispatch(Command::Delegate {
                id: task,
                person,
                chase_on: None,
            })
            .unwrap();
        let mut management = ManagementViewModel::new();
        management.open_people();

        management.request_person_delete(person, &controller);

        assert_eq!(management.person_confirm, None);
        assert_eq!(
            management.error(),
            Some("Priya has 1 waiting task. Reassign it first.")
        );
        assert_eq!(controller.persons().len(), 1);
    }

    #[test]
    fn renaming_a_person_and_a_section_goes_through_enter_and_escape_cancels() {
        let (mut controller, person, section) = people_and_sections_controller();
        let mut management = ManagementViewModel::new();
        management.open_people();

        management.start_rename_person(person, "Priya");
        assert_eq!(management.input, "Priya");
        assert!(management.is_renaming());
        assert_eq!(
            management.handle_key(ManagementKey::Escape, &mut controller),
            Some(ManagementAction::Changed)
        );
        assert!(!management.is_renaming());
        assert_eq!(management.input, "");

        management.start_rename_person(person, "Priya");
        management.set_input("Priya Raman");
        management.submit(&mut controller).unwrap();
        assert_eq!(controller.persons()[0].name, "Priya Raman");
        assert!(!management.is_renaming());

        management.open_sections();
        management.start_rename_section(section, "Ops");
        management.set_input(&"x".repeat(101));
        let error = management.submit(&mut controller).unwrap_err();
        assert!(
            error.starts_with("Could not rename the section."),
            "{error}"
        );
        assert!(management.is_renaming(), "a refusal keeps the rename open");
        management.set_input("Operations");
        management.submit(&mut controller).unwrap();
        assert_eq!(controller.sections()[0].name, "Operations");

        management.start_rename_section(section, "Operations");
        management.open_people();
        assert!(!management.is_renaming(), "a tab switch drops the rename");
    }

    #[test]
    fn close_drops_a_pending_project_rename() {
        let (mut controller, project) = controller_with_project("Work");
        let mut management = ManagementViewModel::new();
        management.open_project_rename(project, "Work");
        management.close();
        assert_eq!(management.renaming_project, None);

        // Reopening + Project after closing creates instead of renaming.
        management.open_projects();
        management.input = "Home".into();
        assert!(matches!(
            management.handle_key(ManagementKey::Enter, &mut controller),
            Some(ManagementAction::Created(ManagementCreated::Project(_)))
        ));
        assert_eq!(controller.projects().len(), 2);
        assert!(
            controller
                .projects()
                .iter()
                .any(|known| known.name == "Work")
        );
    }

    #[test]
    fn opening_projects_drops_pending_renames_and_choosers() {
        let (mut controller, project) = controller_with_project("Work");
        controller
            .dispatch(Command::CreateFolder {
                name: "Life".into(),
            })
            .unwrap();
        let folder = controller.folders()[0].id;
        let mut management = ManagementViewModel::new();

        management.open_project_rename(project, "Work");
        management.open_projects();
        assert_eq!(management.renaming_project, None);
        assert_eq!(management.input, "");

        management.open_folders();
        management.start_rename(folder, "Life");
        management.folder_confirm = Some(folder);
        management.open_folder_picker(project);
        management.open_icon_picker(tally_core::IconTarget::Folder(folder));
        management.open_projects();
        assert_eq!(management.renaming, None);
        assert_eq!(management.folder_confirm, None);
        assert_eq!(management.folder_picker, None);
        assert_eq!(management.icon_picker, None);

        // Enter on the fresh Projects tab creates a project; the folder keeps
        // its name.
        management.input = "Errands".into();
        assert!(matches!(
            management.handle_key(ManagementKey::Enter, &mut controller),
            Some(ManagementAction::Created(ManagementCreated::Project(_)))
        ));
        assert_eq!(controller.folders()[0].name, "Life");

        management.open_projects();
        management.open_folder_picker(project);
        management.open_projects();
        assert_eq!(management.folder_picker, None);
    }

    #[test]
    fn every_tab_switch_drops_a_pending_project_rename() {
        let (_controller, project) = controller_with_project("Work");
        let mut management = ManagementViewModel::new();
        for open in [
            ManagementViewModel::open_folders,
            ManagementViewModel::open_sections,
            ManagementViewModel::open_people,
            ManagementViewModel::open_projects,
        ] {
            management.open_project_rename(project, "Work");
            open(&mut management);
            assert_eq!(management.renaming_project, None);
        }
    }

    #[test]
    fn set_input_replaces_the_text_and_clears_the_error() {
        let mut controller = management_controller();
        let mut management = ManagementViewModel::projects();
        management.input = "   ".into();
        management.submit(&mut controller).unwrap_err();
        assert!(management.error().is_some());

        management.set_input("Work");

        assert_eq!(management.input, "Work");
        assert!(management.error().is_none());
    }

    #[test]
    fn typing_and_backspace_edit_the_input_by_grapheme() {
        let mut management = ManagementViewModel::projects();
        management.type_char('a');
        management.type_char('b');
        assert_eq!(management.input, "ab");

        management.handle_key(ManagementKey::Backspace, &mut management_controller());
        assert_eq!(management.input, "a");

        management.input = "a👨‍👩‍👧‍👦".into();
        management.backspace();
        assert_eq!(
            management.input, "a",
            "backspace must delete the whole grapheme"
        );
    }

    #[test]
    fn archiving_needs_confirmation_and_keeps_the_project_tasks() {
        let project = Project::new("Work", ts(1)).unwrap();
        let project_id = project.id;
        let mut task = fixture_task(FIRST, "still here");
        task.project_id = Some(project_id);
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![task],
                projects: vec![project],
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        let mut management = ManagementViewModel::new();
        management.request_archive(project_id);
        assert_eq!(
            management.confirm,
            Some(Confirm {
                project: project_id
            })
        );

        assert_eq!(
            management.handle_key(ManagementKey::Escape, &mut controller),
            Some(ManagementAction::Cancelled)
        );
        assert!(management.confirm.is_none());
        assert!(!controller.projects()[0].is_archived());

        management.request_archive(project_id);
        assert_eq!(
            management.handle_key(ManagementKey::Confirm, &mut controller),
            Some(ManagementAction::Archived(project_id))
        );
        assert!(management.confirm.is_none());
        assert!(controller.projects()[0].is_archived());
        assert_eq!(
            controller.get(FIRST.parse().unwrap()).unwrap().project_id,
            Some(project_id),
            "archiving must not detach the project's tasks"
        );
    }

    /// A sink whose project writes fail, to exercise the archive error path.
    #[derive(Debug, Default)]
    struct ProjectWriteFails {
        inner: MemSink,
    }

    impl TaskSink for ProjectWriteFails {
        fn commit_insert(&mut self, task: &Task, event: &Event) -> Result<(), SinkError> {
            self.inner.commit_insert(task, event)
        }

        fn commit_update(&mut self, task: &Task, event: &Event) -> Result<(), SinkError> {
            self.inner.commit_update(task, event)
        }

        fn commit_update_unhold(
            &mut self,
            task: &Task,
            held: Option<tally_core::HeldId>,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_update_unhold(task, held, event)
        }

        fn commit_project(&mut self, _project: &Project, _event: &Event) -> Result<(), SinkError> {
            Err(SinkError::Backend("injected project failure".into()))
        }

        fn commit_section(&mut self, section: &Section, event: &Event) -> Result<(), SinkError> {
            self.inner.commit_section(section, event)
        }

        fn commit_person(
            &mut self,
            person: &tally_core::Person,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_person(person, event)
        }

        fn delete_person(
            &mut self,
            id: tally_core::PersonId,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.delete_person(id, event)
        }

        fn commit_sections(
            &mut self,
            sections: &[tally_core::Section],
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_sections(sections, event)
        }

        fn delete_section(
            &mut self,
            id: tally_core::SectionId,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.delete_section(id, event)
        }

        fn commit_folders(
            &mut self,
            folders: &[tally_core::Folder],
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_folders(folders, event)
        }

        fn delete_folder(
            &mut self,
            id: tally_core::FolderId,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.delete_folder(id, event)
        }

        fn set_project_folder(
            &mut self,
            project: tally_core::ProjectId,
            folder: Option<tally_core::FolderId>,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.set_project_folder(project, folder, event)
        }

        fn set_icon(
            &mut self,
            target: tally_core::IconTarget,
            icon: Option<&str>,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.set_icon(target, icon, event)
        }

        fn set_setting(&mut self, key: &str, value: &str, event: &Event) -> Result<(), SinkError> {
            self.inner.set_setting(key, value, event)
        }

        fn commit_plan(
            &mut self,
            assignments: &[(TaskId, tally_core::BlockId, u16)],
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_plan(assignments, event)
        }

        fn commit_block(
            &mut self,
            block: &tally_core::Block,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_block(block, event)
        }

        fn delete_block(
            &mut self,
            id: tally_core::BlockId,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.delete_block(id, event)
        }

        fn commit_hold(
            &mut self,
            item: &tally_core::HeldItem,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_hold(item, event)
        }

        fn commit_held_resolution(
            &mut self,
            id: tally_core::HeldId,
            unplan: &[TaskId],
            assignments: &[(TaskId, tally_core::BlockId, u16)],
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner
                .commit_held_resolution(id, unplan, assignments, event)
        }

        fn push_undo(
            &mut self,
            entry: &tally_core::UndoEntry,
        ) -> Result<tally_core::UndoEntry, SinkError> {
            self.inner.push_undo(entry)
        }

        fn clear_redo(&mut self) -> Result<(), SinkError> {
            self.inner.clear_redo()
        }

        fn commit_undo(
            &mut self,
            entry: &tally_core::UndoEntry,
            event: &Event,
        ) -> Result<tally_core::UndoEntry, SinkError> {
            self.inner.commit_undo(entry, event)
        }

        fn apply_undo(
            &mut self,
            id: tally_core::UndoId,
            undone: bool,
            ops: &[tally_core::UndoOp],
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.apply_undo(id, undone, ops, event)
        }
    }

    #[test]
    fn a_failed_archive_keeps_the_confirmation_and_reports_the_error() {
        let project = Project::new("Work", ts(1)).unwrap();
        let project_id = project.id;
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects: vec![project],
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            ProjectWriteFails::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        let mut management = ManagementViewModel::new();
        management.request_archive(project_id);

        assert_eq!(
            management.handle_key(ManagementKey::Confirm, &mut controller),
            None
        );

        assert_eq!(
            management.confirm,
            Some(Confirm {
                project: project_id
            })
        );
        assert!(management.error().unwrap().contains("Could not archive"));
        assert!(!controller.projects()[0].is_archived());
    }

    #[test]
    fn a_failed_create_keeps_the_input_and_reports_the_error() {
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            ProjectWriteFails::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        let mut management = ManagementViewModel::projects();
        management.input = "Work".into();

        let error = management.submit(&mut controller).unwrap_err();

        assert!(
            error.contains("Could not create the project"),
            "unexpected: {error}"
        );
        assert_eq!(management.input, "Work");
        assert_eq!(management.mode, ManagementMode::Projects);
        assert_eq!(controller.projects().len(), 0);
    }

    #[test]
    fn archiving_clears_a_filter_pointing_at_that_project() {
        let (mut controller, project) = controller_with_project("Work");
        let mut list = TaskListViewModel::on_all();
        list.refresh(&controller, now());
        list.handle_sidebar(SidebarKind::Project(project), &controller);
        assert_eq!(list.view_filter, ViewFilter::Project(project));

        controller
            .dispatch(Command::ArchiveProject(project))
            .unwrap();
        assert!(list.clear_filter_if_project(project, &controller));

        assert_eq!(list.view_filter, ViewFilter::All);
        assert!(!list.clear_filter_if_project(project, &controller));
    }

    // Day view.

    fn day_block(day: LocalDate, start: u16, end: u16, kind: BlockKind) -> Block {
        Block::new(day, start, end, kind, Flexibility::Committed, ts(1)).unwrap()
    }

    fn flexible_day_block(day: LocalDate, start: u16, end: u16, kind: BlockKind) -> Block {
        Block::new(day, start, end, kind, Flexibility::Flexible, ts(1)).unwrap()
    }

    fn day_controller(tasks: Vec<Task>, blocks: Vec<Block>) -> Controller<MemSink> {
        day_controller_with_held(tasks, blocks, Vec::new())
    }

    fn day_controller_with_held(
        tasks: Vec<Task>,
        blocks: Vec<Block>,
        held: Vec<HeldItem>,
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
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            sink,
            Box::new(FixedClock::at(date(2026, 11, 25))),
        )
    }

    fn active_day_task(id: &str, title: &str, kind: Kind, minutes: u16) -> Task {
        let mut task = fixture_task(id, title);
        task.state = State::Active;
        task.kind = kind;
        task.estimate_min = Some(minutes);
        task
    }

    #[test]
    fn opening_another_date_materialises_only_that_date_and_keeps_today() {
        let today = date(2026, 11, 25);
        let tomorrow = date(2026, 11, 26);
        let saturday = date(2026, 11, 28);
        let templates = vec![
            (
                jiff::civil::Weekday::Wednesday,
                default_template(jiff::civil::Weekday::Wednesday),
            ),
            (
                jiff::civil::Weekday::Thursday,
                default_template(jiff::civil::Weekday::Thursday),
            ),
        ];
        let task = active_day_task(FIRST, "future work", Kind::Deep, 30);
        let task_id = task.id;
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates,
                tasks: vec![task.clone()],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::seeded(vec![task], Vec::new()),
            Box::new(FixedClock::at(today)),
        );
        let mut day_view = DayViewModel::new();

        assert_eq!(day_view.open(today, &mut controller), Ok(true));
        let today_blocks: Vec<_> = controller
            .blocks(today)
            .iter()
            .map(|block| block.id)
            .collect();
        assert_eq!(today_blocks.len(), 4);

        assert_eq!(day_view.open(tomorrow, &mut controller), Ok(true));
        assert_eq!(controller.blocks(tomorrow).len(), 4);
        assert_eq!(
            controller
                .blocks(today)
                .iter()
                .map(|block| block.id)
                .collect::<Vec<_>>(),
            today_blocks,
            "opening another date must not touch today's blocks"
        );
        assert_eq!(day_view.date, tomorrow);

        assert_eq!(
            day_view.open(tomorrow, &mut controller),
            Ok(false),
            "a date with blocks is not materialised again"
        );
        assert_eq!(controller.blocks(tomorrow).len(), 4);
        assert_eq!(
            day_view.open(saturday, &mut controller),
            Ok(true),
            "an empty weekend template is still a successful empty-day open"
        );
        assert_eq!(controller.blocks(saturday).len(), 0);

        // A future date accepts its plan, and a rollover for today leaves it
        // alone: rollover and expiry act on today only.
        assert_eq!(day_view.open(tomorrow, &mut controller), Ok(false));
        assert_eq!(
            day_view.handle(DayKey::AcceptAll, &mut controller),
            Some(DayAction::Changed)
        );
        let planned = controller.get(task_id).unwrap().block_id.unwrap();
        assert!(
            controller
                .blocks(tomorrow)
                .iter()
                .any(|block| block.id == planned)
        );
        controller.rollover(today).unwrap();
        assert_eq!(controller.get(task_id).unwrap().block_id, Some(planned));
    }

    /// Wednesday 2026-11-25 is "today" in `day_controller`. Monday and Tuesday
    /// hold 2 h and 3 h committed, Wednesday 2.5 h flexible; two active
    /// tasks sit in no block.
    fn strip_fixture() -> Controller<MemSink> {
        let blocks = vec![
            day_block(date(2026, 11, 23), 540, 660, BlockKind::Deep),
            day_block(date(2026, 11, 24), 540, 720, BlockKind::Deep),
            flexible_day_block(date(2026, 11, 25), 540, 690, BlockKind::Admin),
        ];
        let mut due = active_day_task(FIRST, "due Wednesday", Kind::Deep, 30);
        due.due_on = Some(date(2026, 11, 25));
        let other = active_day_task(SECOND, "no date", Kind::Admin, 30);
        day_controller(vec![due, other], blocks)
    }

    #[test]
    fn week_strip_marks_today_and_shown_separately() {
        let mut controller = strip_fixture();
        let mut day = DayViewModel::new();
        day.open(date(2026, 11, 27), &mut controller).unwrap();

        let strip = &day.week;
        assert_eq!(strip.days.len(), 7);
        assert_eq!(strip.days[0].date, date(2026, 11, 23));
        assert_eq!(strip.days[6].date, date(2026, 11, 29));
        let today: Vec<_> = strip.days.iter().filter(|d| d.is_today).collect();
        let shown: Vec<_> = strip.days.iter().filter(|d| d.is_shown).collect();
        assert_eq!(today.len(), 1);
        assert_eq!(shown.len(), 1);
        assert_eq!(today[0].date, date(2026, 11, 25));
        assert_eq!(shown[0].date, date(2026, 11, 27));
        assert_eq!(
            (today[0].weekday_label.as_str(), today[0].day_label.as_str()),
            ("Wed", "25")
        );
        assert_eq!(
            (
                today[0].committed_min,
                today[0].capacity_min,
                today[0].open_count
            ),
            (0, 150, 1)
        );
        assert_eq!(
            (strip.days[0].committed_min, strip.days[0].capacity_min),
            (120, 120)
        );

        // Opening today makes the same cell both.
        day.open(date(2026, 11, 25), &mut controller).unwrap();
        let both = day
            .week
            .days
            .iter()
            .filter(|d| d.is_today && d.is_shown)
            .count();
        assert_eq!(both, 1);
    }

    #[test]
    fn next_day_crosses_week_boundary() {
        let mut controller = strip_fixture();
        let mut day = DayViewModel::new();
        day.open(date(2026, 11, 29), &mut controller).unwrap();
        assert_eq!(day.week.days[0].date, date(2026, 11, 23));

        assert_eq!(day.handle(DayKey::NextDay, &mut controller), None);
        assert_eq!(day.date, date(2026, 11, 30));
        assert!(!day.follows_today);
        assert_eq!(day.week.days[0].date, date(2026, 11, 30), "the new week");
        assert!(day.week.days[0].is_shown);

        assert_eq!(day.handle(DayKey::PrevDay, &mut controller), None);
        assert_eq!(day.date, date(2026, 11, 29));
        assert_eq!(day.week.days[0].date, date(2026, 11, 23));
        assert!(day.week.days[6].is_shown);
    }

    #[test]
    fn next_week_keeps_weekday() {
        let mut controller = strip_fixture();
        let mut day = DayViewModel::new();
        day.open(date(2026, 11, 24), &mut controller).unwrap();

        day.handle(DayKey::NextWeek, &mut controller);
        assert_eq!(day.date, date(2026, 12, 1));
        assert_eq!(day.date.weekday(), jiff::civil::Weekday::Tuesday);
        assert_eq!(day.week.days[0].date, date(2026, 11, 30));
        assert!(day.week.days[1].is_shown);

        day.handle(DayKey::PrevWeek, &mut controller);
        day.handle(DayKey::PrevWeek, &mut controller);
        assert_eq!(day.date, date(2026, 11, 17));
        assert!(day.week.days[1].is_shown);
        assert!(!day.follows_today);
    }

    #[test]
    fn totals_label_uses_hours() {
        let mut controller = strip_fixture();
        let mut day = DayViewModel::new();
        day.open(date(2026, 11, 25), &mut controller).unwrap();
        // 120 + 180 committed minutes, 150 flexible, two unplaced active tasks.
        assert_eq!(
            day.week.totals_label,
            "Week: 5 h committed · 2.5 h flexible"
        );
        // The totals follow the shown week, not today's.
        day.handle(DayKey::NextWeek, &mut controller);
        assert!(
            day.week
                .totals_label
                .starts_with("Week: 0 h committed · 0 h flexible"),
            "{}",
            day.week.totals_label
        );
    }

    fn week_reads() -> (u32, u32) {
        WEEK_READS.with(std::cell::Cell::get)
    }

    #[test]
    fn strip_is_one_query_per_refresh() {
        let mut controller = strip_fixture();
        let mut day = DayViewModel::new();
        WEEK_READS.with(|reads| reads.set((0, 0)));
        day.open(date(2026, 11, 25), &mut controller).unwrap();
        // One task query and one block pass, however many days the week has.
        assert_eq!(week_reads(), (1, 1), "open refreshes once");
        day.refresh(&controller);
        assert_eq!(week_reads(), (2, 2));
        // Moving a cursor never reads the week again.
        day.handle(DayKey::NextBlock, &mut controller);
        day.handle(DayKey::NextTask, &mut controller);
        assert_eq!(week_reads(), (2, 2));
        // A day hop is one open, hence one refresh; so is a write.
        day.handle(DayKey::NextDay, &mut controller);
        assert_eq!(week_reads(), (3, 3));
        day.handle(DayKey::AcceptAll, &mut controller);
        assert_eq!(week_reads(), (4, 4));
    }

    #[test]
    fn day_hops_do_not_auto_repeat() {
        for key in [
            DayKey::PrevDay,
            DayKey::NextDay,
            DayKey::PrevWeek,
            DayKey::NextWeek,
        ] {
            assert!(!key.accepts_repeat(), "{key:?}");
        }
        assert!(DayKey::NextBlock.accepts_repeat());
    }

    #[test]
    fn day_hops_wait_while_a_swap_preview_is_open() {
        let day = date(2026, 11, 25);
        let block = day_block(day, 540, 600, BlockKind::Deep);
        let planned = planned_day_task(FIRST, "planned", Kind::Deep, 60, block.id);
        let mut incoming = active_day_task(SECOND, "incoming", Kind::Deep, 30);
        incoming.priority = Priority::P1;
        let held = held_for(&incoming, ProposedAction::Swap, 10);
        let mut controller =
            day_controller_with_held(vec![planned, incoming], vec![block], vec![held]);
        let mut view = DayViewModel::new();
        view.refresh(&controller);
        view.handle(DayKey::HoldSelected, &mut controller);
        view.handle(DayKey::ResolveSwap, &mut controller);
        assert!(view.held_preview.is_some());

        for key in [
            DayKey::NextDay,
            DayKey::PrevDay,
            DayKey::NextWeek,
            DayKey::PrevWeek,
        ] {
            assert_eq!(view.handle(key, &mut controller), None);
            assert_eq!(view.date, day, "{key:?} must not move the day");
            assert!(view.held_preview.is_some(), "{key:?} kept the preview");
        }
        // Esc closes the preview, and then a hop works again.
        view.handle(DayKey::Escape, &mut controller);
        view.handle(DayKey::NextDay, &mut controller);
        assert_eq!(view.date, date(2026, 11, 26));
    }

    #[test]
    fn the_first_of_a_month_names_its_month() {
        let mut controller = strip_fixture();
        let mut day = DayViewModel::new();
        day.open(date(2026, 12, 2), &mut controller).unwrap();
        let labels: Vec<&str> = day.week.days.iter().map(|d| d.day_label.as_str()).collect();
        assert_eq!(labels, ["30", "1 Dec", "2", "3", "4", "5", "6"]);
    }

    #[test]
    fn accept_all_moves_every_proposed_task_into_its_block() {
        let day = date(2026, 11, 25);
        let deep = day_block(day, 540, 600, BlockKind::Deep);
        let admin = day_block(day, 660, 720, BlockKind::Admin);
        let deep_task = active_day_task(FIRST, "deep task", Kind::Deep, 30);
        let admin_task = active_day_task(SECOND, "admin task", Kind::Admin, 30);
        let deep_task_id = deep_task.id;
        let admin_task_id = admin_task.id;
        let mut controller = day_controller(vec![deep_task, admin_task], vec![deep, admin]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        assert_eq!(day_view.proposal.blocks.len(), 2);
        assert_eq!(day_view.proposal.blocks[0].items.len(), 1);
        assert_eq!(day_view.proposal.blocks[1].items.len(), 1);

        let action = day_view.handle(DayKey::AcceptAll, &mut controller);

        assert_eq!(action, Some(DayAction::Changed));
        let planned_deep = controller.get(deep_task_id).unwrap();
        let planned_admin = controller.get(admin_task_id).unwrap();
        assert_eq!(
            planned_deep.block_id,
            Some(day_view.proposal.blocks[0].block_id)
        );
        assert_eq!(
            planned_admin.block_id,
            Some(day_view.proposal.blocks[1].block_id)
        );
        assert!(
            day_view
                .proposal
                .blocks
                .iter()
                .all(|block| block.items.is_empty())
        );
        let titles: Vec<&str> = day_view
            .timeline
            .blocks
            .iter()
            .flat_map(|block| block.items.iter())
            .map(|item| item.title.as_str())
            .collect();
        assert_eq!(titles, ["deep task", "admin task"]);
    }

    #[test]
    fn day_current_block_selected_on_open() {
        let day = date(2026, 11, 25);
        let tomorrow = date(2026, 11, 26);
        let morning = day_block(day, 540, 660, BlockKind::Deep);
        let gap_next = day_block(day, 780, 900, BlockKind::Deep);
        let afternoon = day_block(day, 900, 1020, BlockKind::Admin);
        let (morning_id, gap_next_id, afternoon_id) = (morning.id, gap_next.id, afternoon.id);
        let blocks = vec![morning, gap_next, afternoon];
        let at = |hour, minute| {
            let sink = MemSink::seeded(Vec::new(), blocks.clone());
            let mut clock = FixedClock::at(day);
            clock.now = ts_within(day, hour, minute);
            Controller::new(
                ControllerSeed {
                    undo_entries: Vec::new(),
                    templates: Vec::new(),
                    tasks: Vec::new(),
                    projects: Vec::new(),
                    sections: Vec::new(),
                    persons: Vec::new(),
                    blocks: blocks.clone(),
                    held: Vec::new(),
                    cap: WipCap::default(),
                    cap_persisted: false,
                    calendar_prefs: tally_core::CalendarPrefs::default(),
                },
                sink,
                Box::new(clock),
            )
        };

        // 15:30 is inside the last block, not the first.
        let mut controller = at(15, 30);
        let mut day_view = DayViewModel::new();
        assert_eq!(day_view.open(day, &mut controller), Ok(false));
        assert_eq!(day_view.selected_block, Some(afternoon_id));
        assert_eq!(day_view.now_min, Some(15 * 60 + 30));

        // 12:30 is between blocks: the next one to start.
        let mut controller = at(12, 30);
        let mut day_view = DayViewModel::new();
        day_view.open(day, &mut controller).unwrap();
        assert_eq!(day_view.selected_block, Some(gap_next_id));

        // 09:00 is the first block.
        let mut controller = at(9, 0);
        let mut day_view = DayViewModel::new();
        day_view.open(day, &mut controller).unwrap();
        assert_eq!(day_view.selected_block, Some(morning_id));

        // Another day has no "now" and keeps the default selection.
        let mut controller = at(15, 30);
        let mut day_view = DayViewModel::new();
        day_view.open(tomorrow, &mut controller).unwrap();
        assert_eq!(day_view.now_min, None);
    }

    #[test]
    fn day_view_refreshes_after_accept_and_preserves_selection() {
        let day = date(2026, 11, 25);
        let first = day_block(day, 540, 600, BlockKind::Deep);
        let second = day_block(day, 660, 720, BlockKind::Deep);
        let second_id = second.id;
        let task = active_day_task(FIRST, "deep task", Kind::Deep, 30);
        let mut controller = day_controller(vec![task], vec![first, second]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.selected_block = Some(second_id);

        let action = day_view.handle(DayKey::AcceptAll, &mut controller);

        assert_eq!(
            action,
            Some(DayAction::Changed),
            "notice: {:?}",
            day_view.notice
        );
        assert_eq!(day_view.selected_block, Some(second_id));
        assert_eq!(controller.blocks(day).len(), 2);
        assert_eq!(day_view.timeline.blocks[1].id, second_id);
        assert!(
            day_view
                .timeline
                .blocks
                .iter()
                .flat_map(|block| block.items.iter())
                .any(|item| item.title == "deep task")
        );
    }

    #[test]
    fn timeline_caches_titles_explanations_usage_and_unplanned_work() {
        let day = date(2026, 11, 25);
        let block = day_block(day, 540, 600, BlockKind::Deep);
        let too_big = active_day_task(FIRST, "too big", Kind::Deep, 90);
        let controller = day_controller(vec![too_big], vec![block]);
        let mut day_view = DayViewModel::new();

        day_view.refresh(&controller);

        assert_eq!(day_view.date, day);
        assert!(
            day_view.follows_today,
            "a sentinel refresh that adopts today follows it"
        );
        assert_eq!(day_view.timeline.blocks.len(), 1);
        let row = &day_view.timeline.blocks[0];
        assert_eq!((row.start_min, row.end_min), (540, 600));
        assert_eq!(row.capacity_min, 60);
        assert_eq!(row.used_min, 0);
        assert_eq!(row.items.len(), 0);
        assert_eq!(day_view.timeline.unplanned.len(), 1);
        let item = &day_view.timeline.unplanned[0];
        assert_eq!(item.title, "too big");
        assert_eq!(item.minutes, 90);
        assert!(
            !item.explanation.is_empty(),
            "unplanned rows explain why they are out"
        );
    }

    #[test]
    fn accept_block_plans_only_the_selected_block() {
        let day = date(2026, 11, 25);
        let deep = day_block(day, 540, 600, BlockKind::Deep);
        let admin = day_block(day, 660, 720, BlockKind::Admin);
        let deep_id = deep.id;
        let deep_task = active_day_task(FIRST, "deep task", Kind::Deep, 30);
        let admin_task = active_day_task(SECOND, "admin task", Kind::Admin, 30);
        let deep_task_id = deep_task.id;
        let admin_task_id = admin_task.id;
        let mut controller = day_controller(vec![deep_task, admin_task], vec![deep, admin]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.selected_block = Some(deep_id);

        let action = day_view.handle(DayKey::AcceptBlock, &mut controller);

        assert_eq!(action, Some(DayAction::Changed));
        assert_eq!(
            controller.get(deep_task_id).unwrap().block_id,
            Some(deep_id)
        );
        assert_eq!(controller.get(admin_task_id).unwrap().block_id, None);
    }

    #[test]
    fn new_block_uses_the_first_free_hour_and_selects_it() {
        let day = date(2026, 11, 25);
        let mut controller = day_controller(Vec::new(), Vec::new());
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        assert_eq!(day_view.selected_block, None);

        let action = day_view.handle(DayKey::NewBlock, &mut controller);

        assert_eq!(action, Some(DayAction::Changed));
        let blocks = controller.blocks(day);
        assert_eq!(blocks.len(), 1);
        let created = blocks[0];
        assert_eq!((created.start_min, created.end_min), (7 * 60, 8 * 60));
        assert_eq!(created.kind, BlockKind::Admin);
        assert_eq!(created.flexibility, Flexibility::Flexible);
        assert_eq!(created.project_id, None);
        assert_eq!(day_view.selected_block, Some(created.id));
        assert_eq!(day_view.timeline.blocks[0].id, created.id);
    }

    #[test]
    fn a_second_new_block_takes_the_next_free_hour() {
        let day = date(2026, 11, 25);
        let mut controller = day_controller(Vec::new(), Vec::new());
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.handle(DayKey::NewBlock, &mut controller);

        assert_eq!(
            day_view.handle(DayKey::NewBlock, &mut controller),
            Some(DayAction::Changed)
        );

        let blocks = controller.blocks(day);
        assert_eq!(blocks.len(), 2);
        assert_eq!((blocks[0].start_min, blocks[0].end_min), (7 * 60, 8 * 60));
        assert_eq!((blocks[1].start_min, blocks[1].end_min), (8 * 60, 9 * 60));
        assert_eq!(day_view.selected_block, Some(blocks[1].id));
    }

    #[test]
    fn new_block_reports_when_the_day_has_no_free_hour() {
        let day = date(2026, 11, 25);
        let full = day_block(day, 7 * 60, 21 * 60, BlockKind::Admin);
        let mut controller = day_controller(Vec::new(), vec![full]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);

        assert_eq!(day_view.handle(DayKey::NewBlock, &mut controller), None);

        assert_eq!(controller.blocks(day).len(), 1);
        let notice = day_view.notice.as_deref().unwrap();
        assert!(
            notice.contains("No free 60-minute slot"),
            "unexpected: {notice}"
        );
    }

    #[test]
    fn cycling_kind_persists_and_changes_the_proposals_kind_fit() {
        let day = date(2026, 11, 25);
        let block = day_block(day, 540, 600, BlockKind::Admin);
        let block_id = block.id;
        let deep = active_day_task(FIRST, "deep task", Kind::Deep, 30);
        let admin = active_day_task(SECOND, "admin task", Kind::Admin, 30);
        let deep_id = deep.id;
        let admin_id = admin.id;
        let mut controller = day_controller(vec![deep, admin], vec![block]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.selected_block = Some(block_id);
        assert_eq!(
            day_view.proposal.blocks[0].items[0].task_id, admin_id,
            "an Admin/Committed block proposes only Admin work"
        );

        assert_eq!(
            day_view.handle(DayKey::CycleKind, &mut controller),
            Some(DayAction::Changed)
        );

        let changed = controller.blocks(day)[0];
        assert_eq!(changed.kind, BlockKind::Deep);
        assert!(
            day_view.timeline.blocks[0].label.contains("Deep"),
            "the cached label must show the new kind"
        );
        let proposed: Vec<_> = day_view.proposal.blocks[0]
            .items
            .iter()
            .map(|item| item.task_id)
            .collect();
        assert_eq!(proposed, [deep_id], "kind fit follows the new block kind");

        assert_eq!(
            day_view.handle(DayKey::CycleKind, &mut controller),
            Some(DayAction::Changed)
        );
        assert_eq!(controller.blocks(day)[0].kind, BlockKind::Reactive);
        assert_eq!(
            day_view.handle(DayKey::CycleKind, &mut controller),
            Some(DayAction::Changed)
        );
        assert_eq!(controller.blocks(day)[0].kind, BlockKind::Admin);
    }

    #[test]
    fn toggling_flexibility_persists_and_a_committed_planned_block_stays_put() {
        let day = date(2026, 11, 25);
        let block = Block::new(
            day,
            900,
            960,
            BlockKind::Admin,
            Flexibility::Flexible,
            ts(1),
        )
        .unwrap();
        let block_id = block.id;
        let mut task = active_day_task(FIRST, "admin task", Kind::Admin, 30);
        task.block_id = Some(block_id);
        task.planned_order = Some(0);
        let task_id = task.id;
        let mut controller = day_controller(vec![task], vec![block]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.selected_block = Some(block_id);

        assert_eq!(
            day_view.handle(DayKey::ToggleFlexibility, &mut controller),
            Some(DayAction::Changed)
        );

        let changed = controller.blocks(day)[0];
        assert_eq!(changed.flexibility, Flexibility::Committed);
        assert!(day_view.timeline.blocks[0].label.contains("Committed"));
        assert_eq!(controller.get(task_id).unwrap().block_id, Some(block_id));

        controller
            .dispatch(Command::ReflowDay(day))
            .expect("re-flow must accept a now-committed block");
        let after = controller.blocks(day)[0];
        assert_eq!((after.start_min, after.end_min), (900, 960));
        assert_eq!(controller.get(task_id).unwrap().block_id, Some(block_id));

        assert_eq!(
            day_view.handle(DayKey::ToggleFlexibility, &mut controller),
            Some(DayAction::Changed)
        );
        assert_eq!(controller.blocks(day)[0].flexibility, Flexibility::Flexible);
    }

    #[test]
    fn kind_and_flexibility_keys_do_nothing_while_the_held_panel_owns_the_keys() {
        let day = date(2026, 11, 25);
        let block = day_block(day, 540, 600, BlockKind::Admin);
        let block_id = block.id;
        let mut controller = day_controller(Vec::new(), vec![block]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.selected_block = Some(block_id);
        day_view.handle(DayKey::HoldSelected, &mut controller);
        assert!(day_view.held_focused);

        assert_eq!(day_view.handle(DayKey::CycleKind, &mut controller), None);
        assert_eq!(
            day_view.handle(DayKey::ToggleFlexibility, &mut controller),
            None
        );

        let unchanged = controller.blocks(day)[0];
        assert_eq!(unchanged.kind, BlockKind::Admin);
        assert_eq!(unchanged.flexibility, Flexibility::Committed);
        assert!(day_view.notice.is_none());
    }

    #[test]
    fn deleting_an_empty_block_works_but_a_populated_one_is_refused() {
        let day = date(2026, 11, 25);
        let block = day_block(day, 540, 600, BlockKind::Deep);
        let task = active_day_task(FIRST, "deep task", Kind::Deep, 30);
        let mut controller = day_controller(vec![task], vec![block]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.handle(DayKey::AcceptBlock, &mut controller);

        assert_eq!(day_view.handle(DayKey::DeleteBlock, &mut controller), None);
        let notice = day_view.notice.as_deref().unwrap();
        assert!(notice.contains("planned tasks"), "unexpected: {notice}");
        assert_eq!(controller.blocks(day).len(), 1);

        let Change::BlockCreated(empty_id) = controller
            .dispatch(Command::CreateBlock {
                date: day,
                start_min: 780,
                end_min: 840,
                kind: BlockKind::Admin,
                flexibility: Flexibility::Flexible,
                project: None,
                section: None,
            })
            .unwrap()
        else {
            unreachable!()
        };
        day_view.refresh(&controller);
        day_view.selected_block = Some(empty_id);

        assert_eq!(
            day_view.handle(DayKey::DeleteBlock, &mut controller),
            Some(DayAction::Changed)
        );
        assert!(day_view.notice.is_none());
        assert_eq!(controller.blocks(day).len(), 1);
    }

    #[test]
    fn deleting_a_middle_block_selects_the_one_that_takes_its_place() {
        let day = date(2026, 11, 25);
        let first = day_block(day, 540, 600, BlockKind::Deep);
        let middle = day_block(day, 660, 720, BlockKind::Admin);
        let last = day_block(day, 780, 840, BlockKind::Admin);
        let first_id = first.id;
        let middle_id = middle.id;
        let last_id = last.id;
        let mut controller = day_controller(Vec::new(), vec![first, middle, last]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.selected_block = Some(middle_id);

        assert_eq!(
            day_view.handle(DayKey::DeleteBlock, &mut controller),
            Some(DayAction::Changed)
        );

        let remaining: Vec<_> = controller
            .blocks(day)
            .iter()
            .map(|block| block.id)
            .collect();
        assert_eq!(remaining, [first_id, last_id]);
        assert_eq!(day_view.selected_block, Some(last_id));
    }

    #[test]
    fn deleting_the_last_block_selects_the_previous_last() {
        let day = date(2026, 11, 25);
        let first = day_block(day, 540, 600, BlockKind::Deep);
        let last = day_block(day, 660, 720, BlockKind::Admin);
        let first_id = first.id;
        let last_id = last.id;
        let mut controller = day_controller(Vec::new(), vec![first, last]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.selected_block = Some(last_id);

        assert_eq!(
            day_view.handle(DayKey::DeleteBlock, &mut controller),
            Some(DayAction::Changed)
        );

        assert_eq!(controller.blocks(day).len(), 1);
        assert_eq!(day_view.selected_block, Some(first_id));
    }

    #[test]
    fn selection_wraps_within_the_timeline() {
        let day = date(2026, 11, 25);
        let first = day_block(day, 540, 600, BlockKind::Deep);
        let second = day_block(day, 660, 720, BlockKind::Deep);
        let first_id = first.id;
        let second_id = second.id;
        let mut controller = day_controller(Vec::new(), vec![first, second]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);

        assert_eq!(day_view.selected_block, Some(first_id));
        day_view.handle(DayKey::NextBlock, &mut controller);
        assert_eq!(day_view.selected_block, Some(second_id));
        day_view.handle(DayKey::NextBlock, &mut controller);
        assert_eq!(day_view.selected_block, Some(second_id));
        day_view.handle(DayKey::PrevBlock, &mut controller);
        assert_eq!(day_view.selected_block, Some(first_id));
        day_view.handle(DayKey::PrevBlock, &mut controller);
        assert_eq!(day_view.selected_block, Some(first_id));
    }

    #[test]
    fn held_count_comes_from_the_controller() {
        let day = date(2026, 11, 25);
        let task = active_day_task(FIRST, "held task", Kind::Deep, 30);
        let held = HeldItem {
            id: HeldId::new(),
            task_id: task.id,
            arrived_at: ts(10),
            expires_at: ts_within(day, 17, 0),
            proposed_action: ProposedAction::Defer,
            created_at: ts(10),
        };
        let controller = day_controller_with_held(vec![task], Vec::new(), vec![held]);
        let mut day_view = DayViewModel::new();

        day_view.refresh(&controller);

        assert_eq!(day_view.held_count, 1);
    }

    #[test]
    fn escape_asks_the_view_to_leave_the_day() {
        let mut controller = day_controller(Vec::new(), Vec::new());
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);

        assert_eq!(
            day_view.handle(DayKey::Escape, &mut controller),
            Some(DayAction::Leave)
        );
    }

    fn held_for(task: &Task, action: ProposedAction, arrived_ms: i64) -> HeldItem {
        HeldItem {
            id: HeldId::new(),
            task_id: task.id,
            arrived_at: ts(arrived_ms),
            expires_at: ts_within(date(2026, 11, 25), 17, 0),
            proposed_action: action,
            created_at: ts(arrived_ms),
        }
    }

    fn planned_day_task(id: &str, title: &str, kind: Kind, minutes: u16, block: BlockId) -> Task {
        let mut task = active_day_task(id, title, kind, minutes);
        task.block_id = Some(block);
        task.planned_order = Some(0);
        task
    }

    #[test]
    fn swap_resolution_moves_the_displaced_tasks_out_and_the_new_task_in() {
        let day = date(2026, 11, 25);
        let block = day_block(day, 540, 600, BlockKind::Deep);
        let block_id = block.id;
        let planned = planned_day_task(FIRST, "planned", Kind::Deep, 60, block_id);
        let planned_id = planned.id;
        let mut incoming = active_day_task(SECOND, "incoming", Kind::Deep, 30);
        incoming.priority = Priority::P1;
        let incoming_id = incoming.id;
        let held = held_for(&incoming, ProposedAction::Swap, 10);
        let mut controller =
            day_controller_with_held(vec![planned, incoming], vec![block], vec![held]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);

        assert_eq!(day_view.held.len(), 1);
        let row = &day_view.held[0];
        assert_eq!(row.title, "incoming");
        assert_eq!(row.proposed_action, ProposedAction::Swap);
        assert_eq!(row.cost, HeldCost::Displaces(60));
        assert_eq!(row.detail_label, "displaces 60 min");
        let held_id = row.id;

        assert_eq!(day_view.handle(DayKey::HoldSelected, &mut controller), None);
        assert!(day_view.held_focused);

        assert_eq!(
            day_view.handle(DayKey::ResolveSwap, &mut controller),
            None,
            "the first swap key only opens the preview"
        );
        let (preview_id, preview) = day_view.held_preview.as_ref().unwrap();
        assert_eq!(*preview_id, held_id);
        assert_eq!(preview.block_id, block_id);
        assert_eq!(day_view.held_preview_rows.len(), 1);
        let displaced = &day_view.held_preview_rows[0];
        assert_eq!(displaced.title, "planned");
        assert_eq!(displaced.minutes, 60);
        assert_eq!(displaced.next_fit, None, "no other block can take it");
        assert!(controller.get(incoming_id).unwrap().block_id.is_none());

        assert_eq!(
            day_view.handle(DayKey::ResolveSwap, &mut controller),
            Some(DayAction::Changed),
            "notice: {:?}",
            day_view.notice
        );
        assert_eq!(controller.get(planned_id).unwrap().block_id, None);
        assert_eq!(
            controller.get(incoming_id).unwrap().block_id,
            Some(block_id)
        );
        assert_eq!(day_view.held, Vec::new());
        assert_eq!(day_view.held_count, 0);
        assert!(day_view.held_focused);
        assert!(day_view.held_preview.is_none());
    }

    #[test]
    fn defer_falls_back_to_tomorrow_when_today_has_no_fit() {
        let day = date(2026, 11, 25);
        let tomorrow = date(2026, 11, 26);
        let today_block = day_block(day, 540, 600, BlockKind::Deep);
        let tomorrow_block = day_block(tomorrow, 540, 600, BlockKind::Deep);
        let tomorrow_id = tomorrow_block.id;
        let filler = planned_day_task(FIRST, "filler", Kind::Deep, 60, today_block.id);
        let mut incoming = active_day_task(SECOND, "incoming", Kind::Deep, 30);
        incoming.priority = Priority::P1;
        let incoming_id = incoming.id;
        let held = held_for(&incoming, ProposedAction::Defer, 10);
        let mut controller = day_controller_with_held(
            vec![filler, incoming],
            vec![today_block, tomorrow_block],
            vec![held],
        );
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.handle(DayKey::HoldSelected, &mut controller);

        assert_eq!(
            day_view.handle(DayKey::ResolveDefer, &mut controller),
            Some(DayAction::Changed),
            "notice: {:?}",
            day_view.notice
        );

        assert_eq!(
            controller.get(incoming_id).unwrap().block_id,
            Some(tomorrow_id)
        );
        assert_eq!(day_view.held, Vec::new());
        assert_eq!(day_view.held_count, 0);
    }

    #[test]
    fn held_panel_opens_selects_and_moves_between_items() {
        let first = active_day_task(FIRST, "first held", Kind::Deep, 30);
        let second = active_day_task(SECOND, "second held", Kind::Deep, 30);
        let first_held = held_for(&first, ProposedAction::Defer, 10);
        let second_held = held_for(&second, ProposedAction::Defer, 20);
        let first_id = first_held.id;
        let second_id = second_held.id;
        let mut controller = day_controller_with_held(
            vec![first, second],
            Vec::new(),
            vec![first_held, second_held],
        );
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);

        assert_eq!(day_view.held_count, 2);
        assert!(!day_view.held_focused);
        assert_eq!(day_view.selected_block, None);

        assert_eq!(day_view.handle(DayKey::HoldSelected, &mut controller), None);
        assert!(day_view.held_focused);
        assert_eq!(day_view.selected_held, Some(first_id));

        assert_eq!(day_view.handle(DayKey::NextHeld, &mut controller), None);
        assert_eq!(day_view.selected_held, Some(second_id));
        assert_eq!(day_view.handle(DayKey::NextHeld, &mut controller), None);
        assert_eq!(day_view.selected_held, Some(second_id));
        assert_eq!(day_view.handle(DayKey::PrevHeld, &mut controller), None);
        assert_eq!(day_view.selected_held, Some(first_id));

        assert_eq!(
            day_view.handle(DayKey::Escape, &mut controller),
            None,
            "Escape closes the panel before leaving the day"
        );
        assert!(!day_view.held_focused);
        assert_eq!(
            day_view.handle(DayKey::Escape, &mut controller),
            Some(DayAction::Leave)
        );
    }

    #[test]
    fn swap_preview_lists_each_displaced_task_and_its_next_fit() {
        let day = date(2026, 11, 25);
        let full = day_block(day, 540, 600, BlockKind::Deep);
        let spare = day_block(day, 660, 720, BlockKind::Deep);
        let spare_id = spare.id;
        let planned = planned_day_task(FIRST, "planned", Kind::Deep, 60, full.id);
        let mut incoming = active_day_task(SECOND, "incoming", Kind::Deep, 30);
        incoming.priority = Priority::P1;
        let held = held_for(&incoming, ProposedAction::Swap, 10);
        let mut controller =
            day_controller_with_held(vec![planned, incoming], vec![full, spare], vec![held]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.handle(DayKey::HoldSelected, &mut controller);

        assert_eq!(day_view.handle(DayKey::ResolveSwap, &mut controller), None);

        assert_eq!(day_view.held_preview_rows.len(), 1);
        let row = &day_view.held_preview_rows[0];
        assert_eq!(row.title, "planned");
        assert_eq!(row.minutes, 60);
        assert_eq!(row.next_fit, Some(spare_id));
    }

    #[test]
    fn escape_closes_an_open_swap_preview_first() {
        let day = date(2026, 11, 25);
        let block = day_block(day, 540, 600, BlockKind::Deep);
        let planned = planned_day_task(FIRST, "planned", Kind::Deep, 60, block.id);
        let mut incoming = active_day_task(SECOND, "incoming", Kind::Deep, 30);
        incoming.priority = Priority::P1;
        let held = held_for(&incoming, ProposedAction::Swap, 10);
        let mut controller =
            day_controller_with_held(vec![planned, incoming], vec![block], vec![held]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.handle(DayKey::HoldSelected, &mut controller);
        day_view.handle(DayKey::ResolveSwap, &mut controller);
        assert!(day_view.held_preview.is_some());

        assert_eq!(day_view.handle(DayKey::Escape, &mut controller), None);

        assert!(day_view.held_preview.is_none());
        assert!(
            day_view.held_focused,
            "the item stays selected after cancel"
        );
        assert_eq!(day_view.held_count, 1);
    }

    #[test]
    fn a_failed_swap_keeps_the_held_item_and_selection() {
        let day = date(2026, 11, 25);
        let block = day_block(day, 540, 600, BlockKind::Deep);
        let block_id = block.id;
        let planned = planned_day_task(FIRST, "planned", Kind::Deep, 60, block_id);
        let planned_id = planned.id;
        let mut incoming = active_day_task(SECOND, "incoming", Kind::Deep, 30);
        incoming.priority = Priority::P1;
        let held = held_for(&incoming, ProposedAction::Swap, 10);
        let held_id = held.id;
        let mut controller =
            day_controller_with_held(vec![planned, incoming], vec![block], vec![held]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.handle(DayKey::HoldSelected, &mut controller);
        day_view.handle(DayKey::ResolveSwap, &mut controller);
        assert!(day_view.held_preview.is_some());

        // Remove the plan the preview was built from, so confirmation fails.
        controller
            .dispatch(Command::UnplanTask(planned_id))
            .unwrap();
        controller.dispatch(Command::DeleteBlock(block_id)).unwrap();

        assert_eq!(day_view.handle(DayKey::ResolveSwap, &mut controller), None);

        assert_eq!(day_view.held_count, 1);
        assert_eq!(day_view.held.len(), 1);
        assert_eq!(day_view.selected_held, Some(held_id));
        let notice = day_view.notice.as_deref().unwrap();
        assert!(
            notice.contains("Could not resolve the held item"),
            "unexpected: {notice}"
        );
    }

    #[test]
    fn a_swap_with_no_fit_is_reported_and_the_item_stays() {
        let mut incoming = active_day_task(FIRST, "incoming", Kind::Deep, 30);
        incoming.priority = Priority::P1;
        let held = held_for(&incoming, ProposedAction::Swap, 10);
        let held_id = held.id;
        let mut controller = day_controller_with_held(vec![incoming], Vec::new(), vec![held]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.handle(DayKey::HoldSelected, &mut controller);

        assert_eq!(day_view.handle(DayKey::ResolveSwap, &mut controller), None);

        assert!(day_view.held_preview.is_none());
        assert_eq!(day_view.selected_held, Some(held_id));
        assert_eq!(day_view.held_count, 1);
        let notice = day_view.notice.as_deref().unwrap();
        assert!(notice.contains("No swap fits"), "unexpected: {notice}");
    }

    #[test]
    fn dismiss_removes_the_item_without_touching_the_plan() {
        let day = date(2026, 11, 25);
        let block = day_block(day, 540, 600, BlockKind::Deep);
        let block_id = block.id;
        let planned = planned_day_task(FIRST, "planned", Kind::Deep, 30, block_id);
        let planned_id = planned.id;
        let mut incoming = active_day_task(SECOND, "incoming", Kind::Deep, 30);
        incoming.priority = Priority::P1;
        let held = held_for(&incoming, ProposedAction::Defer, 10);
        let mut controller =
            day_controller_with_held(vec![planned, incoming], vec![block], vec![held]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.handle(DayKey::HoldSelected, &mut controller);

        assert_eq!(
            day_view.handle(DayKey::ResolveDismiss, &mut controller),
            Some(DayAction::Changed)
        );

        assert_eq!(controller.get(planned_id).unwrap().block_id, Some(block_id));
        assert_eq!(day_view.held, Vec::new());
    }

    #[test]
    fn dismiss_does_not_reflow_a_flexible_block() {
        let day = date(2026, 11, 25);
        let block = Block::new(
            day,
            660,
            720,
            BlockKind::Admin,
            Flexibility::Flexible,
            ts(1),
        )
        .unwrap();
        let block_id = block.id;
        let incoming = active_day_task(FIRST, "incoming", Kind::Admin, 30);
        let held = held_for(&incoming, ProposedAction::Defer, 10);
        let mut controller = day_controller_with_held(vec![incoming], vec![block], vec![held]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.handle(DayKey::HoldSelected, &mut controller);

        assert_eq!(
            day_view.handle(DayKey::ResolveDismiss, &mut controller),
            Some(DayAction::Changed)
        );

        let after = controller.blocks(day)[0];
        assert_eq!(after.id, block_id);
        assert_eq!(
            (after.start_min, after.end_min),
            (660, 720),
            "dismiss must not re-flow a flexible block to 07:00"
        );
    }

    #[test]
    fn defer_without_any_fit_reports_and_removes_the_item() {
        let mut incoming = active_day_task(FIRST, "incoming", Kind::Deep, 30);
        incoming.priority = Priority::P1;
        let held = held_for(&incoming, ProposedAction::Defer, 10);
        let mut controller = day_controller_with_held(vec![incoming], Vec::new(), vec![held]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.handle(DayKey::HoldSelected, &mut controller);

        assert_eq!(
            day_view.handle(DayKey::ResolveDefer, &mut controller),
            Some(DayAction::Changed)
        );

        assert_eq!(day_view.held, Vec::new());
        let notice = day_view.notice.as_deref().unwrap();
        assert!(notice.contains("Left unplanned"), "unexpected: {notice}");
    }

    #[test]
    fn held_cost_reports_no_fit_free_fit_and_displacement() {
        let mut incoming = active_day_task(FIRST, "incoming", Kind::Deep, 30);
        incoming.priority = Priority::P1;
        let held = held_for(&incoming, ProposedAction::Swap, 10);
        let controller = day_controller_with_held(vec![incoming], Vec::new(), vec![held]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        assert_eq!(day_view.held[0].cost, HeldCost::NoFit);
        assert_eq!(day_view.held[0].detail_label, "no swap fits — defer");

        let day = date(2026, 11, 25);
        let block = day_block(day, 540, 600, BlockKind::Deep);
        let mut incoming = active_day_task(FIRST, "incoming", Kind::Deep, 30);
        incoming.priority = Priority::P1;
        let held = held_for(&incoming, ProposedAction::Swap, 10);
        let controller = day_controller_with_held(vec![incoming], vec![block], vec![held]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        assert_eq!(day_view.held[0].cost, HeldCost::FitsFree);
        assert_eq!(day_view.held[0].detail_label, "fits without displacing");

        let full = day_block(day, 540, 600, BlockKind::Deep);
        let planned = planned_day_task(FIRST, "planned", Kind::Deep, 60, full.id);
        let mut incoming = active_day_task(SECOND, "incoming", Kind::Deep, 30);
        incoming.priority = Priority::P1;
        let held = held_for(&incoming, ProposedAction::Swap, 10);
        let controller = day_controller_with_held(vec![planned, incoming], vec![full], vec![held]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        assert_eq!(day_view.held[0].cost, HeldCost::Displaces(60));
        assert_eq!(day_view.held[0].detail_label, "displaces 60 min");
    }

    #[test]
    fn confirming_a_preview_after_the_selection_moved_does_nothing() {
        let day = date(2026, 11, 25);
        let block = day_block(day, 540, 600, BlockKind::Deep);
        let block_id = block.id;
        let planned = planned_day_task(FIRST, "planned", Kind::Deep, 60, block_id);
        let planned_id = planned.id;
        let mut first = active_day_task(SECOND, "first", Kind::Deep, 30);
        first.priority = Priority::P1;
        let first_id = first.id;
        let mut second = active_day_task(THIRD, "second", Kind::Deep, 30);
        second.priority = Priority::P1;
        let second_id = second.id;
        let first_held = held_for(&first, ProposedAction::Swap, 10);
        let second_held = held_for(&second, ProposedAction::Swap, 20);
        let second_held_id = second_held.id;
        let mut controller = day_controller_with_held(
            vec![planned, first, second],
            vec![block],
            vec![first_held, second_held],
        );
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.handle(DayKey::HoldSelected, &mut controller);
        day_view.handle(DayKey::ResolveSwap, &mut controller);
        assert!(day_view.held_preview.is_some());

        day_view.selected_held = Some(second_held_id);
        assert_eq!(day_view.handle(DayKey::ResolveSwap, &mut controller), None);

        assert!(day_view.held_preview.is_none());
        assert_eq!(day_view.held_count, 2);
        assert_eq!(controller.get(first_id).unwrap().block_id, None);
        assert_eq!(controller.get(second_id).unwrap().block_id, None);
        assert_eq!(controller.get(planned_id).unwrap().block_id, Some(block_id));
    }

    #[test]
    fn held_panel_can_open_empty_and_closes_before_leaving() {
        let mut controller = day_controller(Vec::new(), Vec::new());
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);

        assert_eq!(day_view.handle(DayKey::HoldSelected, &mut controller), None);
        assert!(day_view.held_focused);
        assert_eq!(day_view.selected_held, None);
        assert_eq!(day_view.handle(DayKey::NextHeld, &mut controller), None);
        assert_eq!(day_view.selected_held, None);

        assert_eq!(day_view.handle(DayKey::Escape, &mut controller), None);
        assert!(!day_view.held_focused);
        assert_eq!(
            day_view.handle(DayKey::Escape, &mut controller),
            Some(DayAction::Leave)
        );
    }

    #[test]
    fn held_footer_and_day_map_never_offer_d_as_defer() {
        assert!(HELD_FOOTER_HINTS.contains(&"f defer"));
        assert!(
            !HELD_FOOTER_HINTS.iter().any(|hint| hint.starts_with('d')),
            "the held legend must not advertise d"
        );
        assert!(DAY_FOOTER_HINTS.contains(&"d delete"));
        assert!(DAY_FOOTER_HINTS.contains(&"t kind"));
        assert!(DAY_FOOTER_HINTS.contains(&"u unplan"));
        assert!(DAY_FOOTER_HINTS.contains(&"j k task"));
        assert!(DAY_FOOTER_HINTS.contains(&"[ ] block"));
        assert!(DAY_FOOTER_HINTS.contains(&"c commit"));
        assert!(
            !DAY_FOOTER_HINTS.iter().any(|hint| hint.contains("f defer")),
            "the normal legend must not advertise a held-only key"
        );
        assert_eq!(day_key_for(true, "f"), Some(DayKey::ResolveDefer));
        assert_eq!(day_key_for(true, "d"), None);
        assert_eq!(day_key_for(true, "k"), Some(DayKey::PrevHeld));
        assert_eq!(day_key_for(true, "c"), None);
        assert_eq!(day_key_for(true, "t"), None);
        assert_eq!(day_key_for(true, "u"), None);
        assert_eq!(day_key_for(true, "s"), Some(DayKey::ResolveSwap));
        assert_eq!(day_key_for(true, "x"), Some(DayKey::ResolveDismiss));
        assert_eq!(day_key_for(false, "d"), Some(DayKey::DeleteBlock));
        assert_eq!(day_key_for(false, "f"), None);
        assert_eq!(day_key_for(false, "j"), Some(DayKey::NextTask));
        assert_eq!(day_key_for(false, "k"), Some(DayKey::PrevTask));
        assert_eq!(day_key_for(false, "t"), Some(DayKey::CycleKind));
        assert_eq!(day_key_for(false, "u"), Some(DayKey::UnplanTask));
        assert_eq!(day_key_for(false, "["), Some(DayKey::PrevBlock));
        assert_eq!(day_key_for(false, "]"), Some(DayKey::NextBlock));
        assert_eq!(day_key_for(false, "up"), Some(DayKey::PrevBlock));
        assert_eq!(day_key_for(false, "c"), Some(DayKey::ToggleFlexibility));
    }

    #[test]
    fn refresh_rebuilds_held_rows_and_drops_resolved_items() {
        let first = active_day_task(FIRST, "first held", Kind::Deep, 30);
        let first_id = first.id;
        let held = held_for(&first, ProposedAction::Defer, 10);
        let held_id = held.id;
        let mut controller = day_controller_with_held(vec![first], Vec::new(), vec![held]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.handle(DayKey::HoldSelected, &mut controller);
        assert_eq!(day_view.selected_held, Some(held_id));

        controller
            .dispatch(Command::ResolveHeld {
                id: held_id,
                action: HeldResolution::Dismiss,
            })
            .unwrap();
        day_view.refresh(&controller);

        assert_eq!(day_view.held, Vec::new());
        assert_eq!(day_view.held_count, 0);
        assert_eq!(day_view.selected_held, None);
        assert!(day_view.held_focused, "the empty panel is a real state");
        assert_eq!(controller.get(first_id).unwrap().state, State::Active);
    }

    #[test]
    fn task_cursor_navigates_planned_work_clamps_and_resets_per_block() {
        let day = date(2026, 11, 25);
        let first_block = day_block(day, 540, 600, BlockKind::Deep);
        let empty_block = day_block(day, 660, 720, BlockKind::Admin);
        let first_block_id = first_block.id;
        let empty_block_id = empty_block.id;
        let mut first = planned_day_task(FIRST, "first", Kind::Deep, 10, first_block_id);
        first.planned_order = Some(0);
        let first_id = first.id;
        let mut second = planned_day_task(SECOND, "second", Kind::Deep, 10, first_block_id);
        second.planned_order = Some(1);
        let second_id = second.id;
        let mut third = planned_day_task(THIRD, "third", Kind::Deep, 10, first_block_id);
        third.planned_order = Some(2);
        let third_id = third.id;
        let mut controller =
            day_controller(vec![third, first, second], vec![first_block, empty_block]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);

        assert_eq!(day_view.selected_block, Some(first_block_id));
        assert_eq!(day_view.selected_task, Some(first_id));

        day_view.handle(DayKey::NextTask, &mut controller);
        assert_eq!(day_view.selected_task, Some(second_id));
        day_view.handle(DayKey::NextTask, &mut controller);
        assert_eq!(day_view.selected_task, Some(third_id));
        day_view.handle(DayKey::NextTask, &mut controller);
        assert_eq!(day_view.selected_task, Some(third_id), "clamped at the end");
        day_view.handle(DayKey::PrevTask, &mut controller);
        assert_eq!(day_view.selected_task, Some(second_id));
        day_view.handle(DayKey::PrevTask, &mut controller);
        assert_eq!(day_view.selected_task, Some(first_id));
        day_view.handle(DayKey::PrevTask, &mut controller);
        assert_eq!(day_view.selected_task, Some(first_id), "clamped at the top");

        day_view.handle(DayKey::NextBlock, &mut controller);
        assert_eq!(day_view.selected_block, Some(empty_block_id));
        assert_eq!(day_view.selected_task, None, "an empty block has no cursor");

        day_view.handle(DayKey::PrevBlock, &mut controller);
        assert_eq!(day_view.selected_block, Some(first_block_id));
        assert_eq!(
            day_view.selected_task,
            Some(first_id),
            "the cursor restarts on the block's first planned task"
        );
    }

    // Calendar events on the Day timeline.

    fn work_calendar() -> tally_core::CalendarRef {
        tally_core::CalendarRef {
            id: "work".into(),
            account: "me@example.com".into(),
            title: "Work".into(),
        }
    }

    fn calendar_event(title: &str, start: Timestamp, end: Timestamp) -> tally_core::CalendarEvent {
        tally_core::CalendarEvent {
            calendar: work_calendar(),
            calendar_color: "#3366CC".into(),
            title: title.into(),
            start,
            end,
            all_day: false,
            declined: false,
        }
    }

    /// Switches the work calendar on, with the given all-day switch.
    fn show_work_calendar(controller: &mut Controller<MemSink>, show_all_day: bool) {
        let mut prefs = tally_core::CalendarPrefs {
            show_all_day,
            ..tally_core::CalendarPrefs::default()
        };
        prefs.set_enabled(&work_calendar(), true);
        controller
            .dispatch(Command::SetCalendarPrefs(prefs))
            .unwrap();
    }

    /// Opens today in a fresh view, hands it `events` in UTC, and refreshes.
    fn day_with_events(
        controller: &Controller<MemSink>,
        events: Vec<tally_core::CalendarEvent>,
    ) -> DayViewModel {
        let mut day_view = DayViewModel::new();
        day_view.refresh(controller);
        assert!(day_view.set_calendar_events(day_view.date, events, jiff::tz::TimeZone::UTC));
        day_view.refresh(controller);
        day_view
    }

    /// Block 09:00–11:00 holding a 60-minute task then a 30-minute task.
    fn block_with_two_tasks() -> (Controller<MemSink>, BlockId, TaskId, TaskId) {
        let block = day_block(date(2026, 11, 25), 540, 660, BlockKind::Deep);
        let block_id = block.id;
        let first = planned_day_task(FIRST, "first", Kind::Deep, 60, block_id);
        let mut second = planned_day_task(SECOND, "second", Kind::Deep, 30, block_id);
        second.planned_order = Some(1);
        let (first_id, second_id) = (first.id, second.id);
        let mut controller = day_controller(vec![first, second], vec![block]);
        show_work_calendar(&mut controller, false);
        (controller, block_id, first_id, second_id)
    }

    #[test]
    fn day_rows_show_an_event_inside_its_block_before_the_task_at_the_same_minute() {
        let (controller, _, _, _) = block_with_two_tasks();
        let today = date(2026, 11, 25);
        let event = calendar_event("Standup", ts_within(today, 10, 0), ts_within(today, 10, 30));
        let day_view = day_with_events(&controller, vec![event]);

        let block = &day_view.timeline.blocks[0];
        assert_eq!(block.items.len(), 2);
        assert_eq!(
            block.events,
            vec![BlockEvent {
                before_item: 1,
                row: DayEventRow {
                    start_min: 600,
                    time_label: "10:00–10:30".into(),
                    title: "Standup".into(),
                    calendar_name: "Work".into(),
                    calendar_color: "#3366CC".into(),
                    note: String::new(),
                },
            }]
        );
        assert_eq!(day_view.timeline.gap_events, Vec::<GapEvent>::new());
    }

    #[test]
    fn day_rows_put_a_late_event_after_the_last_task() {
        let (controller, _, _, _) = block_with_two_tasks();
        let today = date(2026, 11, 25);
        let event = calendar_event("Call", ts_within(today, 10, 45), ts_within(today, 10, 55));
        let day_view = day_with_events(&controller, vec![event]);

        let block = &day_view.timeline.blocks[0];
        assert_eq!(block.events.len(), 1);
        assert_eq!(usize::from(block.events[0].before_item), block.items.len());
    }

    #[test]
    fn day_rows_note_continued_and_continues_after() {
        let today = date(2026, 11, 25);
        let blocks = vec![
            day_block(today, 540, 600, BlockKind::Deep),
            day_block(today, 600, 660, BlockKind::Reactive),
            day_block(today, 660, 720, BlockKind::Admin),
        ];
        let mut controller = day_controller(Vec::new(), blocks);
        show_work_calendar(&mut controller, false);
        let event = calendar_event("Offsite", ts_within(today, 9, 30), ts_within(today, 11, 30));
        let day_view = day_with_events(&controller, vec![event]);

        let notes: Vec<&str> = day_view
            .timeline
            .blocks
            .iter()
            .map(|block| block.events[0].row.note.as_str())
            .collect();
        assert_eq!(
            notes,
            vec![
                "continues after",
                "continued · continues after",
                "continued"
            ]
        );
    }

    #[test]
    fn day_rows_place_gap_events_after_the_previous_block() {
        let today = date(2026, 11, 25);
        let morning = day_block(today, 540, 600, BlockKind::Deep);
        let morning_id = morning.id;
        let afternoon = day_block(today, 720, 780, BlockKind::Admin);
        let mut controller = day_controller(Vec::new(), vec![morning, afternoon]);
        show_work_calendar(&mut controller, false);
        let early = calendar_event("Gym", ts_within(today, 7, 0), ts_within(today, 8, 0));
        let lunch = calendar_event("Lunch", ts_within(today, 10, 0), ts_within(today, 11, 0));
        let day_view = day_with_events(&controller, vec![lunch, early]);

        let gaps: Vec<(Option<BlockId>, &str, &str)> = day_view
            .timeline
            .gap_events
            .iter()
            .map(|gap| {
                (
                    gap.after_block,
                    gap.row.title.as_str(),
                    gap.row.note.as_str(),
                )
            })
            .collect();
        assert_eq!(
            gaps,
            vec![(None, "Gym", ""), (Some(morning_id), "Lunch", "")]
        );
        assert!(
            day_view
                .timeline
                .blocks
                .iter()
                .all(|block| block.events.is_empty())
        );
    }

    #[test]
    fn day_rows_list_events_on_a_day_without_blocks() {
        let today = date(2026, 11, 25);
        let mut controller = day_controller(Vec::new(), Vec::new());
        show_work_calendar(&mut controller, false);
        let events = vec![
            calendar_event("One", ts_within(today, 9, 0), ts_within(today, 10, 0)),
            calendar_event("Two", ts_within(today, 14, 0), ts_within(today, 15, 0)),
        ];
        let day_view = day_with_events(&controller, events);

        let gaps = &day_view.timeline.gap_events;
        assert_eq!(gaps.len(), 2);
        assert!(gaps.iter().all(|gap| gap.after_block.is_none()));
        assert_eq!(gaps[1].row.time_label, "14:00–15:00");
    }

    #[test]
    fn day_rows_hide_disabled_calendars_declined_and_all_day_by_default() {
        let today = date(2026, 11, 25);
        let mut controller = day_controller(Vec::new(), Vec::new());
        show_work_calendar(&mut controller, false);
        let shown = calendar_event("Shown", ts_within(today, 9, 0), ts_within(today, 10, 0));
        let mut other_calendar = shown.clone();
        other_calendar.title = "Home".into();
        other_calendar.calendar = tally_core::CalendarRef {
            id: "home".into(),
            account: "me@example.com".into(),
            title: "Home".into(),
        };
        let mut declined = shown.clone();
        declined.title = "Declined".into();
        declined.declined = true;
        let mut all_day = calendar_event(
            "Ana's birthday",
            ts_within(today, 0, 0),
            ts_within(date(2026, 11, 26), 0, 0),
        );
        all_day.all_day = true;
        let day_view = day_with_events(&controller, vec![other_calendar, declined, all_day, shown]);

        let titles: Vec<&str> = day_view
            .timeline
            .gap_events
            .iter()
            .map(|gap| gap.row.title.as_str())
            .collect();
        assert_eq!(titles, vec!["Shown"]);
        assert_eq!(day_view.timeline.all_day, Vec::<String>::new());
    }

    #[test]
    fn day_rows_show_all_day_titles_when_switched_on() {
        let today = date(2026, 11, 25);
        let mut controller = day_controller(Vec::new(), Vec::new());
        show_work_calendar(&mut controller, true);
        let mut birthday = calendar_event(
            "Ana's birthday",
            ts_within(today, 0, 0),
            ts_within(date(2026, 11, 26), 0, 0),
        );
        birthday.all_day = true;
        let day_view = day_with_events(&controller, vec![birthday]);

        assert_eq!(day_view.timeline.all_day, vec!["Ana's birthday".to_owned()]);
        assert_eq!(day_view.timeline.gap_events, Vec::<GapEvent>::new());
    }

    #[test]
    fn calendar_events_for_another_date_are_refused() {
        let today = date(2026, 11, 25);
        let mut controller = day_controller(Vec::new(), Vec::new());
        show_work_calendar(&mut controller, false);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        let tomorrow = date(2026, 11, 26);
        let event = calendar_event(
            "Later",
            ts_within(tomorrow, 9, 0),
            ts_within(tomorrow, 10, 0),
        );

        assert!(!day_view.set_calendar_events(tomorrow, vec![event], jiff::tz::TimeZone::UTC));
        day_view.refresh(&controller);
        assert_eq!(day_view.date, today);
        assert_eq!(day_view.timeline.gap_events, Vec::<GapEvent>::new());
    }

    #[test]
    fn opening_another_day_clears_events() {
        let today = date(2026, 11, 25);
        let mut controller = day_controller(Vec::new(), Vec::new());
        show_work_calendar(&mut controller, false);
        let event = calendar_event("Today", ts_within(today, 9, 0), ts_within(today, 10, 0));
        let mut day_view = day_with_events(&controller, vec![event]);
        assert_eq!(day_view.timeline.gap_events.len(), 1);

        day_view.open(date(2026, 11, 26), &mut controller).unwrap();
        assert_eq!(day_view.timeline.gap_events, Vec::<GapEvent>::new());
        day_view.open(today, &mut controller).unwrap();
        assert!(
            day_view.timeline.gap_events.is_empty(),
            "events for a day are dropped once another day opens"
        );
    }

    #[test]
    fn cursor_never_lands_on_an_event_row() {
        let (mut controller, block_id, first_id, second_id) = block_with_two_tasks();
        let today = date(2026, 11, 25);
        let events = vec![
            calendar_event("Before", ts_within(today, 9, 0), ts_within(today, 9, 15)),
            calendar_event("Between", ts_within(today, 10, 0), ts_within(today, 10, 15)),
            calendar_event("After", ts_within(today, 10, 45), ts_within(today, 10, 55)),
        ];
        let mut day_view = day_with_events(&controller, events);
        assert_eq!(day_view.timeline.blocks[0].events.len(), 3);
        assert_eq!(day_view.selected_block, Some(block_id));
        assert_eq!(day_view.selected_task, Some(first_id));

        let keys = ["j", "j", "j", "k", "k", "k", "j", "k"];
        let mut seen = Vec::new();
        for key in keys {
            let key = day_key_for(false, key).unwrap();
            day_view.handle(key, &mut controller);
            seen.push(day_view.selected_task);
        }
        assert_eq!(
            seen,
            vec![
                Some(second_id),
                Some(second_id),
                Some(second_id),
                Some(first_id),
                Some(first_id),
                Some(first_id),
                Some(second_id),
                Some(first_id),
            ]
        );
    }

    #[test]
    fn unplanning_the_highlighted_task_moves_the_cursor_and_leaves_the_block() {
        let day = date(2026, 11, 25);
        let block = day_block(day, 540, 600, BlockKind::Deep);
        let block_id = block.id;
        let mut first = planned_day_task(FIRST, "first", Kind::Deep, 10, block_id);
        first.planned_order = Some(0);
        let first_id = first.id;
        let mut second = planned_day_task(SECOND, "second", Kind::Deep, 10, block_id);
        second.planned_order = Some(1);
        let second_id = second.id;
        let mut third = planned_day_task(THIRD, "third", Kind::Deep, 10, block_id);
        third.planned_order = Some(2);
        let third_id = third.id;
        let mut controller = day_controller(vec![first, second, third], vec![block]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.handle(DayKey::NextTask, &mut controller);
        assert_eq!(day_view.selected_task, Some(second_id));

        assert_eq!(
            day_view.handle(DayKey::UnplanTask, &mut controller),
            Some(DayAction::Changed)
        );
        assert_eq!(controller.get(second_id).unwrap().block_id, None);
        assert_eq!(
            day_view.selected_task,
            Some(third_id),
            "the cursor follows the row that moved into place"
        );

        assert_eq!(
            day_view.handle(DayKey::UnplanTask, &mut controller),
            Some(DayAction::Changed)
        );
        assert_eq!(controller.get(third_id).unwrap().block_id, None);
        assert_eq!(
            day_view.selected_task,
            Some(first_id),
            "the cursor clamps at the end"
        );

        assert_eq!(
            day_view.handle(DayKey::UnplanTask, &mut controller),
            Some(DayAction::Changed)
        );
        assert_eq!(controller.get(first_id).unwrap().block_id, None);
        assert_eq!(day_view.selected_task, None);
        assert_eq!(controller.blocks(day).len(), 1, "the block itself remains");
        assert!(day_view.notice.is_none());
    }

    #[test]
    fn held_keys_keep_navigating_held_items_and_never_unplan() {
        let day = date(2026, 11, 25);
        let block = day_block(day, 540, 600, BlockKind::Deep);
        let block_id = block.id;
        let planned = planned_day_task(FIRST, "planned", Kind::Deep, 30, block_id);
        let planned_id = planned.id;
        let first_held = active_day_task(SECOND, "first held", Kind::Deep, 30);
        let first_held_item = held_for(&first_held, ProposedAction::Defer, 10);
        let first_held_id = first_held_item.id;
        let second_held = active_day_task(THIRD, "second held", Kind::Deep, 30);
        let second_held_item = held_for(&second_held, ProposedAction::Defer, 20);
        let second_held_id = second_held_item.id;
        let mut controller = day_controller_with_held(
            vec![planned, first_held, second_held],
            vec![block],
            vec![first_held_item, second_held_item],
        );
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.handle(DayKey::HoldSelected, &mut controller);

        assert_eq!(day_key_for(true, "j"), Some(DayKey::NextHeld));
        assert_eq!(day_key_for(true, "k"), Some(DayKey::PrevHeld));
        assert_eq!(day_key_for(true, "u"), None);
        let cursor = day_view.selected_task;
        day_view.handle(DayKey::NextHeld, &mut controller);
        assert_eq!(day_view.selected_held, Some(second_held_id));
        assert_eq!(day_view.selected_task, cursor, "the task cursor stays put");
        day_view.handle(DayKey::PrevHeld, &mut controller);
        assert_eq!(day_view.selected_held, Some(first_held_id));

        assert_eq!(day_view.handle(DayKey::UnplanTask, &mut controller), None);
        assert_eq!(
            controller.get(planned_id).unwrap().block_id,
            Some(block_id),
            "u must not unplan while the held panel owns the keys"
        );
        assert!(day_view.notice.is_none());
    }

    /// A deep block that one proposal fills, so the second deep task is left
    /// in the Not planned lane although the block still has room for accepted
    /// work.
    #[test]
    fn the_block_picker_says_which_blocks_can_take_the_task_and_why_not() {
        use crate::block_plan::{BlockChoiceStatus, block_choices, plan_into, unplan};
        let day = date(2026, 11, 25);
        let deep = day_block(day, 600, 660, BlockKind::Deep);
        let small = day_block(day, 660, 690, BlockKind::Deep);
        let admin = day_block(day, 720, 780, BlockKind::Admin);
        let roomy = flexible_day_block(day, 840, 960, BlockKind::Admin);
        let task = active_day_task(FIRST, "write", Kind::Deep, 45);
        let ids = (deep.id, small.id, admin.id, roomy.id);
        let mut controller = day_controller(vec![task.clone()], vec![deep, small, admin, roomy]);

        let choices = block_choices(&controller, task.id, day);
        let statuses: Vec<BlockChoiceStatus> = choices.blocks.iter().map(|b| b.status).collect();
        assert_eq!(
            statuses,
            vec![
                BlockChoiceStatus::Open,
                BlockChoiceStatus::Full,
                BlockChoiceStatus::WrongKind,
                BlockChoiceStatus::Open,
            ],
            "a flexible block of another kind still takes it"
        );
        assert_eq!(choices.blocks[0].title, "10:00–11:00 · Deep");
        assert_eq!(choices.blocks[0].detail, "0 of 60 min planned");
        assert_eq!(choices.blocks[2].detail, "Admin work only");
        assert_eq!(choices.current_label, None);

        plan_into(&mut controller, task.id, ids.3).unwrap();
        let choices = block_choices(&controller, task.id, day);
        assert_eq!(choices.blocks[3].status, BlockChoiceStatus::Current);
        assert_eq!(choices.blocks[3].detail, "Planned here");
        assert_eq!(choices.current_label.as_deref(), Some("Today 14:00"));

        let refusal = plan_into(&mut controller, task.id, ids.1).unwrap_err();
        assert!(refusal.starts_with("That block has no room"), "{refusal}");
        let refusal = plan_into(&mut controller, task.id, ids.2).unwrap_err();
        assert!(refusal.starts_with("That block is committed"), "{refusal}");

        unplan(&mut controller, task.id).unwrap();
        assert_eq!(controller.get(task.id).unwrap().block_id, None);
        let _ = ids.0;
    }

    #[test]
    fn the_overdue_count_takes_every_open_task_past_a_due_or_hard_due_date() {
        let today = date(2026, 11, 25);
        let mut late = active_day_task(FIRST, "late", Kind::Deep, 30);
        late.due_on = Some(date(2026, 11, 24));
        let mut past_deadline = active_day_task(SECOND, "past deadline", Kind::Deep, 30);
        past_deadline.deadline_on = Some(date(2026, 11, 20));
        let mut due_today = active_day_task(THIRD, "due today", Kind::Deep, 30);
        due_today.due_on = Some(today);
        let mut done = active_day_task("01ARZ3NDEKTSV4RRFFQ69G5FB4", "done", Kind::Deep, 30);
        done.due_on = Some(date(2026, 11, 1));
        done.state = State::Done;
        let controller = day_controller(vec![late, past_deadline, due_today, done], Vec::new());
        let mut list = TaskListViewModel::new();
        list.refresh(&controller, controller.now());
        assert_eq!(list.overdue_count, 2);
    }

    #[test]
    fn a_list_row_names_the_block_its_task_is_planned_into() {
        let today = date(2026, 11, 25);
        let block = day_block(today, 540, 600, BlockKind::Deep);
        let later = day_block(date(2026, 11, 27), 840, 900, BlockKind::Deep);
        let mut first = active_day_task(FIRST, "first", Kind::Deep, 30);
        first.block_id = Some(block.id);
        let mut second = active_day_task(SECOND, "second", Kind::Deep, 30);
        second.block_id = Some(later.id);
        let third = active_day_task(THIRD, "third", Kind::Deep, 30);
        let controller = day_controller(vec![first, second, third], vec![block, later]);
        let mut list = TaskListViewModel::new();
        list.view_filter = ViewFilter::All;
        list.refresh(&controller, controller.now());
        let labels: Vec<(String, Option<BlockKind>)> = list
            .display_rows
            .iter()
            .map(|row| (row.block_label.clone(), row.block_kind))
            .collect();
        assert!(
            labels.contains(&("Today 09:00".to_owned(), Some(BlockKind::Deep))),
            "{labels:?}"
        );
        assert!(
            labels.contains(&("Fri 14:00".to_owned(), Some(BlockKind::Deep))),
            "{labels:?}"
        );
        assert!(labels.contains(&(String::new(), None)), "{labels:?}");
    }

    fn crowded_day() -> (Controller<MemSink>, TaskId, TaskId, BlockId) {
        let day = date(2026, 11, 25);
        let block = day_block(day, 600, 660, BlockKind::Deep);
        let block_id = block.id;
        let mut first = active_day_task(FIRST, "first", Kind::Deep, 60);
        first.priority = Priority::P1;
        let mut second = active_day_task(SECOND, "second", Kind::Deep, 30);
        second.priority = Priority::P4;
        let (first_id, second_id) = (first.id, second.id);
        (
            day_controller(vec![first, second], vec![block]),
            first_id,
            second_id,
            block_id,
        )
    }

    /// An Admin chore due today (2026-11-25), every three days, preferring
    /// the 15:00 Admin block.
    fn admin_chore() -> Task {
        let mut task = active_day_task(FIRST, "water the plants", Kind::Admin, 60);
        let today = date(2026, 11, 25);
        task.due_on = Some(today);
        task.recurrence = Some(tally_core::Recurrence::EveryDays(3));
        task.recur_anchor = Some(today);
        task.series_id = Some(task.id);
        task.pref_block = Some(tally_core::PreferredBlock {
            start_min: 15 * 60,
            kind: BlockKind::Admin,
        });
        task
    }

    fn unplanned_explanation(controller: &Controller<MemSink>, id: TaskId) -> String {
        let mut day_view = DayViewModel::new();
        day_view.refresh(controller);
        day_view
            .timeline
            .unplanned
            .iter()
            .find(|row| row.task_id == id)
            .map(|row| row.explanation.clone())
            .expect("the chore is in Not planned")
    }

    #[test]
    fn preferred_block_reason_only_speaks_for_unplanned_copies_due_by_the_day() {
        let today = date(2026, 11, 25);
        let controller = day_controller(Vec::new(), Vec::new());
        let reason = |task: &Task| preferred_block_reason(task, today, &controller);

        let mut overdue = admin_chore();
        overdue.due_on = Some(date(2026, 11, 24));
        assert_eq!(
            reason(&overdue).as_deref(),
            Some("no 15:00 Admin block today"),
            "an overdue copy is offered today's block"
        );
        assert_eq!(
            reason(&admin_chore()).as_deref(),
            Some("no 15:00 Admin block today")
        );

        let mut later = admin_chore();
        later.due_on = Some(date(2026, 11, 26));
        assert_eq!(reason(&later), None, "not due yet");

        let mut planned = admin_chore();
        planned.block_id = Some(day_block(today, 9 * 60, 10 * 60, BlockKind::Admin).id);
        assert_eq!(reason(&planned), None, "already planned");
    }

    #[test]
    fn preferred_block_reason_names_each_cause_on_today() {
        let today = date(2026, 11, 25);
        let reason = |task: Task, blocks: Vec<Block>| {
            let id = task.id;
            let controller = day_controller(vec![task], blocks);
            let task = controller.get(id).unwrap();
            preferred_block_reason(&task, today, &controller)
        };

        assert_eq!(
            reason(admin_chore(), Vec::new()).as_deref(),
            Some("no 15:00 Admin block today")
        );
        assert_eq!(
            reason(
                admin_chore(),
                vec![day_block(today, 15 * 60, 17 * 60, BlockKind::Deep)]
            )
            .as_deref(),
            Some("the 15:00 block today is Deep, not Admin"),
            "a block of another kind is not called full"
        );
        assert_eq!(
            reason(
                admin_chore(),
                vec![day_block(today, 15 * 60, 15 * 60 + 30, BlockKind::Admin)]
            )
            .as_deref(),
            Some("its 15:00 Admin block is full today")
        );
        let mut deep = admin_chore();
        deep.kind = Kind::Deep;
        assert_eq!(
            reason(
                deep,
                vec![day_block(today, 15 * 60, 17 * 60, BlockKind::Admin)]
            )
            .as_deref(),
            Some("its 15:00 Admin block today does not take Deep tasks")
        );
        // The clock reads 09:00, so an 08:00-09:00 block has ended.
        let mut early = admin_chore();
        early.pref_block = Some(tally_core::PreferredBlock {
            start_min: 8 * 60,
            kind: BlockKind::Admin,
        });
        assert_eq!(
            reason(
                early,
                vec![day_block(today, 8 * 60, 9 * 60, BlockKind::Admin)]
            )
            .as_deref(),
            Some("its 08:00 Admin block already ended")
        );
        assert_eq!(
            reason(
                admin_chore(),
                vec![day_block(today, 15 * 60, 17 * 60, BlockKind::Admin)]
            ),
            None,
            "the block can take it"
        );
    }

    #[test]
    fn preferred_block_reason_names_the_viewed_day() {
        let today = date(2026, 11, 25);
        let at = |day: LocalDate, blocks: Vec<Block>| {
            let mut chore = admin_chore();
            chore.due_on = Some(day);
            chore.recur_anchor = Some(day);
            let id = chore.id;
            let controller = day_controller(vec![chore], blocks);
            let task = controller.get(id).unwrap();
            preferred_block_reason(&task, day, &controller)
        };
        let tomorrow = date(2026, 11, 26);
        assert_eq!(
            at(tomorrow, Vec::new()).as_deref(),
            Some("no 15:00 Admin block tomorrow")
        );
        let friday = date(2026, 11, 27);
        assert_eq!(
            at(
                friday,
                vec![day_block(friday, 15 * 60, 15 * 60 + 30, BlockKind::Admin)]
            )
            .as_deref(),
            Some("its 15:00 Admin block is full on Fri")
        );
        let later = date(2026, 12, 9);
        assert_eq!(
            at(
                later,
                vec![day_block(later, 15 * 60, 17 * 60, BlockKind::Reactive)]
            )
            .as_deref(),
            Some("the 15:00 block on 9 Dec is Reactive, not Admin")
        );
        // A block that ended at this minute on another day has not ended.
        let mut early = admin_chore();
        early.due_on = Some(tomorrow);
        early.pref_block = Some(tally_core::PreferredBlock {
            start_min: 8 * 60,
            kind: BlockKind::Admin,
        });
        let id = early.id;
        let controller = day_controller(
            vec![early],
            vec![day_block(tomorrow, 8 * 60, 9 * 60, BlockKind::Admin)],
        );
        let task = controller.get(id).unwrap();
        assert_eq!(preferred_block_reason(&task, tomorrow, &controller), None);
        assert_eq!(
            preferred_block_reason(&task, today, &controller),
            None,
            "not due by today"
        );
    }

    #[test]
    fn day_phrase_names_near_days_and_dates_others() {
        use crate::i18n::{Lang, day_phrase};
        let today = date(2026, 11, 25);
        assert_eq!(day_phrase(Lang::PtBr, today, today), "hoje");
        // Wednesday 25 November: Friday is feminine, Saturday and Sunday masculine.
        assert_eq!(day_phrase(Lang::PtBr, date(2026, 11, 27), today), "na sex");
        assert_eq!(day_phrase(Lang::PtBr, date(2026, 11, 28), today), "no sáb");
        assert_eq!(day_phrase(Lang::PtBr, date(2026, 11, 29), today), "no dom");
        assert_eq!(day_phrase(Lang::PtBr, date(2026, 11, 30), today), "na seg");
        assert_eq!(day_phrase(Lang::PtBr, date(2026, 12, 9), today), "em 9 dez");
        for (day, en) in [
            (27, "on Fri"),
            (28, "on Sat"),
            (29, "on Sun"),
            (30, "on Mon"),
        ] {
            assert_eq!(day_phrase(Lang::En, date(2026, 11, day), today), en);
        }
        assert_eq!(day_phrase(Lang::En, date(2026, 12, 1), today), "on Tue");
        assert_eq!(day_phrase(Lang::En, date(2026, 11, 24), today), "yesterday");
        assert_eq!(day_phrase(Lang::En, date(2026, 11, 20), today), "on 20 Nov");
    }

    #[test]
    fn a_snooze_ending_now_is_not_labelled_snoozed() {
        let today = date(2026, 11, 25);
        let controller = day_controller(Vec::new(), Vec::new());
        let now = controller.now();
        let mut task = active_day_task(FIRST, "call back", Kind::Admin, 15);
        task.snooze_until = Some(now);
        assert_eq!(snoozed_label(&controller, &task, now, today), "");
        task.snooze_until = Some(now + jiff::SignedDuration::from_hours(1));
        assert!(
            snoozed_label(&controller, &task, now, today).starts_with("snoozed until "),
            "a later snooze is labelled"
        );
    }

    #[test]
    fn day_not_planned_reason_for_full_preferred_block() {
        let today = date(2026, 11, 25);
        let chore = admin_chore();
        let id = chore.id;
        // 30 minutes cannot take an hour of work.
        let small = day_block(today, 15 * 60, 15 * 60 + 30, BlockKind::Admin);
        let controller = day_controller(vec![chore], vec![small]);
        let explanation = unplanned_explanation(&controller, id);
        assert!(
            explanation.starts_with("its 15:00 Admin block is full today"),
            "{explanation}"
        );
    }

    #[test]
    fn day_not_planned_reason_for_missing_preferred_block() {
        let today = date(2026, 11, 25);
        let chore = admin_chore();
        let id = chore.id;
        let elsewhere = day_block(today, 9 * 60, 11 * 60, BlockKind::Admin);
        let controller = day_controller(vec![chore], vec![elsewhere]);
        let explanation = unplanned_explanation(&controller, id);
        assert!(
            explanation.starts_with("no 15:00 Admin block today · Suggested for 09:00"),
            "{explanation}"
        );
    }

    #[test]
    fn day_not_planned_has_no_block_reason_when_the_block_has_room() {
        let today = date(2026, 11, 25);
        let chore = admin_chore();
        let id = chore.id;
        let roomy = day_block(today, 15 * 60, 17 * 60, BlockKind::Admin);
        let controller = day_controller(vec![chore], vec![roomy]);
        let explanation = unplanned_explanation(&controller, id);
        assert!(
            explanation.starts_with("Suggested for 15:00"),
            "{explanation}"
        );
    }

    #[test]
    fn day_not_planned_has_no_block_reason_without_a_preferred_block() {
        let today = date(2026, 11, 25);
        let mut chore = admin_chore();
        chore.pref_block = None;
        let id = chore.id;
        let elsewhere = day_block(today, 9 * 60, 11 * 60, BlockKind::Admin);
        let controller = day_controller(vec![chore], vec![elsewhere]);
        let explanation = unplanned_explanation(&controller, id);
        assert!(
            explanation.starts_with("Suggested for 09:00"),
            "{explanation}"
        );
    }

    #[test]
    fn day_not_planned_has_no_block_reason_before_the_copy_is_due() {
        let today = date(2026, 11, 25);
        let mut chore = admin_chore();
        chore.due_on = Some(date(2026, 11, 26));
        chore.recur_anchor = chore.due_on;
        let id = chore.id;
        let elsewhere = day_block(today, 9 * 60, 11 * 60, BlockKind::Admin);
        let controller = day_controller(vec![chore], vec![elsewhere]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        let row = day_view
            .timeline
            .unplanned
            .iter()
            .find(|row| row.task_id == id);
        assert!(
            row.is_none_or(|row| !row.explanation.contains("block today")),
            "{row:?}"
        );
    }

    #[test]
    fn day_rows_carry_the_repeat_label() {
        let today = date(2026, 11, 25);
        let chore = admin_chore();
        let id = chore.id;
        let mut planned = active_day_task(SECOND, "plain", Kind::Admin, 30);
        let block = day_block(today, 15 * 60, 17 * 60, BlockKind::Admin);
        planned.block_id = Some(block.id);
        let mut copy_in_block = admin_chore();
        copy_in_block.id = THIRD.parse().unwrap();
        copy_in_block.series_id = Some(copy_in_block.id);
        copy_in_block.block_id = Some(block.id);
        let controller = day_controller(vec![chore, planned, copy_in_block], vec![block]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        let items: Vec<&DayItemRow> = day_view
            .timeline
            .blocks
            .iter()
            .flat_map(|block| &block.items)
            .chain(&day_view.timeline.unplanned)
            .collect();
        let label = |id: TaskId| {
            items
                .iter()
                .find(|row| row.task_id == id)
                .map(|row| row.repeat_label.clone())
        };
        assert_eq!(label(id).as_deref(), Some("every 3 days"), "proposed");
        assert_eq!(
            label(THIRD.parse().unwrap()).as_deref(),
            Some("every 3 days"),
            "planned"
        );
        assert_eq!(label(SECOND.parse().unwrap()).as_deref(), Some(""));
    }

    #[test]
    fn place_puts_the_unplanned_row_in_the_first_block_it_fits_and_one_undo_reverses_it() {
        let (mut controller, first_id, second_id, block_id) = crowded_day();
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        assert_eq!(
            day_view
                .timeline
                .unplanned
                .iter()
                .map(|row| row.task_id)
                .collect::<Vec<_>>(),
            vec![first_id, second_id],
            "the lane lists the suggested task too, then the one that does not fit"
        );
        assert!(
            day_view.timeline.unplanned[0]
                .explanation
                .starts_with("Suggested for 10:00"),
            "{}",
            day_view.timeline.unplanned[0].explanation
        );

        assert_eq!(
            day_view.handle(DayKey::FocusUnplanned, &mut controller),
            None
        );
        assert!(day_view.unplanned_focused);
        day_view.handle(DayKey::NextUnplanned, &mut controller);
        assert_eq!(day_view.selected_unplanned, Some(second_id));

        assert_eq!(
            day_view.handle(DayKey::PlaceTask, &mut controller),
            Some(DayAction::Changed)
        );
        assert_eq!(controller.get(second_id).unwrap().block_id, Some(block_id));
        // The block now holds accepted work, so the proposal that sat there is
        // left out: the cursor lands on the row that took its place.
        assert!(day_view.unplanned_focused);
        assert_eq!(day_view.selected_unplanned, Some(first_id));

        controller.undo().unwrap();
        day_view.refresh(&controller);
        assert_eq!(controller.get(second_id).unwrap().block_id, None);
        assert_eq!(day_view.timeline.unplanned.len(), 2, "back in the lane");
    }

    #[test]
    fn the_unplanned_cursor_moves_and_escape_returns_to_the_timeline_first() {
        let day = date(2026, 11, 25);
        let block = day_block(day, 600, 630, BlockKind::Deep);
        let mut a = active_day_task(FIRST, "a", Kind::Deep, 30);
        a.priority = Priority::P1;
        let b = active_day_task(SECOND, "b", Kind::Deep, 30);
        let c = active_day_task(THIRD, "c", Kind::Deep, 30);
        let mut controller = day_controller(vec![a, b, c], vec![block]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        let lane: Vec<TaskId> = day_view
            .timeline
            .unplanned
            .iter()
            .map(|r| r.task_id)
            .collect();
        assert_eq!(
            lane.len(),
            3,
            "the suggested task and the two that do not fit"
        );

        day_view.handle(DayKey::FocusUnplanned, &mut controller);
        assert_eq!(day_view.selected_unplanned, Some(lane[0]));
        day_view.handle(DayKey::NextUnplanned, &mut controller);
        assert_eq!(day_view.selected_unplanned, Some(lane[1]));
        day_view.handle(DayKey::NextUnplanned, &mut controller);
        day_view.handle(DayKey::NextUnplanned, &mut controller);
        assert_eq!(day_view.selected_unplanned, Some(lane[2]), "clamped");
        day_view.handle(DayKey::PrevUnplanned, &mut controller);
        day_view.handle(DayKey::PrevUnplanned, &mut controller);
        assert_eq!(day_view.selected_unplanned, Some(lane[0]));

        assert_eq!(day_view.handle(DayKey::Escape, &mut controller), None);
        assert!(
            !day_view.unplanned_focused,
            "esc returns focus, not to the list"
        );
        assert_eq!(
            day_view.handle(DayKey::Escape, &mut controller),
            Some(DayAction::Leave)
        );
    }

    #[test]
    fn focusing_an_empty_lane_does_nothing_and_the_held_lane_takes_the_keys() {
        let day = date(2026, 11, 25);
        let block = day_block(day, 600, 660, BlockKind::Deep);
        let mut controller = day_controller(Vec::new(), vec![block]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.handle(DayKey::FocusUnplanned, &mut controller);
        assert!(!day_view.unplanned_focused);

        let (mut controller, ..) = crowded_day();
        day_view.refresh(&controller);
        day_view.handle(DayKey::FocusUnplanned, &mut controller);
        assert!(day_view.unplanned_focused);
        day_view.handle(DayKey::HoldSelected, &mut controller);
        assert!(day_view.held_focused);
        assert!(
            !day_view.unplanned_focused,
            "one lane owns the keys at a time"
        );
    }

    #[test]
    fn place_with_no_block_that_takes_the_task_says_why_and_changes_nothing() {
        let day = date(2026, 11, 25);
        let reactive = day_block(day, 600, 660, BlockKind::Reactive);
        let task = active_day_task(FIRST, "deep work", Kind::Deep, 30);
        let id = task.id;
        let mut controller = day_controller(vec![task], vec![reactive]);
        let mut day_view = DayViewModel::new();
        day_view.refresh(&controller);
        day_view.handle(DayKey::FocusUnplanned, &mut controller);
        assert_eq!(day_view.handle(DayKey::PlaceTask, &mut controller), None);
        assert_eq!(
            day_view.notice.as_deref(),
            Some(
                "Could not place the task. No block has room for this task. Make a block longer or add one."
            )
        );
        assert_eq!(controller.get(id).unwrap().block_id, None);
        assert!(!controller.can_undo());
    }

    #[test]
    fn a_past_day_refuses_place_as_read_only() {
        let (mut controller, ..) = crowded_day();
        let mut day_view = DayViewModel::new();
        day_view.date = date(2026, 11, 24);
        day_view.refresh(&controller);
        assert_eq!(day_view.handle(DayKey::PlaceTask, &mut controller), None);
        assert_eq!(
            day_view.notice.as_deref(),
            Some("Past days are read-only. Nothing was changed.")
        );
    }

    #[test]
    fn the_unplanned_lane_keys_are_named() {
        assert_eq!(day_key_for(false, "p"), Some(DayKey::FocusUnplanned));
        assert_eq!(day_key_for(true, "p"), None);
        assert_eq!(day_key_for_unplanned("enter"), Some(DayKey::PlaceTask));
        assert_eq!(day_key_for_unplanned("j"), Some(DayKey::NextUnplanned));
        assert_eq!(day_key_for_unplanned("down"), Some(DayKey::NextUnplanned));
        assert_eq!(day_key_for_unplanned("k"), Some(DayKey::PrevUnplanned));
        assert_eq!(day_key_for_unplanned("p"), Some(DayKey::FocusUnplanned));
        assert_eq!(day_key_for_unplanned("escape"), Some(DayKey::Escape));
        assert_eq!(day_key_for_unplanned("h"), Some(DayKey::HoldSelected));
        assert_eq!(day_key_for_unplanned("left"), Some(DayKey::PrevDay));
        assert_eq!(day_key_for_unplanned("a"), None, "timeline keys stay off");
        assert_eq!(day_key_for_unplanned("d"), None);
        assert!(DayKey::NextUnplanned.accepts_repeat());
        assert!(!DayKey::PlaceTask.accepts_repeat());
    }

    // Calendar, focus, and overview.

    fn project_fixture(name: &str, created: i64) -> Project {
        Project::new(name, ts(created)).unwrap()
    }

    fn focus_controller() -> (Controller<MemSink>, ProjectId, ProjectId) {
        let day = date(2026, 11, 25);
        let alpha = project_fixture("Alpha", 1);
        let beta = project_fixture("Beta", 2);
        let mut alpha_task = active_day_task(FIRST, "alpha task", Kind::Deep, 30);
        alpha_task.project_id = Some(alpha.id);
        let mut beta_task = active_day_task(SECOND, "beta task", Kind::Deep, 30);
        beta_task.project_id = Some(beta.id);
        let mut archived = project_fixture("Hidden", 3);
        archived.archive(ts(4));
        let mut archived_task = active_day_task(THIRD, "hidden task", Kind::Deep, 30);
        archived_task.project_id = Some(archived.id);
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![alpha_task, beta_task, archived_task],
                projects: vec![alpha.clone(), beta.clone(), archived],
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: vec![day_block(day, 540, 660, BlockKind::Deep)],
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(day)),
        );
        (controller, alpha.id, beta.id)
    }

    #[test]
    fn focus_isolates_the_selected_project_and_never_lists_other_work() {
        let day = date(2026, 11, 25);
        let (mut controller, alpha, beta) = focus_controller();
        let mut focus = FocusViewModel::new();
        focus.show(Some(alpha));
        focus.refresh(&controller, day);

        assert_eq!(focus.project_name.as_deref(), Some("Alpha"));
        assert_eq!(focus.next.len(), 1);
        assert_eq!(focus.next[0].task_id, FIRST.parse().unwrap());
        assert!(
            focus
                .next
                .iter()
                .all(|item| item.task_id != SECOND.parse().unwrap()),
            "Beta's task must not leak into Alpha's focus"
        );

        focus.show(Some(beta));
        focus.refresh(&controller, day);
        assert_eq!(focus.next.len(), 1);
        assert_eq!(focus.next[0].task_id, SECOND.parse().unwrap());

        // A change to Alpha's task leaves Beta's focus row untouched.
        controller
            .dispatch(Command::Start(FIRST.parse().unwrap()))
            .unwrap();
        focus.refresh(&controller, day);
        assert_eq!(focus.next[0].task_id, SECOND.parse().unwrap());
    }

    #[test]
    fn focus_takes_the_top_three_proposal_items_with_their_reasons() {
        let day = date(2026, 11, 25);
        let project = project_fixture("Alpha", 1);
        let mut tasks = Vec::new();
        for (id, title) in [
            (FIRST, "one"),
            (SECOND, "two"),
            (THIRD, "three"),
            ("01ARZ3NDEKTSV4RRFFQ69G5FAY", "four"),
        ] {
            let mut task = active_day_task(id, title, Kind::Admin, 15);
            task.project_id = Some(project.id);
            tasks.push(task);
        }
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks,
                projects: vec![project.clone()],
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: vec![flexible_day_block(day, 540, 600, BlockKind::Admin)],
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(day)),
        );
        let proposal = controller.proposal(day);
        let expected: Vec<TaskId> = proposal
            .blocks
            .iter()
            .flat_map(|block| block.items.iter())
            .chain(proposal.unplanned.iter())
            .map(|item| item.task_id)
            .take(3)
            .collect();
        assert_eq!(expected.len(), 3);

        let mut focus = FocusViewModel::new();
        focus.show(Some(project.id));
        focus.refresh(&controller, day);

        assert_eq!(
            focus
                .next
                .iter()
                .map(|item| item.task_id)
                .collect::<Vec<_>>(),
            expected
        );
        assert!(
            focus.next.iter().all(|item| !item.explanation.is_empty()),
            "each next priority keeps the planner's explanation"
        );
    }

    #[test]
    fn focus_groups_planned_work_by_section_position() {
        let day = date(2026, 11, 25);
        let project = project_fixture("Alpha", 1);
        let now_section = Section::new(project.id, "Now", 0).unwrap();
        let later_section = Section::new(project.id, "Later", 10).unwrap();
        let block = day_block(day, 540, 660, BlockKind::Deep);
        let mut later = active_day_task(FIRST, "later task", Kind::Deep, 30);
        later.project_id = Some(project.id);
        later.section_id = Some(later_section.id);
        later.block_id = Some(block.id);
        later.planned_order = Some(0);
        let mut now = active_day_task(SECOND, "now task", Kind::Deep, 30);
        now.project_id = Some(project.id);
        now.section_id = Some(now_section.id);
        now.block_id = Some(block.id);
        now.planned_order = Some(1);
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![later, now],
                projects: vec![project.clone()],
                sections: vec![later_section, now_section],
                persons: Vec::new(),
                blocks: vec![block],
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(day)),
        );

        let mut focus = FocusViewModel::new();
        focus.show(Some(project.id));
        focus.refresh(&controller, day);

        assert_eq!(
            focus
                .sections
                .iter()
                .map(|section| section.name.as_str())
                .collect::<Vec<_>>(),
            ["Now", "Later"],
            "sections follow position, not plan order"
        );
        assert_eq!(focus.sections[0].tasks[0].task_id, SECOND.parse().unwrap());
        assert_eq!(focus.sections[1].tasks[0].task_id, FIRST.parse().unwrap());
    }

    #[test]
    fn focus_without_a_project_prompts_and_clears_project_data() {
        let day = date(2026, 11, 25);
        let (controller, _, _) = focus_controller();
        let mut focus = FocusViewModel::new();
        focus.show(None);
        focus.refresh(&controller, day);

        assert!(focus.project.is_none());
        assert!(focus.project_name.is_none());
        assert_eq!(focus.next, [] as [FocusItem; 0]);
        assert_eq!(focus.sections, [] as [FocusSection; 0]);
        assert!(focus.current_block.is_none());
        assert_eq!(focus.wip, (0, tally_core::WIP_CAP_DEFAULT));
    }

    #[test]
    fn focus_clears_a_retained_project_when_it_is_archived_or_missing() {
        let day = date(2026, 11, 25);
        let (mut controller, alpha, _) = focus_controller();
        let mut focus = FocusViewModel::new();
        focus.show(Some(alpha));
        focus.refresh(&controller, day);
        assert_eq!(focus.project, Some(alpha));
        assert_ne!(focus.next, [] as [FocusItem; 0]);

        controller.dispatch(Command::ArchiveProject(alpha)).unwrap();
        focus.refresh(&controller, day);
        assert_eq!(
            focus.project, None,
            "an archived project must not stay focused"
        );
        assert!(focus.project_name.is_none());
        assert_eq!(focus.next, [] as [FocusItem; 0]);
        assert_eq!(focus.sections, [] as [FocusSection; 0]);
        assert!(focus.current_block.is_none());

        let missing: ProjectId = "01ARZ3NDEKTSV4RRFFQ69G5FAZ".parse().unwrap();
        focus.show(Some(missing));
        focus.refresh(&controller, day);
        assert_eq!(
            focus.project, None,
            "a project missing from the vault must not stay focused"
        );
        assert!(focus.project_name.is_none());
    }

    #[test]
    fn focus_counts_open_and_planned_work_per_project() {
        let day = date(2026, 11, 25);
        let (controller, alpha, beta) = focus_controller();
        let mut focus = FocusViewModel::new();
        focus.show(None);
        focus.refresh(&controller, day);
        focus.handle(FocusKey::OpenPicker, &controller, day);
        let by_id = |id: ProjectId| {
            focus
                .picker_rows
                .iter()
                .find(|row| row.id == id)
                .map(|row| (row.open_count, row.planned_today))
                .unwrap()
        };
        let (alpha_open, alpha_planned) = by_id(alpha);
        assert!(alpha_open > 0 && alpha_planned <= alpha_open);
        let (beta_open, _) = by_id(beta);
        assert!(beta_open > 0);
        focus.show(Some(alpha));
        focus.refresh(&controller, day);
        assert_eq!(focus.open_count, alpha_open);
        assert_eq!(focus.planned_count, alpha_planned);
    }

    #[test]
    fn the_lane_keys_stay_off_a_past_day() {
        let (mut controller, ..) = crowded_day();
        let mut day_view = DayViewModel::new();
        day_view.date = date(2026, 11, 24);
        day_view.refresh(&controller);
        assert_eq!(
            day_view.handle(DayKey::FocusUnplanned, &mut controller),
            None
        );
        assert!(!day_view.unplanned_focused);
        // A hop that lands on a past day gives the keys back.
        day_view.open(date(2026, 11, 25), &mut controller).unwrap();
        day_view.handle(DayKey::FocusUnplanned, &mut controller);
        assert!(day_view.unplanned_focused);
        day_view.handle(DayKey::PrevDay, &mut controller);
        assert!(!day_view.unplanned_focused, "a past day is read-only");
    }

    #[test]
    fn focus_picker_filters_moves_and_confirms_a_project() {
        let day = date(2026, 11, 25);
        let (controller, alpha, beta) = focus_controller();
        let mut focus = FocusViewModel::new();
        focus.show(None);
        focus.refresh(&controller, day);

        assert_eq!(
            focus.handle(FocusKey::OpenPicker, &controller, day),
            FocusAction::Changed
        );
        assert_eq!(
            focus
                .picker_rows
                .iter()
                .map(|row| row.name.as_str())
                .collect::<Vec<_>>(),
            ["Alpha", "Beta"],
            "the picker hides archived projects and sorts by name"
        );
        focus.handle(FocusKey::Char('b'), &controller, day);
        assert_eq!(
            focus
                .picker_rows
                .iter()
                .map(|row| row.id)
                .collect::<Vec<_>>(),
            [beta]
        );
        focus.handle(FocusKey::Backspace, &controller, day);
        focus.handle(FocusKey::PickerDown, &controller, day);
        assert_eq!(focus.picker.as_ref().unwrap().selected, 1);
        focus.handle(FocusKey::PickerUp, &controller, day);
        assert_eq!(focus.picker.as_ref().unwrap().selected, 0);
        assert_eq!(
            focus.handle(FocusKey::Confirm, &controller, day),
            FocusAction::Changed
        );
        assert_eq!(focus.project, Some(alpha));
        assert!(focus.picker.is_none());

        focus.handle(FocusKey::OpenPicker, &controller, day);
        focus.handle(FocusKey::Escape, &controller, day);
        assert!(focus.picker.is_none());
        assert_eq!(
            focus.handle(FocusKey::Escape, &controller, day),
            FocusAction::Leave
        );
        assert_eq!(
            focus.handle(FocusKey::Confirm, &controller, day),
            FocusAction::OpenDay
        );
    }

    #[test]
    fn focus_key_mapping_ignores_control_and_alt_chords() {
        assert_eq!(
            focus_key_for(false, "p", false, false),
            Some(FocusKey::OpenPicker)
        );
        assert_eq!(focus_key_for(false, "p", true, false), None);
        assert_eq!(focus_key_for(false, "d", false, true), None);
        assert_eq!(
            focus_key_for(false, "d", false, false),
            Some(FocusKey::Confirm)
        );
        assert_eq!(focus_key_for(false, "enter", false, false), None);
        assert_eq!(focus_key_for(true, "j", true, false), None);
        assert_eq!(
            focus_key_for(true, "down", false, false),
            Some(FocusKey::PickerDown)
        );
        assert_eq!(
            focus_key_for(true, "up", false, false),
            Some(FocusKey::PickerUp)
        );
        assert_eq!(
            focus_key_for(true, "j", false, false),
            None,
            "j types into the picker filter instead of moving the highlight"
        );
        assert_eq!(
            focus_key_for(true, "k", false, false),
            None,
            "k types into the picker filter instead of moving the highlight"
        );
        assert_eq!(focus_key_for(false, "j", false, false), None);

        let day = date(2026, 11, 25);
        let (controller, alpha, _) = focus_controller();
        let mut focus = FocusViewModel::new();
        focus.show(Some(alpha));
        focus.refresh(&controller, day);
        let before = focus.project;
        assert_eq!(
            focus.handle(FocusKey::Escape, &controller, day),
            FocusAction::Leave
        );
        assert_eq!(focus.project, before, "Escape keeps the picker project");
    }

    #[test]
    fn focus_current_block_is_the_one_containing_now_or_the_next_today() {
        let day = date(2026, 11, 25);
        let project = project_fixture("Alpha", 1);
        let morning = day_block(day, 540, 660, BlockKind::Deep);
        let afternoon = flexible_day_block(day, 780, 900, BlockKind::Deep);
        for (now, minute, expected) in [
            (ts_within(day, 10, 30), 630, 540),
            (ts_within(day, 11, 30), 690, 780),
            (ts_within(day, 18, 0), 1_080, u16::MAX),
        ] {
            let controller = Controller::new(
                ControllerSeed {
                    undo_entries: Vec::new(),
                    templates: Vec::new(),
                    tasks: Vec::new(),
                    projects: vec![project.clone()],
                    sections: Vec::new(),
                    persons: Vec::new(),
                    blocks: vec![morning.clone(), afternoon.clone()],
                    held: Vec::new(),
                    cap: WipCap::default(),
                    cap_persisted: false,
                    calendar_prefs: tally_core::CalendarPrefs::default(),
                },
                MemSink::default(),
                Box::new(FixedClock { now, date: day }),
            );
            let mut focus = FocusViewModel::new();
            focus.show(Some(project.id));
            focus.refresh(&controller, day);
            let actual = focus
                .current_block
                .as_ref()
                .map_or(u16::MAX, |block| block.start_min);
            assert_eq!(actual, expected, "at minute {minute}");
        }
    }

    #[test]
    fn focus_refreshes_when_the_clock_crosses_a_block_boundary() {
        let day = date(2026, 11, 25);
        let project = project_fixture("Alpha", 1);
        let clock = MovableClock::at(day);
        clock.advance(ts_within(day, 10, 59), day);
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects: vec![project.clone()],
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: vec![
                    day_block(day, 540, 660, BlockKind::Deep),
                    flexible_day_block(day, 780, 900, BlockKind::Deep),
                ],
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(clock.clone()),
        );
        let mut focus = FocusViewModel::new();
        focus.show(Some(project.id));
        focus.refresh(&controller, day);
        assert_eq!(
            focus.current_block.as_ref().map(|block| block.start_min),
            Some(540)
        );
        assert!(
            !focus.needs_refresh(controller.now(), day),
            "before 11:00 the cached block is current"
        );

        clock.advance(ts_within(day, 11, 0), day);
        assert!(
            focus.needs_refresh(controller.now(), day),
            "the 11:00 boundary invalidates the cached block"
        );
        focus.refresh(&controller, day);
        assert_eq!(
            focus.current_block.as_ref().map(|block| block.start_min),
            Some(780),
            "11:00 moves Focus to the next block"
        );
        assert!(!focus.needs_refresh(controller.now(), day));
        assert!(focus.needs_refresh(ts_within(day, 11, 0), date(2026, 11, 26)));
    }

    #[test]
    fn past_dates_do_not_materialise_a_template_or_change_week_totals() {
        let today = date(2026, 11, 25);
        let monday = date(2026, 11, 23);
        let templates = vec![(
            jiff::civil::Weekday::Monday,
            default_template(jiff::civil::Weekday::Monday),
        )];
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates,
                tasks: Vec::new(),
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(today)),
        );
        let before = WeekStrip::build(&controller, monday, today);

        let mut day_view = DayViewModel::new();
        assert_eq!(day_view.open(monday, &mut controller), Ok(false));
        assert_eq!(day_view.date, monday);
        assert_eq!(controller.blocks(monday), Vec::<&Block>::new());
        assert_eq!(day_view.timeline.blocks, Vec::<DayBlockRow>::new());

        let after = WeekStrip::build(&controller, monday, today);
        assert_eq!(after, before, "past-date opening adds no blocks");
        assert!(after.days.iter().all(|day| day.capacity_min == 0));
    }

    #[test]
    fn past_dates_refuse_every_mutating_key_without_writing() {
        let past = date(2026, 11, 24);
        let task = active_day_task(FIRST, "past work", Kind::Deep, 30);
        let task_id = task.id;
        let block = day_block(past, 540, 660, BlockKind::Deep);
        let block_id = block.id;
        let mut controller = day_controller(vec![task], vec![block]);
        let mut day_view = DayViewModel::new();
        assert_eq!(day_view.open(past, &mut controller), Ok(false));
        assert_eq!(day_view.selected_block, Some(block_id));
        let blocks_before = controller.blocks(past).len();

        for key in [
            DayKey::AcceptAll,
            DayKey::AcceptBlock,
            DayKey::NewBlock,
            DayKey::UnplanTask,
            DayKey::CycleKind,
            DayKey::ToggleFlexibility,
            DayKey::DeleteBlock,
            DayKey::ResolveSwap,
            DayKey::ResolveDefer,
            DayKey::ResolveDismiss,
        ] {
            assert_eq!(day_view.handle(key, &mut controller), None, "{key:?}");
            assert_eq!(
                day_view.notice.as_deref(),
                Some("Past days are read-only. Nothing was changed."),
                "{key:?}"
            );
            assert_eq!(
                controller.get(task_id).unwrap().block_id,
                None,
                "{key:?} must not plan a past task"
            );
            assert_eq!(
                controller.blocks(past).len(),
                blocks_before,
                "{key:?} must not add or delete a past block"
            );
            assert_eq!(
                controller.blocks(past)[0].kind,
                BlockKind::Deep,
                "{key:?} must not change a past block"
            );
            assert!(
                !controller.can_undo(),
                "{key:?} must not write a journal entry"
            );
        }
    }

    /// Builds an instant at local noon on `date`.
    fn local_noon(date: LocalDate) -> Timestamp {
        date.at(12, 0, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .unwrap()
            .timestamp()
    }

    /// Four waiting tasks across two people plus one active task.
    ///
    /// Sam's oldest chase (day − 2) makes Sam's group first, then Priya's
    /// (day − 1). The ids are returned in group order: Sam overdue, Sam today,
    /// Priya overdue, Priya later.
    fn waiting_controller(day: LocalDate) -> (Controller<MemSink>, [TaskId; 4]) {
        let priya = Person::new("Priya", None, ts(1)).unwrap();
        let sam = Person::new("Sam", None, ts(2)).unwrap();
        let waiting = |id: &str, title: &str, person: &Person, delegated_days: i64, chase_on| {
            let mut task = fixture_task(id, title);
            task.state = State::Waiting;
            task.assignee_id = Some(person.id);
            task.delegated_at = Some(local_noon(
                day.saturating_add(jiff::ToSpan::days(-delegated_days)),
            ));
            task.chase_on = Some(chase_on);
            task
        };
        let sam_overdue = waiting(
            "01ARZ3NDEKTSV4RRFFQ69G5FB0",
            "sam overdue",
            &sam,
            10,
            day.saturating_add((-2).days()),
        );
        let sam_today = waiting("01ARZ3NDEKTSV4RRFFQ69G5FB2", "sam today", &sam, 1, day);
        let priya_overdue = waiting(
            "01ARZ3NDEKTSV4RRFFQ69G5FB1",
            "priya overdue",
            &priya,
            5,
            day.saturating_add((-1).days()),
        );
        let priya_later = waiting(
            "01ARZ3NDEKTSV4RRFFQ69G5FB3",
            "priya later",
            &priya,
            2,
            day.saturating_add(2.days()),
        );
        let active = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FB4", "active task");
        let ids = [
            sam_overdue.id,
            sam_today.id,
            priya_overdue.id,
            priya_later.id,
        ];
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![sam_overdue, priya_overdue, sam_today, priya_later, active],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: vec![priya, sam],
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(day)),
        );
        (controller, ids)
    }

    #[test]
    fn waiting_rows_group_by_person_and_order_groups_by_earliest_chase() {
        let day = date(2026, 11, 25);
        let (controller, ids) = waiting_controller(day);
        let mut waiting = WaitingViewModel::new();
        waiting.refresh(&controller, day);

        assert_eq!(
            waiting
                .rows
                .iter()
                .map(|row| row.task_id)
                .collect::<Vec<_>>(),
            ids,
            "Sam's day-2 chase beats Priya's day-1 chase"
        );
        assert_eq!(
            waiting
                .rows
                .iter()
                .map(|row| row.person.as_str())
                .collect::<Vec<_>>(),
            ["Sam", "Sam", "Priya", "Priya"]
        );
        assert_eq!(
            waiting
                .rows
                .iter()
                .map(|row| row.days_waiting)
                .collect::<Vec<_>>(),
            [10, 1, 5, 2]
        );
        assert_eq!(
            waiting.rows.iter().map(|row| row.due).collect::<Vec<_>>(),
            [true, true, true, false],
            "chase today or earlier is due"
        );
        assert_eq!(waiting.selected, Some(ids[0]));
        assert_eq!(
            waiting.selected_display_index(),
            Some(1),
            "after Sam's header"
        );
        assert_eq!(
            waiting.person_count("Sam"),
            WaitingPersonCount { total: 2, due: 2 }
        );
        assert_eq!(
            waiting.person_count("Priya"),
            WaitingPersonCount { total: 2, due: 1 }
        );
    }

    #[test]
    fn push_week_chases_in_one_week_and_keeps_the_selection() {
        let day = date(2026, 11, 25);
        let (mut controller, ids) = waiting_controller(day);
        let mut waiting = WaitingViewModel::new();
        waiting.refresh(&controller, day);
        waiting.selected = Some(ids[2]);

        let action = waiting.handle(WaitingKey::PushWeek, &mut controller, day);
        assert_eq!(action, WaitingAction::Changed);
        assert_eq!(
            controller.get(ids[2]).unwrap().chase_on,
            Some(date(2026, 12, 2)),
            "⇧p chases in seven calendar days"
        );
        assert_eq!(
            waiting.selected,
            Some(ids[2]),
            "the pushed task stays selected"
        );
        assert!(waiting.error().is_none());
    }

    #[test]
    fn push_week_key_mapping_and_repeat() {
        assert_eq!(
            waiting_key_for("shift-p", false, false),
            Some(WaitingKey::PushWeek)
        );
        assert_eq!(waiting_key_for("shift-p", true, false), None);
        assert!(!WaitingKey::PushWeek.accepts_repeat());
    }

    #[test]
    fn resume_removes_the_row_and_clamps_the_selection() {
        let day = date(2026, 11, 25);
        let (mut controller, ids) = waiting_controller(day);
        let mut waiting = WaitingViewModel::new();
        waiting.refresh(&controller, day);
        waiting.selected = Some(ids[1]);

        let action = waiting.handle(WaitingKey::Resume, &mut controller, day);
        assert_eq!(action, WaitingAction::Changed);
        assert_eq!(
            controller.get(ids[1]).unwrap().state,
            State::Active,
            "resume moves the task back to active"
        );
        assert_eq!(
            waiting
                .rows
                .iter()
                .map(|row| row.task_id)
                .collect::<Vec<_>>(),
            [ids[0], ids[2], ids[3]]
        );
        assert_eq!(
            waiting.selected,
            Some(ids[2]),
            "the row that moved into the removed place is selected"
        );
    }

    #[test]
    fn push_chase_updates_the_row_moves_the_group_and_keeps_the_selection() {
        let day = date(2026, 11, 25);
        let (mut controller, ids) = waiting_controller(day);
        let mut waiting = WaitingViewModel::new();
        waiting.refresh(&controller, day);
        waiting.selected = Some(ids[2]);
        let default_chase = tally_core::default_chase_date(day);

        let action = waiting.handle(WaitingKey::Push, &mut controller, day);
        assert_eq!(action, WaitingAction::Changed);
        let task = controller.get(ids[2]).unwrap();
        assert_eq!(task.chase_on, Some(default_chase));
        assert!(!task.is_chase_due(day), "two working days ahead is not due");
        assert_eq!(
            waiting
                .rows
                .iter()
                .map(|row| row.task_id)
                .collect::<Vec<_>>(),
            [ids[0], ids[1], ids[3], ids[2]],
            "Sam's day-2 group still sorts before Priya's pushed Friday group"
        );
        assert_eq!(
            waiting.selected,
            Some(ids[2]),
            "the pushed task stays selected"
        );
        assert_eq!(
            waiting.rows.last().map(|row| row.chase_on),
            Some(Some(default_chase))
        );
        assert_eq!(waiting.rows.last().map(|row| row.due), Some(false));
    }

    #[test]
    fn resume_of_the_last_waiting_task_clears_the_selection() {
        let day = date(2026, 11, 25);
        let person = Person::new("Priya", None, ts(1)).unwrap();
        let mut task = fixture_task(FIRST, "only waiting");
        task.state = State::Waiting;
        task.assignee_id = Some(person.id);
        task.delegated_at = Some(local_noon(day));
        task.chase_on = Some(day);
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![task],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: vec![person],
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(day)),
        );
        let mut waiting = WaitingViewModel::new();
        waiting.refresh(&controller, day);
        assert_eq!(waiting.selected, Some(FIRST.parse().unwrap()));

        waiting.handle(WaitingKey::Resume, &mut controller, day);
        assert_eq!(waiting.rows, [] as [WaitingRow; 0]);
        assert_eq!(waiting.selected, None);
        assert_eq!(waiting.selected_display_index(), None);
    }

    #[test]
    fn waiting_filter_orders_by_chase_and_appends_person_and_chase_metadata() {
        let day = date(2026, 11, 25);
        let (controller, ids) = waiting_controller(day);
        let mut vm = TaskListViewModel::on_all();
        vm.view_filter = ViewFilter::Waiting;
        vm.refresh(&controller, ts(100));

        assert_eq!(
            vm.rows,
            [ids[0], ids[2], ids[1], ids[3]],
            "due chases first, then oldest chase, then title"
        );
        assert_eq!(
            vm.display_rows
                .iter()
                .map(|row| row.meta.clone())
                .collect::<Vec<_>>(),
            [
                "→ Sam · to chase",
                "→ Priya · to chase",
                "→ Sam · chase today",
                "→ Priya",
            ],
            "waiting rows append the person and a due chase, cached per refresh"
        );
    }

    #[test]
    fn waiting_sidebar_counts_every_row_and_the_due_badge() {
        let day = date(2026, 11, 25);
        let (controller, _) = waiting_controller(day);
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));

        let waiting = vm
            .sidebar
            .iter()
            .find(|item| item.kind == SidebarKind::Waiting)
            .unwrap();
        assert_eq!(waiting.label, "Waiting");
        assert_eq!(waiting.count, 4);
        assert_eq!(waiting.due, 3, "three chases are due today or earlier");
        assert!(
            vm.sidebar
                .iter()
                .filter(|item| item.kind != SidebarKind::Waiting)
                .all(|item| item.due == 0)
        );

        let action = vm.handle_sidebar(SidebarKind::Waiting, &controller);
        assert_eq!(action, Some(ViewAction::Filter(ViewFilter::Waiting)));
        assert_eq!(vm.rows.len(), 4);
    }

    #[test]
    fn list_delegation_moves_started_active_work_to_waiting_and_frees_wip() {
        let day = date(2026, 11, 25);
        let task = started_task();
        let id = task.id;
        let mut controller = controller_with(vec![task], FixedClock::at(day));
        let Change::PersonCreated(person) = controller
            .dispatch(Command::CreatePerson {
                name: "Priya".into(),
                handle: None,
            })
            .unwrap()
        else {
            unreachable!()
        };
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        assert_eq!(vm.selected, Some(id));
        assert_eq!(vm.wip.0, 1, "the started task counts before delegation");

        vm.open_delegate_picker(&controller);
        assert!(vm.delegate_picker.is_some());
        assert!(vm.handle_delegate_picker(DelegatePickerKey::Confirm, &mut controller));

        let waiting = controller.get(id).unwrap();
        assert_eq!(waiting.state, State::Waiting);
        assert_eq!(waiting.assignee_id, Some(person));
        assert_eq!(waiting.chase_on, Some(tally_core::default_chase_date(day)));
        assert_eq!(vm.wip.0, 0, "waiting work leaves the WIP meter");
        assert!(vm.delegate_picker.is_none());
        assert!(vm.error().is_none());

        vm.open_delegate_picker(&controller);
        assert!(vm.delegate_picker.is_none());
        assert_eq!(
            vm.error(),
            Some("That task is already waiting on someone. Pick another task.")
        );
    }

    #[test]
    fn waiting_keeps_a_chase_less_row_and_counts_it() {
        let day = date(2026, 11, 25);
        let person = Person::new("Priya", None, ts(1)).unwrap();
        let mut task = fixture_task(FIRST, "legacy waiting");
        task.state = State::Waiting;
        task.assignee_id = Some(person.id);
        task.delegated_at = Some(local_noon(day));
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![task],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: vec![person],
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(day)),
        );
        let mut waiting = WaitingViewModel::new();
        waiting.refresh(&controller, day);

        assert_eq!(waiting.rows.len(), 1, "no waiting row is silently dropped");
        assert_eq!(waiting.rows[0].chase_on, None);
        assert!(!waiting.rows[0].due);
        assert_eq!(
            waiting.person_count("Priya"),
            WaitingPersonCount { total: 1, due: 0 }
        );
        assert_eq!(waiting.selected, Some(FIRST.parse().unwrap()));
    }

    #[test]
    fn waiting_keys_map_and_ignore_chords() {
        assert_eq!(waiting_key_for("j", false, false), Some(WaitingKey::Next));
        assert_eq!(
            waiting_key_for("down", false, false),
            Some(WaitingKey::Next)
        );
        assert_eq!(waiting_key_for("k", false, false), Some(WaitingKey::Prev));
        assert_eq!(waiting_key_for("r", false, false), Some(WaitingKey::Resume));
        assert_eq!(waiting_key_for("p", false, false), Some(WaitingKey::Push));
        assert_eq!(
            waiting_key_for("escape", false, false),
            Some(WaitingKey::Escape)
        );
        assert_eq!(waiting_key_for("enter", false, false), None);
        assert_eq!(waiting_key_for("j", true, false), None);
        assert_eq!(waiting_key_for("j", false, true), None);
        assert!(WaitingKey::Next.accepts_repeat());
        assert!(WaitingKey::Prev.accepts_repeat());
        assert!(!WaitingKey::Resume.accepts_repeat());
        assert!(!WaitingKey::Push.accepts_repeat());
        assert!(!WaitingKey::Escape.accepts_repeat());
    }
}

#[cfg(test)]
mod folder_view_tests {
    use super::*;
    use tally_core::test_support::*;
    use tally_core::{Controller, ControllerSeed, IconTarget, Project};

    fn controller() -> (Controller<MemSink>, ProjectId, ProjectId) {
        let website = Project::new("Website", ts(1)).unwrap();
        let reading = Project::new("Reading", ts(2)).unwrap();
        let controller = Controller::new(
            ControllerSeed {
                tasks: Vec::new(),
                projects: vec![website.clone(), reading.clone()],
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: tally_core::WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
                undo_entries: Vec::new(),
                templates: Vec::new(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        (controller, website.id, reading.id)
    }

    fn kinds(vm: &TaskListViewModel) -> Vec<SidebarKind> {
        vm.sidebar.iter().map(|item| item.kind).collect()
    }

    #[test]
    fn folders_group_projects_and_unfiled_projects_come_last() {
        let (mut controller, website, reading) = controller();
        controller
            .dispatch(Command::CreateFolder {
                name: "Work".into(),
            })
            .unwrap();
        let work = controller.folders()[0].id;
        controller
            .dispatch(Command::SetProjectFolder {
                project: website,
                folder: Some(work),
            })
            .unwrap();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));

        assert_eq!(
            kinds(&vm),
            [
                SidebarKind::Today,
                SidebarKind::Inbox,
                SidebarKind::All,
                SidebarKind::Waiting,
                SidebarKind::Heading,
                SidebarKind::Folder(work),
                SidebarKind::Project(website),
                SidebarKind::Heading,
                SidebarKind::Project(reading),
            ]
        );
        let depths: Vec<u8> = vm.sidebar.iter().map(|item| item.depth).collect();
        assert_eq!(depths, [0, 0, 0, 0, 0, 0, 1, 0, 1]);
    }

    #[test]
    fn collapsing_a_folder_hides_its_projects_but_keeps_its_count() {
        let (mut controller, website, _) = controller();
        controller
            .dispatch(Command::CreateFolder {
                name: "Work".into(),
            })
            .unwrap();
        let work = controller.folders()[0].id;
        controller
            .dispatch(Command::SetProjectFolder {
                project: website,
                folder: Some(work),
            })
            .unwrap();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));

        vm.toggle_folder(work);
        vm.refresh(&controller, ts(100));
        assert!(vm.folder_collapsed(work));
        assert!(!kinds(&vm).contains(&SidebarKind::Project(website)));
        let folder = vm
            .sidebar
            .iter()
            .find(|item| item.kind == SidebarKind::Folder(work))
            .unwrap();
        assert_eq!(folder.count, 0);

        vm.handle_sidebar(SidebarKind::Folder(work), &controller);
        assert!(!vm.folder_collapsed(work));
        assert!(kinds(&vm).contains(&SidebarKind::Project(website)));
    }

    #[test]
    fn folder_and_project_icons_reach_the_sidebar() {
        let (mut controller, website, _) = controller();
        controller
            .dispatch(Command::CreateFolder {
                name: "Work".into(),
            })
            .unwrap();
        let work = controller.folders()[0].id;
        controller
            .dispatch(Command::SetIcon {
                target: IconTarget::Folder(work),
                icon: Some("tabler:briefcase".into()),
            })
            .unwrap();
        controller
            .dispatch(Command::SetIcon {
                target: IconTarget::Project(website),
                icon: Some("tabler:world".into()),
            })
            .unwrap();
        controller
            .dispatch(Command::SetProjectFolder {
                project: website,
                folder: Some(work),
            })
            .unwrap();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));

        let folder = vm
            .sidebar
            .iter()
            .find(|item| item.kind == SidebarKind::Folder(work))
            .unwrap();
        assert_eq!(folder.icon.as_deref(), Some("tabler:briefcase"));
        let project = vm
            .sidebar
            .iter()
            .find(|item| item.kind == SidebarKind::Project(website))
            .unwrap();
        assert_eq!(project.icon.as_deref(), Some("tabler:world"));
    }
}

#[cfg(test)]
mod sidebar_health_tests {
    use super::*;
    use tally_core::test_support::*;
    use tally_core::{Controller, ControllerSeed, Project, Task};

    /// Today is 2026-11-25. Each project spec is `(name, folder, overdue, waiting, calm)`:
    /// that many overdue tasks, tasks waiting on someone, and tasks due today.
    type Spec = (&'static str, Option<usize>, u32, u32, u32);

    fn seed(folders: &[&str], specs: &[Spec]) -> Controller<MemSink> {
        let mut tasks = Vec::new();
        let mut projects = Vec::new();
        for &(name, folder, overdue, waiting, calm) in specs {
            let project = Project::new(name, ts(1)).unwrap();
            let id = project.id;
            let mut add = |due: Option<LocalDate>, state: State| {
                let mut task = Task::new("task", ts(10)).unwrap();
                task.project_id = Some(id);
                task.due_on = due;
                task.state = state;
                tasks.push(task);
            };
            for _ in 0..overdue {
                add(Some(date(2026, 11, 20)), State::Active);
            }
            for _ in 0..waiting {
                add(None, State::Waiting);
            }
            for _ in 0..calm {
                add(Some(date(2026, 11, 25)), State::Active);
            }
            projects.push((project, folder));
        }
        let mut seeded = Controller::new(
            ControllerSeed {
                tasks,
                projects: projects
                    .iter()
                    .map(|(project, _)| project.clone())
                    .collect(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: tally_core::WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
                undo_entries: Vec::new(),
                templates: Vec::new(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        for name in folders {
            seeded
                .dispatch(Command::CreateFolder {
                    name: (*name).into(),
                })
                .unwrap();
        }
        let folder_ids: Vec<_> = seeded.folders().iter().map(|folder| folder.id).collect();
        for (project, folder) in &projects {
            if let Some(folder) = folder {
                seeded
                    .dispatch(Command::SetProjectFolder {
                        project: project.id,
                        folder: Some(folder_ids[*folder]),
                    })
                    .unwrap();
            }
        }
        seeded
    }

    fn labels(vm: &TaskListViewModel) -> Vec<&str> {
        vm.sidebar.iter().map(|item| item.label.as_str()).collect()
    }

    fn project<'a>(vm: &'a TaskListViewModel, name: &str) -> &'a SidebarItem {
        vm.sidebar
            .iter()
            .find(|item| matches!(item.kind, SidebarKind::Project(_)) && item.label == name)
            .unwrap()
    }

    #[test]
    fn project_rows_carry_overdue_and_waiting() {
        let controller = seed(
            &[],
            &[("Website", None, 3, 2, 1), ("Reading", None, 0, 0, 0)],
        );
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));

        let website = project(&vm, "Website");
        assert_eq!(
            (website.count, website.overdue, website.waiting),
            (6, 3, 2),
            "open, overdue (before today) and waiting"
        );
        let reading = project(&vm, "Reading");
        assert_eq!((reading.count, reading.overdue, reading.waiting), (0, 0, 0));
        assert!(
            vm.sidebar
                .iter()
                .filter(|item| !matches!(item.kind, SidebarKind::Project(_)))
                .all(|item| item.overdue == 0 && item.waiting == 0),
            "only project rows carry the health counts"
        );
    }

    #[test]
    fn projects_follow_the_manual_order_inside_each_folder() {
        let controller = seed(
            &["Work", "Play"],
            &[
                ("Alpha", Some(0), 0, 0, 1),
                ("Bravo", Some(0), 2, 0, 0),
                ("Charlie", Some(0), 2, 1, 0),
                ("Delta", Some(0), 0, 3, 0),
                ("Foxtrot", Some(1), 1, 0, 0),
                ("Echo", Some(1), 1, 0, 0),
                ("Golf", None, 0, 0, 0),
                ("Hotel", None, 4, 0, 0),
            ],
        );
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        let manual: Vec<&str> = labels(&vm)
            .into_iter()
            .skip_while(|label| *label != "Work")
            .collect();
        assert_eq!(
            manual,
            [
                "Work",
                "Alpha",
                "Bravo",
                "Charlie",
                "Delta",
                "Play",
                "Echo",
                "Foxtrot",
                "Ungrouped",
                "Golf",
                "Hotel",
            ],
            "manual order is by name inside each folder"
        );
    }

    #[test]
    fn one_projects_heading_sits_above_the_tree_and_ungrouped_follows_folders() {
        let controller = seed(
            &["Work"],
            &[("Alpha", Some(0), 0, 0, 0), ("Golf", None, 0, 0, 0)],
        );
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        let kinds: Vec<SidebarKind> = vm.sidebar.iter().map(|item| item.kind).collect();
        assert_eq!(
            &kinds[..4],
            [
                SidebarKind::Today,
                SidebarKind::Inbox,
                SidebarKind::All,
                SidebarKind::Waiting
            ],
            "the fixed rows"
        );
        assert_eq!(vm.sidebar[4].kind, SidebarKind::Heading);
        assert_eq!(vm.sidebar[4].label, "Projects");
        assert!(matches!(vm.sidebar[5].kind, SidebarKind::Folder(_)));
        let second = kinds
            .iter()
            .enumerate()
            .filter(|(_, kind)| **kind == SidebarKind::Heading)
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        assert_eq!(second.len(), 2);
        assert_eq!(vm.sidebar[second[1]].label, "Ungrouped");

        // With no folders there is nothing to be ungrouped from.
        let flat = seed(&[], &[("Golf", None, 0, 0, 0)]);
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&flat, ts(100));
        assert_eq!(
            vm.sidebar
                .iter()
                .filter(|item| item.kind == SidebarKind::Heading)
                .count(),
            1
        );
    }
}

#[cfg(test)]
mod heading_tests {
    use super::*;
    use tally_core::test_support::*;
    use tally_core::{Controller, ControllerSeed, Project, Section, Task};

    fn controller() -> (Controller<MemSink>, ProjectId) {
        let project = Project::new("Website", ts(1)).unwrap();
        let project_id = project.id;
        let later = Section::new(project_id, "Later", 1).unwrap();
        let now = Section::new(project_id, "Now", 0).unwrap();
        let mut first = Task::new("first", ts(10)).unwrap();
        first
            .assign_section(Some(later.id), Some(project_id), ts(11))
            .unwrap();
        let mut second = Task::new("second", ts(10)).unwrap();
        second
            .assign_section(Some(now.id), Some(project_id), ts(11))
            .unwrap();
        let mut third = Task::new("third", ts(10)).unwrap();
        third
            .assign_section(Some(later.id), Some(project_id), ts(11))
            .unwrap();
        let controller = Controller::new(
            ControllerSeed {
                tasks: vec![first, second, third],
                projects: vec![project],
                sections: vec![later, now],
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: tally_core::WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
                undo_entries: Vec::new(),
                templates: Vec::new(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        (controller, project_id)
    }

    #[test]
    fn project_view_interleaves_one_heading_per_populated_section() {
        let (controller, project) = controller();
        let mut vm = TaskListViewModel::on_all();
        vm.view_filter = ViewFilter::Project(project);
        vm.refresh(&controller, ts(100));

        assert_eq!(
            vm.headings
                .iter()
                .map(|heading| (heading.at, heading.name.as_str()))
                .collect::<Vec<_>>(),
            [(0, "Now"), (1, "Later")]
        );
        assert_eq!(vm.visual_index(0), 1);
        assert_eq!(vm.visual_index(2), 4);
    }

    fn snoozed_project_controller() -> (Controller<MemSink>, ProjectId, [TaskId; 4]) {
        let project = Project::new("Website", ts(1)).unwrap();
        let project_id = project.id;
        let a = Section::new(project_id, "A", 0).unwrap();
        let b = Section::new(project_id, "B", 1).unwrap();
        let c = Section::new(project_id, "C", 2).unwrap();
        let until = ts_within(date(2026, 11, 30), 9, 0);
        let make = |title: &str, section: &Section, snoozed: bool| {
            let mut task = Task::new(title, ts(10)).unwrap();
            task.assign_section(Some(section.id), Some(project_id), ts(11))
                .unwrap();
            if snoozed {
                task.snooze_until = Some(until);
            }
            task
        };
        let a_snoozed = make("a-snoozed", &a, true);
        let a_awake = make("a-awake", &a, false);
        let b_awake = make("b-awake", &b, false);
        let c_snoozed = make("c-snoozed", &c, true);
        let ids = [a_awake.id, a_snoozed.id, b_awake.id, c_snoozed.id];
        let controller = Controller::new(
            ControllerSeed {
                tasks: vec![a_snoozed, a_awake, b_awake, c_snoozed],
                projects: vec![project],
                sections: vec![c, b, a],
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: tally_core::WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
                undo_entries: Vec::new(),
                templates: Vec::new(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        (controller, project_id, ids)
    }

    #[test]
    fn project_view_keeps_snoozed_rows_inside_their_own_section() {
        let (controller, project, [a_awake, a_snoozed, b_awake, c_snoozed]) =
            snoozed_project_controller();
        let mut vm = TaskListViewModel::on_all();
        vm.view_filter = ViewFilter::Project(project);
        vm.set_show_snoozed(true);
        vm.refresh(&controller, controller.now());

        assert_eq!(vm.rows, [a_awake, a_snoozed, b_awake, c_snoozed]);
        assert_eq!(
            vm.headings
                .iter()
                .map(|heading| (heading.at, heading.name.as_str()))
                .collect::<Vec<_>>(),
            [(0, "A"), (2, "B"), (3, "C")],
            "a section holding only a snoozed row keeps its heading in order"
        );
    }

    #[test]
    fn an_empty_section_keeps_its_heading_in_position_order() {
        let (mut controller, project) = controller();
        let later = controller
            .sections()
            .into_iter()
            .find(|section| section.name == "Later")
            .map(|section| section.id)
            .unwrap();
        let now = controller
            .sections()
            .into_iter()
            .find(|section| section.name == "Now")
            .map(|section| section.id)
            .unwrap();
        for (name, after) in [("Next", Some(now)), ("Last", Some(later)), ("Top", None)] {
            controller
                .dispatch(tally_core::Command::InsertSection {
                    project,
                    name: name.into(),
                    after,
                })
                .unwrap();
        }
        let mut vm = TaskListViewModel::on_all();
        vm.view_filter = ViewFilter::Project(project);
        vm.refresh(&controller, ts(100));

        assert_eq!(
            vm.headings
                .iter()
                .map(|heading| (heading.at, heading.name.as_str()))
                .collect::<Vec<_>>(),
            [
                (0, "Top"),
                (0, "Now"),
                (1, "Next"),
                (1, "Later"),
                (3, "Last")
            ]
        );

        vm.query = "first".into();
        vm.refresh(&controller, ts(100));
        assert_eq!(
            vm.headings
                .iter()
                .map(|heading| heading.name.as_str())
                .collect::<Vec<_>>(),
            ["Later"],
            "a search names only sections with matches"
        );
    }

    #[test]
    fn flat_views_have_no_headings() {
        let (controller, _) = controller();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&controller, ts(100));
        assert_eq!(vm.headings, []);
    }
}

#[cfg(test)]
mod round2_layout_tests {
    use super::*;
    use tally_core::test_support::*;
    use tally_core::{Command, Controller, ControllerSeed, Person, Project, Section, WipCap};

    struct Fixture {
        controller: Controller<MemSink>,
        work: ProjectId,
        folder: FolderId,
    }

    /// Work (in the folder Life, with an overdue and a due-today task), the
    /// section Ops, and a person named Priya.
    fn fixture() -> Fixture {
        let work = Project::new("Work", ts(1)).unwrap();
        let ops = Section::new(work.id, "Ops", 0).unwrap();
        let priya = Person::new("Priya", None, ts(3)).unwrap();
        let mut overdue = Task::new("late report", ts(10)).unwrap();
        overdue
            .assign_section(Some(ops.id), Some(work.id), ts(10))
            .unwrap();
        overdue.due_on = Some(date(2026, 11, 20));
        let mut loose = Task::new("loose task", ts(11)).unwrap();
        loose.assign_section(None, Some(work.id), ts(11)).unwrap();
        let mut controller = Controller::new(
            ControllerSeed {
                tasks: vec![overdue, loose],
                projects: vec![work.clone()],
                sections: vec![ops],
                persons: vec![priya],
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
                undo_entries: Vec::new(),
                templates: Vec::new(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        controller
            .dispatch(Command::CreateFolder {
                name: "Life".into(),
            })
            .unwrap();
        let folder = controller.folders()[0].id;
        controller
            .dispatch(Command::SetProjectFolder {
                project: work.id,
                folder: Some(folder),
            })
            .unwrap();
        Fixture {
            controller,
            work: work.id,
            folder,
        }
    }

    fn metas(vm: &TaskListViewModel) -> Vec<String> {
        vm.display_rows.iter().map(|row| row.meta.clone()).collect()
    }

    // L4
    #[test]
    fn a_project_view_drops_the_project_and_section_from_meta() {
        let f = fixture();
        let mut vm = TaskListViewModel::showing(ViewFilter::Project(f.work));
        vm.refresh(&f.controller, f.controller.now());
        assert_eq!(metas(&vm), ["", ""], "the view and its headings say them");
    }

    #[test]
    fn other_views_keep_the_project_and_section_in_meta() {
        let f = fixture();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&f.controller, f.controller.now());
        let metas = metas(&vm);
        assert!(metas.contains(&"Work · Ops".to_owned()), "{metas:?}");
        assert!(metas.contains(&"Work".to_owned()), "{metas:?}");
    }

    // L7
    #[test]
    fn a_collapsed_folder_rolls_its_projects_overdue_up() {
        let f = fixture();
        let mut vm = TaskListViewModel::on_all();
        vm.refresh(&f.controller, f.controller.now());
        let overdue = |vm: &TaskListViewModel| {
            vm.sidebar
                .iter()
                .find(|item| item.kind == SidebarKind::Folder(f.folder))
                .unwrap()
                .overdue
        };
        assert_eq!(overdue(&vm), 0, "open: the project row below says it");
        vm.toggle_folder(f.folder);
        vm.refresh(&f.controller, f.controller.now());
        assert_eq!(overdue(&vm), 1, "collapsed: the folder row says it");
    }

    // L11
    fn preview(f: &Fixture, text: &str) -> String {
        capture_preview(&f.controller, text)
    }

    #[test]
    fn the_capture_preview_names_what_the_parser_recognised() {
        let f = fixture();
        assert_eq!(
            preview(&f, "Call Sam !p2 ~fri @work"),
            "P2 · due Fri · Work"
        );
        assert_eq!(
            preview(&f, "Call Sam !p1 ~tomorrow @work #ops /deep"),
            "P1 · Deep · due tomorrow · Work · Ops"
        );
        assert_eq!(preview(&f, "Chase it /to:priya"), "→ Priya · Inbox");
    }

    #[test]
    fn the_capture_preview_names_a_repeat_rule() {
        let f = fixture();
        assert_eq!(
            preview(&f, "Water the plants *every 3 days"),
            "every 3 days · Inbox"
        );
        assert_eq!(
            preview(&f, "Pay rent !p2 *monthly on the 1st @work"),
            "P2 · monthly on the 1st · Work"
        );
    }

    #[test]
    fn the_capture_preview_is_empty_without_tokens() {
        let f = fixture();
        assert_eq!(preview(&f, "Plain words"), "");
        assert_eq!(preview(&f, ""), "");
    }

    #[test]
    fn unrecognised_tokens_stay_in_the_title_and_are_not_previewed() {
        let f = fixture();
        assert_eq!(preview(&f, "Call Sam @nobody ~someday"), "");
        assert_eq!(preview(&f, "Call Sam !p3 @nobody"), "P3 · Inbox");
    }

    #[test]
    fn a_line_with_only_tokens_has_no_preview_yet() {
        let f = fixture();
        assert_eq!(preview(&f, "!p1 ~fri"), "");
    }
}

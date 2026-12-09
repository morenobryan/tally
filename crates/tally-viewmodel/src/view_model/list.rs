//! The task list and its sidebar: rows, filters, selection and commands.

use std::{collections::HashMap, rc::Rc, time::Duration};

use tally_core::{
    BlockKind, Command, Controller, DomainError, FolderId, LocalDate, Person, Priority, Project,
    ProjectId, ProjectMeta, Query, Section, SectionId, State, Task, TaskId, TaskSink, Timestamp,
};
use unicode_segmentation::UnicodeSegmentation as _;

use super::shared::{
    OPEN_STATES, count, display_names, filtered_persons, in_today, is_overdue, is_past_due,
    is_snoozed, is_started, meta_line, priority_label, recurred_notice, repeat_label,
    snoozed_label, with_block,
};
use super::triage::Picker;
use crate::i18n::{localized_error, t, tf};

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
    pub(super) fn on_all() -> Self {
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

#[cfg(test)]
#[path = "list_tests.rs"]
mod tests;

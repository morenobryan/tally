//! The task list over the bridge: `shell.view_model` plus the list
//! orchestration in `tally_shell::screens::list` (moved out of `TaskListView`
//! in the former Rust UI's `task_list.rs`).
//!
//! Every mutating call returns only its own result (whether it ran, a notice,
//! an action); read [`list_snapshot`](TallySession::list_snapshot) after it.
//! The calls mirror `TallyUI`'s `ListBackend` one to one:
//!
//! - `list_handle_key` is `TaskListView::apply` without view state: the rows
//!   are rebuilt after Complete, Drop, Filter and `ClearSearch`; a Snooze is
//!   returned for the caller to run with `list_snooze`, and `FocusSearch` /
//!   `FocusList` tell the window where the keyboard goes.
//! - `list_begin_completion` → 460 ms → `list_finish_completion` is the
//!   animated completion; `list_flush_completions` commits early.
//! - `list_drop_task`, `list_act_on_task`, `list_snooze`, `list_capture`,
//!   `list_adjust_wip_cap`, the delegate picker calls and
//!   `list_set_project_color` are the `tally_shell` methods of the same names.
//!
//! The snapshot's `notice` is what the former Rust UI's list painted: the app notice, else
//! the list's own (kept here by the same rules). `SwiftUI` keeps the list's
//! own notice in its model from the returned values; both agree.
//!
//! # Row revisions and the row table
//!
//! Serialising every row on every call is what makes a large vault slow over
//! the boundary (about 70 ms for 50k rows). Two mechanisms avoid it:
//!
//! - **Revisions.** The rows carry a revision that advances whenever the view
//!   model rebuilds its row cache. A snapshot includes rows only when the
//!   caller's `known_revision` differs, so selection moves and clicks send
//!   none and the adapter reuses its cached rows.
//! - **The row table.** When rows are sent, each formatted row crosses at
//!   most once: it gets a slot number in a table the bridge and the adapter
//!   both keep, and [`ListRows`] carries only the rows new since the last
//!   send plus the visible order as slot numbers. A row whose text changed
//!   gets a fresh slot.
//!
//! `known_revision = 0` means the caller has nothing: the table is reset and
//! every row is sent. The scheme assumes one adapter per session that applies
//! every snapshot it receives.

use std::collections::HashMap;
use std::rc::Rc;

use tally_core::{Command, FolderId, Priority, ProjectId, SectionId, TaskId};
use tally_shell::Shell;
use tally_shell::screens::list::DropOutcome;
use tally_viewmodel::drag::DropTarget;
use tally_viewmodel::i18n::t;
use tally_viewmodel::markdown::parse_title;
use tally_viewmodel::view_model::{
    DelegatePickerKey, DueTone, SidebarItem, TaskListRow, ViewAction, ViewFilter, ViewKey,
};

use crate::common::{
    BridgeSidebarItem, BridgeSpan, PlanningBlockKind, bridge_sidebar, bridge_spans,
    filter_sidebar_id, parse_sidebar_id, parse_task_id,
};
use crate::error::BridgeError;
use crate::screens::shell::BridgeNoticeKind;
use crate::session::{STOPPED, SessionState, TallySession};

/// One task row, already formatted by the view model.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ListRow {
    /// The task's ULID.
    pub id: String,
    /// The title as typed.
    pub title: String,
    /// The title parsed as inline markdown.
    pub title_spans: Vec<BridgeSpan>,
    /// Secondary text: priority, dates, project, person (`meta_line`). May
    /// be empty.
    pub meta: String,
    /// 1 (most urgent) through 4.
    pub priority: u8,
    /// Active and started: the rows the WIP meter counts.
    pub started: bool,
    /// Relative due wording ("due Fri"); empty without a due date.
    pub due_label: String,
    /// How the due label is toned.
    pub due_tone: ListDueTone,
    /// "snoozed until Mon 09:00" for a snoozed row; empty when awake.
    pub snoozed_label: String,
    /// "Today 09:00": the block the task is planned into; empty when none.
    pub block_label: String,
    /// That block's kind, for its colour.
    pub block_kind: Option<PlanningBlockKind>,
    /// The repeat rule's short label ("every 3 days"); empty without a rule.
    pub repeat_label: String,
}

/// How urgent a row's due date is (`DueTone`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ListDueTone {
    /// No due date, or one after today.
    None,
    /// Due today.
    Today,
    /// Due before today.
    Overdue,
}

impl From<DueTone> for ListDueTone {
    fn from(tone: DueTone) -> Self {
        match tone {
            DueTone::None => Self::None,
            DueTone::Today => Self::Today,
            DueTone::Overdue => Self::Overdue,
        }
    }
}

/// A row entering the shared row table.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ListRowEntry {
    /// The slot it occupies. A task keeps its slot for the life of the
    /// table: a changed row replaces the one already in its slot, and a
    /// task new to the table takes the next slot, the table's length when
    /// it arrives.
    pub slot: u32,
    /// The row.
    pub row: ListRow,
}

/// The visible rows, as changes to the shared row table plus an order.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ListRows {
    /// Empty the table before applying `added`.
    pub reset: bool,
    /// Rows new to the table or changed since it got them: a slot below the
    /// table's length replaces that slot's row, the next slot appends.
    pub added: Vec<ListRowEntry>,
    /// The visible rows, top to bottom, as table slots.
    pub order: Vec<u32>,
}

/// A section heading drawn before row `before_index` in a project view.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ListHeading {
    /// Index into the rows this heading precedes.
    pub before_index: u32,
    /// The section's ULID; `None` for the "No section" heading.
    pub section_id: Option<String>,
    /// Display name.
    pub name: String,
    /// Optional icon reference.
    pub icon: Option<String>,
}

/// Which tasks the list shows (`ViewFilter`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ListFilter {
    /// Every open task.
    All,
    /// The triage queue.
    Inbox,
    /// Due today or earlier.
    Today,
    /// Delegated and waiting.
    Waiting,
    /// One project.
    Project {
        /// The project's ULID.
        id: String,
    },
}

impl From<ViewFilter> for ListFilter {
    fn from(filter: ViewFilter) -> Self {
        match filter {
            ViewFilter::All => Self::All,
            ViewFilter::Inbox => Self::Inbox,
            ViewFilter::Today => Self::Today,
            ViewFilter::Waiting => Self::Waiting,
            ViewFilter::Project(id) => Self::Project { id: id.to_string() },
        }
    }
}

/// The project a project view shows, for the header.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ListProjectHeader {
    /// The project's ULID.
    pub id: String,
    /// Its name.
    pub name: String,
    /// `#RRGGBB`, if set.
    pub color: Option<String>,
    /// The stored icon reference, if any.
    pub icon: Option<String>,
    /// The folder it is filed in, if any.
    pub folder: Option<String>,
}

/// A person the delegate picker offers.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ListPerson {
    /// The person's ULID.
    pub id: String,
    /// Display name.
    pub name: String,
}

/// The open delegate picker.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ListDelegatePicker {
    /// The filter text.
    pub query: String,
    /// The highlighted match.
    pub selected: u32,
    /// People matching `query`, in order.
    pub matches: Vec<ListPerson>,
    /// `numeric_date(default_chase_date(today))`.
    pub chase_on: String,
}

/// Everything the list column draws.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ListSnapshot {
    /// The revision of the rows this snapshot describes.
    pub rows_revision: u64,
    /// The rows, or `None` when they are unchanged since the caller's
    /// `known_revision` (reuse the cached rows).
    pub rows: Option<ListRows>,
    /// Section headings, by row index.
    pub headings: Vec<ListHeading>,
    /// The selected task's ULID.
    pub selected_id: Option<String>,
    /// The screen title: "All tasks", "Inbox", a project name.
    pub title: String,
    /// The search text.
    pub query: String,
    /// The current filter.
    pub filter: ListFilter,
    /// Sidebar rows, in order.
    pub sidebar: Vec<BridgeSidebarItem>,
    /// The sidebar row matching the current filter.
    pub active_sidebar_id: Option<String>,
    /// Tasks in the triage queue.
    pub inbox_count: u32,
    /// Started tasks.
    pub wip_started: u32,
    /// The WIP cap.
    pub wip_cap: u8,
    /// The open delegate picker.
    pub delegate_picker: Option<ListDelegatePicker>,
    /// Rows playing their completion animation, oldest first.
    pub completing: Vec<String>,
    /// `view_model.error()`: the most recent refusal from a key, the WIP
    /// meter or the delegate picker.
    pub error: Option<String>,
    /// View ▸ Show Snoozed is on.
    pub show_snoozed: bool,
    /// Snoozed tasks the current view would list with the toggle on, counted
    /// whether or not it is on, so the header can say they exist.
    pub snoozed_count: u32,
    /// The viewed project, in a project view.
    pub project_header: Option<ListProjectHeader>,
    /// `long_date(today)`, the header's kicker.
    pub today_label: String,
    /// The banner to paint: the app notice, else the list's own (a refusal
    /// such as "could not complete the task: …").
    pub notice: Option<String>,
    /// The app-wide notice alone (undo feedback, drop results).
    pub app_notice: Option<String>,
    /// Whether `app_notice` is a confirmation or a refusal.
    pub app_notice_kind: BridgeNoticeKind,
}

/// A key the list understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ListKey {
    /// Move the selection up.
    Up,
    /// Move the selection down.
    Down,
    /// Complete the selected task at once (no animation); in search, return
    /// to the list.
    Enter,
    /// ⌘K: focus the search field.
    CmdK,
    /// Clear the search.
    Escape,
    /// Start the selected task.
    Start,
    /// Snooze the selected task until tomorrow (returned for `list_snooze`).
    Snooze,
    /// Drop the selected task.
    Drop,
    /// Delegate the selected task (opens the delegate picker).
    Delegate,
    /// Set the selected task's priority (the 1 to 4 keys).
    Priority {
        /// 1 (most urgent) through 4; anything else is P4.
        level: u8,
    },
}

impl From<ListKey> for ViewKey {
    fn from(key: ListKey) -> Self {
        match key {
            ListKey::Up => Self::Up,
            ListKey::Down => Self::Down,
            ListKey::Enter => Self::Enter,
            ListKey::CmdK => Self::CmdK,
            ListKey::Escape => Self::Escape,
            ListKey::Start => Self::Start,
            ListKey::Snooze => Self::Snooze,
            ListKey::Drop => Self::Drop,
            ListKey::Delegate => Self::Delegate,
            ListKey::Priority { level } => Self::Priority(match level {
                1 => Priority::P1,
                2 => Priority::P2,
                3 => Priority::P3,
                _ => Priority::P4,
            }),
        }
    }
}

/// What the window still has to do after a key (`ViewAction`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ListAction {
    /// The task was completed (rows already rebuilt).
    Complete {
        /// The task's ULID.
        id: String,
    },
    /// The search field takes the keyboard.
    FocusSearch,
    /// The search was cleared; the list takes the keyboard.
    ClearSearch,
    /// The task was started.
    Start {
        /// The task's ULID.
        id: String,
    },
    /// The filter changed.
    Filter {
        /// The new filter.
        filter: ListFilter,
    },
    /// Snooze this task: call `list_snooze`.
    Snooze {
        /// The task's ULID.
        id: String,
    },
    /// The task was dropped (rows already rebuilt).
    Drop {
        /// The task's ULID.
        id: String,
    },
    /// ↵ in search: the list takes the keyboard.
    FocusList,
}

impl From<ViewAction> for ListAction {
    fn from(action: ViewAction) -> Self {
        match action {
            ViewAction::Complete(id) => Self::Complete { id: id.to_string() },
            ViewAction::FocusSearch => Self::FocusSearch,
            ViewAction::ClearSearch => Self::ClearSearch,
            ViewAction::Start(id) => Self::Start { id: id.to_string() },
            ViewAction::Filter(filter) => Self::Filter {
                filter: filter.into(),
            },
            ViewAction::Snooze(id) => Self::Snooze { id: id.to_string() },
            ViewAction::Drop(id) => Self::Drop { id: id.to_string() },
            ViewAction::FocusList => Self::FocusList,
        }
    }
}

/// A key while the delegate picker is open.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ListPickerKey {
    /// Highlight the next person.
    Next,
    /// Highlight the previous person.
    Prev,
    /// Delegate to the highlighted person.
    Confirm,
    /// Close without delegating.
    Cancel,
    /// Remove one grapheme from the filter.
    Backspace,
    /// Typed filter text (control characters are skipped).
    Text {
        /// The text.
        text: String,
    },
}

/// A context-menu command (`act_on_task`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ListTaskCommand {
    /// Complete at once.
    Complete,
    /// Due today.
    SetDueToday,
    /// Priority 1 through 4.
    SetPriority {
        /// 1 (most urgent) through 4; anything else is P4.
        priority: u8,
    },
    /// Snooze to tomorrow.
    SnoozeTomorrow,
    /// Drop.
    Drop,
}

impl ListTaskCommand {
    const fn command(self, id: TaskId) -> Command {
        match self {
            Self::Complete => Command::Complete(id),
            Self::SetDueToday => Command::SetDueToday(id),
            Self::SetPriority { priority } => Command::SetPriority {
                id,
                priority: match priority {
                    1 => Priority::P1,
                    2 => Priority::P2,
                    3 => Priority::P3,
                    _ => Priority::P4,
                },
            },
            Self::SnoozeTomorrow => Command::SnoozeTomorrow(id),
            Self::Drop => Command::Drop(id),
        }
    }
}

/// Where a dragged task lands.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ListDropTarget {
    /// A project, by ULID.
    Project {
        /// The project's ULID.
        id: String,
    },
    /// The inbox: the task leaves its project.
    Inbox,
}

/// What a drop did.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ListDropOutcome {
    /// A command ran; `notice` is the app notice it set ("Removed from
    /// {project}; still open under All" for a drop on Inbox).
    Moved {
        /// The notice, if any.
        notice: Option<String>,
    },
    /// The task is gone or already there.
    Unchanged,
    /// Refused; the message is also the app notice.
    Refused {
        /// The localized reason.
        message: String,
    },
}

impl From<DropOutcome> for ListDropOutcome {
    fn from(outcome: DropOutcome) -> Self {
        match outcome {
            DropOutcome::Moved { notice } => Self::Moved { notice },
            DropOutcome::Unchanged => Self::Unchanged,
            DropOutcome::Refused(message) => Self::Refused { message },
        }
    }
}

/// The list's bridge state: its notice, the row revision and the row table.
#[derive(Debug, Default)]
pub struct ListBridge {
    /// The list's own notice, like `TaskListView::notice`.
    notice: Option<String>,
    /// The row cache the current revision describes. Holding it keeps the
    /// allocation alive, so a pointer comparison cannot be fooled by reuse.
    revision_rows: Rc<Vec<TaskListRow>>,
    /// Advances whenever the view model rebuilds its rows.
    pub rows_revision: u64,
    /// Each task's slot in the table the adapter mirrors. A task keeps its
    /// slot when its row changes, so the table never holds more rows than
    /// tasks the list has shown, however often rows change.
    slot_of: HashMap<TaskId, u32>,
    /// What each slot holds.
    slots: Vec<SlotRow>,
    /// The sidebar `sidebar` was converted from; held, like `revision_rows`,
    /// so the pointer comparison is sound.
    sidebar_source: Rc<Vec<SidebarItem>>,
    /// The sidebar as last converted, reused until the view model rebuilds it.
    sidebar: Vec<BridgeSidebarItem>,
}

/// What one table slot holds, to tell whether a refreshed row still matches.
#[derive(Debug)]
struct SlotRow {
    title: String,
    meta: String,
    priority: &'static str,
    started: bool,
    due_label: String,
    due_tone: DueTone,
    snoozed_label: String,
    block_label: String,
    block_kind: Option<tally_core::BlockKind>,
}

impl SlotRow {
    fn of(row: &TaskListRow) -> Self {
        Self {
            title: row.title.clone(),
            meta: row.meta.clone(),
            priority: row.priority,
            started: row.started,
            due_label: row.due_label.clone(),
            due_tone: row.due_tone,
            snoozed_label: row.snoozed_label.clone(),
            block_label: row.block_label.clone(),
            block_kind: row.block_kind,
        }
    }

    fn matches(&self, row: &TaskListRow) -> bool {
        self.priority == row.priority
            && self.title == row.title
            && self.meta == row.meta
            && self.started == row.started
            && self.due_label == row.due_label
            && self.due_tone == row.due_tone
            && self.snoozed_label == row.snoozed_label
            && self.block_label == row.block_label
            && self.block_kind == row.block_kind
    }
}

impl ListBridge {
    /// Drops the list's own notice.
    pub fn clear_notice(&mut self) {
        self.notice = None;
    }

    /// How many slots the row table holds (the soak benchmark watches it).
    #[cfg(test)]
    pub(crate) const fn table_len(&self) -> usize {
        self.slots.len()
    }

    /// The visible rows against the row table, adding the rows it lacks.
    fn table_rows(&mut self, reset: bool) -> ListRows {
        if reset {
            self.slot_of.clear();
            self.slots.clear();
        }
        let mut added = Vec::new();
        let mut order = Vec::with_capacity(self.revision_rows.len());
        let rows = Rc::clone(&self.revision_rows);
        for row in rows.iter() {
            let held = self.slot_of.get(&row.id).and_then(|&slot| {
                let at = usize::try_from(slot).ok()?;
                Some((slot, self.slots.get_mut(at)?))
            });
            let slot = match held {
                Some((slot, held)) if held.matches(row) => slot,
                // Changed since the table got it: replace it in place.
                Some((slot, held)) => {
                    *held = SlotRow::of(row);
                    added.push(ListRowEntry {
                        slot,
                        row: list_row(row),
                    });
                    slot
                }
                None => {
                    let slot = u32::try_from(self.slots.len()).unwrap_or(u32::MAX);
                    self.slots.push(SlotRow::of(row));
                    self.slot_of.insert(row.id, slot);
                    added.push(ListRowEntry {
                        slot,
                        row: list_row(row),
                    });
                    slot
                }
            };
            order.push(slot);
        }
        ListRows {
            reset,
            added,
            order,
        }
    }

    /// The list as it stands, with rows only if they changed since
    /// `known_revision`.
    pub fn build(&mut self, shell: &Shell, known_revision: u64) -> ListSnapshot {
        let view_model = &shell.view_model;
        if !Rc::ptr_eq(&self.revision_rows, &view_model.display_rows) {
            self.revision_rows = Rc::clone(&view_model.display_rows);
            self.rows_revision = self.rows_revision.saturating_add(1);
        }
        let rows =
            (known_revision != self.rows_revision).then(|| self.table_rows(known_revision == 0));
        if !Rc::ptr_eq(&self.sidebar_source, &view_model.sidebar) {
            self.sidebar_source = Rc::clone(&view_model.sidebar);
            self.sidebar = bridge_sidebar(&view_model.sidebar);
        }
        ListSnapshot {
            rows_revision: self.rows_revision,
            rows,
            headings: view_model
                .headings
                .iter()
                .map(|heading| ListHeading {
                    before_index: u32::try_from(heading.at).unwrap_or(u32::MAX),
                    section_id: heading.section.map(|section| section.to_string()),
                    name: heading.name.clone(),
                    icon: heading.icon.clone(),
                })
                .collect(),
            selected_id: view_model.selected.map(|id| id.to_string()),
            title: title(shell),
            query: view_model.query.clone(),
            filter: view_model.view_filter.into(),
            sidebar: self.sidebar.clone(),
            active_sidebar_id: Some(filter_sidebar_id(view_model.view_filter)),
            inbox_count: view_model.inbox_count,
            wip_started: view_model.wip.0,
            wip_cap: view_model.wip.1,
            delegate_picker: shell
                .list_delegate_picker()
                .map(|picker| ListDelegatePicker {
                    query: picker.query,
                    selected: u32::try_from(picker.selected).unwrap_or(u32::MAX),
                    matches: picker
                        .matches
                        .into_iter()
                        .map(|(id, name)| ListPerson {
                            id: id.to_string(),
                            name,
                        })
                        .collect(),
                    chase_on: picker.chase_on,
                }),
            completing: view_model
                .completing()
                .iter()
                .map(ToString::to_string)
                .collect(),
            error: view_model.error().map(str::to_owned),
            show_snoozed: view_model.show_snoozed(),
            snoozed_count: view_model.snoozed_count,
            project_header: shell.list_project_header().map(|header| ListProjectHeader {
                id: header.id.to_string(),
                name: header.name,
                color: header.color,
                icon: header.icon,
                folder: header.folder,
            }),
            today_label: shell.list_today_label(),
            notice: shell.notice.clone().or_else(|| self.notice.clone()),
            app_notice: shell.notice.clone(),
            app_notice_kind: shell.notice_kind.into(),
        }
    }

    /// `TaskListView::apply` for one key, keeping the list notice as the former Rust UI
    /// did. Snooze is returned undone.
    fn handle_key(
        &mut self,
        shell: &mut Shell,
        key: ListKey,
        search_focused: bool,
    ) -> Option<ViewAction> {
        let action = shell.list_handle_key(key.into(), search_focused);
        match action {
            Some(
                ViewAction::Complete(_)
                | ViewAction::Drop(_)
                | ViewAction::Filter(_)
                | ViewAction::ClearSearch,
            ) => self.notice = None,
            Some(ViewAction::Snooze(_)) => {}
            Some(ViewAction::Start(_) | ViewAction::FocusSearch | ViewAction::FocusList) | None => {
                self.notice = shell.view_model.error().map(str::to_owned);
            }
        }
        action
    }

    /// `TaskListView::snooze`.
    fn snooze(&mut self, shell: &mut Shell, id: &str) -> Option<String> {
        let id = parse_task_id(id)?;
        let notice = shell.list_snooze(id);
        self.notice.clone_from(&notice);
        notice
    }

    /// `TaskListView::select_sidebar`.
    pub(crate) fn choose_sidebar(&mut self, shell: &mut Shell, id: &str) -> bool {
        shell.clear_notice();
        let Some(kind) = parse_sidebar_id(id) else {
            return false;
        };
        let changed = shell.list_choose_sidebar(kind);
        if changed {
            self.notice = None;
        }
        changed
    }

    /// `TaskListView::sync_search_input`.
    fn set_query(&mut self, shell: &mut Shell, query: &str) {
        if shell.list_set_query(query) {
            self.notice = None;
        }
    }

    /// `TaskListView::submit_composer`: a refusal becomes the list notice.
    fn capture(
        &mut self,
        shell: &mut Shell,
        text: &str,
        project: Option<&str>,
    ) -> Result<(), String> {
        if text.trim().is_empty() {
            // The composer ignores an idle (empty) draft.
            return Ok(());
        }
        let project = project.and_then(|id| id.parse::<ProjectId>().ok());
        let result = shell.capture_from_list(text, project);
        self.notice = result.clone().err();
        result
    }

    /// The end of the completion animation; a refusal becomes the notice.
    fn finish_completion(&mut self, shell: &mut Shell, id: &str) -> Option<String> {
        let id = parse_task_id(id)?;
        let notice = shell.finish_completion(id);
        if notice.is_some() {
            self.notice.clone_from(&notice);
        }
        notice
    }
}

/// The list title, as the app's header shows it.
fn title(shell: &Shell) -> String {
    match shell.view_model.view_filter {
        ViewFilter::All => t("All tasks").to_owned(),
        ViewFilter::Inbox => t("Inbox").to_owned(),
        ViewFilter::Today => t("Today").to_owned(),
        ViewFilter::Waiting => t("Waiting").to_owned(),
        ViewFilter::Project(id) => shell
            .controller
            .as_ref()
            .and_then(|controller| {
                controller
                    .projects()
                    .into_iter()
                    .find(|project| project.id == id)
                    .map(|project| project.name.clone())
            })
            .unwrap_or_else(|| t("Project").to_owned()),
    }
}

fn list_row(row: &TaskListRow) -> ListRow {
    ListRow {
        id: row.id.to_string(),
        title: row.title.clone(),
        // Parsed here, for the rows that cross, not for every row a refilter
        // builds: a slot's spans follow from its title, which it is keyed on.
        title_spans: bridge_spans(&parse_title(&row.title)),
        meta: row.meta.clone(),
        priority: match row.priority {
            "P1" => 1,
            "P2" => 2,
            "P3" => 3,
            _ => 4,
        },
        started: row.started,
        due_label: row.due_label.clone(),
        due_tone: row.due_tone.into(),
        snoozed_label: row.snoozed_label.clone(),
        block_label: row.block_label.clone(),
        block_kind: row.block_kind.map(PlanningBlockKind::from),
        repeat_label: row.repeat_label.clone(),
    }
}

/// The snapshot returned when the worker has stopped.
fn stopped_snapshot() -> ListSnapshot {
    ListSnapshot {
        rows_revision: 0,
        rows: Some(ListRows {
            reset: true,
            added: Vec::new(),
            order: Vec::new(),
        }),
        headings: Vec::new(),
        selected_id: None,
        title: String::new(),
        query: String::new(),
        filter: ListFilter::All,
        sidebar: Vec::new(),
        active_sidebar_id: None,
        inbox_count: 0,
        wip_started: 0,
        wip_cap: 0,
        delegate_picker: None,
        completing: Vec::new(),
        error: None,
        show_snoozed: false,
        snoozed_count: 0,
        project_header: None,
        today_label: String::new(),
        notice: Some(STOPPED.to_owned()),
        app_notice: Some(STOPPED.to_owned()),
        app_notice_kind: BridgeNoticeKind::Error,
    }
}

impl TallySession {
    /// Runs `job` on the list's state, or returns `fallback` when the worker
    /// has stopped.
    fn on_list<R: Send + 'static>(
        &self,
        fallback: R,
        job: impl FnOnce(&mut Shell, &mut ListBridge) -> R + Send + 'static,
    ) -> R {
        self.run(move |state: &mut SessionState| job(&mut state.shell, &mut state.screens.list))
            .unwrap_or(fallback)
    }
}

// `UniFFI` passes strings by value; `#[must_use]` means nothing to Swift.
#[allow(clippy::needless_pass_by_value, clippy::must_use_candidate)]
#[uniffi::export]
impl TallySession {
    /// The list as it stands. Rows are included only when they changed since
    /// `known_revision` (0 always includes them and resets the table).
    pub fn list_snapshot(&self, known_revision: u64) -> ListSnapshot {
        self.run(move |state| state.screens.list.build(&state.shell, known_revision))
            .unwrap_or_else(stopped_snapshot)
    }

    /// `handle_key_in_mode` for one key, with the former Rust UI's refresh rules.
    /// `search_focused` is whether the search field owns the keyboard (it
    /// changes what ↵ and esc mean). A `Snooze` action is not run: call
    /// [`Self::list_snooze`].
    pub fn list_handle_key(&self, key: ListKey, search_focused: bool) -> Option<ListAction> {
        self.on_list(None, move |shell, list| {
            list.handle_key(shell, key, search_focused).map(Into::into)
        })
    }

    /// Selects the visible task with this ULID; returns false (and changes
    /// nothing) for anything else.
    pub fn list_select(&self, id: String) -> bool {
        self.on_list(false, move |shell, _| {
            parse_task_id(&id).is_some_and(|id| shell.list_select(id))
        })
    }

    /// Chooses a sidebar row by id (see [`crate::common`]); from another
    /// screen this returns to the list. Returns whether the filter changed
    /// or the screen switched.
    pub fn list_choose_sidebar(&self, id: String) -> bool {
        self.on_list(false, move |shell, list| list.choose_sidebar(shell, &id))
    }

    /// Replaces the search text and refilters.
    pub fn list_set_query(&self, query: String) {
        self.on_list((), move |shell, list| list.set_query(shell, &query));
    }

    /// View ▸ Show Snoozed: lists snoozed rows after the awake ones (or hides
    /// them again) and rebuilds the rows. Per session; it starts off.
    pub fn list_set_show_snoozed(&self, on: bool) {
        self.on_list((), move |shell, _| {
            shell.list_set_show_snoozed(on);
        });
    }

    /// Files composer text, `CaptureIn` the project when given (else a plain
    /// capture). Blank text is ignored.
    ///
    /// # Errors
    ///
    /// `Refused` with the localized refusal sentence.
    pub fn list_capture(&self, text: String, project: Option<String>) -> Result<(), BridgeError> {
        self.on_list(Err(STOPPED.to_owned()), move |shell, list| {
            list.capture(shell, &text, project.as_deref())
        })
        .map_err(BridgeError::refused)
    }

    /// Starts the completion animation for a visible row: the cursor moves on
    /// at once and nothing commits yet. Returns `false` for a row that is not
    /// visible or already completing (play no animation then). Call
    /// [`Self::list_finish_completion`] after 460 ms.
    pub fn list_begin_completion(&self, id: String) -> bool {
        self.on_list(false, move |shell, _| {
            shell.clear_notice();
            parse_task_id(&id).is_some_and(|id| shell.begin_completion(id))
        })
    }

    /// Commits a completion whose animation has finished (a no-op when undo,
    /// redo or quit already committed it). Returns the refusal notice.
    pub fn list_finish_completion(&self, id: String) -> Option<String> {
        self.on_list(None, move |shell, list| list.finish_completion(shell, &id))
    }

    /// Commits every animating completion now (before undo, quit or a mode
    /// switch).
    pub fn list_flush_completions(&self) {
        self.on_list((), |shell, _| shell.flush_completions());
    }

    /// Snoozes a task until tomorrow. Returns the notice, or `None` on
    /// success: the localized refusal sentence.
    pub fn list_snooze(&self, id: String) -> Option<String> {
        self.on_list(None, move |shell, list| list.snooze(shell, &id))
    }

    /// One context-menu command; refusals are silent. Returns whether it ran.
    pub fn list_act_on_task(&self, id: String, command: ListTaskCommand) -> bool {
        self.on_list(false, move |shell, _| {
            parse_task_id(&id).is_some_and(|id| shell.list_act_on_task(command.command(id)))
        })
    }

    /// Moves the WIP cap by `delta` within 1…32. Returns whether it changed;
    /// a refusal is the snapshot's `error`.
    pub fn list_adjust_wip_cap(&self, delta: i8) -> bool {
        self.on_list(false, move |shell, list| {
            let changed = shell.list_adjust_wip_cap(delta);
            list.notice = shell.view_model.error().map(str::to_owned);
            changed
        })
    }

    /// One key for the open delegate picker. Returns whether a task was
    /// delegated; a refusal is the snapshot's `error`.
    pub fn list_delegate_picker_key(&self, key: ListPickerKey) -> bool {
        self.on_list(false, move |shell, list| {
            let delegated = match key {
                ListPickerKey::Next => shell.list_delegate_picker_key(DelegatePickerKey::Next),
                ListPickerKey::Prev => shell.list_delegate_picker_key(DelegatePickerKey::Prev),
                ListPickerKey::Confirm => {
                    shell.list_delegate_picker_key(DelegatePickerKey::Confirm)
                }
                ListPickerKey::Cancel => shell.list_delegate_picker_key(DelegatePickerKey::Cancel),
                ListPickerKey::Backspace => {
                    shell.list_delegate_picker_key(DelegatePickerKey::Backspace)
                }
                ListPickerKey::Text { text } => {
                    shell.list_delegate_picker_text(&text);
                    false
                }
            };
            list.notice = shell.view_model.error().map(str::to_owned);
            delegated
        })
    }

    /// Closes the delegate picker (on a mode switch).
    pub fn list_close_delegate_picker(&self) {
        self.on_list((), |shell, _| shell.view_model.close_delegate_picker());
    }

    /// Files a dragged task into a sidebar target (`drop_task`).
    pub fn list_drop_task(&self, id: String, target: ListDropTarget) -> ListDropOutcome {
        self.on_list(ListDropOutcome::Unchanged, move |shell, list| {
            list.notice = None;
            let Some(id) = parse_task_id(&id) else {
                return ListDropOutcome::Unchanged;
            };
            let target = match target {
                ListDropTarget::Inbox => DropTarget::Inbox,
                ListDropTarget::Project { id } => match id.parse() {
                    Ok(project) => DropTarget::Project(project),
                    Err(_) => return ListDropOutcome::Unchanged,
                },
            };
            shell.list_drop_task(id, target).into()
        })
    }

    /// The list's inline "Add section": `name` in `project`, right after
    /// section `after` (or first when `None`). Returns the refusal, if any.
    pub fn list_insert_section(
        &self,
        project: String,
        name: String,
        after: Option<String>,
    ) -> Option<String> {
        self.on_list(Some(STOPPED.to_owned()), move |shell, list| {
            let project = project.parse::<ProjectId>().ok()?;
            let after = match after {
                Some(after) => Some(after.parse::<SectionId>().ok()?),
                None => None,
            };
            let refusal = shell.list_insert_section(project, &name, after).err();
            if refusal.is_some() {
                list.notice = None;
            }
            refusal
        })
    }

    /// A sidebar project dropped into `folder` (`None`: no folder), right
    /// before project `before` (`None`: last there). Returns the refusal.
    pub fn list_move_project(
        &self,
        project: String,
        folder: Option<String>,
        before: Option<String>,
    ) -> Option<String> {
        self.on_list(Some(STOPPED.to_owned()), move |shell, list| {
            let project = project.parse::<ProjectId>().ok()?;
            let folder = match folder {
                Some(folder) => Some(folder.parse::<FolderId>().ok()?),
                None => None,
            };
            let before = match before {
                Some(before) => Some(before.parse::<ProjectId>().ok()?),
                None => None,
            };
            let refusal = shell.list_move_project(project, folder, before).err();
            if refusal.is_some() {
                list.notice = None;
            }
            refusal
        })
    }

    /// A section heading dropped at `position` in its project. Returns the
    /// refusal, if any.
    pub fn list_move_section(&self, section: String, position: u32) -> Option<String> {
        self.on_list(Some(STOPPED.to_owned()), move |shell, list| {
            let section = section.parse::<SectionId>().ok()?;
            let refusal = shell.list_move_section(section, position).err();
            if refusal.is_some() {
                list.notice = None;
            }
            refusal
        })
    }

    /// A task dropped on a section heading or its tasks (`None`: "No
    /// section"). Returns the refusal, if any.
    pub fn list_assign_section(&self, task: String, section: Option<String>) -> Option<String> {
        self.on_list(Some(STOPPED.to_owned()), move |shell, list| {
            let task = task.parse::<TaskId>().ok()?;
            let section = match section {
                Some(section) => Some(section.parse::<SectionId>().ok()?),
                None => None,
            };
            let refusal = shell.list_assign_section(task, section).err();
            if refusal.is_some() {
                list.notice = None;
            }
            refusal
        })
    }

    /// The quick date picker: sets or clears a task's due date (or its hard
    /// deadline when `deadline`). `date` is `YYYY-MM-DD`, `None` clears.
    /// Returns the refusal, if any (also for a malformed date).
    pub fn list_set_date(
        &self,
        task: String,
        deadline: bool,
        date: Option<String>,
    ) -> Option<String> {
        self.on_list(Some(STOPPED.to_owned()), move |shell, list| {
            let task = task.parse::<TaskId>().ok()?;
            let date = match date {
                Some(text) => match text.parse::<tally_core::LocalDate>() {
                    Ok(date) => Some(date),
                    Err(_) => return Some(format!("\"{text}\" is not a date")),
                },
                None => None,
            };
            let refusal = shell.list_set_date(task, deadline, date).err();
            if refusal.is_some() {
                list.notice = None;
            }
            refusal
        })
    }

    /// The sidebar's inline project rename. Returns the refusal, if any.
    pub fn list_rename_project(&self, project: String, name: String) -> Option<String> {
        self.on_list(Some(STOPPED.to_owned()), move |shell, list| {
            let project = project.parse::<ProjectId>().ok()?;
            let refusal = shell.list_rename_project(project, &name).err();
            if refusal.is_some() {
                list.notice = None;
            }
            refusal
        })
    }

    /// The project menu's colour row. Returns the refusal, if any.
    pub fn list_set_project_color(&self, project: String, color: Option<String>) -> Option<String> {
        self.on_list(Some(STOPPED.to_owned()), move |shell, list| {
            let project = project.parse::<ProjectId>().ok()?;
            match shell.list_set_project_color(project, color) {
                Ok(()) => None,
                Err(message) => {
                    list.notice = None;
                    Some(message)
                }
            }
        })
    }
}

#[cfg(test)]
#[path = "list_tests.rs"]
mod tests;

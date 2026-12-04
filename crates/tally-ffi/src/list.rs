//! The list window over the bridge.
//!
//! Records mirroring the Swift contract
//! (`apps/macos-spike/Sources/TallySpike/Contract/Backend.swift`) and the
//! operations [`crate::SpikeSession`] exports, driving
//! [`TaskListViewModel`] the way `tally-app` does. Each operation mirrors one
//! place in the app:
//!
//! - [`ListState::send`] is `TaskListView::apply` with the search unfocused
//!   (`handle_key_in_mode`, then a refresh after Complete, Drop, Filter and
//!   `ClearSearch`, and the snooze dispatch with its exact error wording).
//! - [`ListState::select`] is `TaskListView::select`.
//! - [`ListState::choose_sidebar`] is `TaskListView::select_sidebar`.
//! - [`ListState::set_query`] is `TaskListView::sync_search_input`.
//! - [`ListState::capture`] is `TaskListView::submit_composer` and
//!   `TallyApp::capture` (`Command::CaptureIn` inside a project view).
//! - [`ListState::complete`] is `TallyApp::finish_completion`. The Swift view
//!   plays the ink-strike animation first, then calls this.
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
//!   most once: it gets a slot number in a table the session and the adapter
//!   both keep, and [`BridgeRows`] carries only the rows new since the last
//!   send plus the visible order as slot numbers. Completing, capturing,
//!   filtering and searching then send a few kilobytes of `u32`s instead of
//!   every title. A row whose text changed gets a fresh slot.
//!
//! `known_revision = 0` means the caller has nothing: the table is reset and
//! every row is sent. The scheme assumes one adapter per session that applies
//! every snapshot it receives, which is how the Swift side uses it.

use std::collections::HashMap;
use std::rc::Rc;

use tally_core::{Command, Controller, DomainError, FolderId, ProjectId, TaskId};
use tally_store::TaskStore;
use tally_viewmodel::i18n::{localized_error, t, tf};
use tally_viewmodel::view_model::{
    SidebarKind, TaskListRow, TaskListViewModel, ViewAction, ViewFilter, ViewKey,
};

use crate::error::SpikeError;

/// One task row, already formatted by the view model.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BridgeRow {
    /// The task's ULID.
    pub id: String,
    /// The title as typed.
    pub title: String,
    /// Secondary text: dates, project, person. May be empty.
    pub meta: String,
    /// 1 (most urgent) through 4.
    pub priority: u8,
}

/// A row entering the shared row table.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BridgeRowEntry {
    /// The slot it occupies. Slots are handed out in order, so each entry's
    /// slot is the table's length when it arrives.
    pub slot: u32,
    /// The row.
    pub row: BridgeRow,
}

/// The visible rows, as changes to the shared row table plus an order.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BridgeRows {
    /// Empty the table before applying `added`.
    pub reset: bool,
    /// Rows new to the table, in slot order.
    pub added: Vec<BridgeRowEntry>,
    /// The visible rows, top to bottom, as table slots.
    pub order: Vec<u32>,
}

/// A section heading drawn before row `before_index` in a project view.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BridgeHeading {
    /// Index into the rows this heading precedes.
    pub before_index: u32,
    /// Display name.
    pub name: String,
}

/// What a sidebar row is.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum BridgeSidebarKind {
    /// The triage queue.
    Inbox,
    /// Due today or earlier.
    Today,
    /// Delegated and waiting.
    Waiting,
    /// Every open task.
    All,
    /// One project, by ULID.
    Project {
        /// The project's ULID.
        id: String,
    },
    /// One folder, by ULID; choosing it toggles its projects.
    Folder {
        /// The folder's ULID.
        id: String,
    },
    /// A non-clickable heading above unfiled projects.
    Heading,
}

/// One sidebar row.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BridgeSidebarItem {
    /// Stable id: "inbox", "today", "waiting", "all", "project:<ulid>",
    /// "folder:<ulid>", or "heading:<n>".
    pub id: String,
    /// What choosing the row does.
    pub kind: BridgeSidebarKind,
    /// Display name.
    pub label: String,
    /// Open tasks the row covers; 0 hides the badge.
    pub count: u32,
    /// 0 for fixed rows and folders, 1 for projects.
    pub depth: u8,
    /// Optional project colour, `#RRGGBB`.
    pub color: Option<String>,
}

/// Everything the list window draws.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BridgeSnapshot {
    /// The revision of the rows this snapshot describes.
    pub rows_revision: u64,
    /// The rows, or `None` when they are unchanged since the caller's
    /// `known_revision` (reuse the cached rows).
    pub rows: Option<BridgeRows>,
    /// Section headings, by row index.
    pub headings: Vec<BridgeHeading>,
    /// The selected task's ULID.
    pub selected_id: Option<String>,
    /// The screen title: "All tasks", "Inbox", a project name.
    pub title: String,
    /// The search text.
    pub query: String,
    /// Sidebar rows, in order.
    pub sidebar: Vec<BridgeSidebarItem>,
    /// The sidebar row matching the current filter, if any.
    pub active_sidebar_id: Option<String>,
    /// Started tasks.
    pub wip_started: u32,
    /// The WIP cap.
    pub wip_cap: u8,
    /// A refusal to show, such as "could not complete the task: …".
    pub error: Option<String>,
}

/// A key the list understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BridgeKey {
    /// Move the selection up.
    Up,
    /// Move the selection down.
    Down,
    /// Complete the selected task at once (no animation).
    Enter,
    /// Clear the search.
    Escape,
    /// Start the selected task.
    Start,
    /// Snooze the selected task until tomorrow.
    Snooze,
    /// Drop the selected task.
    Drop,
}

impl From<BridgeKey> for ViewKey {
    fn from(key: BridgeKey) -> Self {
        match key {
            BridgeKey::Up => Self::Up,
            BridgeKey::Down => Self::Down,
            BridgeKey::Enter => Self::Enter,
            BridgeKey::Escape => Self::Escape,
            BridgeKey::Start => Self::Start,
            BridgeKey::Snooze => Self::Snooze,
            BridgeKey::Drop => Self::Drop,
        }
    }
}

/// The list's state behind the session: the controller, the view model, the
/// list notice and the row revision. Lives on the session's worker thread
/// because the view model shares its row cache through `Rc`.
#[derive(Debug)]
pub struct ListState {
    /// The controller, owning the open store.
    pub controller: Controller<TaskStore>,
    /// The list view model, refreshed after every change.
    pub view_model: TaskListViewModel,
    /// The list's notice, like `TaskListView::notice` in the app.
    notice: Option<String>,
    /// The row cache the current revision describes. Holding it keeps the
    /// allocation alive, so a pointer comparison cannot be fooled by reuse.
    revision_rows: Rc<Vec<TaskListRow>>,
    rows_revision: u64,
    /// The row table the adapter mirrors: each task's current slot, and what
    /// each slot holds.
    slot_of: HashMap<TaskId, u32>,
    slots: Vec<SlotRow>,
}

/// What one table slot holds, to tell whether a refreshed row still matches.
#[derive(Debug)]
struct SlotRow {
    title: String,
    meta: String,
    priority: &'static str,
}

impl SlotRow {
    fn matches(&self, row: &TaskListRow) -> bool {
        self.priority == row.priority && self.title == row.title && self.meta == row.meta
    }
}

impl ListState {
    /// Wraps a controller and builds the view model from it.
    pub fn new(controller: Controller<TaskStore>) -> Self {
        let mut view_model = TaskListViewModel::new();
        view_model.refresh(&controller, controller.now());
        Self {
            controller,
            view_model,
            notice: None,
            revision_rows: Rc::new(Vec::new()),
            rows_revision: 0,
            slot_of: HashMap::new(),
            slots: Vec::new(),
        }
    }

    /// The visible rows against the row table, adding the rows it lacks.
    /// `reset` starts the table over (the caller has nothing).
    /// `limit` keeps only the first rows (see [`Self::first_page`]).
    fn table_rows(&mut self, reset: bool, limit: usize) -> BridgeRows {
        if reset {
            self.slot_of.clear();
            self.slots.clear();
        }
        let mut added = Vec::new();
        let mut order = Vec::with_capacity(self.revision_rows.len().min(limit));
        for row in self.revision_rows.iter().take(limit) {
            let current = self.slot_of.get(&row.id).copied().filter(|slot| {
                usize::try_from(*slot)
                    .ok()
                    .and_then(|at| self.slots.get(at))
                    .is_some_and(|held| held.matches(row))
            });
            let slot = current.unwrap_or_else(|| {
                let slot = u32::try_from(self.slots.len()).unwrap_or(u32::MAX);
                self.slots.push(SlotRow {
                    title: row.title.clone(),
                    meta: row.meta.clone(),
                    priority: row.priority,
                });
                self.slot_of.insert(row.id, slot);
                added.push(BridgeRowEntry {
                    slot,
                    row: bridge_row(row),
                });
                slot
            });
            order.push(slot);
        }
        BridgeRows {
            reset,
            added,
            order,
        }
    }

    fn refresh(&mut self) {
        self.view_model
            .refresh(&self.controller, self.controller.now());
    }

    /// Rebuilds the rows when time crossed a boundary (a snooze ending, a new
    /// day), as the app's wake timer does. Cheap otherwise.
    fn tick(&mut self) {
        self.view_model
            .refresh_for_time(&self.controller, self.controller.now());
    }

    /// The current snapshot, with rows only if they changed since
    /// `known_revision`.
    pub fn snapshot(&mut self, known_revision: u64) -> BridgeSnapshot {
        self.tick();
        self.build(known_revision)
    }

    /// Applies one key, as the app's list does with the search unfocused.
    pub fn send(&mut self, key: BridgeKey, known_revision: u64) -> BridgeSnapshot {
        self.tick();
        self.notice = None;
        let action = self
            .view_model
            .handle_key_in_mode(key.into(), false, &mut self.controller);
        match action {
            Some(
                ViewAction::Complete(_)
                | ViewAction::Drop(_)
                | ViewAction::Filter(_)
                | ViewAction::ClearSearch,
            ) => self.refresh(),
            Some(ViewAction::Snooze(id)) => self.snooze(id),
            Some(ViewAction::Start(_) | ViewAction::FocusSearch | ViewAction::FocusList) | None => {
                self.notice = self.view_model.error().map(str::to_owned);
            }
        }
        self.build(known_revision)
    }

    fn snooze(&mut self, id: TaskId) {
        match self.controller.dispatch(Command::SnoozeTomorrow(id)) {
            Ok(_) => self.refresh(),
            // R18: the exact wording, without the generic command prefix.
            Err(DomainError::SnoozeWaiting) => {
                self.notice = Some(localized_error(&DomainError::SnoozeWaiting));
            }
            Err(error) => {
                self.notice = Some(tf(
                    "could not snooze the task: {}",
                    &[&localized_error(&error)],
                ));
            }
        }
    }

    /// Selects a visible row by ULID; anything else changes nothing.
    pub fn select(&mut self, id: &str, known_revision: u64) -> BridgeSnapshot {
        self.tick();
        if let Ok(id) = id.parse::<TaskId>()
            && self.view_model.rows.contains(&id)
        {
            self.notice = None;
            self.view_model.selected = Some(id);
        }
        self.build(known_revision)
    }

    /// Applies a sidebar click by its contract id.
    pub fn choose_sidebar(&mut self, id: &str, known_revision: u64) -> BridgeSnapshot {
        self.tick();
        if let Some(kind) = parse_sidebar_id(id) {
            let action = self.view_model.handle_sidebar(kind, &self.controller);
            if matches!(action, Some(ViewAction::Filter(_))) {
                self.notice = None;
            }
        }
        self.build(known_revision)
    }

    /// Replaces the search text and refilters.
    pub fn set_query(&mut self, query: String, known_revision: u64) -> BridgeSnapshot {
        self.tick();
        if self.view_model.query != query {
            self.view_model.query = query;
            self.refresh();
            self.notice = None;
        }
        self.build(known_revision)
    }

    /// Files one line of capture text, into the project on screen when the
    /// list shows one.
    ///
    /// # Errors
    ///
    /// Returns [`SpikeError::Capture`] with the app's wording when the
    /// controller refuses the text. The notice is left alone: the caller
    /// shows the thrown error.
    pub fn capture(
        &mut self,
        text: &str,
        known_revision: u64,
    ) -> Result<BridgeSnapshot, SpikeError> {
        self.tick();
        let command = match self.view_model.view_filter {
            ViewFilter::Project(project) => Command::CaptureIn {
                input: text.to_owned(),
                project,
            },
            _ => Command::Capture(text.to_owned()),
        };
        self.controller.dispatch(command).map_err(|error| {
            SpikeError::capture(tf(
                "could not capture the task: {}",
                &[&localized_error(&error)],
            ))
        })?;
        self.refresh();
        self.notice = None;
        Ok(self.build(known_revision))
    }

    /// Commits a completion whose animation has finished, then refreshes.
    /// A refusal (the task was dropped meanwhile, or the id is unknown)
    /// becomes the notice.
    pub fn complete(&mut self, id: &str, known_revision: u64) -> BridgeSnapshot {
        self.tick();
        let result = match id.parse::<TaskId>() {
            Ok(id) => self
                .controller
                .dispatch(Command::Complete(id))
                .map_err(|error| localized_error(&error)),
            Err(error) => Err(error.to_string()),
        };
        self.refresh();
        self.notice = result
            .err()
            .map(|error| tf("could not complete the task: {}", &[&error]));
        self.build(known_revision)
    }

    /// Spike prototype for a faster first paint (`TALLY_SPIKE_FIRST_PAGE` in
    /// the Swift adapter): the snapshot with only the first `limit` rows, as
    /// a fresh row table, and revision 0, so the adapter's next call (known
    /// revision 0) resets the table and receives every row. Headings after
    /// the first `limit` rows are left out.
    pub fn first_page(&mut self, limit: u32) -> BridgeSnapshot {
        self.tick();
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        let mut snapshot = self.build_rows(0, limit);
        snapshot.rows_revision = 0;
        snapshot
            .headings
            .retain(|heading| usize::try_from(heading.before_index).is_ok_and(|at| at < limit));
        snapshot
    }

    fn build(&mut self, known_revision: u64) -> BridgeSnapshot {
        self.build_rows(known_revision, usize::MAX)
    }

    fn build_rows(&mut self, known_revision: u64, limit: usize) -> BridgeSnapshot {
        if !Rc::ptr_eq(&self.revision_rows, &self.view_model.display_rows) {
            self.revision_rows = Rc::clone(&self.view_model.display_rows);
            self.rows_revision = self.rows_revision.saturating_add(1);
        }
        let rows = (known_revision != self.rows_revision)
            .then(|| self.table_rows(known_revision == 0, limit));
        let view_model = &self.view_model;
        BridgeSnapshot {
            rows_revision: self.rows_revision,
            rows,
            headings: view_model
                .headings
                .iter()
                .map(|heading| BridgeHeading {
                    before_index: u32::try_from(heading.at).unwrap_or(u32::MAX),
                    name: heading.name.clone(),
                })
                .collect(),
            selected_id: view_model.selected.map(|id| id.to_string()),
            title: self.title(),
            query: view_model.query.clone(),
            sidebar: bridge_sidebar(&view_model.sidebar),
            active_sidebar_id: Some(filter_sidebar_id(view_model.view_filter)),
            wip_started: view_model.wip.0,
            wip_cap: view_model.wip.1,
            error: self.notice.clone(),
        }
    }

    /// The list title, as the app's header shows it.
    fn title(&self) -> String {
        match self.view_model.view_filter {
            ViewFilter::All => t("All tasks").to_owned(),
            ViewFilter::Inbox => t("Inbox").to_owned(),
            ViewFilter::Today => t("Today").to_owned(),
            ViewFilter::Waiting => t("Waiting").to_owned(),
            ViewFilter::Project(id) => self
                .controller
                .projects()
                .into_iter()
                .find(|project| project.id == id)
                .map_or_else(|| t("Project").to_owned(), |project| project.name.clone()),
        }
    }
}

fn bridge_row(row: &TaskListRow) -> BridgeRow {
    BridgeRow {
        id: row.id.to_string(),
        title: row.title.clone(),
        meta: row.meta.clone(),
        priority: match row.priority {
            "P1" => 1,
            "P2" => 2,
            "P3" => 3,
            _ => 4,
        },
    }
}

fn bridge_sidebar(items: &[tally_viewmodel::view_model::SidebarItem]) -> Vec<BridgeSidebarItem> {
    let mut headings = 0_u32;
    items
        .iter()
        .map(|item| {
            let (id, kind) = match item.kind {
                SidebarKind::Inbox => ("inbox".to_owned(), BridgeSidebarKind::Inbox),
                SidebarKind::Today => ("today".to_owned(), BridgeSidebarKind::Today),
                SidebarKind::Waiting => ("waiting".to_owned(), BridgeSidebarKind::Waiting),
                SidebarKind::All => ("all".to_owned(), BridgeSidebarKind::All),
                SidebarKind::Project(id) => (
                    format!("project:{id}"),
                    BridgeSidebarKind::Project { id: id.to_string() },
                ),
                SidebarKind::Folder(id) => (
                    format!("folder:{id}"),
                    BridgeSidebarKind::Folder { id: id.to_string() },
                ),
                SidebarKind::Heading => {
                    let id = format!("heading:{headings}");
                    headings = headings.saturating_add(1);
                    (id, BridgeSidebarKind::Heading)
                }
            };
            BridgeSidebarItem {
                id,
                kind,
                label: item.label.clone(),
                count: item.count,
                depth: item.depth,
                color: item.color.clone(),
            }
        })
        .collect()
}

/// The contract's sidebar id for the row matching `filter`.
fn filter_sidebar_id(filter: ViewFilter) -> String {
    match filter {
        ViewFilter::All => "all".to_owned(),
        ViewFilter::Inbox => "inbox".to_owned(),
        ViewFilter::Today => "today".to_owned(),
        ViewFilter::Waiting => "waiting".to_owned(),
        ViewFilter::Project(id) => format!("project:{id}"),
    }
}

/// Parses a contract sidebar id. Headings and malformed ids choose nothing.
fn parse_sidebar_id(id: &str) -> Option<SidebarKind> {
    match id {
        "inbox" => Some(SidebarKind::Inbox),
        "today" => Some(SidebarKind::Today),
        "waiting" => Some(SidebarKind::Waiting),
        "all" => Some(SidebarKind::All),
        _ => match id.split_once(':') {
            Some(("project", project)) => {
                project.parse::<ProjectId>().ok().map(SidebarKind::Project)
            }
            Some(("folder", folder)) => folder.parse::<FolderId>().ok().map(SidebarKind::Folder),
            _ => None,
        },
    }
}

#[cfg(test)]
#[path = "list_tests.rs"]
mod tests;

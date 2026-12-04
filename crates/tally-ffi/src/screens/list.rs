//! The task list over the bridge: `shell.view_model` plus the list window's
//! own notice, mirroring `TaskListView` in `crates/tally-app/src/ui/task_list.rs`:
//!
//! - [`list_send`](TallySession::list_send) is `TaskListView::apply`
//!   (`handle_key_in_mode`, a refresh after Complete, Drop, Filter and
//!   `ClearSearch`, and `TaskListView::snooze` with its exact wording).
//!   Enter completes at once, as with Reduce Motion; the animated path is
//!   `list_begin_completion` then `list_finish_completion`.
//! - `list_select` is `TaskListView::select`, `list_choose_sidebar` is
//!   `select_sidebar` (it returns to the list from any screen),
//!   `list_set_query` is `sync_search_input`, `list_capture` is
//!   `submit_composer`.
//!
//! Every call that the app routes through `clear_app_notice` drops the app
//! notice first. The snapshot's `notice` is what the list paints: the app
//! notice, else the list's own.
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

use tally_core::{Command, DomainError, TaskId};
use tally_shell::{AppMode, Shell};
use tally_viewmodel::i18n::{localized_error, t, tf};
use tally_viewmodel::view_model::{TaskListRow, ViewAction, ViewFilter, ViewKey};

use crate::common::{
    BridgeSidebarItem, BridgeSpan, bridge_sidebar, bridge_spans, filter_sidebar_id,
    parse_sidebar_id, parse_task_id,
};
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
    /// Secondary text: dates, project, person. May be empty.
    pub meta: String,
    /// 1 (most urgent) through 4.
    pub priority: u8,
}

/// A row entering the shared row table.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ListRowEntry {
    /// The slot it occupies. Slots are handed out in order, so each entry's
    /// slot is the table's length when it arrives.
    pub slot: u32,
    /// The row.
    pub row: ListRow,
}

/// The visible rows, as changes to the shared row table plus an order.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ListRows {
    /// Empty the table before applying `added`.
    pub reset: bool,
    /// Rows new to the table, in slot order.
    pub added: Vec<ListRowEntry>,
    /// The visible rows, top to bottom, as table slots.
    pub order: Vec<u32>,
}

/// A section heading drawn before row `before_index` in a project view.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ListHeading {
    /// Index into the rows this heading precedes.
    pub before_index: u32,
    /// Display name.
    pub name: String,
    /// Optional icon reference.
    pub icon: Option<String>,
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
    /// Sidebar rows, in order.
    pub sidebar: Vec<BridgeSidebarItem>,
    /// The sidebar row matching the current filter.
    pub active_sidebar_id: Option<String>,
    /// Started tasks.
    pub wip_started: u32,
    /// The WIP cap.
    pub wip_cap: u8,
    /// The banner to paint: the app notice, else the list's own (a refusal
    /// such as "could not complete the task: …").
    pub notice: Option<String>,
}

/// A key the list understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ListKey {
    /// Move the selection up.
    Up,
    /// Move the selection down.
    Down,
    /// Complete the selected task at once (no animation).
    Enter,
    /// ⌘K: focus the search field.
    CmdK,
    /// Clear the search.
    Escape,
    /// Start the selected task.
    Start,
    /// Snooze the selected task until tomorrow.
    Snooze,
    /// Drop the selected task.
    Drop,
    /// Delegate the selected task (opens the delegate picker).
    Delegate,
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
    /// Each task's current slot in the table the adapter mirrors.
    slot_of: HashMap<TaskId, u32>,
    /// What each slot holds.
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

impl ListBridge {
    /// Drops the list's own notice.
    pub fn clear_notice(&mut self) {
        self.notice = None;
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
                added.push(ListRowEntry {
                    slot,
                    row: list_row(row),
                });
                slot
            });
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
        ListSnapshot {
            rows_revision: self.rows_revision,
            rows,
            headings: view_model
                .headings
                .iter()
                .map(|heading| ListHeading {
                    before_index: u32::try_from(heading.at).unwrap_or(u32::MAX),
                    name: heading.name.clone(),
                    icon: heading.icon.clone(),
                })
                .collect(),
            selected_id: view_model.selected.map(|id| id.to_string()),
            title: title(shell),
            query: view_model.query.clone(),
            sidebar: bridge_sidebar(&view_model.sidebar),
            active_sidebar_id: Some(filter_sidebar_id(view_model.view_filter)),
            wip_started: view_model.wip.0,
            wip_cap: view_model.wip.1,
            notice: shell.notice.clone().or_else(|| self.notice.clone()),
        }
    }

    /// `TaskListView::refresh`: rebuild the rows and drop the notice.
    fn refresh(&mut self, shell: &mut Shell) {
        shell.refresh_rows();
        self.notice = None;
    }

    /// `TaskListView::apply` for one key.
    pub fn send(&mut self, shell: &mut Shell, key: ListKey, search_focused: bool) {
        shell.clear_notice();
        let action = match shell.controller.as_mut() {
            Some(controller) => {
                shell
                    .view_model
                    .handle_key_in_mode(key.into(), search_focused, controller)
            }
            None => None,
        };
        match action {
            Some(
                ViewAction::Complete(_)
                | ViewAction::Drop(_)
                | ViewAction::Filter(_)
                | ViewAction::ClearSearch,
            ) => self.refresh(shell),
            Some(ViewAction::Snooze(id)) => self.snooze(shell, id),
            Some(ViewAction::Start(_) | ViewAction::FocusSearch | ViewAction::FocusList) | None => {
                self.notice = shell.view_model.error().map(str::to_owned);
            }
        }
    }

    /// `TaskListView::snooze`: until tomorrow, then rebuild list and triage.
    fn snooze(&mut self, shell: &mut Shell, id: TaskId) {
        shell.clear_notice();
        let Some(controller) = shell.controller.as_mut() else {
            return;
        };
        match controller.dispatch(Command::SnoozeTomorrow(id)) {
            Ok(_) => {
                shell.refresh_rows();
                shell.refresh_triage();
                self.notice = None;
            }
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

    /// `TaskListView::select`: a visible row only.
    pub fn select(shell: &mut Shell, id: &str) {
        shell.clear_notice();
        if let Some(id) = parse_task_id(id)
            && shell.view_model.rows.contains(&id)
        {
            shell.view_model.selected = Some(id);
        }
    }

    /// `TaskListView::select_sidebar`: returns to the list first.
    pub fn choose_sidebar(&mut self, shell: &mut Shell, id: &str) {
        shell.clear_notice();
        let Some(kind) = parse_sidebar_id(id) else {
            return;
        };
        let switched = shell.mode != AppMode::List;
        if switched {
            shell.show_list();
        }
        let action = match shell.controller.as_ref() {
            Some(controller) => shell.view_model.handle_sidebar(kind, controller),
            None => None,
        };
        if switched || matches!(action, Some(ViewAction::Filter(_))) {
            self.notice = None;
        }
    }

    /// `TaskListView::sync_search_input`.
    pub fn set_query(&mut self, shell: &mut Shell, query: String) {
        if shell.view_model.query != query {
            shell.view_model.query = query;
            self.refresh(shell);
        }
    }

    /// `TaskListView::submit_composer`: a refusal becomes the list notice.
    pub fn capture(&mut self, shell: &mut Shell, text: &str) {
        if text.trim().is_empty() {
            // The composer ignores an idle (empty) draft.
            return;
        }
        self.notice = shell.capture_from_composer(text).err();
    }

    /// The end of the completion animation; a refusal becomes the notice.
    pub fn finish_completion(&mut self, shell: &mut Shell, id: &str) {
        let Some(id) = parse_task_id(id) else {
            return;
        };
        if let Some(notice) = shell.finish_completion(id) {
            self.notice = Some(notice);
        }
    }

    /// `TaskListView::act_on_task` with Complete: the Reduce Motion path.
    pub fn complete_now(shell: &mut Shell, id: &str) {
        let Some(id) = parse_task_id(id) else {
            return;
        };
        let done = shell
            .controller
            .as_mut()
            .is_some_and(|controller| controller.dispatch(Command::Complete(id)).is_ok());
        if done {
            shell.refresh_rows();
        }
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
        title_spans: bridge_spans(&row.title_spans),
        meta: row.meta.clone(),
        priority: match row.priority {
            "P1" => 1,
            "P2" => 2,
            "P3" => 3,
            _ => 4,
        },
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
        sidebar: Vec::new(),
        active_sidebar_id: None,
        wip_started: 0,
        wip_cap: 0,
        notice: Some(STOPPED.to_owned()),
    }
}

impl TallySession {
    /// Runs `job` on the list and returns the next snapshot.
    fn list(
        &self,
        known_revision: u64,
        job: impl FnOnce(&mut SessionState) + Send + 'static,
    ) -> ListSnapshot {
        self.run(move |state| {
            job(state);
            state.screens.list.build(&state.shell, known_revision)
        })
        .unwrap_or_else(stopped_snapshot)
    }
}

// `UniFFI` passes strings by value; `#[must_use]` means nothing to Swift.
#[allow(clippy::needless_pass_by_value, clippy::must_use_candidate)]
#[uniffi::export]
impl TallySession {
    /// The list as it stands. Rows are included only when they changed since
    /// `known_revision` (0 always includes them and resets the table).
    pub fn list_snapshot(&self, known_revision: u64) -> ListSnapshot {
        self.list(known_revision, |_| {})
    }

    /// Applies one list key. `search_focused` is whether the search field
    /// owns the keyboard (it changes what Up, Down and Escape mean).
    pub fn list_send(
        &self,
        key: ListKey,
        search_focused: bool,
        known_revision: u64,
    ) -> ListSnapshot {
        self.list(known_revision, move |state| {
            state
                .screens
                .list
                .send(&mut state.shell, key, search_focused);
        })
    }

    /// Selects the visible task with this ULID; anything else changes nothing.
    pub fn list_select(&self, id: String, known_revision: u64) -> ListSnapshot {
        self.list(known_revision, move |state| {
            ListBridge::select(&mut state.shell, &id);
        })
    }

    /// Chooses a sidebar row by id (see [`crate::common`]); from another
    /// screen this returns to the list.
    pub fn list_choose_sidebar(&self, id: String, known_revision: u64) -> ListSnapshot {
        self.list(known_revision, move |state| {
            state.screens.list.choose_sidebar(&mut state.shell, &id);
        })
    }

    /// Replaces the search text and refilters.
    pub fn list_set_query(&self, query: String, known_revision: u64) -> ListSnapshot {
        self.list(known_revision, move |state| {
            state.screens.list.set_query(&mut state.shell, query);
        })
    }

    /// Files the composer's text into the project on screen (else the
    /// inbox). A refusal becomes the snapshot's notice.
    pub fn list_capture(&self, text: String, known_revision: u64) -> ListSnapshot {
        self.list(known_revision, move |state| {
            state.screens.list.capture(&mut state.shell, &text);
        })
    }

    /// Starts the completion animation for a visible row: the cursor moves on
    /// at once and nothing commits yet. Returns `false` for a row that is not
    /// visible or already completing (play no animation then). Call
    /// [`Self::list_finish_completion`] after 460 ms.
    pub fn list_begin_completion(&self, id: String) -> bool {
        self.run(move |state| {
            state.shell.clear_notice();
            parse_task_id(&id).is_some_and(|id| state.shell.begin_completion(id))
        })
        .unwrap_or(false)
    }

    /// Commits a completion whose animation has finished (a no-op when undo,
    /// redo or quit already committed it). A refusal becomes the notice.
    pub fn list_finish_completion(&self, id: String, known_revision: u64) -> ListSnapshot {
        self.list(known_revision, move |state| {
            state.screens.list.finish_completion(&mut state.shell, &id);
        })
    }

    /// Completes a task at once, for Reduce Motion.
    pub fn list_complete_now(&self, id: String, known_revision: u64) -> ListSnapshot {
        self.list(known_revision, move |state| {
            ListBridge::complete_now(&mut state.shell, &id);
        })
    }
}

#[cfg(test)]
#[path = "list_tests.rs"]
mod tests;

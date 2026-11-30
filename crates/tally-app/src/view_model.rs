//! The task list's testable behaviour: filtering, selection, and commands.
//!
//! The GPUI view owns widgets and keystrokes; everything that decides *what*
//! happens lives here so it can be tested without a window.

use std::{rc::Rc, time::Duration};

use tally_core::{Command, Controller, Priority, Query, State, Task, TaskId, TaskSink, Timestamp};
use unicode_segmentation::UnicodeSegmentation as _;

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
pub(crate) struct TaskListRow {
    /// Task this row represents.
    pub(crate) id: TaskId,
    /// Title, copied once per data change.
    pub(crate) title: String,
    /// Priority and date hint, formatted once per data change.
    pub(crate) meta: String,
    /// Priority label (`P1` through `P4`), for the row colour.
    pub(crate) priority: &'static str,
}

impl core::fmt::Debug for TaskListRow {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TaskListRow")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl TaskListRow {
    fn from_task(task: &Task) -> Self {
        Self {
            id: task.id,
            title: task.title.clone(),
            meta: meta_line(task),
            priority: priority_label(task.priority),
        }
    }
}

/// One keystroke the list understands, independent of the GUI toolkit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewKey {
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
    /// Hide the selected task until tomorrow at 09:00.
    Snooze,
}

impl ViewKey {
    pub(crate) const fn accepts_repeat(self) -> bool {
        !matches!(self, Self::Enter | Self::Snooze)
    }
}

/// What the view should do after a key was handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewAction {
    /// The task with this id was completed.
    Complete(TaskId),
    /// Keyboard focus belongs in the search field.
    FocusSearch,
    /// The search was cleared; focus belongs back on the list.
    ClearSearch,
    /// Snooze the task with this id until tomorrow at 09:00.
    Snooze(TaskId),
    /// Enter was pressed while searching: return focus to the list.
    FocusList,
}

/// The ordered, filtered list and its selection, without any GUI types.
pub(crate) struct TaskListViewModel {
    /// Current search text.
    pub(crate) query: String,
    /// Task the keyboard cursor is on, when the list is not empty.
    pub(crate) selected: Option<TaskId>,
    /// Visible task ids, in the controller's order.
    pub(crate) rows: Vec<TaskId>,
    /// Display data for `rows`, rebuilt only by [`refresh`](Self::refresh).
    pub(crate) display_rows: Rc<Vec<TaskListRow>>,
    error: Option<String>,
    refreshed_at: Option<Timestamp>,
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
    /// Builds an empty view model. Call [`refresh`](Self::refresh) to fill it.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            query: String::new(),
            selected: None,
            rows: Vec::new(),
            display_rows: Rc::new(Vec::new()),
            error: None,
            refreshed_at: None,
            next_wake: None,
        }
    }

    /// Rebuilds `rows` from the controller and keeps the selection sensible.
    ///
    /// The previously selected task stays selected when it is still visible.
    /// Otherwise the row that moved into its place is selected, so completing
    /// a task leaves the cursor on the next one. An empty list clears it.
    pub(crate) fn refresh<S: TaskSink>(&mut self, controller: &Controller<S>, now: Timestamp) {
        let previous = self.selected;
        let previous_index = previous.and_then(|id| self.rows.iter().position(|row| *row == id));
        let text = self.query.trim();
        let query = Query {
            states: OPEN_STATES.to_vec(),
            text: (!text.is_empty()).then(|| text.to_owned()),
            include_snoozed: false,
            now,
        };
        let (tasks, next_wake) = controller.tasks_with_next_wake(&query);
        self.refreshed_at = Some(now);
        self.next_wake = next_wake;
        self.rows = tasks.iter().map(|task| task.id).collect();
        self.display_rows = Rc::new(
            tasks
                .iter()
                .map(|task| TaskListRow::from_task(task))
                .collect(),
        );
        self.selected = self.selection_after_refresh(previous, previous_index);
        self.error = None;
    }

    /// Checks time without rebuilding rows unless a boundary was crossed.
    pub(crate) fn refresh_for_time<S: TaskSink>(
        &mut self,
        controller: &Controller<S>,
        now: Timestamp,
    ) -> bool {
        if self.refreshed_at.is_none_or(|previous| now < previous)
            || self.next_wake.is_some_and(|wake| now >= wake)
        {
            let notice = self.error.take();
            self.refresh(controller, now);
            self.error = notice;
            return true;
        }
        false
    }

    pub(crate) fn delay_until_recheck(&self, now: Timestamp) -> Duration {
        self.next_wake
            .and_then(|wake| Duration::try_from(wake.duration_since(now)).ok())
            .map_or(CLOCK_RECHECK, |delay| delay.min(CLOCK_RECHECK))
    }

    /// Handles one key. Completion is dispatched here, not in the view.
    ///
    /// Returns the action the view still has to take, or `None` when the key
    /// only changed the selection or could not be applied.
    pub(crate) fn handle_key<S: TaskSink>(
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
            ViewKey::CmdK => Some(ViewAction::FocusSearch),
            ViewKey::Escape => {
                self.query.clear();
                Some(ViewAction::ClearSearch)
            }
            ViewKey::Snooze => self.selected.map(ViewAction::Snooze),
        }
    }

    /// Appends a typed character to the search text.
    pub(crate) fn type_char(&mut self, ch: char) {
        self.query.push(ch);
    }

    /// Handles a key according to whether the search field has focus.
    ///
    /// This is the view's entry point. With search focused, `Enter` only
    /// returns focus to the list (R26) and never completes a row; `Escape`
    /// clears the query. Arrows and `CmdK` fall through to the list handling.
    pub(crate) fn handle_key_in_mode<S: TaskSink>(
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

    /// Removes the last grapheme from the search text, if any.
    pub(crate) fn backspace(&mut self) {
        if let Some((offset, _)) = self.query.grapheme_indices(true).next_back() {
            self.query.truncate(offset);
        }
    }

    /// Returns the message from the most recent failed action, if any.
    #[must_use]
    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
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
        let current = self
            .selected
            .and_then(|id| self.rows.iter().position(|row| *row == id))
            .unwrap_or(0);
        let last = self.rows.len().saturating_sub(1);
        let next = current.saturating_add_signed(delta).min(last);
        self.selected = self.rows.get(next).copied();
    }

    fn complete_selected<S: TaskSink>(
        &mut self,
        controller: &mut Controller<S>,
    ) -> Option<ViewAction> {
        let id = self.selected?;
        match controller.dispatch(Command::Complete(id)) {
            Ok(_) => {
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
                self.error = Some(format!("could not complete the task: {error}"));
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

const fn priority_label(priority: Priority) -> &'static str {
    match priority {
        Priority::P1 => "P1",
        Priority::P2 => "P2",
        Priority::P3 => "P3",
        Priority::P4 => "P4",
    }
}

fn meta_line(task: &Task) -> String {
    let label = priority_label(task.priority);
    match (task.due_on, task.deadline_on) {
        (Some(due), Some(deadline)) => format!("{label} · due {due} · by {deadline}"),
        (Some(due), None) => format!("{label} · due {due}"),
        (None, Some(deadline)) => format!("{label} · by {deadline}"),
        (None, None) => label.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tally_core::test_support::{FixedClock, MemSink, controller_with, date, ts, ts_within};
    use tally_core::{Event, SinkError, State, Task, TaskSink};

    /// A stable ULID for the first fixture task.
    const FIRST: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
    /// A stable ULID for the second fixture task.
    const SECOND: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAW";

    fn now() -> tally_core::Timestamp {
        ts_within(date(2026, 11, 25), 9, 0)
    }

    #[test]
    fn destructive_keys_ignore_repeat_but_navigation_does_not() {
        assert!(!ViewKey::Enter.accepts_repeat());
        assert!(!ViewKey::Snooze.accepts_repeat());
        assert!(ViewKey::Down.accepts_repeat());
        assert!(ViewKey::Up.accepts_repeat());
    }

    #[test]
    fn query_backspace_removes_a_whole_grapheme() {
        let mut vm = TaskListViewModel::new();
        vm.query = "a👨‍👩‍👧‍👦".into();
        vm.backspace();
        assert_eq!(vm.query, "a");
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
        let mut vm = TaskListViewModel::new();
        vm.query = "matching".into();
        vm.refresh(&controller, now());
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
        let mut vm = TaskListViewModel::new();
        vm.refresh(&controller, now());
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

    fn controller() -> Controller<MemSink> {
        controller_with(
            vec![fixture_task(FIRST, "first"), fixture_task(SECOND, "second")],
            FixedClock::at(date(2026, 11, 25)),
        )
    }

    fn vm_with_two_tasks() -> TaskListViewModel {
        let controller = controller();
        let mut vm = TaskListViewModel::new();
        vm.refresh(&controller, now());
        vm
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

        fn set_setting(&mut self, key: &str, value: &str, event: &Event) -> Result<(), SinkError> {
            self.inner.set_setting(key, value, event)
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
        let mut vm = TaskListViewModel::new();
        vm.refresh(&controller, now());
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
            tasks,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            tally_core::WipCap::default(),
            UpdateFails::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        let mut vm = TaskListViewModel::new();
        vm.refresh(&controller, now());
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
        let mut vm = TaskListViewModel::new();
        assert_eq!(vm.display_rows.len(), 0);

        vm.refresh(&controller, now());

        let rows = vm.display_rows.as_slice();
        assert_eq!(rows.len(), 2);
        let first = rows.first().unwrap();
        assert_eq!(first.id, FIRST.parse().unwrap());
        assert_eq!(first.title, "first");
        assert_eq!(first.priority, "P4");
    }

    #[test]
    fn only_refresh_rebuilds_the_cached_display_rows() {
        let mut controller = controller();
        let mut vm = TaskListViewModel::new();
        vm.refresh(&controller, now());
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

        vm.refresh(&controller, now());
        assert!(
            !Rc::ptr_eq(&vm.display_rows, &cached),
            "refresh must replace the cache"
        );
    }

    #[test]
    fn enter_in_list_mode_completes_and_enter_in_search_mode_only_focuses_the_list() {
        let mut list_controller = controller();
        let mut vm = TaskListViewModel::new();
        vm.refresh(&list_controller, now());
        let first = vm.selected.unwrap();

        let action = vm.handle_key_in_mode(ViewKey::Enter, false, &mut list_controller);

        assert_eq!(action, Some(ViewAction::Complete(first)));
        assert_eq!(list_controller.get(first).unwrap().state, State::Done);

        let mut search_controller = controller();
        let mut vm = TaskListViewModel::new();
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
        let mut vm = TaskListViewModel::new();
        vm.refresh(&controller, now());
        let first = vm.selected.unwrap();
        let second = vm.rows.get(1).copied().unwrap();
        let until = ts_within(date(2026, 11, 26), 9, 0);
        controller
            .dispatch(Command::Snooze { id: first, until })
            .unwrap();

        vm.refresh(&controller, now());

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
        let mut vm = TaskListViewModel::new();
        vm.refresh(&controller, now());
        let second = vm.rows.get(1).copied().unwrap();
        vm.selected = Some(second);

        vm.refresh(&controller, now());

        assert_eq!(vm.selected, Some(second));
    }

    #[test]
    fn refresh_selects_the_row_that_took_the_removed_row_s_place() {
        let mut controller = controller();
        let mut vm = TaskListViewModel::new();
        vm.refresh(&controller, now());
        let first = vm.rows.first().copied().unwrap();
        let second = vm.rows.get(1).copied().unwrap();
        controller
            .dispatch(tally_core::Command::Complete(first))
            .unwrap();

        vm.refresh(&controller, now());

        assert_eq!(vm.rows, vec![second]);
        assert_eq!(vm.selected, Some(second));
    }

    #[test]
    fn refresh_clamps_the_selection_when_the_last_row_disappears() {
        let mut controller = controller();
        let mut vm = TaskListViewModel::new();
        vm.refresh(&controller, now());
        let first = vm.rows.first().copied().unwrap();
        let second = vm.rows.get(1).copied().unwrap();
        vm.selected = Some(second);
        controller
            .dispatch(tally_core::Command::Complete(second))
            .unwrap();

        vm.refresh(&controller, now());

        assert_eq!(vm.rows, vec![first]);
        assert_eq!(vm.selected, Some(first));
    }

    #[test]
    fn refresh_of_an_empty_list_clears_the_selection() {
        let empty = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        let mut vm = TaskListViewModel::new();

        vm.refresh(&empty, now());

        assert_eq!(vm.rows.len(), 0);
        assert_eq!(vm.selected, None);
        assert_eq!(vm.handle_key(ViewKey::Enter, &mut controller()), None);
    }

    #[test]
    fn refresh_uses_the_query_to_filter_rows() {
        let controller = controller();
        let mut vm = TaskListViewModel::new();
        vm.query = "second".into();

        vm.refresh(&controller, now());

        assert_eq!(vm.rows, vec![SECOND.parse().unwrap()]);
    }

    #[test]
    fn refresh_hides_completed_tasks() {
        let mut controller = controller();
        let mut vm = TaskListViewModel::new();
        vm.refresh(&controller, now());
        let first = vm.rows.first().copied().unwrap();
        controller
            .dispatch(tally_core::Command::Complete(first))
            .unwrap();

        vm.refresh(&controller, now());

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
        let mut vm = TaskListViewModel::new();

        vm.refresh(&controller, now());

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
        let mut vm = TaskListViewModel::new();
        vm.query = "second".into();
        vm.refresh(&controller, now());
        assert_eq!(vm.rows.len(), 1);

        vm.handle_key(ViewKey::Escape, &mut controller);
        vm.refresh(&controller, now());

        assert_eq!(vm.rows.len(), 2);
    }

    #[test]
    fn typed_characters_append_to_the_query_and_backspace_removes_one() {
        let mut vm = TaskListViewModel::new();
        vm.type_char('a');
        vm.type_char('b');

        assert_eq!(vm.query, "ab");

        vm.backspace();

        assert_eq!(vm.query, "a");
    }

    #[test]
    fn backspace_on_an_empty_query_is_a_no_op() {
        let mut vm = TaskListViewModel::new();
        vm.backspace();
        assert_eq!(vm.query, "");
    }
}

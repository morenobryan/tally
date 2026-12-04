// The list column's backend: the seam between these views and the Rust
// `TaskListViewModel` plus the few `TallyApp`/`TaskListView` calls the list
// makes. `MockListBackend` implements it for the gallery and tests; the real
// app adapts it over the bridge (wave 2).
//
// Every method is a mutation or a query the GPUI list performs; the screen
// reads `snapshot()` after each call, so the views never hold state the
// backend does not know about. Rust names are kept (snake_case → camelCase).

import Foundation

@MainActor
public protocol ListBackend: AnyObject {
    /// The state to draw now.
    func snapshot() -> TaskList.Snapshot

    /// `TaskListViewModel::handle_key_in_mode`. With `searchFocused`, ↵
    /// returns `focusList` and esc clears the query; otherwise `handle_key`
    /// (↵ completes at once, space starts, x drops, d opens the delegate
    /// picker, s returns `snooze(id)` for the view to dispatch). Like
    /// `TaskListView::apply`, the implementation refreshes the rows after a
    /// `complete`, `drop`, `filter` or `clearSearch` action.
    func handleKeyInMode(_ key: TaskList.ViewKey, searchFocused: Bool) -> TaskList.ViewAction?

    /// Sets `query` and refreshes the rows (`sync_search_input` → `refresh_rows`).
    func setQuery(_ query: String)

    /// Selects a visible row after a click (`TaskListView::select`). Returns
    /// false when the task is not in `rows`.
    @discardableResult
    func select(_ id: String) -> Bool

    /// `handle_sidebar` for a filter row: changes the filter, refreshes and
    /// clears the selection; returns nil when the filter did not change.
    /// The Shell's sidebar calls this through `TaskListScreenModel.chooseFilter`.
    @discardableResult
    func handleSidebar(_ filter: TaskList.ViewFilter) -> TaskList.ViewAction?

    /// `begin_complete`: starts the animation without committing; the cursor
    /// moves on at once. False for a hidden or already-completing row.
    func beginComplete(_ id: String) -> Bool

    /// `TallyApp::finish_completion`: commits one animated completion and
    /// refreshes every screen. Returns the refusal notice, if any; nil when
    /// the id was not pending (for example flushed by an undo).
    func finishCompletion(_ id: String) -> String?

    /// `TallyApp::flush_completions`: commits every animating completion now.
    func flushCompletions()

    /// `TaskListView::snooze`: snoozes until tomorrow 09:00. Returns nil on
    /// success, or the notice: exactly "waiting tasks keep their chase date"
    /// for a waiting task, else "could not snooze the task: …".
    func snooze(_ id: String) -> String?

    /// `act_on_task`: dispatches one context-menu command and refreshes.
    /// Returns whether it was applied (refusals are silent, as in GPUI).
    @discardableResult
    func actOnTask(_ id: String, _ command: TaskList.TaskCommand) -> Bool

    /// `TallyApp::capture` with `capture_command(text, project)`: a plain
    /// capture, or `CaptureIn` the given project. Throws the localized
    /// "could not capture the task: …".
    func capture(_ text: String, project: String?) throws

    /// `adjust_wip_cap`: moves the cap by `delta` within 1…32. Returns whether
    /// it changed; a refused write sets `error`.
    @discardableResult
    func adjustWipCap(_ delta: Int8) -> Bool

    /// `handle_delegate_picker`: returns whether a task was delegated (the
    /// caller then refreshes Waiting). Refusals set `error`.
    @discardableResult
    func handleDelegatePicker(_ key: TaskList.DelegatePickerKey) -> Bool

    /// `close_delegate_picker`.
    func closeDelegatePicker()

    /// `drop_task` / `apply_drop`: files a dragged task into `target`.
    func dropTask(_ id: String, on target: TaskList.DropTarget) -> TaskList.DropOutcome

    /// The project menu's colour row (`ManagementEdit::SetProjectColor`).
    /// Returns the refusal message, if any.
    func setProjectColor(_ project: String, color: String?) -> String?
}

/// Something the list asks its host (Shell, Details, Management) to do.
public enum TaskListIntent: Equatable, Sendable {
    /// Double-click or "Open details…": open the details modal for this task.
    case openDetails(taskID: String)
    /// A plain key or list action happened: clear the app-wide undo notice
    /// (`clear_app_notice`).
    case clearAppNotice
    /// tab, on a fresh press: switch to or from triage (`toggle_triage`).
    case toggleTriage
    /// ?: open or close the keyboard shortcuts sheet.
    case toggleShortcuts
    /// "Add section…" / the header's + : open the section input for a project.
    case openSectionEditor(projectID: String)
    /// "Archive…" / the header's archive button: ask before archiving.
    case requestArchive(projectID: String)
    /// "Rename…" from the project menu.
    case renameProject(projectID: String, name: String)
    /// "Change icon…" or a click on a section heading: open the icon picker.
    case changeIcon(TaskList.IconTarget)
    /// The list's rows changed after a mutation (completion, capture, drop,
    /// delegation, snooze, start, cap): the Shell re-reads sidebar counts and
    /// refreshes the other screens' caches, as `refresh_all_screens` /
    /// `refresh_waiting` do in GPUI.
    case dataChanged
}

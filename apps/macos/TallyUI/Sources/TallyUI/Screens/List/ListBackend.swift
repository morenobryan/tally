// The list column's backend: the seam between these views and the Rust
// `TaskListViewModel` plus the `Shell::list_*` orchestration in tally-shell
// (crates/tally-shell/src/screens/list.rs). `MockListBackend` implements it
// for the gallery and tests; the real app adapts it over the bridge
// (`ListBackendAdapter`).
//
// Every method is one mutation or query the Rust shell performs; the screen
// reads `snapshot()` after each call, so the views never hold state the
// backend does not know about. The doc comments name the Rust function each
// method mirrors (snake_case → camelCase).

import Foundation

@MainActor
public protocol ListBackend: AnyObject {
    /// The state to draw now.
    func snapshot() -> TaskList.Snapshot

    /// `Shell::list_handle_key` over `TaskListViewModel::handle_key_in_mode`.
    /// With `searchFocused`, ↵ returns `focusList` and esc clears the query;
    /// otherwise `handle_key` (↵ completes at once, space starts, x drops,
    /// d opens the delegate picker, s returns `snooze(id)` for the view to
    /// dispatch). The implementation refreshes the rows after a `complete`,
    /// `drop`, `filter` or `clearSearch` action.
    func handleKeyInMode(_ key: TaskList.ViewKey, searchFocused: Bool) -> TaskList.ViewAction?

    /// View ▸ Show Snoozed (`Shell::list_set_show_snoozed`): lists snoozed
    /// rows after the awake ones, or hides them, and rebuilds the rows. Per
    /// session; it starts off.
    func setShowSnoozed(_ on: Bool)

    /// Sets `query` and refreshes the rows (`Shell::list_set_query`).
    func setQuery(_ query: String)

    /// Selects a visible row after a click (`Shell::list_select`). Returns
    /// false when the task is not in `rows`.
    @discardableResult
    func select(_ id: String) -> Bool

    /// `Shell::list_choose_sidebar` for a filter row: changes the filter,
    /// refreshes and clears the selection; returns nil when the filter did
    /// not change.
    /// The Shell's sidebar calls this through `TaskListScreenModel.chooseFilter`.
    @discardableResult
    func handleSidebar(_ filter: TaskList.ViewFilter) -> TaskList.ViewAction?

    /// `Shell::begin_completion`: starts the animation without committing;
    /// the cursor moves on at once. False for a hidden or already-completing
    /// row.
    func beginComplete(_ id: String) -> Bool

    /// `Shell::finish_completion`: commits one animated completion and
    /// rebuilds the list, sidebar and visible screen
    /// (`Shell::refresh_after_write`). Returns the refusal notice, if any;
    /// nil when the id was not pending (for example flushed by an undo).
    func finishCompletion(_ id: String) -> String?

    /// `Shell::flush_completions`: commits every animating completion now.
    func flushCompletions()

    /// `Shell::list_snooze`: snoozes until tomorrow 09:00. Returns nil on
    /// success, or the notice: exactly "Waiting tasks keep their chase date. Change the chase date instead."
    /// for a waiting task, else a plain refusal sentence.
    func snooze(_ id: String) -> String?

    /// `Shell::list_act_on_task`: dispatches one context-menu command and
    /// refreshes.
    /// Returns whether it was applied (refusals are silent).
    @discardableResult
    func actOnTask(_ id: String, _ command: TaskList.TaskCommand) -> Bool

    /// `Shell::capture` with `capture_command(text, project)`: a plain
    /// capture, or `CaptureIn` the given project. Throws the localized
    /// a plain refusal sentence.
    func capture(_ text: String, project: String?) throws

    /// `Shell::list_adjust_wip_cap`: moves the cap by `delta` within 1…32.
    /// Returns whether it changed; a refused write sets `error`.
    @discardableResult
    func adjustWipCap(_ delta: Int8) -> Bool

    /// `Shell::list_delegate_picker_key`: returns whether a task was
    /// delegated (Rust then also rebuilds Waiting). Refusals set `error`.
    @discardableResult
    func handleDelegatePicker(_ key: TaskList.DelegatePickerKey) -> Bool

    /// `TaskListViewModel::close_delegate_picker`.
    func closeDelegatePicker()

    /// `Shell::list_drop_task` (over `apply_drop`): files a dragged task into
    /// `target`.
    func dropTask(_ id: String, on target: TaskList.DropTarget) -> TaskList.DropOutcome

    /// The list's inline "Add section" (`Shell::list_insert_section`):
    /// creates `name` in `project` right after section `after` (first when
    /// nil) and rebuilds the rows. Returns the refusal message, if any.
    func insertSection(project: String, name: String, after: String?) -> String?

    /// A section heading dragged to `position` among its project's sections
    /// (`Shell::list_move_section`). Returns the refusal message, if any.
    func moveSection(_ section: String, to position: Int) -> String?

    /// A task dropped on a section in a project view (nil: "No section";
    /// `Shell::list_assign_section`). Returns the refusal message, if any.
    func assignSection(task: String, section: String?) -> String?

    /// The quick date picker (`Shell::list_set_date`): sets or clears the
    /// task's due date, or its hard due date when `deadline`. `date` is
    /// `YYYY-MM-DD`; nil clears. Returns the refusal message, if any.
    func setDate(task: String, deadline: Bool, date: String?) -> String?

    /// The sidebar's inline rename (`Shell::list_rename_project`). Returns
    /// the refusal message, if any.
    func renameProject(_ project: String, to name: String) -> String?

    /// The project menu's colour row (`Shell::list_set_project_color`).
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
    /// delegation, snooze, start, cap): the host re-reads the sidebar counts
    /// and tells every screen to re-read its snapshot. Rust has already
    /// rebuilt the list, sidebar and visible screen
    /// (`Shell::refresh_after_write`); hidden screens rebuild when shown.
    case dataChanged
}

// The main-actor wrapper over the Rust session: the one place the app talks
// to TallySession for window-level state, and the router screens use to talk
// to the window root.
//
// Rules from tally-shell (docs/superpowers/plans/2026-12-04-swiftui-rewrite-integration-notes.md):
// - The shell never repaints: re-read snapshots after every mutating call.
// - Wakes: check when the window first opens, whenever the app becomes
//   active, then after each returned delay; refresh when `changed`.
// - Quit: close the vault on terminate; the session keeps the vault lock
//   until the process exits.
//
// Bridge calls are synchronous (each a hop to the Rust worker thread and
// back, well under a millisecond for shell calls).
//
// HOW SCREENS FIT IN (wave 3 integrations)
//
// - `makeScreen(core:)` is called ONCE per mode for the life of the app; the
//   returned view is cached and reused across mode switches. Keep the
//   screen's model in the view you return (or in your Integration), not in
//   a fresh object per call.
// - Refresh: observe `core.revision` (for example
//   `.onChange(of: core.revision) { model.reload() }`). It moves after
//   every change that can affect other screens: undo/redo, capture, a wake
//   that changed data, backup, a mode switch, an overlay closing, and every
//   `dataChanged()` a screen raises. Re-read your snapshot when it moves.
// - After a mutation in your screen that other screens or the sidebar
//   counts can see, call `core.dataChanged()`.
// - Intents to the root: `openDetails(taskID:)`, `openManagement(_:)`,
//   `closeOverlay()`, `show(_:)`, `toggleTriage()`, `clearNotice()`,
//   `dataChanged()`. The list registers its screen model with
//   `registerList(_:)`, which routes its `TaskListIntent`s to `handle(_:)`.
// - Undo/redo gate: a screen with its own text editor that AppKit does not
//   see as first responder calls `setTextEditor("<name>", active:)`.

import AppKit
import Observation
import SwiftUI
import TallyFFI
import TallyUI

/// What covers the whole window above the shell.
enum AppOverlay: Equatable {
    /// The details modal for one task.
    case details(taskID: String)
    /// The management panel, opened on a tab or a project-menu entry.
    case management(ManagementEntry)
}

@MainActor
@Observable
final class TallyCore {
    let session: TallySession
    /// The dev vault's database path, or nil for the real vault.
    let devVaultPath: String?
    /// Window-level state: mode, notices, undo availability, sidebar.
    private(set) var shell: TallyFFI.ShellSnapshot {
        didSet {
            shellGeneration &+= 1
            if shell.overdueCount != oldValue.overdueCount { DockBadge.show(overdue: shell.overdueCount) }
        }
    }
    /// Moves with every new `shell`, so readers can tell it changed without
    /// comparing it (ShellAdapter maps it once per generation).
    @ObservationIgnored private(set) var shellGeneration: UInt64 = 0
    /// Moves after every change other screens must re-read (see the header).
    private(set) var revision: UInt64 = 0
    /// The screen whose own change moved `revision` last, if one said so
    /// (`dataChanged(by:)`); nil for anything else.
    @ObservationIgnored private var revisionSource: AppMode?
    /// The modal covering the window, if any.
    private(set) var overlay: AppOverlay?
    /// Text editors screens reported open (`setTextEditor`).
    private(set) var textEditors: Set<String> = []
    /// The list screen's model, once the List integration registered it.
    private(set) var listModel: TaskListScreenModel?

    /// The list's bridge adapter (List integration).
    @ObservationIgnored let list: ListAdapter
    /// EventKit, shared by the Day screen's feed and the Settings window.
    @ObservationIgnored let calendarSource = CalendarSource()
    /// Reads the open date's calendar events for the Day screen.
    @ObservationIgnored private(set) lazy var calendarFeed = CalendarFeed(
        session: session, source: calendarSource, onChange: { [weak self] in self?.calendarChanged() }
    )
    /// The overlay's view, built once when it opens.
    @ObservationIgnored private(set) var overlayView: AnyView?
    /// Each mode's screen, built once.
    @ObservationIgnored private var screens: [AppMode: AnyView] = [:]
    @ObservationIgnored private var wakeTask: Task<Void, Never>?
    @ObservationIgnored private var activeObserver: NSObjectProtocol?
    @ObservationIgnored private var closed = false

    init(_ opened: OpenedSession) {
        session = opened.session
        devVaultPath = opened.devVaultPath
        list = ListAdapter(session: opened.session)
        shell = opened.session.shellSnapshot()
        list.refresh()
        DockBadge.show(overdue: shell.overdueCount)
        session.setVaultObserver(observer: VaultChangeRelay(core: self))
    }

    /// The current screen, as TallyUI's AppMode.
    var mode: AppMode { AppMode(shell.mode) }

    // MARK: - Screens

    /// The screen for `mode`, built on first use and then reused.
    func screen(for mode: AppMode) -> AnyView {
        if let built = screens[mode] { return built }
        let built: AnyView = switch mode {
        case .list: ListIntegration.makeScreen(core: self)
        case .day: DayIntegration.makeScreen(core: self)
        case .focus: FocusIntegration.makeScreen(core: self)
        case .waiting: WaitingIntegration.makeScreen(core: self)
        case .triage: TriageIntegration.makeScreen(core: self)
        }
        screens[mode] = built
        return built
    }

    // MARK: - Refresh

    /// Re-reads the window-level snapshot only.
    func refreshShell() {
        adopt(session.shellSnapshot())
    }

    /// Takes a shell snapshot Rust returned, closing the management overlay
    /// when Rust closed its panel.
    private func adopt(_ next: TallyFFI.ShellSnapshot) {
        let managementClosed = shell.managementOpen && !next.managementOpen
        if next != shell { shell = next }
        // Rust closes the panel on every `show_*` but the list's.
        if managementClosed, case .management = overlay { dropOverlay() }
    }

    /// Something changed that other screens or the sidebar counts can see:
    /// re-read the shell and tell every screen to re-read its snapshot.
    ///
    /// The list is not read here: its screen re-reads on `revision` while it
    /// shows, and again whenever it appears (ListIntegration).
    ///
    /// - Parameter source: the screen that made the change and already holds
    ///   its result, so it may skip re-reading (`isOwnChange`).
    func dataChanged(by source: AppMode? = nil) {
        refreshShell()
        bumpRevision(by: source)
    }

    /// `dataChanged()` with the shell snapshot an intent already returned.
    private func dataChanged(adopting next: TallyFFI.ShellSnapshot) {
        adopt(next)
        bumpRevision(by: nil)
    }

    private func bumpRevision(by source: AppMode?) {
        revision &+= 1
        revisionSource = source
    }

    /// Whether `revision` moved from `old` to `new` by one step, and that step
    /// was `screen`'s own `dataChanged(by:)`. Anything else (another screen,
    /// a wake, an MCP write, or several changes seen at once) is not.
    func isOwnChange(of screen: AppMode, from old: UInt64, to new: UInt64) -> Bool {
        old &+ 1 == new && new == revision && revisionSource == screen
    }

    /// The WIP gauge's cap menu, from any screen that shows the Now strip. The cap is global,
    /// so this is the List's own change (`Shell::list_adjust_wip_cap`); a refusal reaches the
    /// notice line through the shell, and a change reaches every screen through `dataChanged`.
    func adjustWipCap(_ delta: Int8) {
        clearNotice()
        if session.listAdjustWipCap(delta: delta) { dataChanged() } else { refreshShell() }
    }

    /// Calendar events or calendar settings changed: only the Day screen
    /// shows them, and no vault data moved, so screens re-read and nothing else.
    func calendarChanged() {
        bumpRevision(by: nil)
    }

    /// Kept for callers from wave 2: same as `dataChanged()`.
    func refresh() { dataChanged() }

    // MARK: - Intents from screens

    /// The list registers its screen model so the sidebar can choose filters
    /// and accept drops through it, and so undo knows when the list is
    /// editing text. Its intents are routed to `handle(_:)`; set `onIntent`
    /// after this call to intercept some of them first.
    func registerList(_ model: TaskListScreenModel) {
        listModel = model
        model.onIntent = { [weak self] intent in self?.handle(intent) }
        model.onComplete = { CompletionSound.play() }
        model.dateService = QuickDateAdapter(core: self)
        model.blockService = BlockPlanAdapter(core: self)
    }

    /// What the list asks of the window.
    func handle(_ intent: TaskListIntent) {
        switch intent {
        case let .openDetails(taskID):
            openDetails(taskID: taskID)
        case .clearAppNotice:
            clearNotice()
        case .toggleTriage:
            toggleTriage()
        case .toggleShortcuts:
            ShellRegistry.shared.active?.toggleShortcuts()
        case .dataChanged:
            dataChanged()
        // The management panel owns these flows (as the former Rust UI's `edit_management` did):
        // each opens straight on its entry.
        case let .openSectionEditor(projectID):
            openManagement(entry: .section(project: projectID))
        case let .requestArchive(projectID):
            openManagement(entry: .archive(project: projectID))
        case let .renameProject(projectID, _):
            // Rust looks the name up by id (`open_project_rename`).
            openManagement(entry: .rename(project: projectID))
        case let .changeIcon(target):
            openManagement(entry: .icon(ManagementIconTarget(target)))
        }
    }

    /// Opens the details modal over the window. Does nothing when the task
    /// no longer exists.
    func openDetails(taskID: String) {
        guard let view = DetailsIntegration.makeOverlay(core: self, taskID: taskID, onClose: { [weak self] in
            self?.closeOverlay()
        }) else { return }
        overlayView = view
        overlay = .details(taskID: taskID)
        // `Shell::open_details` dropped the notice; repaint without it.
        refreshShell()
    }

    /// Opens the management panel on `tab` ("+ Project", "+ Folder", "People").
    func openManagement(_ tab: ManagementTab) {
        openManagement(entry: .tab(tab))
    }

    /// Opens the management panel on `entry`: a tab, or a project-menu flow
    /// (add section, rename, archive confirmation, icon picker).
    func openManagement(entry: ManagementEntry) {
        clearNotice()
        overlayView = ManagementIntegration.makeOverlay(core: self, entry: entry, onClose: { [weak self] in
            self?.closeOverlay()
        })
        overlay = .management(entry)
        refreshShell()
    }

    /// Drops the overlay; whatever it saved is re-read everywhere.
    func closeOverlay() {
        guard overlay != nil else { return }
        dropOverlay()
        dataChanged()
        // The modal held the keyboard; give it back to the list (the former Rust UI's
        // `close_details` refocused the list), or ↓ does nothing until a click.
        if mode == .list {
            listModel?.focus = .list
        } else {
            // Day, Focus, Waiting (the sidebar's
            // management actions open the panel over any of them).
            ScreenFocus.reclaim()
        }
    }

    private func dropOverlay() {
        overlay = nil
        overlayView = nil
    }

    /// A screen's text editor opened or closed (undo/redo stand aside while
    /// any is open). Name it after the screen: "focus-picker", "day-input".
    func setTextEditor(_ name: String, active: Bool) {
        if active { textEditors.insert(name) } else { textEditors.remove(name) }
    }

    /// Whether ⌘Z / ⇧⌘Z must not reach the journal: a modal is open, a
    /// screen reported a text editor, the list is editing text, or Rust has
    /// an editor open in shared state.
    var undoBlocked: Bool {
        overlay != nil || !textEditors.isEmpty || (listModel?.editingText ?? false) || shell.appTextEditorOpen
    }

    // MARK: - Window intents

    /// Switches screens with the shell's notice rule (⌘1–⌘4, menu, Day, Focus and Waiting rows).
    /// Animating completions commit first, so leaving the list never loses
    /// one with its timer; the delegate picker and any overlay close.
    func show(_ mode: AppMode) {
        if mode != self.mode {
            session.shellFlushCompletions()
            listModel?.closeDelegatePicker()
            if overlay != nil { dropOverlay() }
        }
        dataChanged(adopting: session.shellShow(mode: BridgeAppMode(mode)))
    }

    /// Tab: list ⇄ triage.
    func toggleTriage() {
        if mode == .list { session.shellFlushCompletions() }
        dataChanged(adopting: session.shellToggleTriage())
    }

    /// A sidebar row was clicked: through the list's model when it exists
    /// (so its search focus and notice follow), else straight to the shell.
    func chooseSidebar(_ kind: SidebarKind) {
        guard let id = kind.sidebarID else { return }
        if mode != .list { session.shellFlushCompletions() }
        if let listModel, let filter = kind.filter {
            listModel.chooseFilter(TaskList.ViewFilter(filter))
            let next = session.shellSnapshot()
            dataChanged(adopting: AppMode(next.mode) != .list ? session.shellShow(mode: .list) : next)
        } else {
            dataChanged(adopting: session.shellChooseSidebar(id: id))
        }
    }

    /// Collapses or expands a folder.
    func toggleFolder(_ id: String) {
        dataChanged(adopting: session.shellToggleFolder(id: id))
    }

    /// A task dropped on a sidebar row: the list's drop (`taskDropDestination`
    /// semantics), which posts its notice and raises `dataChanged`.
    func dropTask(_ taskID: String, on target: DropTarget) {
        guard let listModel else {
            AppLaunch.log("drop ignored: the list screen is not registered")
            return
        }
        listModel.drop(taskID: taskID, on: TaskList.DropTarget(target))
        dataChanged()
    }

    /// Drops undo/redo feedback before an unrelated key or message.
    func clearNotice() {
        guard shell.notice != nil else { return }
        session.shellClearNotice()
        dataChanged()
    }

    /// Shows `text` as the app notice (a modal's closing message).
    func postNotice(_ text: String) {
        session.shellPostNotice(text: text)
        dataChanged()
    }

    /// ⌘Z from the window. A refusal still changes the notice, so always re-read.
    func undo(isRepeat: Bool = false) {
        guard !undoBlocked else { return }
        _ = session.shellUndo(repeat: isRepeat)
        dataChanged()
    }

    func redo(isRepeat: Bool = false) {
        guard !undoBlocked else { return }
        _ = session.shellRedo(repeat: isRepeat)
        dataChanged()
    }

    /// ⇧⌘B. A dev vault backs up into `<dev dir>/Backups`.
    func backUpVault(isRepeat: Bool = false) {
        if session.shellBackUpVault(repeat: isRepeat) { dataChanged() }
    }

    /// The Appearance menu: saved by Rust, applied to the window by the shell.
    func setAppearance(_ mode: ThemeMode) {
        session.shellSetThemeMode(mode: mode.rawValue)
        refreshShell()
    }

    var sidebarWidth: Double { session.shellSidebarWidth() }

    func saveSidebarWidth(_ width: Double) { session.shellSaveSidebarWidth(width: width) }

    /// Files one line from the global capture panel into the inbox.
    func capture(_ text: String) throws {
        do {
            try session.shellCapture(text: text)
        } catch let BridgeError.Refused(message) {
            throw BackendError(message: message)
        }
        dataChanged()
    }

    // MARK: - Wakes

    /// Starts the wake schedule: one tick now, one whenever the app becomes
    /// active, and one after each delay the shell returns. Idempotent.
    func startWakes() {
        guard activeObserver == nil else { return }
        // AppKit: SwiftUI's scenePhase does not report app activation on
        // macOS reliably for a single Window scene; the notification does.
        activeObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.wakeTick() }
        }
        wakeTick()
    }

    /// Runs one wake tick and schedules the next.
    func wakeTick() {
        guard !closed else { return }
        let wake = session.shellCheckWakes()
        if wake.changed { dataChanged() }
        wakeTask?.cancel()
        let delay = max(wake.delayMs, 50)
        wakeTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(Int64(clamping: delay)))
            guard !Task.isCancelled else { return }
            self?.wakeTick()
        }
    }

    // MARK: - Quit

    /// Commits animating completions and closes the vault. The lock stays
    /// held by the session until the process exits.
    func closeForQuit() {
        guard !closed else { return }
        closed = true
        wakeTask?.cancel()
        if let activeObserver { NotificationCenter.default.removeObserver(activeObserver) }
        session.shellCloseForQuit()
    }
}

// MARK: - Conversions

extension AppMode {
    init(_ mode: BridgeAppMode) {
        switch mode {
        case .list: self = .list
        case .day: self = .day
        case .focus: self = .focus
        case .waiting: self = .waiting
        case .triage: self = .triage
        }
    }
}

extension NoticeStyle {
    /// The kind the core attached to an app notice.
    init(_ kind: BridgeNoticeKind) {
        switch kind {
        case .info: self = .info
        case .error: self = .error
        }
    }
}

extension BridgeAppMode {
    init(_ mode: AppMode) {
        switch mode {
        case .list: self = .list
        case .day: self = .day
        case .focus: self = .focus
        case .waiting: self = .waiting
        case .triage: self = .triage
        }
    }
}

extension ManagementIconTarget {
    init(_ target: TaskList.IconTarget) {
        switch target {
        case let .project(id): self = .project(id)
        case let .section(id): self = .section(id)
        }
    }
}

extension SidebarKind {
    /// The bridge's sidebar id (crates/tally-ffi/src/common.rs); nil for headings.
    var sidebarID: String? {
        switch self {
        case .inbox: "inbox"
        case .today: "today"
        case .waiting: "waiting"
        case .all: "all"
        case let .project(id): "project:\(id)"
        case let .folder(id): "folder:\(id)"
        case .heading: nil
        }
    }

    init(_ kind: BridgeSidebarKind) {
        switch kind {
        case .inbox: self = .inbox
        case .today: self = .today
        case .waiting: self = .waiting
        case .all: self = .all
        case let .project(id): self = .project(id)
        case let .folder(id): self = .folder(id)
        case .heading: self = .heading
        }
    }
}

extension ViewFilter {
    /// Parses the bridge's active sidebar id; anything else is All.
    init(sidebarID: String?) {
        switch sidebarID {
        case "inbox": self = .inbox
        case "today": self = .today
        case "waiting": self = .waiting
        case let id? where id.hasPrefix("project:"): self = .project(String(id.dropFirst("project:".count)))
        default: self = .all
        }
    }
}

extension TaskList.ViewFilter {
    init(_ filter: ViewFilter) {
        switch filter {
        case .all: self = .all
        case .inbox: self = .inbox
        case .today: self = .today
        case .waiting: self = .waiting
        case let .project(id): self = .project(id)
        }
    }
}

extension TaskList.DropTarget {
    init(_ target: DropTarget) {
        switch target {
        case let .project(id): self = .project(id)
        case .inbox: self = .inbox
        }
    }
}

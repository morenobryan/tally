// A behaviourally faithful in-memory ShellBackend for the gallery and tests.
// It reproduces the Rust rules the shell can observe: sidebar order and
// counts (`refresh` in view_model.rs), folder collapse, `handle_sidebar`
// (same filter → no change), notice clearing per `show_*`, undo/redo with
// journal labels, the repeat guards, drop targets and the inbox drop notice,
// and the sidebar width bounds.

import Foundation
import Observation

@Observable
public final class MockShellBackend: ShellBackend {
    struct Folder { var id: String; var name: String; var icon: String? }
    struct Project { var id: String; var name: String; var color: String?; var icon: String?; var folder: String? }
    struct Task {
        var id: String
        var project: String?
        var inbox: Bool
        var dueToday: Bool
        var waiting: Bool
        var chaseDue: Bool
        var overdue: Bool
    }

    public private(set) var snapshot = ShellSnapshot()
    private var showSnoozed = false
    /// Intents received, in order, for tests ("openManagement(people)", …).
    public private(set) var log: [String] = []
    /// When set, the next backup fails with this message.
    public var backupFailure: String?
    /// Whether an app-level text editor is open (`app_text_editor_open`).
    public var textEditorOpen = false

    private var folders: [Folder]
    private var projects: [Project]
    private var tasks: [Task]
    private var collapsed: Set<String> = []
    private var sidebarSort: SidebarSort = .manual
    private var mode: AppMode = .list
    private var filter: ViewFilter = .today
    private var notice: String?
    private var noticeStyle: NoticeStyle = .error
    private var theme: ThemeMode = .system
    private var undoStack: [(label: String, revert: () -> Void, apply: () -> Void)] = []
    private var redoStack: [(label: String, revert: () -> Void, apply: () -> Void)] = []
    private var storedWidth: String?
    private var backups = 0

    /// The strip the snapshot carries. The gallery picks it with `TALLY_GALLERY_STRIP`.
    public var nowStrip: NowStrip {
        didSet { refresh() }
    }

    public init(mode: AppMode = .list, filter: ViewFilter = .today,
                strip: NowStrip.Canned = .fromEnvironment) {
        nowStrip = .canned(strip)
        folders = [
            Folder(id: "f-work", name: "Work", icon: "tabler:briefcase"),
            Folder(id: "f-home", name: "Home", icon: "tabler:home"),
        ]
        projects = [
            Project(id: "p-launch", name: "Launch", color: "#A9483A", icon: "tabler:rocket", folder: "f-work"),
            Project(id: "p-hiring", name: "Hiring", color: "#42647F", icon: nil, folder: "f-work"),
            Project(id: "p-garden", name: "Garden", color: "#6F8F72", icon: "tabler:plant", folder: "f-home"),
            Project(id: "p-reading", name: "Reading list", color: nil, icon: "tabler:book", folder: nil),
            Project(id: "p-taxes", name: "Taxes", color: "#8C611F", icon: nil, folder: nil),
            Project(id: "p-misc", name: "Odds and ends", color: nil, icon: nil, folder: nil),
        ]
        var tasks: [Task] = []
        func add(_ count: Int, project: String?, inbox: Bool = false, dueToday: Bool = false,
                 waiting: Bool = false, chaseDue: Bool = false, overdue: Bool = false) {
            for _ in 0 ..< count {
                tasks.append(Task(id: "t\(tasks.count + 1)", project: project, inbox: inbox,
                                  dueToday: dueToday, waiting: waiting, chaseDue: chaseDue, overdue: overdue))
            }
        }
        add(3, project: nil, inbox: true)
        add(4, project: "p-launch", dueToday: true)
        add(2, project: "p-launch")
        add(3, project: "p-launch", overdue: true)
        add(2, project: "p-hiring", waiting: true, chaseDue: true)
        add(1, project: "p-hiring", waiting: true)
        add(2, project: "p-hiring", overdue: true)
        add(6, project: "p-garden")
        add(8, project: "p-reading")
        add(1, project: "p-reading", overdue: true)
        add(1, project: "p-taxes", dueToday: true)
        self.tasks = tasks
        self.mode = mode
        self.filter = filter
        refresh()
    }

    // MARK: ShellBackend

    public func chooseSidebar(_ kind: SidebarKind) {
        log.append("chooseSidebar(\(kind))")
        notice = nil
        if case let .folder(id) = kind {
            toggle(id)
            refresh()
            return
        }
        guard let wanted = kind.filter else { return }
        if mode != .list { mode = .list }
        if filter != wanted { filter = wanted }
        refresh()
    }

    public func toggleFolder(_ id: String) {
        log.append("toggleFolder(\(id))")
        toggle(id)
        refresh()
    }

    public func setSidebarSort(_ sort: SidebarSort) {
        log.append("setSidebarSort(\(sort))")
        sidebarSort = sort
        refresh()
    }

    public func showMode(_ next: AppMode) {
        log.append("showMode(\(next))")
        // `show_list` keeps the notice; every other `show_*` clears it first.
        if next != .list { notice = nil }
        mode = next
        refresh()
    }

    public func toggleTriage() {
        log.append("toggleTriage")
        notice = nil
        mode = mode == .triage ? .list : .triage
        refresh()
    }

    public func undo(isRepeat: Bool) {
        guard !isRepeat, !textEditorOpen, let entry = undoStack.popLast() else { return }
        entry.revert()
        redoStack.append(entry)
        notice = LF("Undid: {}", entry.label)
        noticeStyle = .info
        refresh()
    }

    public func redo(isRepeat: Bool) {
        guard !isRepeat, !textEditorOpen, let entry = redoStack.popLast() else { return }
        entry.apply()
        undoStack.append(entry)
        notice = LF("Redid: {}", entry.label)
        noticeStyle = .info
        refresh()
    }

    public func backUp(isRepeat: Bool) {
        guard !isRepeat else { return }
        if let backupFailure {
            notice = LF("Could not back up: {}. Check the folder and try again.", backupFailure)
            noticeStyle = .error
        } else {
            backups += 1
            let name = backups == 1 ? "tally-20261204-091500.db" : "tally-20261204-091500-\(backups - 1).db"
            notice = LF("Backed up to {}", "~/Library/Application Support/Tally/Backups/" + name)
            noticeStyle = .info
        }
        refresh()
    }

    public func toggleShowSnoozed() {
        log.append("toggleShowSnoozed")
        showSnoozed.toggle()
        refresh()
    }

    public func setAppearance(_ mode: ThemeMode) {
        log.append("setAppearance(\(mode.rawValue))")
        theme = mode
        refresh()
    }

    public func openManagement(_ tab: ManagementTab) {
        log.append("openManagement(\(tab.rawValue))")
        notice = nil
        refresh()
    }

    public func dropTask(_ taskID: String, on target: DropTarget) {
        log.append("dropTask(\(taskID))")
        notice = nil
        guard let index = tasks.firstIndex(where: { $0.id == taskID }) else { return }
        let destination: String? = if case let .project(id) = target { id } else { nil }
        let previous = tasks[index].project
        // `drop_command`: nothing to do when the task is already there.
        guard previous != destination else { return }
        let apply: () -> Void = { [weak self] in self?.setProject(taskID, destination) }
        let revert: () -> Void = { [weak self] in self?.setProject(taskID, previous) }
        apply()
        undoStack.append((label: L("assign project"), revert: revert, apply: apply))
        redoStack.removeAll()
        if target == .inbox, let name = projects.first(where: { $0.id == previous })?.name {
            notice = LF("Removed from {}; still open under All", name)
            noticeStyle = .info
        }
        refresh()
    }

    public func renameProject(_ id: String, to name: String) -> String? {
        log.append("renameProject(\(id), \(name))")
        guard let index = projects.firstIndex(where: { $0.id == id }) else { return nil }
        let trimmed = MockListBackend.collapsed(name)
        if let refusal = MockListBackend.nameRefusal(trimmed) {
            post(refusal)
            return refusal
        }
        projects[index].name = trimmed
        notice = nil
        refresh()
        return nil
    }

    public func moveProject(_ id: String, folder: String?, before: String?) {
        log.append("moveProject(\(id), \(folder ?? "none"), \(before ?? "end"))")
        guard let index = projects.firstIndex(where: { $0.id == id }) else { return }
        if manualOrder.isEmpty {
            manualOrder = projects.sorted { $0.name.lowercased() < $1.name.lowercased() }.map(\.id)
        }
        projects[index].folder = folder
        manualOrder.removeAll { $0 == id }
        if let before, let at = manualOrder.firstIndex(of: before) {
            manualOrder.insert(id, at: at)
        } else if let last = manualOrder.lastIndex(where: { other in projects.first { $0.id == other }?.folder == folder }) {
            manualOrder.insert(id, at: last + 1)
        } else {
            manualOrder.append(id)
        }
        sidebarSort = .manual
        refresh()
    }

    /// Project ids in manual order once a project has been dragged; empty
    /// means name order.
    private var manualOrder: [String] = []

    public func changeProjectIcon(_ id: String) { log.append("changeProjectIcon(\(id))") }

    public func capture() { log.append("capture") }

    public func clearNotice() {
        guard notice != nil else { return }
        notice = nil
        refresh()
    }

    public func loadSidebarWidth() -> Double {
        storedWidth.map(SidebarWidth.parse) ?? SidebarWidth.standard
    }

    public func saveSidebarWidth(_ width: Double) {
        storedWidth = String(format: "%.1f", width)
    }

    // MARK: Test hooks

    /// Posts a notice, as a refusal elsewhere in the app would.
    public func post(_ message: String) {
        notice = message
        noticeStyle = .error
        refresh()
    }

    /// Stores a raw sidebar-width preference, as if read from disk.
    public func storeRawSidebarWidth(_ raw: String) { storedWidth = raw }

    // MARK: Model

    private func toggle(_ folder: String) {
        if collapsed.contains(folder) { collapsed.remove(folder) } else { collapsed.insert(folder) }
    }

    private func setProject(_ taskID: String, _ project: String?) {
        guard let index = tasks.firstIndex(where: { $0.id == taskID }) else { return }
        tasks[index].project = project
        // Filing a triage task into a project accepts it, as AssignProject does.
        if project != nil { tasks[index].inbox = false }
    }

    /// Rebuilds the snapshot the way `TaskListViewModel::refresh` builds the sidebar.
    private func refresh() {
        let open = tasks.filter { !$0.inbox }
        func count(_ project: String) -> UInt32 { UInt32(open.filter { $0.project == project }.count) }
        var rows: [SidebarItem] = [
            SidebarItem(kind: .today, label: L("Today"), count: UInt32(open.filter(\.dueToday).count), icon: "tabler:sun"),
            SidebarItem(kind: .inbox, label: L("Inbox"), count: UInt32(tasks.filter(\.inbox).count), icon: "tabler:inbox"),
            SidebarItem(kind: .all, label: L("All tasks"), count: UInt32(open.count), icon: "tabler:list-check"),
            SidebarItem(kind: .waiting, label: L("Waiting"), count: UInt32(open.filter(\.waiting).count),
                        due: UInt32(open.filter(\.chaseDue).count), icon: "tabler:hourglass"),
            SidebarItem(kind: .heading, label: L("Projects")),
        ]
        func overdue(_ project: String) -> UInt32 { UInt32(open.filter { $0.project == project && $0.overdue }.count) }
        func waiting(_ project: String) -> UInt32 { UInt32(open.filter { $0.project == project && $0.waiting }.count) }
        var sorted = projects.sorted { $0.name.lowercased() < $1.name.lowercased() }
        if !manualOrder.isEmpty {
            sorted.sort { (manualOrder.firstIndex(of: $0.id) ?? .max) < (manualOrder.firstIndex(of: $1.id) ?? .max) }
        }
        if sidebarSort == .needsAttention {
            // `sorted` is stable and already in name order, so ties fall back to the name.
            sorted = sorted.sorted { a, b in
                (overdue(a.id), waiting(a.id)) > (overdue(b.id), waiting(b.id))
            }
        }
        func row(_ project: Project) -> SidebarItem {
            SidebarItem(kind: .project(project.id), label: project.name, count: count(project.id),
                        overdue: overdue(project.id), waiting: waiting(project.id),
                        icon: project.icon, depth: 1, color: project.color)
        }
        for folder in folders {
            let inside = sorted.filter { $0.folder == folder.id }
            // A collapsed folder carries its projects' overdue (L7).
            let rolledUp = collapsed.contains(folder.id) ? inside.reduce(0) { $0 + overdue($1.id) } : 0
            rows.append(SidebarItem(kind: .folder(folder.id), label: folder.name,
                                    count: inside.reduce(0) { $0 + count($1.id) }, overdue: rolledUp, icon: folder.icon,
                                    collapsed: collapsed.contains(folder.id)))
            if !collapsed.contains(folder.id) { rows += inside.map(row) }
        }
        let unfiled = sorted.filter { $0.folder == nil }
        if !unfiled.isEmpty {
            if !folders.isEmpty { rows.append(SidebarItem(kind: .heading, label: L("Ungrouped"))) }
            rows += unfiled.map(row)
        }
        snapshot = ShellSnapshot(sidebar: rows, sidebarSort: sidebarSort, viewFilter: filter, mode: mode, notice: notice, noticeStyle: noticeStyle,
                                 canUndo: !undoStack.isEmpty, canRedo: !redoStack.isEmpty, themeMode: theme,
                                 showSnoozed: showSnoozed, nowStrip: nowStrip)
    }
}

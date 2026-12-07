// What the window shell needs from the app, mirroring the Rust names:
// `SidebarItem` / `SidebarKind` / `ViewFilter` (tally-viewmodel view_model.rs),
// `DropTarget` / `drop_target` (drag.rs), `ThemeMode` (tally-shell theme.rs),
// `AppMode` and the `TallyApp` intents behind `install_menu` (app.rs).
// The real app adapts this over the bridge; MockShellBackend
// implements it for the gallery and tests.

import Foundation

// MARK: - Snapshot types

/// What choosing a sidebar row does (`SidebarKind`). Ids are the Rust UUIDs as strings.
public enum SidebarKind: Hashable, Sendable {
    /// The triage queue.
    case inbox
    /// Tasks due today or earlier.
    case today
    /// Tasks delegated to people.
    case waiting
    /// Every open task, with no project filter.
    case all
    /// One non-archived project.
    case project(String)
    /// One folder; choosing it toggles its projects.
    case folder(String)
    /// A non-clickable heading above unfiled projects.
    case heading

    /// The list filter this row chooses, if it chooses one (`SidebarKind::filter`).
    public var filter: ViewFilter? {
        switch self {
        case .inbox: .inbox
        case .today: .today
        case .waiting: .waiting
        case .all: .all
        case let .project(id): .project(id)
        case .folder, .heading: nil
        }
    }

    /// Where a dragged task can land on this row (`drag::drop_target`):
    /// only projects and the inbox accept drops.
    public var dropTarget: DropTarget? {
        switch self {
        case let .project(id): .project(id)
        case .inbox: .inbox
        case .today, .waiting, .all, .folder, .heading: nil
        }
    }

    /// A project row.
    public var isProject: Bool {
        if case .project = self { true } else { false }
    }

    /// One of the four fixed rows at the top.
    public var isFixed: Bool {
        switch self {
        case .inbox, .today, .waiting, .all: true
        default: false
        }
    }
}

/// How the sidebar orders the projects inside each folder (`SidebarSort`).
/// Per session; it starts on `manual`.
public enum SidebarSort: Hashable, Sendable {
    /// By name, the order the sidebar always had.
    case manual
    /// Most overdue first, then most waiting, then name.
    case needsAttention
}

/// Which tasks the list shows (`ViewFilter`).
public enum ViewFilter: Hashable, Sendable {
    case all, inbox, today, waiting
    case project(String)
}

/// Where a dragged task can land (`DropTarget`).
public enum DropTarget: Hashable, Sendable {
    /// A project; the task is filed into it.
    case project(String)
    /// The inbox; the task is removed from its project.
    case inbox
}

/// One sidebar row, as the view model builds it (`SidebarItem`).
public struct SidebarItem: Hashable, Sendable {
    /// What choosing this row does.
    public var kind: SidebarKind
    /// Display name, already translated.
    public var label: String
    /// Non-terminal tasks this row covers.
    public var count: UInt32
    /// Chases due today or earlier; only the Waiting row uses it.
    public var due: UInt32
    /// Open tasks past their due date or deadline; project rows only.
    public var overdue: UInt32
    /// Open tasks waiting on someone; project rows only.
    public var waiting: UInt32
    /// Icon reference (`tabler:<slug>`), or nil for no glyph.
    public var icon: String?
    /// Indentation depth: 0 for fixed rows and folders, 1 for projects.
    public var depth: UInt8
    /// Whether this folder's projects are hidden.
    public var collapsed: Bool
    /// Optional project colour, `#RRGGBB`.
    public var color: String?

    public init(kind: SidebarKind, label: String, count: UInt32 = 0, due: UInt32 = 0, overdue: UInt32 = 0,
                waiting: UInt32 = 0, icon: String? = nil, depth: UInt8 = 0, collapsed: Bool = false,
                color: String? = nil) {
        self.kind = kind
        self.label = label
        self.count = count
        self.due = due
        self.overdue = overdue
        self.waiting = waiting
        self.icon = icon
        self.depth = depth
        self.collapsed = collapsed
        self.color = color
    }
}

/// The window scheme preference (`ThemeMode`). Raw values are the stored spelling.
public enum ThemeMode: String, CaseIterable, Sendable {
    case system, light, dark

    /// Parses a stored value; anything unknown follows the system (`ThemeMode::parse`).
    public static func parse(_ stored: String) -> ThemeMode {
        ThemeMode(rawValue: stored.trimmingCharacters(in: .whitespacesAndNewlines)) ?? .system
    }

    /// The menu label (`ThemeMode::label`).
    public var label: String {
        switch self {
        case .system: L("Follow System")
        case .light: L("Light")
        case .dark: L("Dark")
        }
    }
}

/// The management panel tab the sidebar actions open (`open_projects`,
/// `open_folders`, `open_people`).
public enum ManagementTab: String, Sendable {
    case projects, folders, people
}

/// Everything the shell renders, in one value (one bridge call).
public struct ShellSnapshot: Hashable, Sendable {
    /// Sidebar rows (`TaskListViewModel::sidebar`).
    public var sidebar: [SidebarItem]
    /// How projects are ordered inside each folder (`sidebar_sort`).
    public var sidebarSort: SidebarSort
    /// The list filter (`TaskListViewModel::view_filter`).
    public var viewFilter: ViewFilter
    /// The screen showing (`TallyApp::mode`).
    public var mode: AppMode
    /// The app notice (`TallyApp::notice`, plus the Waiting refusal while
    /// Waiting shows, as `named_screen_notice` does).
    public var notice: String?
    /// Whether `notice` is a confirmation or a refusal, as the core posted it.
    /// Nil when the producer gives no kind (screens then guess from the text).
    public var noticeStyle: NoticeStyle
    /// Whether the journal can undo / redo (`TallyApp::can_undo` / `can_redo`).
    public var canUndo: Bool
    public var canRedo: Bool
    /// The appearance preference (`TallyApp::theme_mode`).
    public var themeMode: ThemeMode
    /// View ▸ Show Snoozed is on (`TaskListViewModel::show_snoozed`).
    public var showSnoozed: Bool
    /// The Now strip for the List, Focus and Waiting headers (`Shell::now_strip`).
    public var nowStrip: NowStrip

    public init(sidebar: [SidebarItem] = [], sidebarSort: SidebarSort = .manual, viewFilter: ViewFilter = .today,
                mode: AppMode = .list, notice: String? = nil, noticeStyle: NoticeStyle = .error, canUndo: Bool = false, canRedo: Bool = false,
                themeMode: ThemeMode = .system, showSnoozed: Bool = false, nowStrip: NowStrip = .empty) {
        self.sidebar = sidebar
        self.sidebarSort = sidebarSort
        self.viewFilter = viewFilter
        self.mode = mode
        self.notice = notice
        self.noticeStyle = noticeStyle
        self.canUndo = canUndo
        self.canRedo = canRedo
        self.themeMode = themeMode
        self.showSnoozed = showSnoozed
        self.nowStrip = nowStrip
    }
}

/// Why the vault could not open (`StartupError`): what went wrong and what to do.
public struct StartupErrorModel: Hashable, Sendable {
    /// What went wrong, in one sentence, translated.
    public var message: String
    /// What the person can do about it, translated.
    public var recovery: String

    public init(message: String, recovery: String) {
        self.message = message
        self.recovery = recovery
    }
}

// MARK: - Backend

/// The shell's view of the app. Implementations are `@Observable` so the shell
/// redraws when `snapshot` changes. Every intent refreshes `snapshot`.
@MainActor
public protocol ShellBackend: AnyObject {
    /// The current state.
    var snapshot: ShellSnapshot { get }

    /// A sidebar row was clicked (`select_sidebar` → `handle_sidebar`): a folder
    /// toggles; a filter row switches to List and applies its filter; choosing
    /// the current filter changes nothing. Clears the app notice.
    func chooseSidebar(_ kind: SidebarKind)
    /// Collapses or expands a folder (`toggle_folder`).
    func toggleFolder(_ id: String)
    /// The sidebar header's toggle (`set_sidebar_sort`): manual (name) order or
    /// Needs attention. Lasts for the session.
    func setSidebarSort(_ sort: SidebarSort)
    /// Switches screens (`show_list`, `show_day`, … from ⌘1–⌘4, the Day,
    /// Focus and Waiting rows and the menu). Every screen but List clears the
    /// app notice first.
    func showMode(_ mode: AppMode)
    /// Tab: List ⇄ Triage (`toggle_triage`).
    func toggleTriage()
    /// ⌘Z (`undo_shortcut`): ignored when `isRepeat` or an app text editor is
    /// open; posts "Undid: …" or "could not undo: …".
    func undo(isRepeat: Bool)
    /// ⇧⌘Z (`redo_shortcut`), the mirror of `undo`.
    func redo(isRepeat: Bool)
    /// Tally → Back Up Vault (`back_up_vault_with_repeat`): ignored when
    /// `isRepeat`; posts "Backed up to {}" or "Could not back up: {}. Check the folder and try again.".
    func backUp(isRepeat: Bool)
    /// Appearance menu (`set_theme_mode`): applies and remembers the choice.
    func setAppearance(_ mode: ThemeMode)
    /// View ▸ Show Snoozed (⇧⌘S): flips the list's toggle (`list_set_show_snoozed`).
    func toggleShowSnoozed()
    /// "+ Project" / "+ Folder" / "People": opens the management panel.
    func openManagement(_ tab: ManagementTab)
    /// A project row's inline rename (double-click on its name):
    /// `list_rename_project`. Returns the refusal, if any, which is also
    /// posted as the app notice; the row keeps its field open then.
    func renameProject(_ id: String, to name: String) -> String?
    /// A project row dragged onto another project or a folder
    /// (`list_move_project`): files it into `folder` (nil: no folder), right
    /// before project `before` (nil: last there). The sidebar switches to
    /// manual order so the move shows.
    func moveProject(_ id: String, folder: String?, before: String?)
    /// A double-click on a project row's icon: the icon picker for it.
    func changeProjectIcon(_ id: String)
    /// A dragged task was dropped on a sidebar target (`drop_task`).
    func dropTask(_ taskID: String, on target: DropTarget)
    /// ⇧⌘N: opens the capture window (the Capture agent's panel).
    func capture()
    /// Drops undo/redo feedback before an unrelated key (`clear_notice`).
    func clearNotice()
    /// The stored sidebar width, already parsed and clamped
    /// (`load_sidebar_width` / `parse_sidebar_width`).
    func loadSidebarWidth() -> Double
    /// Remembers the sidebar width after a resize (`save_sidebar_width`).
    func saveSidebarWidth(_ width: Double)
}

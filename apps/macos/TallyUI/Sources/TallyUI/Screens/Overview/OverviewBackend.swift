// The Overview screen's seam to the app, mirroring tally-viewmodel's
// `OverviewViewModel` (crates/tally-viewmodel/src/view_model.rs) and tally-shell's
// `show_overview` / `handle_overview`.

import Foundation

/// One project row (`ProjectRow`).
public struct OverviewProjectRow: Hashable, Sendable {
    /// The project's ULID.
    public var project: String
    public var name: String
    /// Non-terminal tasks in the project.
    public var open: Int
    /// Open tasks whose due date or deadline is before today.
    public var overdue: Int
    /// Open tasks waiting on someone else.
    public var waiting: Int

    public init(project: String, name: String, open: Int, overdue: Int, waiting: Int) {
        self.project = project
        self.name = name
        self.open = open
        self.overdue = overdue
        self.waiting = waiting
    }
}

/// This week's load (`WeekSummary`).
public struct OverviewWeekSummary: Hashable, Sendable {
    public var committedMin: Int
    public var flexibleMin: Int
    public var blockCount: Int

    public init(committedMin: Int = 0, flexibleMin: Int = 0, blockCount: Int = 0) {
        self.committedMin = committedMin
        self.flexibleMin = flexibleMin
        self.blockCount = blockCount
    }
}

/// Everything the overview draws (`OverviewViewModel`'s public state).
public struct OverviewSnapshot: Hashable, Sendable {
    /// Active projects sorted by name.
    public var rows: [OverviewProjectRow]
    public var wipStarted: Int
    public var wipCap: Int
    public var week: OverviewWeekSummary
    /// Active tasks with no block, hiding future snoozes.
    public var unscheduled: Int
    /// Highlighted project (`selected_project()`); nil only for an empty table.
    public var selected: String?
    /// "{c} min committed · {f} min flexible · {n} block(s)", formatted by
    /// Rust with the app language's plural rule (pt-BR: 0 is singular). Nil
    /// formats it locally with the English rule (mock and gallery).
    public var weekSummary: String?

    public init(rows: [OverviewProjectRow] = [], wipStarted: Int = 0, wipCap: Int = 3, week: OverviewWeekSummary = .init(), unscheduled: Int = 0, selected: String? = nil, weekSummary: String? = nil) {
        self.weekSummary = weekSummary
        self.rows = rows
        self.wipStarted = wipStarted
        self.wipCap = wipCap
        self.week = week
        self.unscheduled = unscheduled
        self.selected = selected
    }

    /// `selected_index()`: the selected row, or 0 when nothing is selected.
    public var selectedIndex: Int {
        selected.flatMap { id in rows.firstIndex { $0.project == id } } ?? 0
    }
}

/// One keystroke the overview understands (`OverviewKey`).
public enum OverviewKey: Hashable, Sendable {
    case next, prev, open, escape

    public var acceptsRepeat: Bool {
        switch self {
        case .next, .prev: true
        case .open, .escape: false
        }
    }
}

/// The overview backend. The real app adapts the Rust view model; the mock
/// reproduces it.
@MainActor
public protocol OverviewBackend: AnyObject {
    var snapshot: OverviewSnapshot { get }
    /// `refresh(controller, today)`; also what entering the screen calls.
    func refresh()
    /// `move_selection(delta)`: clamped, stored by project id.
    func moveSelection(_ delta: Int)
    /// Re-reads the snapshot without rebuilding, after the shell rebuilt it.
    func reload()
    /// ↵: what the app does with the selected project. The default asks for
    /// Focus on `snapshot.selected`; the real app lets Rust decide.
    func open() -> OverviewIntent?
    /// esc: whether to leave. The default always leaves; the real app sends
    /// the key through Rust (`overview_send(.escape)`), which also clears
    /// the list's own notice, as the original Rust view's key handler did.
    func leave() -> OverviewIntent?
}

public extension OverviewBackend {
    func reload() {}
    func open() -> OverviewIntent? {
        snapshot.selected.map { .openFocus(project: $0) }
    }
    func leave() -> OverviewIntent? { .leave }
}

/// Screen changes the overview asks the shell for.
public enum OverviewIntent: Hashable, Sendable {
    /// Show Focus for this project (`show_focus_for(Some(project))`).
    case openFocus(project: String)
    case leave
}

/// `overview_key_for` plus the repeat rule of `on_overview_key`.
enum OverviewKeyRouting {
    static func key(for input: CalendarChrome.KeyInput) -> OverviewKey? {
        if input.control || input.option || input.command { return nil }
        switch input.key {
        case "j", "down": return .next
        case "k", "up": return .prev
        case "enter": return .open
        case "escape": return .escape
        default: return nil
        }
    }

    static func route(_ input: CalendarChrome.KeyInput) -> CalendarChrome.Route<OverviewKey> {
        guard let key = key(for: input) else { return .pass }
        if input.isRepeat && !key.acceptsRepeat { return .swallow }
        return .run(key)
    }
}

/// The screen's observable state; applies keys like `App::handle_overview`.
@MainActor
@Observable
public final class OverviewModel {
    public private(set) var snapshot: OverviewSnapshot
    @ObservationIgnored public let backend: OverviewBackend
    @ObservationIgnored public var onIntent: (OverviewIntent) -> Void

    public init(backend: OverviewBackend, onIntent: @escaping (OverviewIntent) -> Void = { _ in }) {
        self.backend = backend
        self.onIntent = onIntent
        self.snapshot = backend.snapshot
    }

    /// Entering the screen refreshes its counts first (`show_overview`).
    public func show() { refresh() }

    public func refresh() {
        backend.refresh()
        snapshot = backend.snapshot
    }

    /// Re-reads the backend's snapshot without rebuilding it.
    public func reload() {
        backend.reload()
        snapshot = backend.snapshot
    }

    @discardableResult
    func press(_ input: CalendarChrome.KeyInput) -> Bool {
        switch OverviewKeyRouting.route(input) {
        case .pass: return false
        case .swallow: return true
        case .run(let key):
            send(key)
            return true
        }
    }

    public func send(_ key: OverviewKey) {
        switch key {
        case .next: backend.moveSelection(1)
        case .prev: backend.moveSelection(-1)
        case .open:
            if let intent = backend.open() { onIntent(intent) }
        case .escape:
            if let intent = backend.leave() { onIntent(intent) }
        }
        snapshot = backend.snapshot
    }
}

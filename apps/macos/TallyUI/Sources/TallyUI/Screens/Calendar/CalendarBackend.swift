// The Calendar screen's seam to the app, mirroring tally-viewmodel's
// `CalendarViewModel` (crates/tally-viewmodel/src/view_model.rs) and the app
// glue in tally-app's `show_calendar` / `handle_calendar`.

import Foundation

/// One block bar in a calendar column (`CalendarBlock`).
public struct CalendarBlockModel: Hashable, Sendable {
    /// First minute of the block.
    public var startMin: Int
    /// One past the last minute.
    public var endMin: Int
    public var kind: CalendarBlockKind
    public var flexibility: CalendarFlexibility

    public init(startMin: Int, endMin: Int, kind: CalendarBlockKind, flexibility: CalendarFlexibility) {
        self.startMin = startMin
        self.endMin = endMin
        self.kind = kind
        self.flexibility = flexibility
    }
}

/// One day column (`CalendarDay`).
public struct CalendarDayModel: Hashable, Sendable {
    public var date: CalendarDate
    /// Blocks on the date, ordered by start and end.
    public var blocks: [CalendarBlockModel]
    public var blockCount: Int
    /// Non-terminal, unsnoozed tasks due on the date.
    public var openCount: Int
    public var isToday: Bool
    /// The short weekday in the app language ("Mon" / "seg"), from Rust's
    /// `weekday_short`; nil formats it locally (mock and gallery).
    public var weekdayLabel: String?
    /// The month and day in the system's regional format; nil formats it
    /// locally.
    public var monthDayLabel: String?

    public init(date: CalendarDate, blocks: [CalendarBlockModel], blockCount: Int, openCount: Int, isToday: Bool, weekdayLabel: String? = nil, monthDayLabel: String? = nil) {
        self.date = date
        self.blocks = blocks
        self.blockCount = blockCount
        self.openCount = openCount
        self.isToday = isToday
        self.weekdayLabel = weekdayLabel
        self.monthDayLabel = monthDayLabel
    }
}

/// Everything the calendar draws (`CalendarViewModel`'s public state).
public struct CalendarSnapshot: Hashable, Sendable {
    /// Monday of the shown week.
    public var weekStart: CalendarDate
    /// Monday through Sunday.
    public var days: [CalendarDayModel]
    /// Whether the week stays anchored to today's week.
    public var following: Bool
    /// The day the cursor is on (`selected_date()`).
    public var selectedDate: CalendarDate
    /// "<start> – <end>" as numeric dates in the app language, from Rust;
    /// nil formats it locally.
    public var weekLabel: String?

    public init(weekStart: CalendarDate, days: [CalendarDayModel], following: Bool, selectedDate: CalendarDate, weekLabel: String? = nil) {
        self.weekStart = weekStart
        self.days = days
        self.following = following
        self.selectedDate = selectedDate
        self.weekLabel = weekLabel
    }
}

/// One keystroke the calendar understands (`CalendarKey`).
public enum CalendarKey: Hashable, Sendable {
    case prevWeek, nextWeek, prevDay, nextDay, today, open, escape

    /// Only movement repeats while held (`accepts_repeat`).
    public var acceptsRepeat: Bool {
        switch self {
        case .prevWeek, .nextWeek, .prevDay, .nextDay: true
        case .today, .open, .escape: false
        }
    }
}

/// What the app must do after a key (`CalendarAction`).
public enum CalendarAction: Hashable, Sendable {
    /// The week changed and was rebuilt.
    case changed
    /// Only the cursor moved; the week's data is unchanged.
    case selectionChanged
    /// Open the Day view at this date.
    case openDay(CalendarDate)
    /// Return to the list.
    case leave
}

/// The calendar's backend. The real app adapts the Rust view model over the
/// bridge; `MockCalendarBackend` reproduces it for the gallery and tests.
@MainActor
public protocol CalendarBackend: AnyObject {
    /// The cached week, as of the last call.
    var snapshot: CalendarSnapshot { get }
    /// Entering the screen: `follow_today(today)` then `refresh`.
    func show()
    /// `refresh(controller, today)`: rebuild the week (wakes, undo, edits).
    func refresh()
    /// `handle(key, today)`, refreshing on `.changed` like `App::handle_calendar`.
    func handle(_ key: CalendarKey) -> CalendarAction
    /// Re-reads the snapshot without rebuilding, after the shell rebuilt the
    /// week itself (a wake, undo, capture). The mock has nothing to do.
    func reload()
}

public extension CalendarBackend {
    func reload() {}
}

/// Screen changes the calendar asks the shell for.
public enum CalendarIntent: Hashable, Sendable {
    /// Open Day at this date (pinned when it is not today).
    case openDay(CalendarDate)
    case leave
}

/// `calendar_key_for` plus the repeat rule from `on_calendar_key`.
enum CalendarKeyRouting {
    static func key(for input: CalendarChrome.KeyInput) -> CalendarKey? {
        // Control and Option chords belong to the system; ⌘ chords to menus.
        if input.control || input.option || input.command { return nil }
        switch input.key {
        case "h", "left": return .prevWeek
        case "l", "right": return .nextWeek
        case "j", "down": return .nextDay
        case "k", "up": return .prevDay
        case "t": return .today
        case "enter": return .open
        case "escape": return .escape
        default: return nil
        }
    }

    static func route(_ input: CalendarChrome.KeyInput) -> CalendarChrome.Route<CalendarKey> {
        guard let key = key(for: input) else { return .pass }
        if input.isRepeat && !key.acceptsRepeat { return .swallow }
        return .run(key)
    }
}

/// The screen's observable state: the snapshot plus key routing and intents.
@MainActor
@Observable
public final class CalendarModel {
    public private(set) var snapshot: CalendarSnapshot
    @ObservationIgnored public let backend: CalendarBackend
    @ObservationIgnored public var onIntent: (CalendarIntent) -> Void

    public init(backend: CalendarBackend, onIntent: @escaping (CalendarIntent) -> Void = { _ in }) {
        self.backend = backend
        self.onIntent = onIntent
        self.snapshot = backend.snapshot
    }

    /// Call when the screen becomes the current one.
    public func show() {
        backend.show()
        snapshot = backend.snapshot
    }

    public func refresh() {
        backend.refresh()
        snapshot = backend.snapshot
    }

    /// Re-reads the backend's snapshot without rebuilding it (after a wake
    /// tick or another screen's edit rebuilt it in the shell).
    public func reload() {
        backend.reload()
        snapshot = backend.snapshot
    }

    /// Routes one keystroke; returns whether the screen consumed it.
    @discardableResult
    func press(_ input: CalendarChrome.KeyInput) -> Bool {
        switch CalendarKeyRouting.route(input) {
        case .pass: return false
        case .swallow: return true
        case .run(let key):
            send(key)
            return true
        }
    }

    public func send(_ key: CalendarKey) {
        let action = backend.handle(key)
        snapshot = backend.snapshot
        switch action {
        case .changed, .selectionChanged: break
        case .openDay(let date): onIntent(.openDay(date))
        case .leave: onIntent(.leave)
        }
    }
}

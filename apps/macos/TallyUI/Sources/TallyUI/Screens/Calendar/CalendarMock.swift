// A behaviourally faithful stand-in for the Rust `CalendarViewModel`, for the
// gallery and tests. It reproduces `new`, `follow_today`, `refresh`,
// `move_week`, `move_day` and `handle` over a small in-memory world. Domain
// rules stay in Rust; this exists only so the screen can run without it.

import Foundation

@MainActor
public final class MockCalendarBackend: CalendarBackend {
    /// A task as the calendar's count sees it.
    public struct Task: Sendable {
        public var dueOn: CalendarDate?
        /// Non-terminal and not snoozed into the future (`OPEN_STATES`, `include_snoozed: false`).
        public var open: Bool
        public init(dueOn: CalendarDate?, open: Bool = true) {
            self.dueOn = dueOn
            self.open = open
        }
    }

    public var today: CalendarDate
    public var blocks: [CalendarDate: [CalendarBlockModel]]
    public var tasks: [Task]
    public private(set) var snapshot: CalendarSnapshot
    /// How many times the week was rebuilt (lets tests see `.selectionChanged` skip it).
    public private(set) var refreshCount = 0

    public init(today: CalendarDate, blocks: [CalendarDate: [CalendarBlockModel]] = [:], tasks: [Task] = []) {
        self.today = today
        self.blocks = blocks
        self.tasks = tasks
        // `CalendarViewModel::new(today)`: positioned, but no days until refresh.
        self.snapshot = CalendarSnapshot(weekStart: today.monday, days: [], following: true, selectedDate: today)
    }

    public func show() {
        // `follow_today`
        snapshot.following = true
        snapshot.weekStart = today.monday
        snapshot.selectedDate = today
        refresh()
    }

    public func refresh() {
        refreshCount += 1
        let first = snapshot.following ? today.monday : snapshot.weekStart
        let last = first.adding(days: 6)
        if snapshot.selectedDate < first || snapshot.selectedDate > last {
            snapshot.selectedDate = (today >= first && today <= last) ? today : first
        }
        snapshot.weekStart = first
        snapshot.days = (0..<7).map { offset in
            let date = first.adding(days: offset)
            let bars = (blocks[date] ?? []).sorted { ($0.startMin, $0.endMin) < ($1.startMin, $1.endMin) }
            return CalendarDayModel(
                date: date,
                blocks: bars,
                blockCount: bars.count,
                openCount: tasks.filter { $0.open && $0.dueOn == date }.count,
                isToday: date == today
            )
        }
    }

    public func handle(_ key: CalendarKey) -> CalendarAction {
        switch key {
        case .prevWeek:
            moveWeek(-1)
            refresh()
            return .changed
        case .nextWeek:
            moveWeek(1)
            refresh()
            return .changed
        case .prevDay:
            moveDay(-1)
            return .selectionChanged
        case .nextDay:
            moveDay(1)
            return .selectionChanged
        case .today:
            show()
            return .changed
        case .open:
            return .openDay(snapshot.selectedDate)
        case .escape:
            return .leave
        }
    }

    private func moveWeek(_ delta: Int) {
        snapshot.following = false
        snapshot.weekStart = snapshot.weekStart.adding(days: delta * 7)
        snapshot.selectedDate = snapshot.selectedDate.adding(days: delta * 7)
    }

    private func moveDay(_ delta: Int) {
        let last = snapshot.weekStart.adding(days: 6)
        let moved = snapshot.selectedDate.adding(days: delta)
        snapshot.selectedDate = min(max(moved, snapshot.weekStart), last)
    }
}

extension MockCalendarBackend {
    /// A plausible week around `today` for the gallery.
    public static func sample(today: CalendarDate = .today()) -> MockCalendarBackend {
        let monday = today.monday
        func block(_ start: Int, _ end: Int, _ kind: CalendarBlockKind, _ flex: CalendarFlexibility = .flexible) -> CalendarBlockModel {
            CalendarBlockModel(startMin: start, endMin: end, kind: kind, flexibility: flex)
        }
        let blocks: [CalendarDate: [CalendarBlockModel]] = [
            monday: [block(540, 660, .deep, .committed), block(780, 840, .admin)],
            monday.adding(days: 1): [block(600, 690, .reactive)],
            monday.adding(days: 2): [block(510, 630, .deep), block(660, 720, .reactive), block(900, 960, .admin)],
            monday.adding(days: 4): [block(540, 720, .deep, .committed)],
            monday.adding(days: 8): [block(540, 600, .deep)],
        ]
        let tasks: [Task] = [
            Task(dueOn: monday), Task(dueOn: monday), Task(dueOn: monday.adding(days: 2)),
            Task(dueOn: monday.adding(days: 4)), Task(dueOn: monday.adding(days: 4)),
            Task(dueOn: monday.adding(days: 4)), Task(dueOn: monday.adding(days: 5), open: false),
            Task(dueOn: today),
        ]
        return MockCalendarBackend(today: today, blocks: blocks, tasks: tasks)
    }
}

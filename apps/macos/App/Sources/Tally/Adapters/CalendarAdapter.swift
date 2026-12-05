// The calendar's side of the bridge (crates/tally-ffi/src/screens/calendar.rs):
// conforms TallyUI's CalendarBackend to the `calendar_*` session calls.
//
// Keys go to Rust with their repeat flag (`calendar_send`), which applies the
// repeat gate, moves the week or the cursor, and drops the list's notice. It
// never navigates: ↵ and esc come back as actions that CalendarIntegration
// turns into TallyCore navigation (`openDay(at:)`, `show(.list)`).

import Foundation
import TallyFFI
import TallyUI

@MainActor
final class CalendarAdapter: CalendarBackend {
    let session: TallySession
    private(set) var snapshot: CalendarSnapshot

    init(session: TallySession) {
        self.session = session
        snapshot = Self.convert(session.calendarSnapshot())
    }

    /// Entering the screen: `shell_show(Calendar)` (follow today, rebuild)
    /// with the shell's notice rule.
    func show() {
        _ = session.shellShow(mode: .calendar)
        reload()
    }

    func refresh() {
        snapshot = Self.convert(session.calendarRefresh())
    }

    func reload() {
        snapshot = Self.convert(session.calendarSnapshot())
    }

    func handle(_ key: CalendarKey) -> CalendarAction {
        send(key, isRepeat: false)
    }

    /// One key with its auto-repeat flag (the screen already swallows
    /// non-repeating repeats; Rust checks again).
    func send(_ key: CalendarKey, isRepeat: Bool) -> CalendarAction {
        let outcome = session.calendarSend(command: Self.command(key), repeat: isRepeat)
        reload()
        switch outcome {
        case .changed: return .changed
        case .selectionChanged, .ignored: return .selectionChanged
        case .openDay(let date): return .openDay(CalendarDate(iso: date) ?? snapshot.selectedDate)
        case .leave: return .leave
        }
    }

    private static func command(_ key: CalendarKey) -> CalendarCommand {
        switch key {
        case .prevWeek: .prevWeek
        case .nextWeek: .nextWeek
        case .prevDay: .prevDay
        case .nextDay: .nextDay
        case .today: .today
        case .open: .open
        case .escape: .escape
        }
    }

    static func convert(_ week: CalendarWeekSnapshot) -> CalendarSnapshot {
        let today = CalendarDate.today()
        let weekStart = CalendarDate(iso: week.weekStart) ?? today.monday
        return CalendarSnapshot(
            weekStart: weekStart,
            days: week.columns.map { column in
                CalendarDayModel(
                    date: CalendarDate(iso: column.date) ?? weekStart,
                    blocks: column.bars.map { bar in
                        CalendarBlockModel(
                            startMin: Int(bar.startMin),
                            endMin: Int(bar.endMin),
                            kind: CalendarBlockKind(bar.kind),
                            flexibility: CalendarFlexibility(bar.flexibility)
                        )
                    },
                    blockCount: Int(column.blockCount),
                    openCount: Int(column.openCount),
                    isToday: column.isToday,
                    weekdayLabel: column.weekdayLabel,
                    monthDayLabel: column.monthDayLabel
                )
            },
            following: week.following,
            selectedDate: CalendarDate(iso: week.selectedDate) ?? today,
            weekLabel: week.weekLabel.isEmpty ? nil : week.weekLabel
        )
    }
}

extension CalendarDate {
    /// Parses the bridge's `YYYY-MM-DD`.
    init?(iso: String) {
        let parts = iso.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3 else { return nil }
        self.init(year: parts[0], month: parts[1], day: parts[2])
    }
}

extension CalendarBlockKind {
    init(_ kind: PlanningBlockKind) {
        switch kind {
        case .deep: self = .deep
        case .reactive: self = .reactive
        case .admin: self = .admin
        }
    }
}

extension CalendarFlexibility {
    init(_ flexibility: PlanningFlexibility) {
        switch flexibility {
        case .committed: self = .committed
        case .flexible: self = .flexible
        }
    }
}

// MARK: - Navigation (minimal additive API on TallyCore for the root)

extension TallyCore {
    /// Opens Day at `date`: pinned when it is not today (`show_day_at`). The
    /// calendar's ↵. Re-reads every snapshot, so `mode` becomes `.day`.
    func openDay(at date: CalendarDate) {
        session.calendarOpenDay(date: date.description)
        refresh()
    }
}

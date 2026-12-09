// A behaviourally faithful in-memory `WaitingBackend`, mirroring
// `WaitingViewModel` over a tiny controller: grouping and ordering, the
// selection after refresh, resume (with the WIP-cap check
// for started work), push-chase by two working days, and the refusals.
//
// It exists for the gallery and tests only; the real app goes through Rust.

@testable import TallyUI
import Foundation

@MainActor
public final class MockWaitingBackend: WaitingBackend {
    public enum State: Hashable, Sendable { case waiting, active }

    public struct Task: Hashable, Sendable {
        public var id: String
        public var title: String
        public var titleSpans: [InlineSpanModel]?
        public var state: State = .waiting
        public var person: String
        /// Day the task was delegated; `nil` counts from today.
        public var delegatedOn: TriageWaitingDay?
        public var chaseOn: TriageWaitingDay?
        /// Whether the task was started before it was delegated (resuming it
        /// takes a WIP slot).
        public var started: Bool
        /// 1 (P1) through 4 (P4).
        public var priority: Int
        public var projectName: String
        public var repeatLabel: String

        public init(id: String, title: String, titleSpans: [InlineSpanModel]? = nil, person: String, delegatedOn: TriageWaitingDay?, chaseOn: TriageWaitingDay?, started: Bool = false, priority: Int = 4, projectName: String = "", repeatLabel: String = "") {
            self.repeatLabel = repeatLabel
            self.id = id
            self.title = title
            self.titleSpans = titleSpans
            self.person = person
            self.delegatedOn = delegatedOn
            self.chaseOn = chaseOn
            self.started = started
            self.priority = priority
            self.projectName = projectName
        }
    }

    public private(set) var tasks: [Task]
    public var today: TriageWaitingDay
    /// Started tasks outside Waiting, counted against the cap on resume.
    public var startedElsewhere: Int
    public var wipCap: Int
    /// When set, every write is refused with this reason.
    public var refuseWritesWith: String?

    private var rows: [WaitingRowModel] = []
    private var selected: String?
    private var error: String?

    public init(tasks: [Task], today: TriageWaitingDay = .today(), startedElsewhere: Int = 0, wipCap: Int = 3) {
        self.tasks = tasks
        self.today = today
        self.startedElsewhere = startedElsewhere
        self.wipCap = wipCap
        rebuild()
    }

    public func task(_ id: String) -> Task? { tasks.first { $0.id == id } }

    // MARK: WaitingBackend

    public func snapshot() -> WaitingSnapshot {
        WaitingSnapshot(rows: rows, selected: selected, error: error,
                        wip: TaskList.Wip(started: UInt32(startedElsewhere), cap: UInt8(clamping: wipCap)))
    }

    public func refresh() -> WaitingSnapshot {
        rebuild()
        return snapshot()
    }

    public func handle(_ key: WaitingKey) -> (action: WaitingAction, snapshot: WaitingSnapshot) {
        error = nil
        switch key {
        case .next:
            move(by: 1)
        case .prev:
            move(by: -1)
        case .resume:
            if let id = selected, let index = tasks.firstIndex(where: { $0.id == id }) {
                if let reason = refuseWritesWith {
                    error = LF("Could not resume the task. {}", reason)
                } else if tasks[index].started, startedElsewhere >= wipCap {
                    error = LF("Could not resume the task. {}", LF("You already have {} started and the cap is {}. Finish or drop one first.", String(startedElsewhere), String(wipCap)))
                        + " " + L("Press esc for the List: started tasks have a half-filled ring.")
                } else {
                    tasks[index].state = .active
                    if tasks[index].started { startedElsewhere += 1 }
                    rebuild()
                }
            }
        case .push, .pushWeek:
            if let id = selected, let index = tasks.firstIndex(where: { $0.id == id }) {
                if let reason = refuseWritesWith {
                    error = LF("Could not push the chase. {}", reason)
                } else {
                    tasks[index].chaseOn = key == .pushWeek ? today.adding(days: 7) : today.defaultChaseDate
                    rebuild()
                }
            }
        case .escape:
            return (.leave, snapshot())
        }
        return (.changed, snapshot())
    }

    public func clearError() -> WaitingSnapshot {
        error = nil
        return snapshot()
    }

    // MARK: WaitingViewModel mirror

    private func rebuild() {
        let previous = selected
        let previousIndex = previous.flatMap { id in rows.firstIndex { $0.id == id } }
        let waiting = tasks.filter { $0.state == .waiting }
        var earliest: [String: TriageWaitingDay] = [:]
        for task in waiting {
            guard let chase = task.chaseOn else { continue }
            earliest[task.person] = min(earliest[task.person] ?? chase, chase)
        }
        let far = TriageWaitingDay(9999, 12, 31)
        let sorted = waiting.sorted { a, b in
            let ka = (earliest[a.person] ?? far, a.person.lowercased(), a.chaseOn ?? far, a.title.lowercased(), a.id)
            let kb = (earliest[b.person] ?? far, b.person.lowercased(), b.chaseOn ?? far, b.title.lowercased(), b.id)
            if ka.0 != kb.0 { return ka.0 < kb.0 }
            if ka.1 != kb.1 { return ka.1 < kb.1 }
            if ka.2 != kb.2 { return ka.2 < kb.2 }
            if ka.3 != kb.3 { return ka.3 < kb.3 }
            return ka.4 < kb.4
        }
        rows = sorted.map { task in
            let delegated = task.delegatedOn ?? today
            let days = max(today.days(since: delegated), 0)
            let chase: WaitingChase = switch task.chaseOn {
            case nil: .none
            case let day? where day < today: .overdue
            case let day? where day == today: .today
            case .some: .upcoming
            }
            return WaitingRowModel(
                id: task.id, title: task.title, titleSpans: task.titleSpans, person: task.person,
                daysWaiting: UInt32(days), waitedLabel: LN(days, "waiting {} day", "waiting {} days"), chase: chase,
                chaseLabel: task.chaseOn.map { $0.chaseLabel(today: today) } ?? L("no chase date"),
                due: task.chaseOn.map { $0 <= today } ?? false,
                priority: task.priority, started: task.started, projectName: task.projectName,
                repeatLabel: task.repeatLabel
            )
        }
        selected = selectionAfterRefresh(previous: previous, previousIndex: previousIndex)
    }

    private func selectionAfterRefresh(previous: String?, previousIndex: Int?) -> String? {
        if rows.isEmpty { return nil }
        if let previous, rows.contains(where: { $0.id == previous }) { return previous }
        let index = min(previousIndex ?? 0, rows.count - 1)
        return rows[index].id
    }

    private func move(by delta: Int) {
        if rows.isEmpty {
            selected = nil
            return
        }
        guard let current = selected.flatMap({ id in rows.firstIndex { $0.id == id } }) else {
            selected = (delta < 0 ? rows.last : rows.first)?.id
            return
        }
        let index = min(max(current + delta, 0), rows.count - 1)
        selected = rows[index].id
    }
}

public extension MockWaitingBackend {
    /// The gallery's sample: the Rust test fixture (Sam's overdue and today
    /// chases, Priya's overdue and later chases) plus a few more rows.
    static func sample(today: TriageWaitingDay = TriageWaitingDay(2026, 12, 4)) -> MockWaitingBackend {
        MockWaitingBackend(
            tasks: [
                Task(id: "01W0", title: "Contract redlines back from legal", person: "Sam", delegatedOn: today.adding(days: -10), chaseOn: today.adding(days: -2), started: true, priority: 1, projectName: "Launch"),
                Task(id: "01W2", title: "Venue quote for the offsite", person: "Sam", delegatedOn: today.adding(days: -1), chaseOn: today, priority: 3, projectName: "Offsite", repeatLabel: "every 2 weeks"),
                Task(id: "01W1", title: "Review the onboarding doc", person: "Priya", delegatedOn: today.adding(days: -5), chaseOn: today.adding(days: -1), priority: 2, projectName: "Onboarding"),
                Task(id: "01W3", title: "Design feedback on the settings sheet", person: "Priya", delegatedOn: today.adding(days: -2), chaseOn: today.adding(days: 2), projectName: "Onboarding"),
                Task(id: "01W4", title: "Invoice for November", person: "Noor", delegatedOn: today.adding(days: -3), chaseOn: today.adding(days: 5)),
                Task(id: "01W5", title: "Old request without a chase date", person: "Noor", delegatedOn: today.adding(days: -40), chaseOn: nil),
            ],
            today: today,
            startedElsewhere: 3,
            wipCap: 3
        )
    }
}

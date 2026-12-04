// A behaviourally faithful stand-in for the Rust `OverviewViewModel`, for the
// gallery and tests: `refresh` (counts, sort, selection kept by id, week
// totals) and `move_selection`. Domain rules stay in Rust.

import Foundation

@MainActor
public final class MockOverviewBackend: OverviewBackend {
    public struct Project: Sendable {
        public var id: String
        public var name: String
        public var archived: Bool
        public init(id: String, name: String, archived: Bool = false) {
            self.id = id
            self.name = name
            self.archived = archived
        }
    }

    public struct Task: Sendable {
        public var projectId: String?
        /// Non-terminal and not snoozed into the future.
        public var open: Bool
        public var waiting: Bool
        public var dueOn: CalendarDate?
        public var deadlineOn: CalendarDate?
        public init(projectId: String?, open: Bool = true, waiting: Bool = false, dueOn: CalendarDate? = nil, deadlineOn: CalendarDate? = nil) {
            self.projectId = projectId
            self.open = open
            self.waiting = waiting
            self.dueOn = dueOn
            self.deadlineOn = deadlineOn
        }
    }

    public var today: CalendarDate
    public var projects: [Project]
    public var tasks: [Task]
    /// Blocks by date: (minutes, flexibility).
    public var blocks: [CalendarDate: [(minutes: Int, flexibility: CalendarFlexibility)]]
    public var unscheduled: Int
    public var wipStarted: Int
    public var wipCap: Int
    public private(set) var snapshot = OverviewSnapshot()

    public init(today: CalendarDate, projects: [Project], tasks: [Task] = [], blocks: [CalendarDate: [(minutes: Int, flexibility: CalendarFlexibility)]] = [:], unscheduled: Int = 0, wipStarted: Int = 0, wipCap: Int = 3) {
        self.today = today
        self.projects = projects
        self.tasks = tasks
        self.blocks = blocks
        self.unscheduled = unscheduled
        self.wipStarted = wipStarted
        self.wipCap = wipCap
        snapshot.wipCap = wipCap
    }

    public func refresh() {
        let previous = snapshot.selected
        let active = projects
            .filter { !$0.archived }
            .sorted { ($0.name.lowercased(), $0.id) < ($1.name.lowercased(), $1.id) }
        snapshot.rows = active.map { project in
            var row = OverviewProjectRow(project: project.id, name: project.name, open: 0, overdue: 0, waiting: 0)
            for task in tasks where task.open && task.projectId == project.id {
                row.open += 1
                if task.waiting { row.waiting += 1 }
                let overdue = (task.deadlineOn.map { $0 < today } ?? false) || (task.dueOn.map { $0 < today } ?? false)
                if overdue { row.overdue += 1 }
            }
            return row
        }
        snapshot.selected = previous.flatMap { id in snapshot.rows.contains { $0.project == id } ? id : nil }
            ?? snapshot.rows.first?.project
        snapshot.wipStarted = wipStarted
        snapshot.wipCap = wipCap
        snapshot.unscheduled = unscheduled
        var week = OverviewWeekSummary()
        let monday = today.monday
        for offset in 0..<7 {
            for block in blocks[monday.adding(days: offset)] ?? [] {
                week.blockCount += 1
                switch block.flexibility {
                case .committed: week.committedMin += block.minutes
                case .flexible: week.flexibleMin += block.minutes
                }
            }
        }
        snapshot.week = week
    }

    public func moveSelection(_ delta: Int) {
        let last = max(snapshot.rows.count - 1, 0)
        let next = min(max(snapshot.selectedIndex + delta, 0), last)
        snapshot.selected = snapshot.rows.indices.contains(next) ? snapshot.rows[next].project : nil
    }
}

extension MockOverviewBackend {
    public static func sample(today: CalendarDate = .today()) -> MockOverviewBackend {
        let names = ["Garden shed", "Tax return", "Book club", "Kitchen renovation", "Marathon training",
                     "Newsletter", "Photo archive", "Quarterly review", "Website refresh", "Wedding gifts",
                     "Car service", "Language course", "Home network", "Insurance renewal"]
        var projects = names.enumerated().map { Project(id: String(format: "P%02d", $0.offset), name: $0.element) }
        projects.append(Project(id: "PX", name: "Archived thing", archived: true))
        let yesterday = today.adding(days: -1)
        var tasks: [Task] = []
        for (index, project) in projects.enumerated() {
            for n in 0..<((index * 5) % 9 + 1) {
                tasks.append(Task(
                    projectId: project.id,
                    waiting: n % 4 == 1,
                    dueOn: n % 5 == 2 ? yesterday : nil,
                    deadlineOn: n == 7 ? yesterday : nil
                ))
            }
        }
        let monday = today.monday
        let blocks: [CalendarDate: [(minutes: Int, flexibility: CalendarFlexibility)]] = [
            monday: [(120, .committed), (60, .flexible)],
            monday.adding(days: 2): [(90, .flexible)],
            monday.adding(days: 4): [(180, .committed)],
        ]
        return MockOverviewBackend(today: today, projects: projects, tasks: tasks, blocks: blocks, unscheduled: 7, wipStarted: 2, wipCap: 3)
    }
}

// DEV ONLY. An in-memory `TallyBackend` for developing the views with a
// realistic amount of data before the real mock and the Rust bridge land.
// RootView uses it instead of the app's backend when TALLY_SPIKE_DEV_ROWS=N
// is set. Never shipped, never touches a vault.
//
// It behaves plausibly rather than exactly like the Rust view model: views
// filter, search narrows, ↑/↓ move, start counts against a WIP cap of 3,
// complete/drop/snooze remove the row and move the selection to its
// neighbour, capture understands `p1`…`p4` and `#project`.

import Foundation

@MainActor
final class PreviewBackend: TallyBackend {
    private struct Project {
        let id: String
        let name: String
        let color: String
        let folder: String?
        let sections: [String]
    }

    private enum State { case open, started, waiting, closed }

    private struct Task {
        let id: String
        let title: String
        let lowered: String
        let priority: Int
        let project: Int?
        let section: Int
        /// Days from today; nil when undated.
        let due: Int?
        var state: State
    }

    private let folders: [(id: String, name: String)] = [("work", "Work"), ("home", "Home")]
    private let projects: [Project] = [
        Project(id: "sync", name: "Sync engine", color: "#6F8F72", folder: "work", sections: ["Next", "Later", "Someday"]),
        Project(id: "design", name: "Design review", color: "#42647F", folder: "work", sections: ["Feedback", "Polish"]),
        Project(id: "roadmap", name: "Q1 roadmap", color: "#8C611F", folder: "work", sections: ["Draft", "Review"]),
        Project(id: "house", name: "House", color: "#A9483A", folder: "home", sections: ["Repairs", "Errands"]),
        Project(id: "garden", name: "Garden", color: "#7C8F3F", folder: "home", sections: ["Spring", "Autumn"]),
        Project(id: "reading", name: "Reading list", color: "#8A6FA0", folder: nil, sections: ["Next up", "Maybe"]),
        Project(id: "spanish", name: "Spanish", color: "#C28A3A", folder: nil, sections: ["Lessons", "Practice"]),
    ]

    private var tasks: [Task] = []
    private var indexByID: [String: Int] = [:]
    private var filter = "all"
    private var query = ""
    private var rows: [TaskRowModel] = []
    /// Task indices behind `rows`, same order.
    private var rowTasks: [Int] = []
    private var headings: [HeadingModel] = []
    private var selected: Int?
    private var counts: [String: UInt32] = [:]
    private var sidebar: [SidebarItemModel] = []
    private var started: UInt32 = 0
    private let cap: UInt8 = 3
    private var error: String?
    private var nextID: Int

    init(count: Int) {
        nextID = count
        var rng = SplitMix(seed: 0x7A11)
        tasks.reserveCapacity(count)
        for index in 0..<count {
            tasks.append(Self.makeTask(index: index, rng: &rng, projects: projects))
        }
        // The list is ordered by priority, then age; filtering keeps the order.
        tasks = (1...4).flatMap { level in tasks.filter { $0.priority == level } }
        for (offset, task) in tasks.enumerated() { indexByID[task.id] = offset }
        for task in tasks { bump(task, by: 1) }
        rebuildRows(keepSelection: false)
        rebuildSidebar()
    }

    // MARK: TallyBackend

    func snapshot() -> ListSnapshot {
        ListSnapshot(
            rows: rows,
            headings: headings,
            selectedID: selected.map { rows[$0].id },
            title: title,
            query: query,
            sidebar: sidebar,
            activeSidebarID: filter,
            wip: (started, cap),
            error: error
        )
    }

    func send(_ key: ListKey) -> ListSnapshot {
        error = nil
        switch key {
        case .up: move(by: -1)
        case .down: move(by: 1)
        case .enter: if let id = selectedID { return complete(id: id) }
        case .escape:
            if !query.isEmpty {
                query = ""
                rebuildRows(keepSelection: true)
            }
        case .start: startSelected()
        case .snooze: if let id = selectedID { close(id: id) }
        case .drop: if let id = selectedID { close(id: id) }
        }
        return snapshot()
    }

    func select(id: String) -> ListSnapshot {
        if let row = rows.firstIndex(where: { $0.id == id }) { selected = row }
        return snapshot()
    }

    func chooseSidebar(id: String) -> ListSnapshot {
        error = nil
        guard !id.hasPrefix("heading:") else { return snapshot() }
        filter = id
        query = ""
        rebuildRows(keepSelection: false)
        return snapshot()
    }

    func setQuery(_ query: String) -> ListSnapshot {
        error = nil
        self.query = query
        rebuildRows(keepSelection: true)
        return snapshot()
    }

    func capture(_ text: String) throws -> ListSnapshot {
        error = nil
        var words: [Substring] = []
        var priority = 4
        var project: Int? = filter.hasPrefix("project:")
            ? projects.firstIndex { "project:\($0.id)" == filter }
            : nil
        for word in text.split(separator: " ") {
            if word.count == 2, word.first == "p", let level = Int(word.dropFirst()), (1...4).contains(level) {
                priority = level
            } else if word.hasPrefix("#"), word.count > 1 {
                let name = word.dropFirst().lowercased()
                guard let match = projects.firstIndex(where: {
                    $0.name.lowercased().replacingOccurrences(of: " ", with: "") == name || $0.id == name
                }) else {
                    throw BackendError(message: "could not file the task: no project named “\(word.dropFirst())”")
                }
                project = match
            } else {
                words.append(word)
            }
        }
        let title = words.joined(separator: " ")
        guard !title.isEmpty else { throw BackendError(message: "could not file the task: the title is empty") }
        let task = Task(
            id: Self.fixtureID(nextID), title: title, lowered: title.lowercased(),
            priority: priority, project: project, section: 0, due: nil, state: .open
        )
        nextID += 1
        tasks.append(task)
        indexByID[task.id] = tasks.count - 1
        bump(task, by: 1)
        rebuildSidebar()
        if matchesView(task) {
            rows.insert(row(for: task), at: 0)
            rowTasks.insert(tasks.count - 1, at: 0)
            headings = headings.map { HeadingModel(beforeIndex: $0.beforeIndex == 0 ? 0 : $0.beforeIndex + 1, name: $0.name) }
            selected = 0
        }
        return snapshot()
    }

    func complete(id: String) -> ListSnapshot {
        error = nil
        close(id: id)
        return snapshot()
    }

    // MARK: Behaviour

    private var selectedID: String? { selected.map { rows[$0].id } }

    private var title: String {
        sidebar.first(where: { $0.id == filter })?.label ?? "All tasks"
    }

    private func move(by delta: Int) {
        guard !rows.isEmpty else { return }
        let current = selected ?? (delta > 0 ? -1 : rows.count)
        selected = min(max(current + delta, 0), rows.count - 1)
    }

    private func startSelected() {
        guard let row = selected else { return }
        let index = rowTasks[row]
        guard tasks[index].state == .open else { return }
        guard started < UInt32(cap) else {
            error = "could not start the task: the WIP limit is \(cap); finish or pause something first"
            return
        }
        tasks[index].state = .started
        started += 1
        rows[row] = self.row(for: tasks[index])
    }

    /// Completes, drops or snoozes: the row leaves and the selection lands on
    /// its neighbour.
    private func close(id: String) {
        guard let index = indexByID[id], tasks[index].state != .closed else { return }
        if tasks[index].state == .started { started -= 1 }
        bump(tasks[index], by: -1)
        tasks[index].state = .closed
        rebuildSidebar()
        let row = (selected.flatMap { rows[$0].id == id ? $0 : nil }) ?? rows.firstIndex(where: { $0.id == id })
        guard let row else { return }
        rows.remove(at: row)
        rowTasks.remove(at: row)
        headings = headings.map { HeadingModel(beforeIndex: $0.beforeIndex > row ? $0.beforeIndex - 1 : $0.beforeIndex, name: $0.name) }
        if let current = selected {
            if rows.isEmpty {
                selected = nil
            } else if current > row || current == rows.count {
                selected = current - 1
            }
        }
    }

    /// The current filter, resolved once per rebuild rather than per task.
    private enum Target { case all, inbox, today, waiting, project(Int), folder(String) }

    private var target: Target {
        switch filter {
        case "inbox": return .inbox
        case "today": return .today
        case "waiting": return .waiting
        case let id where id.hasPrefix("project:"):
            return projects.firstIndex { "project:\($0.id)" == id }.map(Target.project) ?? .all
        case let id where id.hasPrefix("folder:"):
            return .folder(String(id.dropFirst("folder:".count)))
        default: return .all
        }
    }

    private func matchesView(_ task: Task) -> Bool {
        matches(task, target: target, lowered: query.lowercased())
    }

    private func matches(_ task: Task, target: Target, lowered: String) -> Bool {
        switch task.state {
        case .closed: return false
        case .waiting: guard case .waiting = target else { return false }
        case .open, .started: if case .waiting = target { return false }
        }
        if !lowered.isEmpty && !task.lowered.contains(lowered) { return false }
        switch target {
        case .all, .waiting: return true
        case .inbox: return task.project == nil
        case .today: return (task.due ?? 1) <= 0
        case let .project(project): return task.project == project
        case let .folder(folder): return task.project.map { projects[$0].folder == folder } ?? false
        }
    }

    private func rebuildRows(keepSelection: Bool) {
        let keep = keepSelection ? selectedID : nil
        let lowered = query.lowercased()
        let target = self.target
        var matched: [Int] = []
        for index in tasks.indices where matches(tasks[index], target: target, lowered: lowered) {
            matched.append(index)
        }
        headings = []
        if case let .project(project) = target {
            var grouped: [Int] = []
            for (section, name) in projects[project].sections.enumerated() {
                let members = matched.filter { tasks[$0].section == section }
                if members.isEmpty { continue }
                headings.append(HeadingModel(beforeIndex: grouped.count, name: name))
                grouped += members
            }
            matched = grouped
        }
        rowTasks = matched
        rows = matched.map { row(for: tasks[$0]) }
        if let keep, let row = rows.firstIndex(where: { $0.id == keep }) {
            selected = row
        } else {
            selected = rows.isEmpty ? nil : 0
        }
    }

    private func row(for task: Task) -> TaskRowModel {
        var meta: [String] = []
        if task.state == .started { meta.append("Started") }
        if let due = task.due { meta.append(Self.dueLabels[due] ?? Self.dueLabel(due)) }
        if let project = task.project, !filter.hasPrefix("project:") { meta.append(projects[project].name) }
        return TaskRowModel(id: task.id, title: task.title, meta: meta.joined(separator: " · "), priority: task.priority)
    }

    // MARK: Counts and sidebar

    /// Sidebar ids a task in each project counts towards.
    private lazy var projectKeys: [[String]] = projects.map { project in
        ["project:\(project.id)"] + (project.folder.map { ["folder:\($0)"] } ?? [])
    }

    private func bump(_ task: Task, by delta: Int) {
        guard task.state != .closed else { return }
        var keys: [String] = []
        if task.state == .waiting {
            keys.append("waiting")
        } else {
            keys.append("all")
            if task.project == nil { keys.append("inbox") }
            if (task.due ?? 1) <= 0 { keys.append("today") }
            if let project = task.project { keys += projectKeys[project] }
        }
        for key in keys { counts[key, default: 0] = UInt32(Int(counts[key, default: 0]) + delta) }
    }

    private func rebuildSidebar() {
        var items: [SidebarItemModel] = [
            SidebarItemModel(id: "inbox", kind: .inbox, label: "Inbox", count: counts["inbox", default: 0], depth: 0, color: nil),
            SidebarItemModel(id: "today", kind: .today, label: "Today", count: counts["today", default: 0], depth: 0, color: nil),
            SidebarItemModel(id: "waiting", kind: .waiting, label: "Waiting", count: counts["waiting", default: 0], depth: 0, color: nil),
            SidebarItemModel(id: "all", kind: .all, label: "All tasks", count: counts["all", default: 0], depth: 0, color: nil),
        ]
        for folder in folders {
            let id = "folder:\(folder.id)"
            items.append(SidebarItemModel(id: id, kind: .folder(id: folder.id), label: folder.name, count: counts[id, default: 0], depth: 0, color: nil))
            for project in projects where project.folder == folder.id {
                items.append(projectItem(project, depth: 1))
            }
        }
        items.append(SidebarItemModel(id: "heading:0", kind: .heading, label: "Projects", count: 0, depth: 0, color: nil))
        for project in projects where project.folder == nil {
            items.append(projectItem(project, depth: 0))
        }
        sidebar = items
    }

    private func projectItem(_ project: Project, depth: UInt8) -> SidebarItemModel {
        let id = "project:\(project.id)"
        return SidebarItemModel(id: id, kind: .project(id: project.id), label: project.name, count: counts[id, default: 0], depth: depth, color: project.color)
    }

    // MARK: Fixtures

    private static let verbs = [
        "Draft", "Reply to", "Review", "Book", "Call", "Fix", "Write up", "Plan", "Order", "Read",
        "Email", "Sketch", "Update", "Pay", "Schedule", "Clean up", "Research", "Prepare", "Send", "Finish",
    ]
    private static let objects = [
        "the Q1 roadmap for sync", "the design review notes", "Ana about the offsite", "the dentist",
        "the conflict-resolution doc", "the leaking kitchen tap", "slides for Thursday", "the invoice from March",
        "the onboarding checklist", "a reply to the landlord", "the garden shed quote", "chapter four",
        "the WIP limit proposal", "flights to Lisbon", "the backup script", "the quarterly taxes",
        "notes from the retro", "the API changelog", "a birthday card for Leo", "the bike's brake pads",
        "the migration plan", "the accessibility audit", "Spanish lesson 12", "the encrypted export path",
    ]
    private static let weekdays = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
    private static let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]

    /// Labels for the fixture's due range, formatted once.
    private static let dueLabels: [Int: String] = Dictionary(uniqueKeysWithValues: (-4...22).map { ($0, dueLabel($0)) })

    private static func dueLabel(_ days: Int) -> String {
        switch days {
        case ..<(-1): return "\(-days) days overdue"
        case -1: return "Yesterday"
        case 0: return "Today"
        case 1: return "Tomorrow"
        default:
            let date = Calendar.current.date(byAdding: .day, value: days, to: Date()) ?? Date()
            let parts = Calendar.current.dateComponents([.weekday, .day, .month], from: date)
            return "\(weekdays[(parts.weekday ?? 1) - 1]) \(parts.day ?? 1) \(months[(parts.month ?? 1) - 1])"
        }
    }

    /// "T0000042": sortable like a ULID, without String(format:)'s cost.
    private static func fixtureID(_ index: Int) -> String {
        let digits = String(index)
        return "T" + String(repeating: "0", count: max(0, 7 - digits.count)) + digits
    }

    private static func makeTask(index: Int, rng: inout SplitMix, projects: [Project]) -> Task {
        let title = "\(verbs[rng.next(verbs.count)]) \(objects[rng.next(objects.count)])"
        let roll = rng.next(100)
        let priority = roll < 8 ? 1 : roll < 28 ? 2 : roll < 60 ? 3 : 4
        let project = rng.next(100) < 25 ? nil : rng.next(projects.count)
        let section = project.map { rng.next(projects[$0].sections.count) } ?? 0
        let due = rng.next(100) < 50 ? nil : rng.next(26) - 4
        let state: State = rng.next(100) < 3 ? .waiting : .open
        return Task(
            id: fixtureID(index), title: title, lowered: title.lowercased(),
            priority: priority, project: project, section: section, due: due, state: state
        )
    }
}

/// A small deterministic generator so fixture data is the same every run.
private struct SplitMix {
    var state: UInt64
    init(seed: UInt64) { state = seed }

    mutating func next(_ bound: Int) -> Int {
        state &+= 0x9E37_79B9_7F4A_7C15
        var z = state
        z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
        z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
        z ^= z >> 31
        return Int(z % UInt64(bound))
    }
}

// A behaviourally faithful stand-in for the Rust `FocusViewModel`, for the
// gallery and tests: `show`, `refresh` (with the archived-project fallback),
// `handle`, the picker, `focus_block`, `focus_next` and `focus_sections`, over
// a small in-memory world. Domain rules stay in Rust.

@testable import TallyUI
import Foundation

@MainActor
public final class MockFocusBackend: FocusBackend {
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

    public struct Section: Sendable {
        public var id: String
        public var projectId: String
        public var name: String
        public var position: Int
        public init(id: String, projectId: String, name: String, position: Int) {
            self.id = id
            self.projectId = projectId
            self.name = name
            self.position = position
        }
    }

    public struct Task: Sendable {
        public var id: String
        public var title: String
        public var projectId: String?
        public var sectionId: String?
        public var priority: Int
        public var started: Bool
        public var dueLabel: String
        public var hardDeadline: Bool
        public var repeatLabel = ""
        public init(id: String, title: String, projectId: String?, sectionId: String? = nil, priority: Int = 4, started: Bool = false, dueLabel: String = "", hardDeadline: Bool = false, repeatLabel: String = "") {
            self.repeatLabel = repeatLabel
            self.id = id
            self.title = title
            self.projectId = projectId
            self.sectionId = sectionId
            self.priority = priority
            self.started = started
            self.dueLabel = dueLabel
            self.hardDeadline = hardDeadline
        }
    }

    /// One of today's blocks with the tasks planned into it, in order.
    public struct Block: Sendable {
        public var id: String
        public var startMin: Int
        public var endMin: Int
        public var kind: CalendarBlockKind
        public var flexibility: CalendarFlexibility
        public var taskIds: [String]
        public init(id: String, startMin: Int, endMin: Int, kind: CalendarBlockKind, flexibility: CalendarFlexibility = .flexible, taskIds: [String] = []) {
            self.id = id
            self.startMin = startMin
            self.endMin = endMin
            self.kind = kind
            self.flexibility = flexibility
            self.taskIds = taskIds
        }
    }

    /// One proposal item: a task and the planner's (localized) reason.
    public struct ProposalItem: Sendable {
        public var taskId: String
        public var explanation: String
        public var hardDeadline: Bool
        public init(_ taskId: String, _ explanation: String = "", hardDeadline: Bool = false) {
            self.taskId = taskId
            self.explanation = explanation
            self.hardDeadline = hardDeadline
        }
    }

    public var projects: [Project]
    public var sections: [Section]
    public var tasks: [Task]
    /// Today's blocks, ordered by start.
    public var blocks: [Block]
    /// Proposal items in day order: planned blocks first, then unplanned.
    public var proposal: [ProposalItem]
    public var nowMinute: Int
    public var wipStarted: Int
    public var wipCap: Int
    public private(set) var snapshot = FocusSnapshot()

    public init(projects: [Project], sections: [Section] = [], tasks: [Task] = [], blocks: [Block] = [], proposal: [ProposalItem] = [], nowMinute: Int = 600, wipStarted: Int = 0, wipCap: Int = 3) {
        self.projects = projects
        self.sections = sections
        self.tasks = tasks
        self.blocks = blocks
        self.proposal = proposal
        self.nowMinute = nowMinute
        self.wipStarted = wipStarted
        self.wipCap = wipCap
        snapshot.wipCap = wipCap
    }

    public func show(project: String?) {
        snapshot.project = project
        snapshot.picker = nil
        snapshot.pickerRows = []
        refresh()
    }

    public func refresh() {
        snapshot.wipStarted = wipStarted
        snapshot.wipCap = wipCap
        snapshot.projectName = snapshot.project.flatMap { id in
            projects.first { $0.id == id && !$0.archived }?.name
        }
        // A retained project archived (or gone) between refreshes falls back
        // to the prompt rather than showing work behind a stale id.
        if snapshot.project != nil && snapshot.projectName == nil {
            snapshot.project = nil
        }
        if snapshot.picker != nil {
            rebuildPickerRows()
        } else {
            snapshot.pickerRows = []
        }
        let planned = Set(blocks.flatMap(\.taskIds))
        (snapshot.openCount, snapshot.plannedCount) = counts(for: snapshot.project, planned: planned)
        guard let project = snapshot.project else {
            snapshot.currentBlock = nil
            snapshot.next = []
            snapshot.sections = []
            return
        }
        snapshot.currentBlock = currentBlock()
        snapshot.next = nextItems(project)
        snapshot.sections = sectionGroups(project)
    }

    public func handle(_ key: FocusKey) -> FocusAction {
        if snapshot.picker != nil { return handlePicker(key) }
        switch key {
        case .openPicker:
            snapshot.picker = FocusPicker()
            rebuildPickerRows()
            return .changed
        case .confirm:
            return snapshot.project != nil ? .openDay : .changed
        case .escape:
            return .leave
        case .pickerDown, .pickerUp, .backspace, .char:
            return .changed
        }
    }

    private func handlePicker(_ key: FocusKey) -> FocusAction {
        switch key {
        case .escape:
            snapshot.picker = nil
            snapshot.pickerRows = []
        case .confirm:
            let rows = snapshot.pickerRows
            if let picker = snapshot.picker, !rows.isEmpty {
                snapshot.project = rows[min(picker.selected, rows.count - 1)].id
                snapshot.picker = nil
                snapshot.pickerRows = []
                refresh()
            }
        case .pickerDown, .pickerUp:
            let last = max(snapshot.pickerRows.count - 1, 0)
            if var picker = snapshot.picker {
                picker.selected = min(max(picker.selected + (key == .pickerDown ? 1 : -1), 0), last)
                snapshot.picker = picker
            }
        case .backspace:
            if var picker = snapshot.picker {
                if !picker.query.isEmpty { picker.query.removeLast() } // one grapheme
                picker.selected = 0
                snapshot.picker = picker
            }
            rebuildPickerRows()
        case .char(let ch):
            if var picker = snapshot.picker {
                picker.query.append(ch)
                picker.selected = 0
                snapshot.picker = picker
            }
            rebuildPickerRows()
        case .openPicker:
            break
        }
        return .changed
    }

    /// `filtered_projects`: unarchived, case-folded substring, sorted by
    /// case-folded name then id.
    private func rebuildPickerRows() {
        let folded = (snapshot.picker?.query ?? "").lowercased()
        snapshot.pickerRows = projects
            .filter { !$0.archived && (folded.isEmpty || $0.name.lowercased().contains(folded)) }
            .sorted { ($0.name.lowercased(), $0.id) < ($1.name.lowercased(), $1.id) }
            .map { project in
                let planned = Set(blocks.flatMap(\.taskIds))
                let (open, today) = counts(for: project.id, planned: planned)
                return FocusProjectRow(id: project.id, name: project.name, openCount: open, plannedToday: today)
            }
        if var picker = snapshot.picker {
            picker.selected = min(picker.selected, max(snapshot.pickerRows.count - 1, 0))
            snapshot.picker = picker
        }
    }

    private func counts(for project: String?, planned: Set<String>) -> (Int, Int) {
        guard let project else { return (0, 0) }
        let mine = tasks.filter { $0.projectId == project }
        return (mine.count, mine.filter { planned.contains($0.id) }.count)
    }

    private func currentBlock() -> FocusBlock? {
        let found = blocks.first { $0.startMin <= nowMinute && nowMinute < $0.endMin }
            ?? blocks.first { $0.startMin > nowMinute }
        return found.map { FocusBlock(id: $0.id, startMin: $0.startMin, endMin: $0.endMin, kind: $0.kind, flexibility: $0.flexibility) }
    }

    private func item(_ task: Task, explanation: String = "", hardDeadline: Bool = false) -> FocusItem {
        FocusItem(taskId: task.id, title: task.title, titleSpans: MockInlineParser.parse(task.title), explanation: explanation, hardDeadline: hardDeadline, priority: task.priority, started: task.started, dueLabel: task.dueLabel, repeatLabel: task.repeatLabel)
    }

    private func nextItems(_ project: String) -> [FocusItem] {
        var next: [FocusItem] = []
        for entry in proposal {
            guard let task = tasks.first(where: { $0.id == entry.taskId }), task.projectId == project else { continue }
            next.append(item(task, explanation: entry.explanation, hardDeadline: entry.hardDeadline))
            if next.count == 3 { break }
        }
        return next
    }

    private func sectionGroups(_ project: String) -> [FocusSection] {
        var grouped: [String?: [FocusItem]] = [:]
        for block in blocks {
            for id in block.taskIds {
                guard let task = tasks.first(where: { $0.id == id }), task.projectId == project else { continue }
                grouped[task.sectionId, default: []].append(item(task, hardDeadline: task.hardDeadline))
            }
        }
        let ordered = sections
            .filter { $0.projectId == project }
            .sorted { ($0.position, $0.name.lowercased(), $0.id) < ($1.position, $1.name.lowercased(), $1.id) }
        var result: [FocusSection] = ordered.compactMap { section in
            grouped.removeValue(forKey: section.id).map { FocusSection(section: section.id, name: section.name, tasks: $0) }
        }
        if let loose = grouped.removeValue(forKey: nil) {
            result.append(FocusSection(section: nil, name: L("No section"), tasks: loose))
        }
        return result
    }
}

extension MockFocusBackend {
    /// Two active projects, one archived, a day of blocks and a proposal.
    public static func sample() -> MockFocusBackend {
        let projects = [
            Project(id: "P1", name: "Garden shed"),
            Project(id: "P2", name: "Tax return"),
            Project(id: "P3", name: "Old website", archived: true),
            Project(id: "P4", name: "Book club"),
            Project(id: "P5", name: "Kitchen renovation"),
            Project(id: "P6", name: "Marathon training"),
            Project(id: "P7", name: "Newsletter"),
            Project(id: "P8", name: "Photo archive"),
        ]
        let sections = [
            Section(id: "S1", projectId: "P1", name: "Foundation", position: 0),
            Section(id: "S2", projectId: "P1", name: "Walls and roof", position: 1),
        ]
        let tasks = [
            Task(id: "T1", title: "Level the gravel bed", projectId: "P1", sectionId: "S1", priority: 2, started: true, dueLabel: "due today"),
            Task(id: "T2", title: "Order **treated** timber", projectId: "P1", sectionId: "S2", priority: 1),
            Task(id: "T3", title: "Call the council about permits", projectId: "P1", dueLabel: "due Fri", hardDeadline: true),
            Task(id: "T4", title: "Collect receipts", projectId: "P2"),
            Task(id: "T5", title: "Sketch the roof pitch", projectId: "P1", sectionId: "S2", priority: 3),
            Task(id: "T6", title: "Pour the concrete footings", projectId: "P1", sectionId: "S1"),
            Task(id: "T7", title: "Water the seedlings", projectId: "P1", sectionId: "S1", repeatLabel: "every mon"),
        ]
        let blocks = [
            Block(id: "B1", startMin: 540, endMin: 660, kind: .deep, flexibility: .committed, taskIds: ["T1", "T4", "T6", "T7"]),
            Block(id: "B2", startMin: 780, endMin: 840, kind: .admin, taskIds: ["T3"]),
        ]
        let proposal = [
            ProposalItem("T1"), ProposalItem("T4", "due today"), ProposalItem("T6"),
            ProposalItem("T2", "hard due in 3 days · project focus", hardDeadline: true), ProposalItem("T5", "active for 2 days"),
        ]
        return MockFocusBackend(projects: projects, sections: sections, tasks: tasks, blocks: blocks, proposal: proposal, nowMinute: 570, wipStarted: 2, wipCap: 3)
    }
}

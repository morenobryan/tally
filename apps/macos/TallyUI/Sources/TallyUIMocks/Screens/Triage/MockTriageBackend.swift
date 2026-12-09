// A behaviourally faithful in-memory `TriageBackend`, mirroring
// `TriageViewModel` over a tiny controller: the inbox queue (oldest first,
// future snoozes hidden), the commands triage dispatches, the pickers'
// filtering and clamping, and the refusals with their Rust wording.
//
// It exists for the gallery and tests only; the real app goes through Rust.

@testable import TallyUI
import Foundation

@MainActor
public final class MockTriageBackend: TriageBackend {
    public enum State: Hashable, Sendable { case inbox, active, waiting, dropped }

    public struct Task: Hashable, Sendable {
        public var id: String
        public var title: String
        public var titleSpans: [InlineSpanModel]?
        public var state: State = .inbox
        public var priority: Int = 4
        public var projectID: String?
        public var sectionID: String?
        public var dueOn: TriageWaitingDay?
        public var deadlineOn: TriageWaitingDay?
        /// Creation order; the queue is oldest first.
        public var createdAt: Int
        /// Hidden from the queue until this day (snoozed to 09:00 that day).
        public var snoozedUntil: TriageWaitingDay?
        public var startedAt: Int?
        public var assigneeID: String?
        public var chaseOn: TriageWaitingDay?
        public var notes: String?

        public init(id: String, title: String, titleSpans: [InlineSpanModel]? = nil, priority: Int = 4, projectID: String? = nil, sectionID: String? = nil, dueOn: TriageWaitingDay? = nil, deadlineOn: TriageWaitingDay? = nil, createdAt: Int, snoozedUntil: TriageWaitingDay? = nil, notes: String? = nil) {
            self.notes = notes
            self.id = id
            self.title = title
            self.titleSpans = titleSpans
            self.priority = priority
            self.projectID = projectID
            self.sectionID = sectionID
            self.dueOn = dueOn
            self.deadlineOn = deadlineOn
            self.createdAt = createdAt
            self.snoozedUntil = snoozedUntil
        }
    }

    public struct Project: Hashable, Sendable {
        public var id: String
        public var name: String
        public var archived: Bool
        public init(id: String, name: String, archived: Bool = false) {
            self.id = id
            self.name = name
            self.archived = archived
        }
    }

    public struct Section: Hashable, Sendable {
        public var id: String
        public var projectID: String
        public var name: String
        public var position: Int
        public init(id: String, projectID: String, name: String, position: Int) {
            self.id = id
            self.projectID = projectID
            self.name = name
            self.position = position
        }
    }

    public struct Person: Hashable, Sendable {
        public var id: String
        public var name: String
        public init(id: String, name: String) {
            self.id = id
            self.name = name
        }
    }

    // Controller state.
    public private(set) var tasks: [Task]
    public var projects: [Project]
    public var sections: [Section]
    public var persons: [Person]
    public var today: TriageWaitingDay
    /// When set, every write is refused with this reason (like the Rust tests'
    /// `UpdateFails` sink).
    public var refuseWritesWith: String?

    // View-model state.
    private var current: String?
    private var remaining: UInt32 = 0
    private var picker: TriagePickerModel?
    private var error: String?

    public init(tasks: [Task], projects: [Project] = [], sections: [Section] = [], persons: [Person] = [], today: TriageWaitingDay = .today()) {
        self.tasks = tasks
        self.projects = projects
        self.sections = sections
        self.persons = persons
        self.today = today
        refreshQueue()
    }

    /// Started tasks and the cap, for the header's read-only WIP status.
    public var wipStarted = 1
    public var wipCap = 3

    public func task(_ id: String) -> Task? { tasks.first { $0.id == id } }

    // MARK: TriageBackend

    public func snapshot() -> TriageSnapshot {
        var picker = self.picker
        if picker != nil {
            picker!.matches = pickerMatches()
            if picker!.kind == .person { picker!.defaultChaseOn = today.defaultChaseDate.relative(to: today) }
        }
        return TriageSnapshot(current: current.flatMap(taskModel), remaining: remaining, picker: picker, error: error,
                              wip: TaskList.Wip(started: UInt32(wipStarted), cap: UInt8(wipCap)))
    }

    public func refresh() -> TriageSnapshot {
        refreshQueue()
        return snapshot()
    }

    public func handle(_ key: TriageKey) -> (action: TriageAction?, snapshot: TriageSnapshot) {
        let action = handleKey(key)
        return (action, snapshot())
    }

    public func typeText(_ text: String) -> TriageSnapshot {
        for scalar in text.unicodeScalars where scalar.properties.generalCategory != .control {
            error = nil
            if picker != nil {
                picker!.query.unicodeScalars.append(scalar)
                picker!.selected = 0
            }
        }
        return snapshot()
    }

    public func backspace() -> TriageSnapshot {
        if picker != nil {
            if !picker!.query.isEmpty { picker!.query.removeLast() }
            picker!.selected = 0
        }
        return snapshot()
    }

    public func setDate(id: String, deadline: Bool, date: String?) -> (snapshot: TriageSnapshot, refusal: String?) {
        guard let index = tasks.firstIndex(where: { $0.id == id }) else {
            return (snapshot(), LF("no task with id {}", id))
        }
        if let reason = refuseWritesWith { return (snapshot(), reason) }
        let day: TriageWaitingDay? = date.flatMap { iso in
            let parts = iso.split(separator: "-").compactMap { Int($0) }
            return parts.count == 3 ? TriageWaitingDay(parts[0], parts[1], parts[2]) : nil
        }
        if deadline {
            tasks[index].deadlineOn = day
            if let due = tasks[index].dueOn, let day, day < due { tasks[index].dueOn = nil }
        } else {
            if let day, let hard = tasks[index].deadlineOn, hard < day {
                return (snapshot(), L("The due date is after the hard due date."))
            }
            tasks[index].dueOn = day
        }
        return (snapshot(), nil)
    }

    public func snoozeTomorrow(id: String) throws -> TriageSnapshot {
        guard let index = tasks.firstIndex(where: { $0.id == id }) else {
            throw BackendError(message: LF("no task with id {}", id))
        }
        if tasks[index].state == .waiting {
            throw BackendError(message: L("Waiting tasks keep their chase date. Change the chase date instead."))
        }
        if tasks[index].startedAt != nil {
            throw BackendError(message: L("A started task cannot be snoozed. Complete or drop it first."))
        }
        if let reason = refuseWritesWith {
            throw BackendError(message: reason)
        }
        tasks[index].snoozedUntil = today.adding(days: 1)
        refreshQueue()
        return snapshot()
    }

    public func leave() {
        picker = nil
    }

    // MARK: TriageViewModel mirror

    private func refreshQueue() {
        let queue = tasks
            .filter { $0.state == .inbox && ($0.snoozedUntil.map { $0 <= today } ?? true) }
            .sorted { ($0.createdAt, $0.id) < ($1.createdAt, $1.id) }
        let next = queue.first?.id
        if next != current { picker = nil }
        current = next
        remaining = UInt32(queue.count)
        error = nil
    }

    private func handleKey(_ key: TriageKey) -> TriageAction? {
        error = nil
        if picker != nil { return handlePicker(key) }
        switch key {
        case .accept:
            return apply(L("Could not keep the task.")) { $0.state = .active; return nil }
        case .drop:
            return apply(L("Could not drop the task.")) { $0.state = .dropped; return nil }
        case .snooze:
            return current.map(TriageAction.snooze)
        case .dueToday:
            let today = today
            return apply(L("Could not set the due date.")) { task in
                if let deadline = task.deadlineOn, today > deadline {
                    return LF("The due date {} is after the hard due date {}. Pick an earlier due date or move the hard due date.", today.formatted, deadline.formatted)
                }
                task.dueOn = today
                return nil
            }
        case .priority(let level):
            return apply(L("Could not set the priority.")) { $0.priority = level; return nil }
        case .project:
            picker = TriagePickerModel(kind: .project)
            return .changed
        case .section:
            guard let id = current, let task = task(id) else { return nil }
            if task.projectID == nil {
                error = L("Pick a project first, then press return.")
                return nil
            }
            picker = TriagePickerModel(kind: .section)
            return .changed
        case .delegate:
            guard current != nil else { return nil }
            if persons.isEmpty {
                error = L("There is no one to delegate to. Add someone in People first.")
                return nil
            }
            picker = TriagePickerModel(kind: .person)
            return .changed
        case .pickerDown, .pickerUp:
            return nil
        case .escape:
            return .exit
        }
    }

    /// Dispatches a command on the current task; `mutate` returns a domain
    /// refusal reason, or `nil` on success.
    private func apply(_ message: String, _ mutate: (inout Task) -> String?) -> TriageAction? {
        guard let id = current, let index = tasks.firstIndex(where: { $0.id == id }) else { return nil }
        if let reason = refuseWritesWith {
            error = "\(message) \(reason)"
            return nil
        }
        var task = tasks[index]
        if let reason = mutate(&task) {
            error = "\(message) \(reason)"
            return nil
        }
        tasks[index] = task
        refreshQueue()
        return .changed
    }

    private func handlePicker(_ key: TriageKey) -> TriageAction? {
        switch key {
        case .escape:
            picker = nil
            return .changed
        case .accept:
            return confirmPicker()
        case .pickerDown:
            movePicker(1)
            return .changed
        case .pickerUp:
            movePicker(-1)
            return .changed
        default:
            return nil
        }
    }

    private func movePicker(_ delta: Int) {
        guard picker != nil else { return }
        let last = max(pickerMatches().count - 1, 0)
        picker!.selected = min(max(picker!.selected + delta, 0), last)
    }

    private func pickerMatches() -> [TriagePickerMatch] {
        guard let picker else { return [] }
        let folded = picker.query.lowercased()
        // Rust `str::contains("")` is true; Swift's `contains("")` is not.
        let matches = { (name: String) in folded.isEmpty || name.lowercased().contains(folded) }
        switch picker.kind {
        case .project:
            return projects
                .filter { !$0.archived && matches($0.name) }
                .sorted { ($0.name.lowercased(), $0.id) < ($1.name.lowercased(), $1.id) }
                .map { TriagePickerMatch(id: $0.id, name: $0.name) }
        case .section:
            guard let id = current, let project = task(id)?.projectID else { return [] }
            return sections
                .filter { $0.projectID == project && matches($0.name) }
                .sorted { ($0.position, $0.name.lowercased(), $0.id) < ($1.position, $1.name.lowercased(), $1.id) }
                .map { TriagePickerMatch(id: $0.id, name: $0.name) }
        case .person:
            return persons
                .filter { matches($0.name) }
                .sorted { ($0.name.lowercased(), $0.id) < ($1.name.lowercased(), $1.id) }
                .map { TriagePickerMatch(id: $0.id, name: $0.name) }
        }
    }

    private func confirmPicker() -> TriageAction? {
        guard let open = picker, let id = current, let index = tasks.firstIndex(where: { $0.id == id }) else { return nil }
        if open.kind == .section, tasks[index].projectID == nil {
            error = L("Pick a project first, then press return.")
            picker = nil
            return nil
        }
        let matches = pickerMatches()
        guard !matches.isEmpty else { return nil }
        let chosen = matches[min(open.selected, matches.count - 1)].id
        if let reason = refuseWritesWith {
            error = switch open.kind {
            case .project: LF("Could not assign the project. {}", reason)
            case .section: LF("Could not assign the section. {}", reason)
            case .person: LF("Could not delegate the task. {}", reason)
            }
            return nil
        }
        switch open.kind {
        case .project:
            if tasks[index].projectID != chosen { tasks[index].sectionID = nil }
            tasks[index].projectID = chosen
        case .section:
            tasks[index].sectionID = chosen
        case .person:
            tasks[index].state = .waiting
            tasks[index].assigneeID = chosen
            tasks[index].chaseOn = today.defaultChaseDate
        }
        picker = nil
        refreshQueue()
        return .changed
    }

    private func taskModel(_ id: String) -> TriageTaskModel? {
        guard let task = task(id) else { return nil }
        let project = task.projectID.flatMap { pid in projects.first { $0.id == pid }?.name }
        let section = task.sectionID.flatMap { sid in sections.first { $0.id == sid }?.name }
        return TriageTaskModel(
            id: task.id, title: task.title, titleSpans: task.titleSpans, priority: task.priority,
            project: project, section: section,
            dueLabel: task.dueOn.map { $0.dueLabel(today: today) },
            deadlineLabel: task.deadlineOn.map { $0.hardDueLabel(today: today) },
            hardDeadline: task.deadlineOn != nil,
            notesLine: task.notes?.split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces) }.first { !$0.isEmpty }
        )
    }
}

public extension MockTriageBackend {
    /// The gallery's sample inbox.
    static func sample(today: TriageWaitingDay = TriageWaitingDay(2026, 12, 4)) -> MockTriageBackend {
        MockTriageBackend(
            tasks: [
                Task(id: "01T1", title: "Reply to the landlord about the boiler service", priority: 2, projectID: "home", sectionID: "home-admin", dueOn: today.adding(days: 3), createdAt: 1),
                Task(id: "01T2", title: "Draft the Q1 roadmap one-pager", priority: 1, projectID: "work", deadlineOn: today.adding(days: -1), createdAt: 2, notes: "Start from last quarter's outline; Priya has the metrics."),
                Task(id: "01T3", title: "Book a dentist appointment", createdAt: 3),
                Task(id: "01T4", title: "Read the Rust 2027 edition notes", priority: 3, createdAt: 4),
                Task(id: "01T5", title: "Renew passport", createdAt: 5, snoozedUntil: today.adding(days: 2)),
            ],
            projects: [
                Project(id: "work", name: "Work"),
                Project(id: "home", name: "Home"),
                Project(id: "equipe", name: "Équipe"),
                Project(id: "old", name: "Archive2025", archived: true),
            ],
            sections: [
                Section(id: "home-admin", projectID: "home", name: "Admin", position: 0),
                Section(id: "home-garden", projectID: "home", name: "Garden", position: 1),
                Section(id: "work-ops", projectID: "work", name: "Ops", position: 0),
                Section(id: "work-plan", projectID: "work", name: "Planning", position: 1),
            ],
            persons: [
                Person(id: "priya", name: "Priya"),
                Person(id: "sam", name: "Sam"),
                Person(id: "noor", name: "Noor"),
            ],
            today: today
        )
    }
}

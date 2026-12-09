// A behaviourally faithful in-memory `ListBackend`, mirroring
// `TaskListViewModel` (refresh, selection, keys, completion, delegate picker,
// WIP cap) and the `TallyApp`/`TaskListView` calls the list makes (snooze,
// capture, drop, act_on_task). Used by the gallery and tests; it scales to
// 50,000 rows for performance checks.
//
// Domain rules here are copies for development only. The real app runs them
// in Rust (tally-core's controller) and this file never ships in its logic path.

@testable import TallyUI
import Foundation

@MainActor
public final class MockListBackend: ListBackend {
    // MARK: Fixture model

    public enum State: Equatable { case inbox, active, waiting, done, dropped }

    public struct MockTask: Equatable {
        public var id: String
        public var title: String
        public var state: State
        public var started: Bool
        public var priority: Int
        public var dueOn: Int?
        public var deadlineOn: Int?
        public var project: String?
        public var section: String?
        public var person: String?
        public var chaseOn: Int?
        /// Fixture day the snooze ends (09:00), nil when awake.
        public var snoozedUntilDay: Int?
        /// Creation order, for the index's tie-break.
        public var order: Int
        /// The repeat rule's label ("every 3 days"); empty when it does not repeat.
        public var repeatLabel = ""

        var snoozed: Bool { snoozedUntilDay != nil }

        /// The WIP meter's predicate: active and started.
        var isStarted: Bool { state == .active && started }
    }

    public struct MockProject: Equatable {
        public var id: String
        public var name: String
        public var color: String?
        public var icon: String?
        public var folder: String?
        public var archived: Bool
        /// Section ids and names, in position order.
        public var sections: [(id: String, name: String, icon: String?)]

        public static func == (a: MockProject, b: MockProject) -> Bool {
            a.id == b.id && a.name == b.name && a.color == b.color && a.icon == b.icon
                && a.folder == b.folder && a.archived == b.archived
                && a.sections.map(\.id) == b.sections.map(\.id)
        }
    }

    /// Days since the fixture epoch; `today` is Thursday 4 December 2026.
    public let today = 0
    public private(set) var tasks: [String: MockTask] = [:]
    public var projects: [MockProject]
    public var persons: [TaskList.Person]
    public var cap: UInt8 = 3
    /// Makes the next store write fail, to exercise refusal notices.
    public var failNextWrite: String?
    /// Every command dispatched, for tests ("complete <id>", …).
    public private(set) var log: [String] = []

    // MARK: View-model state (`TaskListViewModel` fields)

    private var query = ""
    private var selected: String?
    private var rows: [TaskList.Row] = []
    private var rowIDs: [String] = []
    private var rowIndex: [String: Int] = [:]
    private var headings: [TaskList.HeadingRow] = []
    private var viewFilter: TaskList.ViewFilter = .all
    private var showSnoozed = false
    /// Snoozed tasks this view would list with the toggle on.
    private var snoozedTotal = 0
    private var picker: (query: String, selected: Int)?
    private var completing: [String] = []
    private var error: String?
    private var revision: UInt64 = 0
    private var nextOrder = 0
    private var rowCache: [String: TaskList.Row] = [:]
    private var spanCache: [String: [InlineSpanModel]] = [:]

    // MARK: Setup

    public init(taskCount: Int = 60, filter: TaskList.ViewFilter = .all) {
        projects = Self.fixtureProjects
        persons = [
            TaskList.Person(id: "p-ana", name: "Ana"),
            TaskList.Person(id: "p-dmitri", name: "Dmitri"),
            TaskList.Person(id: "p-priya", name: "Priya"),
            TaskList.Person(id: "p-sam", name: "Sam Okafor"),
        ]
        seed(count: taskCount)
        viewFilter = filter
        refresh()
    }

    /// An empty vault (no tasks), for the empty state.
    public static func empty() -> MockListBackend {
        MockListBackend(taskCount: 0)
    }

    /// Adds one task directly, as fixture setup.
    @discardableResult
    public func addTask(
        _ title: String,
        state: State = .active,
        started: Bool = false,
        priority: Int = 4,
        project: String? = nil,
        section: String? = nil,
        dueOn: Int? = nil,
        snoozedUntilDay: Int? = nil,
        repeatLabel: String = ""
    ) -> String {
        nextOrder += 1
        let id = String(format: "01MOCK%020d", nextOrder)
        tasks[id] = MockTask(
            id: id, title: title, state: state, started: started, priority: priority,
            dueOn: dueOn, deadlineOn: nil, project: project, section: section,
            person: nil, chaseOn: nil, snoozedUntilDay: snoozedUntilDay, order: nextOrder,
            repeatLabel: repeatLabel
        )
        return id
    }

    /// Rebuilds the rows after fixture changes.
    public func reload() { refresh() }

    /// Makes a task repeat, as far as its row shows: the rule's label.
    public func setRepeatLabel(_ label: String, for id: String) {
        tasks[id]?.repeatLabel = label
    }

    // MARK: ListBackend

    public func snapshot() -> TaskList.Snapshot {
        let header = viewFilter.projectID.flatMap { id in projects.first { $0.id == id } }.map { project in
            TaskList.ProjectHeader(
                id: project.id, name: project.name, color: project.color,
                icon: project.icon, folder: project.folder
            )
        }
        let pickerModel = picker.map { picker in
            TaskList.DelegatePicker(
                query: picker.query, selected: picker.selected,
                matches: delegateMatches(picker.query), chaseOn: Self.date(today + 4)
            )
        }
        return TaskList.Snapshot(
            query: query,
            selected: selected,
            rows: rows,
            rowsRevision: revision,
            headings: headings,
            viewFilter: viewFilter,
            inboxCount: inboxCount,
            wip: TaskList.Wip(started: startedCount, cap: cap),
            delegatePicker: pickerModel,
            completing: completing,
            error: error,
            projectHeader: header,
            todayLabel: "Thursday, 4 December",
            showSnoozed: showSnoozed,
            snoozedCount: UInt32(snoozedTotal)
        )
    }

    public func handleKeyInMode(_ key: TaskList.ViewKey, searchFocused: Bool) -> TaskList.ViewAction? {
        if searchFocused {
            error = nil
            switch key {
            case .enter: return .focusList
            case .escape:
                query = ""
                // `TaskListView::apply` refreshes the rows after ClearSearch.
                refresh()
                return .clearSearch
            default: break
            }
        }
        return handleKey(key)
    }

    private func handleKey(_ key: TaskList.ViewKey) -> TaskList.ViewAction? {
        error = nil
        switch key {
        case .up: moveBy(-1); return nil
        case .down: moveBy(1); return nil
        case .enter: return completeSelected()
        case .drop: return dropSelected()
        case .start: return startSelected()
        case .cmdK: return .focusSearch
        case .escape:
            query = ""
            refresh()
            return .clearSearch
        case .snooze:
            guard let selected else { return nil }
            // `s` on a snoozed row wakes it; on an awake row it snoozes.
            if tasks[selected]?.snoozed == true {
                tasks[selected]?.snoozedUntilDay = nil
                log.append("wake \(selected)")
                refresh()
                return nil
            }
            return .snooze(selected)
        case .delegate:
            openDelegatePicker()
            return nil
        case let .priority(level):
            guard let selected else { return nil }
            _ = actOnTask(selected, .setPriority(level))
            return nil
        }
    }

    public func setShowSnoozed(_ on: Bool) {
        guard showSnoozed != on else { return }
        showSnoozed = on
        refresh()
    }

    public func setQuery(_ query: String) {
        self.query = query
        refresh()
    }

    public func select(_ id: String) -> Bool {
        guard rowIndex[id] != nil else { return false }
        selected = id
        return true
    }

    public func handleSidebar(_ filter: TaskList.ViewFilter) -> TaskList.ViewAction? {
        guard filter != viewFilter else { return nil }
        viewFilter = filter
        refresh()
        selected = nil
        return .filter(filter)
    }

    public func beginComplete(_ id: String) -> Bool {
        guard !completing.contains(id), let position = rowIndex[id] else { return false }
        completing.append(id)
        if selected == id {
            let open = { (row: TaskList.Row) in !self.completing.contains(row.id) }
            selected = rows[(position + 1)...].first(where: open)?.id
                ?? rows[..<position].last(where: open)?.id
        }
        return true
    }

    public func finishCompletion(_ id: String) -> String? {
        guard let index = completing.firstIndex(of: id) else { return nil }
        completing.remove(at: index)
        let result = dispatchComplete(id)
        refresh()
        return result.map { LF("Could not complete the task. {}", $0) }
    }

    public func flushCompletions() {
        let pending = completing
        completing.removeAll()
        guard !pending.isEmpty else { return }
        for id in pending { _ = dispatchComplete(id) }
        refresh()
    }

    public func snooze(_ id: String) -> String? {
        guard let task = tasks[id] else { return LF("no task with id {}", id) }
        if task.state == .waiting { return L("Waiting tasks keep their chase date. Change the chase date instead.") }
        if let failure = takeFailure() { return failure }
        if task.started {
            return L("A started task cannot be snoozed. Complete or drop it first.")
        }
        tasks[id]?.snoozedUntilDay = today + 1
        log.append("snooze \(id)")
        refresh()
        return nil
    }

    public func actOnTask(_ id: String, _ command: TaskList.TaskCommand) -> Bool {
        guard tasks[id] != nil, takeFailure() == nil else { return false }
        switch command {
        case .complete:
            guard dispatchComplete(id) == nil else { return false }
        case .setDueToday:
            tasks[id]?.dueOn = today
            log.append("due-today \(id)")
        case let .setPriority(priority):
            tasks[id]?.priority = priority
            log.append("priority \(priority) \(id)")
        case .snoozeTomorrow:
            guard snooze(id) == nil else { return false }
        case .drop:
            tasks[id]?.state = .dropped
            log.append("drop \(id)")
        }
        rowCache[id] = nil
        refresh()
        return true
    }

    public func capture(_ text: String, project: String?) throws {
        if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            throw BackendError(message: L("Add a title, then try again."))
        }
        if let failure = takeFailure() {
            throw BackendError(message: failure)
        }
        if let project, projects.first(where: { $0.id == project })?.archived ?? true {
            throw BackendError(message: L("That project is archived. Restore it first."))
        }
        // `CaptureToday`: the Today list's composer dates the task today.
        let dueToday = project == nil && viewFilter == .today
        let id = addTask(text, state: .inbox, project: project, dueOn: dueToday ? today : nil)
        log.append(project.map { "capture-in \($0) \(id)" } ?? (dueToday ? "capture-today \(id)" : "capture \(id)"))
        refresh()
    }

    public func adjustWipCap(_ delta: Int8) -> Bool {
        let target = UInt8(max(1, min(32, Int(cap) + Int(delta))))
        guard target != cap else { return false }
        if let failure = takeFailure() {
            error = LF("Could not change the WIP cap. {}", failure)
            return false
        }
        cap = target
        log.append("cap \(target)")
        refresh()
        return true
    }

    public func handleDelegatePicker(_ key: TaskList.DelegatePickerKey) -> Bool {
        error = nil
        switch key {
        case .cancel:
            picker = nil
        case .next, .prev:
            guard var current = picker else { return false }
            let last = max(0, delegateMatches(current.query).count - 1)
            current.selected = key == .next ? min(current.selected + 1, last) : max(current.selected - 1, 0)
            picker = current
        case .backspace:
            if picker != nil {
                if !picker!.query.isEmpty { picker!.query.removeLast() }
                picker!.selected = 0
            }
        case let .char(ch):
            if picker != nil {
                picker!.query.append(ch)
                picker!.selected = 0
            }
        case .confirm:
            guard let id = selected, let current = picker else {
                picker = nil
                return false
            }
            let matches = delegateMatches(current.query)
            guard !matches.isEmpty else { return false }
            let person = matches[min(current.selected, matches.count - 1)]
            if let failure = takeFailure() {
                error = LF("Could not delegate the task. {}", failure)
                return false
            }
            tasks[id]?.state = .waiting
            tasks[id]?.person = person.id
            tasks[id]?.chaseOn = today + 4
            rowCache[id] = nil
            log.append("delegate \(id) \(person.id)")
            picker = nil
            refresh()
            return true
        }
        return false
    }

    public func closeDelegatePicker() { picker = nil }

    public func dropTask(_ id: String, on target: TaskList.DropTarget) -> TaskList.DropOutcome {
        guard let task = tasks[id] else { return .unchanged }
        let destination: String? = switch target {
        case let .project(project): project
        case .inbox: nil
        }
        guard task.project != destination else { return .unchanged }
        if let destination, projects.first(where: { $0.id == destination })?.archived ?? true {
            return .refused(L("That project is archived. Restore it first."))
        }
        if let failure = takeFailure() { return .refused(failure) }
        let previous = task.project.flatMap { project in projects.first { $0.id == project }?.name }
        tasks[id]?.project = destination
        tasks[id]?.section = nil
        rowCache[id] = nil
        log.append("assign-project \(id) \(destination ?? "none")")
        refresh()
        if target == .inbox, let previous {
            return .moved(notice: LF("Removed from {}; still open under All", previous))
        }
        return .moved(notice: nil)
    }

    public func insertSection(project: String, name: String, after: String?) -> String? {
        guard let index = projects.firstIndex(where: { $0.id == project }), !projects[index].archived else {
            return L("That project is archived. Restore it first.")
        }
        if let failure = takeFailure() { return failure }
        let trimmed = Self.collapsed(name)
        if let refusal = Self.nameRefusal(trimmed) { return refusal }
        if projects[index].sections.contains(where: { $0.name.lowercased() == trimmed.lowercased() }) {
            return LF("A {} with that name already exists. Pick another name.", "section")
        }
        var place = 0
        if let after {
            guard let found = projects[index].sections.firstIndex(where: { $0.id == after }) else {
                return LF("no section with id {}", after)
            }
            place = found + 1
        }
        nextSection += 1
        projects[index].sections.insert(("se-new-\(nextSection)", trimmed, nil), at: place)
        log.append("section \(project) \(trimmed) after \(after ?? "top")")
        refresh()
        return nil
    }

    public func moveSection(_ section: String, to position: Int) -> String? {
        guard let index = projects.firstIndex(where: { $0.sections.contains { $0.id == section } }),
              let from = projects[index].sections.firstIndex(where: { $0.id == section }) else {
            return LF("no section with id {}", section)
        }
        if let failure = takeFailure() { return failure }
        let moved = projects[index].sections.remove(at: from)
        projects[index].sections.insert(moved, at: min(max(0, position), projects[index].sections.count))
        log.append("moveSection \(section) \(position)")
        refresh()
        return nil
    }

    public func assignSection(task: String, section: String?) -> String? {
        guard var found = tasks[task] else { return LF("no task with id {}", task) }
        if let failure = takeFailure() { return failure }
        if let section, !projects.contains(where: { $0.id == found.project && $0.sections.contains { $0.id == section } }) {
            return LF("no section with id {}", section)
        }
        found.section = section
        tasks[task] = found
        log.append("assignSection \(task) \(section ?? "none")")
        refresh()
        return nil
    }

    public func setDate(task: String, deadline: Bool, date: String?) -> String? {
        guard var found = tasks[task] else { return LF("no task with id {}", task) }
        if let failure = takeFailure() { return failure }
        let day = date.flatMap(Self.dayNumber(iso:))
        if deadline {
            found.deadlineOn = day
            if let due = found.dueOn, let day, day < due { found.dueOn = nil }
        } else {
            if let day, let deadline = found.deadlineOn, day > deadline {
                return L("The due date is after the hard due date.")
            }
            found.dueOn = day
        }
        tasks[task] = found
        log.append("setDate \(task) \(deadline ? "deadline" : "due") \(date ?? "none")")
        rowCache.removeAll()
        refresh()
        return nil
    }

    /// The fixture's day number for an ISO date (`YYYY-MM-DD`): days since
    /// Thursday 4 December 2026, the mock's `today` (0).
    static func dayNumber(iso: String) -> Int? {
        let parts = iso.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3 else { return nil }
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        guard let date = calendar.date(from: DateComponents(year: parts[0], month: parts[1], day: parts[2])),
              let epoch = calendar.date(from: DateComponents(year: 2026, month: 12, day: 4)) else { return nil }
        return calendar.dateComponents([.day], from: epoch, to: date).day
    }

    public func renameProject(_ project: String, to name: String) -> String? {
        guard let index = projects.firstIndex(where: { $0.id == project }) else {
            return LF("no project with id {}", project)
        }
        if let failure = takeFailure() { return failure }
        let trimmed = Self.collapsed(name)
        if let refusal = Self.nameRefusal(trimmed) { return refusal }
        if projects.contains(where: { $0.id != project && $0.name.lowercased() == trimmed.lowercased() }) {
            return LF("A {} with that name already exists. Pick another name.", "project")
        }
        projects[index].name = trimmed
        log.append("rename \(project) \(trimmed)")
        rowCache.removeAll()
        refresh()
        return nil
    }

    private var nextSection = 0

    /// `validate_entity_name`: trimmed, inner whitespace runs collapsed to one space.
    static func collapsed(_ name: String) -> String {
        name.split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }

    /// Project and section names: not empty, at most 100 characters.
    static func nameRefusal(_ name: String) -> String? {
        if name.isEmpty { return L("Add a name, then try again.") }
        if name.count > 100 {
            return LF("That name is too long: {} characters, limit {}. Shorten it and try again.", String(name.count), "100")
        }
        return nil
    }

    public func setProjectColor(_ project: String, color: String?) -> String? {
        guard let index = projects.firstIndex(where: { $0.id == project }) else {
            return LF("no project with id {}", project)
        }
        if let failure = takeFailure() { return failure }
        projects[index].color = color
        log.append("colour \(project) \(color ?? "none")")
        rowCache.removeAll()
        refresh()
        return nil
    }

    // MARK: Rules (copies of the Rust behaviour, for the mock only)

    /// `refresh_summaries`: counts rebuilt with the rows, never per snapshot.
    private var startedCount: UInt32 = 0
    private var inboxCount: UInt32 = 0

    private func takeFailure() -> String? {
        defer { failNextWrite = nil }
        return failNextWrite
    }

    /// `Command::Complete`; returns the localized refusal.
    private func dispatchComplete(_ id: String) -> String? {
        guard let task = tasks[id] else { return LF("no task with id {}", id) }
        if let failure = takeFailure() { return failure }
        if task.state == .done || task.state == .dropped {
            return LF("Cannot {} a task in the {} state. Choose another task or action.", "complete", task.state == .done ? "done" : "dropped")
        }
        tasks[id]?.state = .done
        log.append("complete \(id)")
        return nil
    }

    private func completeSelected() -> TaskList.ViewAction? {
        guard let id = selected else { return nil }
        if let failure = dispatchComplete(id) {
            error = LF("Could not complete the task. {}", failure)
            return nil
        }
        refresh()
        return .complete(id)
    }

    private func dropSelected() -> TaskList.ViewAction? {
        guard let id = selected else { return nil }
        if let failure = takeFailure() {
            error = LF("Could not drop the task. {}", failure)
            return nil
        }
        tasks[id]?.state = .dropped
        log.append("drop \(id)")
        refresh()
        return .drop(id)
    }

    private func startSelected() -> TaskList.ViewAction? {
        guard let id = selected, let task = tasks[id] else { return nil }
        if task.state == .waiting || task.state == .done || task.state == .dropped {
            error = LF("Could not start the task. {}", LF("Cannot {} a task in the {} state. Choose another task or action.", "start", "waiting"))
            return nil
        }
        if startedCount >= UInt32(cap) {
            error = LF("Could not start the task. {}", LF("You already have {} started and the cap is {}. Finish or drop one first.", String(startedCount), String(cap)))
            return nil
        }
        if let failure = takeFailure() {
            error = LF("Could not start the task. {}", failure)
            return nil
        }
        tasks[id]?.state = .active
        tasks[id]?.started = true
        rowCache[id] = nil
        log.append("start \(id)")
        refresh()
        return .start(id)
    }

    private func openDelegatePicker() {
        error = nil
        guard let id = selected else {
            error = L("Select a task first.")
            return
        }
        guard let task = tasks[id] else {
            error = LF("no task with id {}", id)
            return
        }
        switch task.state {
        case .inbox, .active: break
        case .waiting:
            error = L("That task is already waiting on someone. Pick another task.")
            return
        case .done, .dropped:
            error = LF("Cannot {} a task in the {} state. Choose another task or action.", "delegate", task.state == .done ? "done" : "dropped")
            return
        }
        if persons.isEmpty {
            error = L("There is no one to delegate to. Add someone in People first.")
            return
        }
        picker = (query: "", selected: 0)
    }

    private func delegateMatches(_ query: String) -> [TaskList.Person] {
        let folded = query.lowercased()
        return persons
            .filter { folded.isEmpty || $0.name.lowercased().contains(folded) }
            .sorted { ($0.name.lowercased(), $0.id) < ($1.name.lowercased(), $1.id) }
    }

    private func moveBy(_ delta: Int) {
        guard !rows.isEmpty else {
            selected = nil
            return
        }
        guard let current = selected.flatMap({ rowIndex[$0] }) else {
            selected = delta < 0 ? rows.last?.id : rows.first?.id
            return
        }
        selected = rows[max(0, min(rows.count - 1, current + delta))].id
    }

    /// `TaskListViewModel::refresh`.
    private func refresh() {
        let previous = selected
        let previousIndex = previous.flatMap { rowIndex[$0] }
        let text = query.trimmingCharacters(in: .whitespaces).lowercased()
        // Inbox and Waiting never list snoozed work.
        let listsSnoozed = showSnoozed && ![.inbox, .waiting].contains(viewFilter)
        let inView = tasks.values.filter { task in
            switch viewFilter {
            case .inbox: guard task.state == .inbox else { return false }
            case .waiting: guard task.state == .waiting else { return false }
            case let .project(id):
                guard task.project == id, [.inbox, .active, .waiting].contains(task.state) else { return false }
            case .today:
                // Due today or earlier, or started (the Rust Today predicate).
                guard [.inbox, .active, .waiting].contains(task.state),
                      task.isStarted || task.dueOn.map({ $0 <= today }) == true else { return false }
            case .all:
                guard [.inbox, .active, .waiting].contains(task.state) else { return false }
            }
            return text.isEmpty || task.title.lowercased().contains(text)
        }
        var visible = inView.filter { !$0.snoozed || listsSnoozed }
        // Counted whether or not they are listed, so the header can say they exist.
        snoozedTotal = [.inbox, .waiting].contains(viewFilter) ? 0 : inView.filter(\.snoozed).count
        // The index orders by priority, then due date, then creation.
        visible.sort { a, b in
            if a.priority != b.priority { return a.priority < b.priority }
            if (a.dueOn ?? .max) != (b.dueOn ?? .max) { return (a.dueOn ?? .max) < (b.dueOn ?? .max) }
            return a.order < b.order
        }
        if viewFilter == .all || viewFilter == .today {
            // Started work first, keeping the index order inside each group.
            // Snoozed rows are the outermost key: they follow every awake row.
            visible = visible.enumerated()
                .sorted {
                    ($0.element.snoozed ? 1 : 0, $0.element.isStarted ? 0 : 1, $0.offset)
                        < ($1.element.snoozed ? 1 : 0, $1.element.isStarted ? 0 : 1, $1.offset)
                }
                .map(\.element)
        }
        if viewFilter == .waiting {
            visible.sort { a, b in
                let aDue = (a.chaseOn ?? .max) <= today, bDue = (b.chaseOn ?? .max) <= today
                if aDue != bDue { return aDue }
                if (a.chaseOn ?? .max) != (b.chaseOn ?? .max) { return (a.chaseOn ?? .max) < (b.chaseOn ?? .max) }
                return a.title.lowercased() < b.title.lowercased()
            }
        }
        var projectSections: [(id: String, name: String, icon: String?)] = []
        if let id = viewFilter.projectID, let project = projects.first(where: { $0.id == id }) {
            projectSections = project.sections
            let positions = Dictionary(uniqueKeysWithValues: project.sections.enumerated().map { ($1.id, $0) })
            let keyed = visible.enumerated().map { (offset, task) in
                (task, task.snoozed ? 1 : 0, task.section.flatMap { positions[$0] } ?? .max, task.isStarted ? 0 : 1, offset)
            }
            visible = keyed.sorted { ($0.1, $0.2, $0.3, $0.4) < ($1.1, $1.2, $1.3, $1.4) }.map(\.0)
        }
        rows = visible.map(row(for:))
        rowIDs = rows.map(\.id)
        rowIndex = Dictionary(uniqueKeysWithValues: rowIDs.enumerated().map { ($1, $0) })
        // `section_headings`: section order, empty sections included (anchored
        // where their tasks would start) unless a search is running.
        headings = []
        var firstRow: [String: Int] = [:]
        var firstLoose: Int?
        for (index, task) in visible.enumerated() {
            if let section = task.section, projectSections.contains(where: { $0.id == section }) {
                if firstRow[section] == nil { firstRow[section] = index }
            } else if firstLoose == nil {
                firstLoose = index
            }
        }
        let showEmpty = query.trimmingCharacters(in: .whitespaces).isEmpty
        var nextAnchor = firstLoose ?? visible.count
        for section in projectSections.reversed() {
            let at: Int
            if let found = firstRow[section.id] {
                at = found
            } else if showEmpty {
                at = nextAnchor
            } else {
                continue
            }
            nextAnchor = at
            headings.insert(TaskList.HeadingRow(at: at, section: section.id, name: section.name, icon: section.icon), at: 0)
        }
        if let at = firstLoose, !headings.isEmpty {
            headings.append(TaskList.HeadingRow(at: at, section: nil, name: L("No section")))
        }
        revision &+= 1
        startedCount = UInt32(tasks.values.filter { $0.started && $0.state == .active }.count)
        inboxCount = UInt32(tasks.values.filter { $0.state == .inbox && !$0.snoozed }.count)
        // `selection_after_refresh`.
        if rows.isEmpty {
            selected = nil
        } else if let previous, rowIndex[previous] != nil {
            selected = previous
        } else {
            selected = rows[min(previousIndex ?? 0, rows.count - 1)].id
        }
        if picker != nil, selected.map({ rowIndex[$0] == nil }) ?? true { picker = nil }
        error = nil
    }

    private func row(for task: MockTask) -> TaskList.Row {
        let dueLabel = task.dueOn.map { Self.listDueLabel($0) } ?? ""
        let snoozedLabel = task.snoozedUntilDay.map { LF("snoozed until {} {}", Self.relativeDate($0), "09:00") } ?? ""
        let dueTone: TaskList.Row.DueTone = task.dueOn.map { $0 < today ? .overdue : ($0 == today ? .today : .none) } ?? .none
        if let cached = rowCache[task.id], cached.title == task.title, cached.started == task.isStarted,
           cached.dueLabel == dueLabel, cached.dueTone == dueTone, cached.snoozedLabel == snoozedLabel,
           cached.repeatLabel == task.repeatLabel { return cached }
        let spans: [InlineSpanModel]
        if let cached = spanCache[task.title] {
            spans = cached
        } else {
            spans = MockInlineParser.parse(task.title)
            spanCache[task.title] = spans
        }
        let row = TaskList.Row(id: task.id, title: task.title, titleSpans: spans, meta: meta(for: task), priority: "P\(task.priority)",
                              started: task.isStarted, dueLabel: dueLabel, dueTone: dueTone,
                              snoozedLabel: snoozedLabel, repeatLabel: task.repeatLabel)
        rowCache[task.id] = row
        return row
    }

    /// `meta_line`.
    private func meta(for task: MockTask) -> String {
        // The ring carries the priority; the meta starts with the deadline, else the project.
        var parts: [String] = []
        if let deadline = task.deadlineOn {
            parts.append(LF("by {}", Self.relativeDate(deadline)))
        }
        // A project view drops the project and the section (L4): the title and
        // the section headings say them.
        if !viewFilter.isProject, let project = task.project.flatMap({ id in projects.first { $0.id == id } }) {
            parts.append(project.name)
            if let section = task.section.flatMap({ id in project.sections.first { $0.id == id } }) {
                parts.append(section.name)
            }
        }
        if task.state == .waiting {
            if let person = task.person.flatMap({ id in persons.first { $0.id == id } }) {
                parts.append("→ " + person.name)
            }
            if let chase = task.chaseOn {
                if chase < today { parts.append(Self.stripLead(L(" · to chase"))) } else if chase == today { parts.append(Self.stripLead(L(" · chase today"))) }
            }
        }
        return parts.joined(separator: " · ")
    }

    /// The table keeps the " · " lead of the Waiting suffixes; the join supplies it.
    private static func stripLead(_ text: String) -> String {
        text.hasPrefix(" · ") ? String(text.dropFirst(3)) : text
    }

    /// `list_due_label`: "Today", "Tomorrow", a weekday, a date; "From yesterday" for a past day.
    static func listDueLabel(_ day: Int) -> String {
        switch day {
        case ..<0:
            var components = DateComponents(year: 2026, month: 12, day: 4)
            components.day! += day
            let date = Calendar(identifier: .gregorian).date(from: components) ?? Date()
            let formatter = DateFormatter()
            formatter.dateFormat = day >= -6 ? "EEE" : "d MMM"
            return LF("From {}", day == -1 ? L("yesterday") : formatter.string(from: date))
        case 0: return L("Today")
        case 1: return L("Tomorrow")
        default: return relativeDate(day)
        }
    }

    /// A fixture day as a short numeric date ("08/12/2026" style).
    /// `relative_date`: "yesterday", "today", "tomorrow", a weekday 2 to 6 days
    /// ahead, otherwise "12 Dec".
    static func relativeDate(_ day: Int) -> String {
        let delta = day
        switch delta {
        case -1: return L("yesterday")
        case 0: return L("today")
        case 1: return L("tomorrow")
        default:
            var components = DateComponents(year: 2026, month: 12, day: 4)
            components.day! += day
            let date = Calendar(identifier: .gregorian).date(from: components) ?? Date()
            let formatter = DateFormatter()
            formatter.dateFormat = (2...6).contains(delta) ? "EEE" : "d MMM"
            return formatter.string(from: date)
        }
    }

    static func date(_ day: Int) -> String {
        var components = DateComponents(year: 2026, month: 12, day: 4)
        components.day! += day
        let date = Calendar(identifier: .gregorian).date(from: components) ?? Date()
        let formatter = DateFormatter()
        formatter.dateFormat = "dd/MM"
        return formatter.string(from: date)
    }

    // MARK: Fixtures

    static let fixtureProjects: [MockProject] = [
        MockProject(id: "pr-planning", name: "Planning", color: "#42647F", icon: "tabler:map", folder: "Work", archived: false,
                    sections: [("se-roadmap", "Roadmap", "tabler:route"), ("se-reviews", "Reviews", "tabler:eye"), ("se-hiring", "Hiring", nil)]),
        MockProject(id: "pr-sync", name: "Sync", color: "#6F8F72", icon: "tabler:refresh", folder: "Work", archived: false,
                    sections: [("se-protocol", "Protocol", "tabler:plug"), ("se-testing", "Testing", nil)]),
        MockProject(id: "pr-home", name: "Home", color: "#B4832F", icon: "tabler:home", folder: "Personal", archived: false,
                    sections: []),
        MockProject(id: "pr-old", name: "Old launch", color: nil, icon: nil, folder: nil, archived: true, sections: []),
    ]

    static let fixtureTitles: [(String, String?, String?)] = [
        ("Draft the **Q1 roadmap** for sync", "pr-planning", "se-roadmap"),
        ("Review the *onboarding* metrics", "pr-planning", "se-reviews"),
        ("Write up the planning retro", "pr-planning", "se-reviews"),
        ("Shortlist candidates for the `iOS` role", "pr-planning", "se-hiring"),
        ("Spec the merge rules for ~~weekly~~ recurring tasks", "pr-sync", "se-protocol"),
        ("Fix the clock skew test in `sync_tests.rs`", "pr-sync", "se-testing"),
        ("Benchmark the **delta encoder**", "pr-sync", "se-protocol"),
        ("Read [the CRDT paper](https://example.com/crdt)", "pr-sync", nil),
        ("Book the boiler service", "pr-home", nil),
        ("Pay the *council tax*", "pr-home", nil),
        ("Call Ana about the weekend", nil, nil),
        ("Renew passport — **before March**", nil, nil),
        ("Buy milk", nil, nil),
        ("Reply to Dmitri's _design review_", nil, nil),
        ("Plan the team offsite", "pr-planning", "se-roadmap"),
        ("Update the hiring scorecard", "pr-planning", "se-hiring"),
        ("Profile the cold sync path", "pr-sync", "se-testing"),
        ("Water the plants", "pr-home", nil),
        ("Collect the planning inputs", "pr-planning", nil),
    ]

    private func seed(count: Int) {
        guard count > 0 else { return }
        tasks.reserveCapacity(count)
        for n in 0..<count {
            let (title, project, section) = Self.fixtureTitles[n % Self.fixtureTitles.count]
            let round = n / Self.fixtureTitles.count
            let state: State = n % 11 == 3 ? .inbox : (n % 13 == 5 ? .waiting : .active)
            let id = addTask(
                round == 0 ? title : "\(title) (\(round + 1))",
                state: state,
                started: n == 1 || n == 6,
                priority: [2, 3, 4, 1, 4, 3, 2, 4][n % 8],
                project: project,
                section: section,
                dueOn: n % 5 == 0 ? (n % 3) - 1 : (n == 3 || n == 8 ? 0 : (n % 7 == 2 ? 3 : nil))
            )
            if state == .waiting {
                tasks[id]?.person = persons[n % persons.count].id
                tasks[id]?.chaseOn = n % 2 == 0 ? today - 1 : today
            }
        }
    }
}

// A realistic stand-in for the Rust view model (tally-app's
// TaskListViewModel), so the views can be built and measured before the
// bridge exists. Behaviour mirrors the Rust code where it matters to the UI:
//
// - Enter completes the selected task; the row goes away and the selection
//   moves to the row that took its place, or the new last row
//   (`complete_selected`).
// - Space starts the task, refusing at the WIP cap with the Rust wording;
//   s snoozes it (hidden), x drops it; Escape clears the search.
// - Choosing a sidebar row filters the list, sets the title and the active id,
//   and adds section headings in project views.
//
// Cost model: every task's row model is built once, and the fields filtering
// reads live in compact parallel arrays. Moving the selection is O(1);
// completing, dropping or snoozing is one O(rows) array removal; filtering and
// searching are one linear pass. Nothing is quadratic, so 50,000 rows stay
// fast. TALLY_SPIKE_ROWS=N picks the task count (default 60).

import Darwin
import Foundation

@MainActor
final class MockBackend: TallyBackend {
    static func requestedRowCount() -> Int {
        guard let raw = ProcessInfo.processInfo.environment["TALLY_SPIKE_ROWS"] else { return 60 }
        guard let count = Int(raw), count >= 0 else {
            Trace.log("mock: ignoring TALLY_SPIKE_ROWS=\(raw); using 60")
            return 60
        }
        return count
    }

    // MARK: - Model

    private enum State: UInt8 {
        case inbox, open, started, waiting, snoozed, done, dropped

        var isLive: Bool { rawValue <= State.waiting.rawValue }
    }

    private enum Filter: Equatable {
        case all, inbox, today, waiting
        case project(Int)
        case folder(Int)
    }

    private struct Counts {
        var all = 0, inbox = 0, today = 0, waiting = 0, started = 0
        var projects = [Int](repeating: 0, count: Fixtures.projects.count)
    }

    private static let none: Int8 = -1
    private static let undated = Int16.max
    private static let folderOfProject: [Int8] = Fixtures.projects.map { Int8($0.folder ?? -1) }

    private let wipCap: UInt8 = 8
    private let days = DayLabels(range: -14...60)
    private var random = SeededRandom(seed: 0x7A11_5EED)

    // Every task ever created, as parallel arrays indexed by creation order.
    private var titles: [String] = []
    private var priorities: [UInt8] = []
    private var projects: [Int8] = []
    private var sections: [Int8] = []
    private var people: [Int8] = []
    private var states: [State] = []
    /// Day offset from today; `undated` when there is no date.
    private var dues: [Int16] = []
    /// Meta without the state prefix.
    private var baseMetas: [String] = []
    private var rowModels: [TaskRowModel] = []
    /// Lowercased UTF-8 titles, built on the first search.
    private var lowered: [[UInt8]]?

    /// All task indices in display order (priority, due date, creation).
    private var order: [Int] = []
    private var byID: [String: Int] = [:]
    private var counts = Counts()
    private var sidebar: [SidebarItemModel] = []

    private var filter: Filter = .all
    private var query = ""
    private var needle: [UInt8] = []

    /// Task indices on screen, parallel to `rows`.
    private var visible: [Int] = []
    private var rows: [TaskRowModel] = []
    private var headings: [HeadingModel] = []
    /// Position in `rows`.
    private var selected: Int?
    private var error: String?

    init(rowCount: Int) {
        generate(rowCount)
        rebuildSidebar()
        rebuildVisible(keeping: nil)
    }

    // MARK: - TallyBackend

    func snapshot() -> ListSnapshot {
        ListSnapshot(
            rows: rows,
            headings: headings,
            selectedID: selected.map { rows[$0].id },
            title: title,
            query: query,
            sidebar: sidebar,
            activeSidebarID: activeSidebarID,
            wip: (UInt32(counts.started), wipCap),
            error: error
        )
    }

    func send(_ key: ListKey) -> ListSnapshot {
        error = nil
        switch key {
        case .up:
            if let current = selected {
                selected = max(current - 1, 0)
            } else if !rows.isEmpty {
                selected = 0
            }
        case .down:
            if let current = selected {
                selected = min(current + 1, rows.count - 1)
            } else if !rows.isEmpty {
                selected = 0
            }
        case .enter:
            if let task = selectedTask { transition(task, to: .done) }
        case .drop:
            if let task = selectedTask { transition(task, to: .dropped) }
        case .snooze:
            if let task = selectedTask { transition(task, to: .snoozed) }
        case .start:
            if let task = selectedTask { start(task) }
        case .escape:
            if !query.isEmpty { applyQuery("") }
        }
        return snapshot()
    }

    func select(id: String) -> ListSnapshot {
        if let task = byID[id], let position = position(of: task) {
            selected = position
        }
        return snapshot()
    }

    func chooseSidebar(id: String) -> ListSnapshot {
        guard let next = filter(forSidebarID: id) else { return snapshot() }
        error = nil
        filter = next
        rebuildVisible(keeping: nil)
        return snapshot()
    }

    func setQuery(_ query: String) -> ListSnapshot {
        applyQuery(query)
        return snapshot()
    }

    func capture(_ text: String) throws -> ListSnapshot {
        var priority = 4
        var words: [Substring] = []
        for word in text.split(whereSeparator: \.isWhitespace) {
            let lower = word.lowercased()
            if lower.count == 2, lower.first == "p", let level = Int(lower.dropFirst()), (1...4).contains(level) {
                priority = level
            } else {
                words.append(word)
            }
        }
        let title = words.joined(separator: " ")
        guard !title.isEmpty else {
            throw BackendError(message: "could not capture the task: the title is empty")
        }
        let project: Int? = if case let .project(index) = filter { index } else { nil }
        let index = addTask(
            title: title, priority: priority, project: project, section: nil,
            person: nil, state: project == nil ? .inbox : .open, due: nil
        )
        // Keep the global order sorted: binary search for the insertion point.
        var low = 0, high = order.count
        while low < high {
            let mid = (low + high) / 2
            if precedes(order[mid], index) { low = mid + 1 } else { high = mid }
        }
        order.insert(index, at: low)
        count(index, 1)
        rebuildSidebar()
        error = nil
        rebuildVisible(keeping: isShown(index) ? index : selectedTask)
        return snapshot()
    }

    func complete(id: String) -> ListSnapshot {
        error = nil
        if let task = byID[id], states[task].isLive {
            transition(task, to: .done)
        } else {
            error = "could not complete the task: it no longer exists"
        }
        return snapshot()
    }

    // MARK: - Actions

    private var selectedTask: Int? {
        selected.map { visible[$0] }
    }

    private func start(_ index: Int) {
        if states[index] == .started {
            error = "could not start the task: it is already started"
            return
        }
        if counts.started >= Int(wipCap) {
            error = "could not start the task: cannot start another task: \(counts.started) already started, cap is \(wipCap)"
            return
        }
        transition(index, to: .started)
    }

    /// Moves a task to `state`, keeps counts and the sidebar current, and
    /// updates or removes its row.
    private func transition(_ index: Int, to state: State) {
        count(index, -1)
        states[index] = state
        rowModels[index] = rowModel(index)
        count(index, 1)
        rebuildSidebar()
        guard let position = position(of: index) else { return }
        if isShown(index) {
            rows[position] = rowModels[index]
        } else {
            removeRow(at: position)
        }
    }

    /// Removes one row, keeping headings and the selection consistent the way
    /// `complete_selected` does: the selection stays at the same position (the
    /// next row slides up), or moves to the new last row.
    private func removeRow(at position: Int) {
        visible.remove(at: position)
        rows.remove(at: position)
        var kept: [HeadingModel] = []
        kept.reserveCapacity(headings.count)
        for heading in headings {
            let before = heading.beforeIndex > position ? heading.beforeIndex - 1 : heading.beforeIndex
            kept.append(HeadingModel(beforeIndex: before, name: heading.name))
        }
        // A heading whose section emptied now shares its index with the next
        // one, or sits past the end; drop it.
        headings = kept.enumerated().compactMap { offset, heading in
            let end = offset + 1 < kept.count ? kept[offset + 1].beforeIndex : rows.count
            return heading.beforeIndex < end ? heading : nil
        }
        if let current = selected {
            if rows.isEmpty {
                selected = nil
            } else if current > position {
                selected = current - 1
            } else if current == position {
                selected = min(position, rows.count - 1)
            }
        }
    }

    private func applyQuery(_ text: String) {
        error = nil
        query = text
        needle = Array(text.trimmingCharacters(in: .whitespaces).lowercased().utf8)
        if !needle.isEmpty, lowered == nil {
            lowered = titles.map { Array($0.lowercased().utf8) }
        }
        rebuildVisible(keeping: selectedTask)
    }

    private func position(of index: Int) -> Int? {
        if let selected, visible[selected] == index { return selected }
        return visible.firstIndex(of: index)
    }

    // MARK: - Filtering

    private func inFilter(_ index: Int) -> Bool {
        let state = states[index]
        guard state.isLive else { return false }
        switch filter {
        case .all: return true
        case .inbox: return state == .inbox
        case .today: return dues[index] <= 0
        case .waiting: return state == .waiting
        case let .project(project): return Int(projects[index]) == project
        case let .folder(folder):
            let project = projects[index]
            return project != Self.none && Int(Self.folderOfProject[Int(project)]) == folder
        }
    }

    private func matchesQuery(_ index: Int) -> Bool {
        guard !needle.isEmpty, let lowered else { return true }
        return lowered[index].withUnsafeBufferPointer { haystack in
            needle.withUnsafeBufferPointer { needle in
                memmem(haystack.baseAddress, haystack.count, needle.baseAddress, needle.count) != nil
            }
        }
    }

    private func isShown(_ index: Int) -> Bool {
        inFilter(index) && matchesQuery(index)
    }

    /// Recomputes the rows for the current filter and query in one pass.
    /// Keeps `keeping` selected when it is still shown, else selects the first
    /// row.
    private func rebuildVisible(keeping keep: Int?) {
        visible.removeAll(keepingCapacity: true)
        headings.removeAll(keepingCapacity: true)
        if case let .project(project) = filter {
            let names = Fixtures.projects[project].sections
            // Bucket 0 holds tasks with no section; they come first, unheaded.
            var buckets = [[Int]](repeating: [], count: names.count + 1)
            for index in order where isShown(index) {
                buckets[Int(sections[index]) + 1].append(index)
            }
            visible = buckets[0]
            for (offset, name) in names.enumerated() where !buckets[offset + 1].isEmpty {
                headings.append(HeadingModel(beforeIndex: visible.count, name: name))
                visible += buckets[offset + 1]
            }
        } else if filter == .all, needle.isEmpty, counts.all == order.count {
            visible = order // every task is live and shown
        } else {
            for index in order where isShown(index) {
                visible.append(index)
            }
        }
        rows = visible.map { rowModels[$0] }
        if let keep, let position = visible.firstIndex(of: keep) {
            selected = position
        } else {
            selected = rows.isEmpty ? nil : 0
        }
    }

    private func filter(forSidebarID id: String) -> Filter? {
        switch id {
        case "inbox": return .inbox
        case "today": return .today
        case "waiting": return .waiting
        case "all": return .all
        default:
            if id.hasPrefix("project:") {
                let key = id.dropFirst("project:".count)
                return Fixtures.projects.firstIndex { $0.id == key }.map(Filter.project)
            }
            if id.hasPrefix("folder:") {
                let key = id.dropFirst("folder:".count)
                return Fixtures.folders.firstIndex { $0.id == key }.map(Filter.folder)
            }
            return nil // headings are not clickable
        }
    }

    private var title: String {
        switch filter {
        case .all: "All tasks"
        case .inbox: "Inbox"
        case .today: "Today"
        case .waiting: "Waiting"
        case let .project(project): Fixtures.projects[project].name
        case let .folder(folder): Fixtures.folders[folder].name
        }
    }

    private var activeSidebarID: String {
        switch filter {
        case .all: "all"
        case .inbox: "inbox"
        case .today: "today"
        case .waiting: "waiting"
        case let .project(project): "project:" + Fixtures.projects[project].id
        case let .folder(folder): "folder:" + Fixtures.folders[folder].id
        }
    }

    // MARK: - Counts and sidebar

    private func count(_ index: Int, _ delta: Int) {
        let state = states[index]
        guard state.isLive else { return }
        counts.all += delta
        switch state {
        case .inbox: counts.inbox += delta
        case .waiting: counts.waiting += delta
        case .started: counts.started += delta
        default: break
        }
        if dues[index] <= 0 { counts.today += delta }
        let project = projects[index]
        if project != Self.none { counts.projects[Int(project)] += delta }
    }

    private func rebuildSidebar() {
        func badge(_ value: Int) -> UInt32 { UInt32(max(value, 0)) }
        var items = [
            SidebarItemModel(id: "inbox", kind: .inbox, label: "Inbox", count: badge(counts.inbox), depth: 0, color: nil),
            SidebarItemModel(id: "today", kind: .today, label: "Today", count: badge(counts.today), depth: 0, color: nil),
            SidebarItemModel(id: "waiting", kind: .waiting, label: "Waiting", count: badge(counts.waiting), depth: 0, color: nil),
            SidebarItemModel(id: "all", kind: .all, label: "All tasks", count: badge(counts.all), depth: 0, color: nil),
        ]
        func projectItem(_ index: Int, depth: UInt8) -> SidebarItemModel {
            let project = Fixtures.projects[index]
            return SidebarItemModel(
                id: "project:" + project.id, kind: .project(id: project.id), label: project.name,
                count: badge(counts.projects[index]), depth: depth, color: project.color
            )
        }
        for (folderIndex, folder) in Fixtures.folders.enumerated() {
            let members = Fixtures.projects.indices.filter { Fixtures.projects[$0].folder == folderIndex }
            let total = members.reduce(0) { $0 + counts.projects[$1] }
            items.append(SidebarItemModel(
                id: "folder:" + folder.id, kind: .folder(id: folder.id), label: folder.name,
                count: badge(total), depth: 0, color: nil
            ))
            items += members.map { projectItem($0, depth: 1) }
        }
        let unfiled = Fixtures.projects.indices.filter { Fixtures.projects[$0].folder == nil }
        if !unfiled.isEmpty {
            items.append(SidebarItemModel(id: "heading:0", kind: .heading, label: "Projects", count: 0, depth: 0, color: nil))
            items += unfiled.map { projectItem($0, depth: 0) }
        }
        sidebar = items
    }

    // MARK: - Fixtures

    private func precedes(_ a: Int, _ b: Int) -> Bool {
        if priorities[a] != priorities[b] { return priorities[a] < priorities[b] }
        if dues[a] != dues[b] { return dues[a] < dues[b] }
        return a < b
    }

    /// "Fri 11 Dec · Work / Planning · → Ana"
    private func meta(project: Int?, person: Int?, state: State, due: Int?) -> String {
        var meta = due.map(days.label) ?? ""
        if let project {
            let info = Fixtures.projects[project]
            if !meta.isEmpty { meta += " · " }
            if let folder = info.folder { meta += Fixtures.folders[folder].name + " / " }
            meta += info.name
        }
        if state == .waiting, let person {
            if !meta.isEmpty { meta += " · " }
            meta += "→ " + Fixtures.people[person]
        }
        return meta
    }

    private func rowModel(_ index: Int) -> TaskRowModel {
        let base = baseMetas[index]
        let meta = states[index] != .started ? base : base.isEmpty ? "Started" : "Started · " + base
        return TaskRowModel(id: rowModels[index].id, title: titles[index], meta: meta, priority: Int(priorities[index]))
    }

    @discardableResult
    private func addTask(
        title: String, priority: Int, project: Int?, section: Int?,
        person: Int?, state: State, due: Int?
    ) -> Int {
        let index = titles.count
        let id = MockID.make(index: index, random: &random)
        let baseMeta = meta(project: project, person: person, state: state, due: due)
        titles.append(title)
        priorities.append(UInt8(priority))
        projects.append(project.map { Int8($0) } ?? Self.none)
        sections.append(section.map { Int8($0) } ?? Self.none)
        people.append(person.map { Int8($0) } ?? Self.none)
        states.append(state)
        dues.append(due.map { Int16($0) } ?? Self.undated)
        baseMetas.append(baseMeta)
        rowModels.append(TaskRowModel(id: id, title: title, meta: baseMeta, priority: priority))
        if state == .started { rowModels[index] = rowModel(index) }
        lowered?.append(Array(title.lowercased().utf8))
        byID[id] = index
        return index
    }

    private func generate(_ total: Int) {
        let capacity = total + 64
        titles.reserveCapacity(capacity)
        baseMetas.reserveCapacity(capacity)
        rowModels.reserveCapacity(capacity)
        byID.reserveCapacity(capacity)
        var startedSoFar = 0
        for index in 0..<total {
            let roll = random.below(100)
            let priority: Int
            switch random.below(100) {
            case 0..<8: priority = 1
            case 8..<30: priority = 2
            case 30..<65: priority = 3
            default: priority = 4
            }
            var due: Int?
            if random.below(100) < 45 {
                // Mostly soon, a few overdue.
                due = random.below(100) < 15 ? -random.below(5) - 1 : random.below(31)
            }
            let qualifier = Fixtures.qualifiers[random.below(Fixtures.qualifiers.count)]
            if roll < 12 {
                let base = Fixtures.inboxTitles[index % Fixtures.inboxTitles.count]
                addTask(title: base + qualifier, priority: priority, project: nil, section: nil,
                        person: nil, state: .inbox, due: due)
                continue
            }
            let project = random.below(Fixtures.projects.count)
            let info = Fixtures.projects[project]
            let section = random.below(5) == 0 ? nil : random.below(info.sections.count)
            let title = info.titles[random.below(info.titles.count)] + qualifier
            var state = State.open
            var person: Int?
            if roll < 18 {
                state = .waiting
                person = random.below(Fixtures.people.count)
            } else if startedSoFar < 3, roll < 30 {
                state = .started
                startedSoFar += 1
            }
            addTask(title: title, priority: priority, project: project, section: section,
                    person: person, state: state, due: due)
        }
        order = Array(titles.indices)
        order.sort(by: precedes)
        for index in titles.indices { count(index, 1) }
    }
}

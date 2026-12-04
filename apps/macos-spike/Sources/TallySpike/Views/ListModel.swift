// The views' view of the backend: the last snapshot, split into fields so a
// selection move only invalidates what reads the selection, plus the UI-only
// state the backend does not know about (in-flight completions, a notice).

import Foundation
import Observation

/// One visual row of the list: a section heading or a task.
enum ListSlot: Hashable {
    case heading(name: String, ordinal: Int)
    case task(index: Int)
}

@MainActor
@Observable
final class ListModel {
    @ObservationIgnored let backend: any TallyBackend

    // The snapshot, field by field. Each is assigned only when it changed,
    // because Observation invalidates on every assignment.
    private(set) var rows: [TaskRowModel] = []
    private(set) var headings: [HeadingModel] = []
    /// `rows` interleaved with `headings`, in draw order.
    private(set) var slots: [ListSlot] = []
    /// Bumped whenever `rows` or `headings` change, so the table knows to
    /// reload without comparing 50k rows itself.
    private(set) var rowsVersion = 0
    private(set) var selectedID: String?
    private(set) var title = ""
    private(set) var query = ""
    private(set) var sidebar: [SidebarItemModel] = []
    private(set) var activeSidebarID: String?
    private(set) var wipStarted: UInt32 = 0
    private(set) var wipCap: UInt8 = 0
    private(set) var backendError: String?

    /// A refusal raised by a throwing call (capture), shown until the next action.
    private(set) var localNotice: String?
    /// Rows playing their completion animation, by task id, with the start time.
    private(set) var completing: [String: Date] = [:]
    /// Mirrors `accessibilityReduceMotion`; set by the root view.
    @ObservationIgnored var reduceMotion = false

    /// The banner text, if any.
    var notice: String? { backendError ?? localNotice }

    init(backend: any TallyBackend) {
        self.backend = backend
        apply(backend.snapshot())
    }

    // MARK: - Applying snapshots

    func apply(_ snapshot: ListSnapshot) {
        // Array == short-circuits when both share a buffer, so an unchanged
        // 50k-row array compares in O(1).
        if snapshot.rows != rows || snapshot.headings != headings {
            rows = snapshot.rows
            headings = snapshot.headings
            slots = Self.makeSlots(rows: snapshot.rows, headings: snapshot.headings)
            rowsVersion &+= 1
        }
        if snapshot.selectedID != selectedID { selectedID = snapshot.selectedID }
        if snapshot.title != title { title = snapshot.title }
        if snapshot.query != query { query = snapshot.query }
        if snapshot.sidebar != sidebar { sidebar = snapshot.sidebar }
        if snapshot.activeSidebarID != activeSidebarID { activeSidebarID = snapshot.activeSidebarID }
        if snapshot.wip.started != wipStarted { wipStarted = snapshot.wip.started }
        if snapshot.wip.cap != wipCap { wipCap = snapshot.wip.cap }
        if snapshot.error != backendError { backendError = snapshot.error }
    }

    private static func makeSlots(rows: [TaskRowModel], headings: [HeadingModel]) -> [ListSlot] {
        guard !headings.isEmpty else {
            return rows.indices.map { .task(index: $0) }
        }
        var slots: [ListSlot] = []
        slots.reserveCapacity(rows.count + headings.count)
        let sorted = headings.sorted { $0.beforeIndex < $1.beforeIndex }
        var next = 0
        for index in rows.indices {
            while next < sorted.count && sorted[next].beforeIndex == index {
                slots.append(.heading(name: sorted[next].name, ordinal: next))
                next += 1
            }
            slots.append(.task(index: index))
        }
        // Headings past the end (an empty last section) still draw.
        while next < sorted.count {
            slots.append(.heading(name: sorted[next].name, ordinal: next))
            next += 1
        }
        return slots
    }

    private func clearNotice() {
        if localNotice != nil { localNotice = nil }
    }

    // MARK: - Actions

    func send(_ key: ListKey) {
        clearNotice()
        apply(backend.send(key))
    }

    func select(id: String) {
        guard id != selectedID else { return }
        apply(backend.select(id: id))
    }

    func chooseSidebar(id: String) {
        clearNotice()
        apply(backend.chooseSidebar(id: id))
    }

    func setQuery(_ text: String) {
        guard text != query else { return }
        apply(backend.setQuery(text))
    }

    /// Files one line from the composer. Returns false when the backend refused.
    @discardableResult
    func capture(_ text: String) -> Bool {
        clearNotice()
        do {
            apply(try backend.capture(text))
            return true
        } catch let error as BackendError {
            localNotice = error.message
        } catch {
            localNotice = error.localizedDescription
        }
        return false
    }

    /// Completes the selected task, with the ink-strike animation.
    func completeSelected() {
        guard let id = selectedID else { return }
        complete(id: id)
    }

    /// Starts the strike and fade for `id`, moves the selection on at once,
    /// and commits the completion when the animation ends. Mirrors
    /// `TaskListView::complete_task` and `begin_complete`.
    func complete(id: String) {
        clearNotice()
        if reduceMotion {
            apply(backend.complete(id: id))
            return
        }
        guard completing[id] == nil, let position = rows.firstIndex(where: { $0.id == id }) else {
            return
        }
        completing[id] = Date()
        if selectedID == id {
            let isOpen = { (row: TaskRowModel) in self.completing[row.id] == nil }
            let next = rows[(position + 1)...].first(where: isOpen)
                ?? rows[..<position].last(where: isOpen)
            if let next { apply(backend.select(id: next.id)) }
        }
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: CompletionTiming.duration)
            self?.finishCompletion(id: id)
        }
    }

    private func finishCompletion(id: String) {
        guard completing.removeValue(forKey: id) != nil else { return }
        apply(backend.complete(id: id))
    }
}

/// Timing of the completion animation, from `task_list.rs`.
enum CompletionTiming {
    /// `COMPLETE_ANIMATION`.
    static let seconds: Double = 0.46
    static let duration: Duration = .milliseconds(460)
    /// `STRIKE_SHARE`: the share of the animation the strike takes to cross the title.
    static let strikeShare: Double = 0.55
    /// `FADE_FROM`: where in the animation the row starts to fade.
    static let fadeFrom: Double = 0.45

    /// Strike width as a fraction of the title, eased out like a pen landing.
    static func strike(at progress: Double) -> Double {
        let t = min(max(progress / strikeShare, 0), 1)
        return 1 - pow(1 - t, 3)
    }

    /// Row opacity: holds, then fades out over the tail.
    static func opacity(at progress: Double) -> Double {
        let fade = min(max((progress - fadeFrom) / (1 - fadeFrom), 0), 1)
        return 1 - fade * fade
    }
}

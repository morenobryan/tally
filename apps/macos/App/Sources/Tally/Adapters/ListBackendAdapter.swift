// TallyUI's `ListBackend` over the bridge. Every method is one `list_*` call
// on the Rust worker (crates/tally-ffi/src/screens/list.rs, which runs the
// tally-shell list orchestration); `snapshot()` reads the list through the
// session's single ListAdapter so the row table stays in step.
//
// No domain rule lives here: refresh rules, notices, wording, clamping and
// the picker all come from Rust. This file only converts types.

import Foundation
import TallyFFI
import TallyUI

@MainActor
final class ListBackendAdapter: ListBackend {
    private let list: ListAdapter
    private var session: TallySession { list.session }

    init(list: ListAdapter) {
        self.list = list
    }

    /// TALLY_LIST_TRACE=1 logs each call's main-thread time (development).
    private static let tracing = ProcessInfo.processInfo.environment["TALLY_LIST_TRACE"] == "1"

    private func timed<T>(_ label: String, _ work: () throws -> T) rethrows -> T {
        guard Self.tracing else { return try work() }
        let start = DispatchTime.now().uptimeNanoseconds
        defer {
            let ms = Double(DispatchTime.now().uptimeNanoseconds - start) / 1_000_000
            FileHandle.standardError.write(Data(String(format: "list-trace %@ %.2fms rows=%d\n", label, ms, list.rows.count).utf8))
        }
        return try work()
    }

    func snapshot() -> TaskList.Snapshot {
        timed("snapshot") { makeSnapshot() }
    }

    private func makeSnapshot() -> TaskList.Snapshot {
        let snap = list.refresh()
        return TaskList.Snapshot(
            query: snap.query,
            selected: snap.selectedId,
            rows: list.rows,
            rowsRevision: list.revision,
            headings: snap.headings.map {
                TaskList.HeadingRow(at: Int($0.beforeIndex), section: $0.sectionId, name: $0.name, icon: $0.icon)
            },
            viewFilter: TaskList.ViewFilter(snap.filter),
            inboxCount: snap.inboxCount,
            wip: TaskList.Wip(started: snap.wipStarted, cap: snap.wipCap),
            delegatePicker: snap.delegatePicker.map {
                TaskList.DelegatePicker(
                    query: $0.query,
                    selected: Int($0.selected),
                    matches: $0.matches.map { TaskList.Person(id: $0.id, name: $0.name) },
                    chaseOn: $0.chaseOn
                )
            },
            completing: snap.completing,
            error: snap.error,
            projectHeader: snap.projectHeader.map {
                TaskList.ProjectHeader(id: $0.id, name: $0.name, color: $0.color, icon: $0.icon, folder: $0.folder)
            },
            todayLabel: snap.todayLabel,
            showSnoozed: snap.showSnoozed,
            snoozedCount: snap.snoozedCount
        )
    }

    func handleKeyInMode(_ key: TaskList.ViewKey, searchFocused: Bool) -> TaskList.ViewAction? {
        timed("handleKeyInMode") { session.listHandleKey(key: ListKey(key), searchFocused: searchFocused).map(TaskList.ViewAction.init) }
    }

    func setShowSnoozed(_ on: Bool) {
        timed("setShowSnoozed") { session.listSetShowSnoozed(on: on) }
    }

    func setQuery(_ query: String) {
        timed("setQuery") { session.listSetQuery(query: query) }
    }

    @discardableResult
    func select(_ id: String) -> Bool {
        session.listSelect(id: id)
    }

    @discardableResult
    func handleSidebar(_ filter: TaskList.ViewFilter) -> TaskList.ViewAction? {
        timed("handleSidebar") { session.listChooseSidebar(id: filter.sidebarID) } ? .filter(filter) : nil
    }

    func beginComplete(_ id: String) -> Bool {
        session.listBeginCompletion(id: id)
    }

    func finishCompletion(_ id: String) -> String? {
        timed("finishCompletion") { session.listFinishCompletion(id: id) }
    }

    func flushCompletions() {
        timed("flushCompletions") { session.listFlushCompletions() }
    }

    func snooze(_ id: String) -> String? {
        timed("snooze") { session.listSnooze(id: id) }
    }

    @discardableResult
    func actOnTask(_ id: String, _ command: TaskList.TaskCommand) -> Bool {
        timed("actOnTask") { session.listActOnTask(id: id, command: ListTaskCommand(command)) }
    }

    func capture(_ text: String, project: String?) throws {
        do {
            try timed("capture") { try session.listCapture(text: text, project: project) }
        } catch let BridgeError.Refused(message) {
            throw BackendError(message: message)
        }
    }

    @discardableResult
    func adjustWipCap(_ delta: Int8) -> Bool {
        session.listAdjustWipCap(delta: delta)
    }

    @discardableResult
    func handleDelegatePicker(_ key: TaskList.DelegatePickerKey) -> Bool {
        session.listDelegatePickerKey(key: ListPickerKey(key))
    }

    func closeDelegatePicker() {
        session.listCloseDelegatePicker()
    }

    func dropTask(_ id: String, on target: TaskList.DropTarget) -> TaskList.DropOutcome {
        let bridged: ListDropTarget = switch target {
        case let .project(project): .project(id: project)
        case .inbox: .inbox
        }
        return switch timed("dropTask", { session.listDropTask(id: id, target: bridged) }) {
        case let .moved(notice): .moved(notice: notice)
        case .unchanged: .unchanged
        case let .refused(message): .refused(message)
        }
    }

    func insertSection(project: String, name: String, after: String?) -> String? {
        timed("insertSection") { session.listInsertSection(project: project, name: name, after: after) }
    }

    func moveSection(_ section: String, to position: Int) -> String? {
        session.listMoveSection(section: section, position: UInt32(max(0, position)))
    }

    func assignSection(task: String, section: String?) -> String? {
        session.listAssignSection(task: task, section: section)
    }

    func setDate(task: String, deadline: Bool, date: String?) -> String? {
        session.listSetDate(task: task, deadline: deadline, date: date)
    }

    func renameProject(_ project: String, to name: String) -> String? {
        session.listRenameProject(project: project, name: name)
    }

    func setProjectColor(_ project: String, color: String?) -> String? {
        session.listSetProjectColor(project: project, color: color)
    }
}

// MARK: - Conversions

extension TaskList.ViewFilter {
    init(_ filter: ListFilter) {
        switch filter {
        case .all: self = .all
        case .inbox: self = .inbox
        case .today: self = .today
        case .waiting: self = .waiting
        case let .project(id): self = .project(id)
        }
    }

    /// The bridge's sidebar id for this filter (crates/tally-ffi/src/common.rs).
    var sidebarID: String {
        switch self {
        case .all: "all"
        case .inbox: "inbox"
        case .today: "today"
        case .waiting: "waiting"
        case let .project(id): "project:\(id)"
        }
    }
}

extension TaskList.ViewAction {
    init(_ action: ListAction) {
        switch action {
        case let .complete(id): self = .complete(id)
        case .focusSearch: self = .focusSearch
        case .clearSearch: self = .clearSearch
        case let .start(id): self = .start(id)
        case let .filter(filter): self = .filter(TaskList.ViewFilter(filter))
        case let .snooze(id): self = .snooze(id)
        case let .drop(id): self = .drop(id)
        case .focusList: self = .focusList
        }
    }
}

extension ListKey {
    init(_ key: TaskList.ViewKey) {
        switch key {
        case .up: self = .up
        case .down: self = .down
        case .enter: self = .enter
        case .cmdK: self = .cmdK
        case .escape: self = .escape
        case .start: self = .start
        case .snooze: self = .snooze
        case .drop: self = .drop
        case .delegate: self = .delegate
        case let .priority(level): self = .priority(level: UInt8(clamping: level))
        }
    }
}

extension ListTaskCommand {
    init(_ command: TaskList.TaskCommand) {
        switch command {
        case .complete: self = .complete
        case .setDueToday: self = .setDueToday
        case let .setPriority(priority): self = .setPriority(priority: UInt8(clamping: priority))
        case .snoozeTomorrow: self = .snoozeTomorrow
        case .drop: self = .drop
        }
    }
}

extension ListPickerKey {
    init(_ key: TaskList.DelegatePickerKey) {
        switch key {
        case .next: self = .next
        case .prev: self = .prev
        case .confirm: self = .confirm
        case .cancel: self = .cancel
        case .backspace: self = .backspace
        case let .char(ch): self = .text(text: String(ch))
        }
    }
}

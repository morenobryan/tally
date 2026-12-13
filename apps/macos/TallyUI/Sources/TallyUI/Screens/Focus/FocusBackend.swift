// The Focus screen's seam to the app, mirroring tally-viewmodel's
// `FocusViewModel` (crates/tally-viewmodel/src/view_model.rs) and tally-shell's
// `show_focus_for` / `handle_focus` / `app_text_editor_open`.

import SwiftUI

/// One task in the next-priorities list or a section card (`FocusItem`).
public struct FocusItem: Hashable, Sendable {
    /// The task's ULID.
    public var taskId: String
    public var title: String
    /// The title parsed once by Rust's `parse_title`.
    public var titleSpans: [InlineSpanModel]
    /// Planner explanation, localized by the backend; empty for planned work.
    public var explanation: String
    /// The task has a hard deadline inside the planner's window (drawn with a flag).
    public var hardDeadline: Bool
    /// Priority 1 (P1) through 4 (P4): the ring's colour.
    public var priority: Int
    /// Active and started: the ring's half-fill.
    public var started: Bool
    /// Relative due wording ("due Fri"); empty without a due date.
    public var dueLabel: String
    /// The repeat rule's label ("every 3 days"); empty when it does not repeat.
    public var repeatLabel: String

    public init(taskId: String, title: String, titleSpans: [InlineSpanModel] = [], explanation: String = "", hardDeadline: Bool = false, priority: Int = 4, started: Bool = false, dueLabel: String = "", repeatLabel: String = "") {
        self.taskId = taskId
        self.title = title
        self.titleSpans = titleSpans.isEmpty ? [InlineSpanModel(text: title)] : titleSpans
        self.explanation = explanation
        self.hardDeadline = hardDeadline
        self.priority = priority
        self.started = started
        self.dueLabel = dueLabel
        self.repeatLabel = repeatLabel
    }
}

/// The block containing now, or the next block today (`FocusBlock`).
public struct FocusBlock: Hashable, Sendable {
    /// "09:00–11:00 · Deep · Committed".
    var summary: String {
        "\(CalendarChrome.timeRange(startMin, endMin)) · \(CalendarChrome.kindLabel(kind)) · \(CalendarChrome.flexLabel(flexibility))"
    }

    public var id: String
    public var startMin: Int
    public var endMin: Int
    public var kind: CalendarBlockKind
    public var flexibility: CalendarFlexibility

    public init(id: String, startMin: Int, endMin: Int, kind: CalendarBlockKind, flexibility: CalendarFlexibility) {
        self.id = id
        self.startMin = startMin
        self.endMin = endMin
        self.kind = kind
        self.flexibility = flexibility
    }
}

/// Planned work for one section of the focused project (`FocusSection`).
public struct FocusSection: Hashable, Sendable {
    /// Section ULID, or nil for work with no section.
    public var section: String?
    /// Section name, or the localized "No section".
    public var name: String
    public var tasks: [FocusItem]

    public init(section: String?, name: String, tasks: [FocusItem]) {
        self.section = section
        self.name = name
        self.tasks = tasks
    }
}

/// One row in the open picker (`FocusProjectRow`).
public struct FocusProjectRow: Hashable, Sendable {
    public var id: String
    public var name: String
    /// Open tasks in the project.
    public var openCount: Int
    /// Open tasks of the project planned into today's blocks.
    public var plannedToday: Int

    public init(id: String, name: String, openCount: Int = 0, plannedToday: Int = 0) {
        self.id = id
        self.name = name
        self.openCount = openCount
        self.plannedToday = plannedToday
    }
}

/// The open type-to-filter picker (`ProjectPicker`).
public struct FocusPicker: Hashable, Sendable {
    public var query: String
    /// Index of the highlighted match.
    public var selected: Int

    public init(query: String = "", selected: Int = 0) {
        self.query = query
        self.selected = selected
    }
}

/// Everything the Focus screen draws (`FocusViewModel`'s public state).
public struct FocusSnapshot: Hashable, Sendable {
    /// The focused project's ULID, or nil for the choose-a-project prompt.
    public var project: String?
    public var projectName: String?
    /// Open tasks in the focused project.
    public var openCount: Int
    /// Open tasks of the focused project planned into today's blocks.
    public var plannedCount: Int
    public var picker: FocusPicker?
    public var pickerRows: [FocusProjectRow]
    public var currentBlock: FocusBlock?
    /// Up to three next priorities.
    public var next: [FocusItem]
    public var sections: [FocusSection]
    /// Started tasks and the WIP cap.
    public var wipStarted: Int
    public var wipCap: Int

    public init(project: String? = nil, projectName: String? = nil, openCount: Int = 0, plannedCount: Int = 0, picker: FocusPicker? = nil, pickerRows: [FocusProjectRow] = [], currentBlock: FocusBlock? = nil, next: [FocusItem] = [], sections: [FocusSection] = [], wipStarted: Int = 0, wipCap: Int = 3) {
        self.project = project
        self.projectName = projectName
        self.openCount = openCount
        self.plannedCount = plannedCount
        self.picker = picker
        self.pickerRows = pickerRows
        self.currentBlock = currentBlock
        self.next = next
        self.sections = sections
        self.wipStarted = wipStarted
        self.wipCap = wipCap
    }

    /// The sections column: the planned work minus the tasks the next-priorities
    /// card already shows, so no task is listed twice. Sections left empty go.
    public var remainingSections: [FocusSection] {
        let shown = Set(next.map(\.taskId))
        return sections.compactMap { section in
            var kept = section
            kept.tasks = section.tasks.filter { !shown.contains($0.taskId) }
            return kept.tasks.isEmpty ? nil : kept
        }
    }

    /// Every task the cursor can visit, in the order the screen draws them:
    /// the next priorities, then the remaining sections.
    public var cursorOrder: [String] {
        next.map(\.taskId) + remainingSections.flatMap { $0.tasks.map(\.taskId) }
    }

    /// The picker owns the keyboard; undo and redo must be ignored
    /// (`app_text_editor_open` while in Focus).
    public var pickerFiltering: Bool { picker != nil }
}

/// One keystroke Focus understands (`FocusKey`).
public enum FocusKey: Hashable, Sendable {
    case pickerDown, pickerUp, openPicker, confirm, escape, backspace
    case char(Character)

    public var acceptsRepeat: Bool {
        switch self {
        case .pickerDown, .pickerUp: true
        default: false
        }
    }
}

/// What the app must do after a key (`FocusAction`).
public enum FocusAction: Hashable, Sendable {
    /// The cache or the picker changed.
    case changed
    /// Open today's Day view without changing the list filter.
    case openDay
    /// Return to the list.
    case leave
}

/// The Focus backend. The real app adapts the Rust view model; the mock
/// reproduces it.
@MainActor
public protocol FocusBackend: AnyObject {
    var snapshot: FocusSnapshot { get }
    /// `show(project)` then `refresh`: point Focus at a project (nil = prompt)
    /// and close the picker. The shell passes the list's project filter, or
    /// the current `snapshot.project` to keep the last choice (`show_focus`).
    func show(project: String?)
    /// `refresh(controller, today)`: rebuild (wakes at block boundaries, undo).
    func refresh()
    /// `handle(key, controller, today)`.
    func handle(_ key: FocusKey) -> FocusAction
    /// Re-reads the snapshot without rebuilding, after the shell rebuilt it
    /// (a block-boundary wake, undo, capture).
    func reload()
}

public extension FocusBackend {
    func reload() {}
}

/// Screen changes Focus asks the shell for.
public enum FocusIntent: Hashable, Sendable {
    /// Open today's Day view; the list filter stays as it is.
    case openDay
    /// Open this task's Details (↵ on the cursor).
    case openDetails(String)
    case leave
}

/// `focus_key_for` plus the typed-text and repeat rules of `on_focus_key`.
enum FocusKeyRouting {
    static func key(pickerOpen: Bool, _ input: CalendarChrome.KeyInput) -> FocusKey? {
        if input.control || input.option || input.command { return nil }
        if pickerOpen {
            switch input.key {
            case "enter": return .confirm
            case "escape": return .escape
            case "down": return .pickerDown
            case "up": return .pickerUp
            case "backspace": return .backspace
            default: return nil
            }
        }
        switch input.key {
        case "p": return .openPicker
        // d opens the day (the backend's `.confirm`); ↵ opens the cursor's Details.
        case "d": return .confirm
        case "escape": return .escape
        default: return nil
        }
    }

    /// The keys one keystroke sends; empty means "not Focus's key".
    static func route(pickerOpen: Bool, _ input: CalendarChrome.KeyInput) -> CalendarChrome.Route<[FocusKey]> {
        if let key = key(pickerOpen: pickerOpen, input) {
            if input.isRepeat && !key.acceptsRepeat { return .swallow }
            return .run([key])
        }
        guard pickerOpen, !input.command, !input.control, !input.option else { return .pass }
        let typed = input.characters.filter { !$0.isControlCharacter }
        guard !typed.isEmpty else { return .pass }
        return .run(typed.map { FocusKey.char($0) })
    }
}

private extension Character {
    var isControlCharacter: Bool {
        unicodeScalars.allSatisfy { CharacterSet.controlCharacters.contains($0) }
            // AppKit's private-use function-key characters (arrows, F-keys).
            || unicodeScalars.allSatisfy { (0xF700...0xF8FF).contains($0.value) }
    }
}

/// The screen's observable state: the snapshot plus key routing and intents.
@MainActor
@Observable
public final class FocusModel {
    public private(set) var snapshot: FocusSnapshot
    /// The task the j/k cursor is on; nil until a key asks for one.
    public private(set) var selectedTaskId: String?
    /// The Now strip the header draws, fed by the host from the shell snapshot.
    public var nowStrip: NowStrip = .empty
    /// The gauge's cap menu: the host wires it to the same cap change the List uses.
    @ObservationIgnored public var onAdjustWip: ((Int8) -> Void)?
    @ObservationIgnored public let backend: FocusBackend
    @ObservationIgnored public var onIntent: (FocusIntent) -> Void

    public init(backend: FocusBackend, onIntent: @escaping (FocusIntent) -> Void = { _ in }) {
        self.backend = backend
        self.onIntent = onIntent
        self.snapshot = backend.snapshot
    }

    public func show(project: String?) {
        backend.show(project: project)
        snapshot = backend.snapshot
        syncCursor()
    }

    /// The cursor never rests on a task that left the screen.
    private func syncCursor() {
        if let id = selectedTaskId, !snapshot.cursorOrder.contains(id) { selectedTaskId = nil }
    }

    /// j/k move the cursor, ↵ opens its Details. Only with a project showing
    /// and no picker filtering (then these letters are text).
    private func pressCursorKey(_ input: CalendarChrome.KeyInput) -> Bool {
        guard snapshot.picker == nil, snapshot.project != nil,
              !input.command, !input.control, !input.option else { return false }
        let order = snapshot.cursorOrder
        switch input.key {
        case "j", "down":
            guard !order.isEmpty else { return true }
            let index = selectedTaskId.flatMap(order.firstIndex(of:))
            selectedTaskId = order[index.map { min($0 + 1, order.count - 1) } ?? 0]
            return true
        case "k", "up":
            guard !order.isEmpty else { return true }
            let index = selectedTaskId.flatMap(order.firstIndex(of:))
            selectedTaskId = order[index.map { max($0 - 1, 0) } ?? 0]
            return true
        case "enter":
            guard !input.isRepeat else { return true }
            if let id = selectedTaskId {
                onIntent(.openDetails(id))
            } else {
                // The footer says "↵ details": with no cursor yet, the first
                // ↵ puts it on the first task instead of being swallowed.
                selectedTaskId = order.first
            }
            return true
        default:
            return false
        }
    }

    /// The screen was entered (the shell already pointed Focus at a project,
    /// or at none): re-read, and with no project open the picker, which is
    /// the empty state. Escape closes it to the prompt and it stays closed.
    public func enter() {
        reload()
        openPickerIfPrompt()
    }

    private func openPickerIfPrompt() {
        guard snapshot.project == nil, snapshot.picker == nil else { return }
        send(.openPicker)
    }

    public func refresh() {
        backend.refresh()
        snapshot = backend.snapshot
        syncCursor()
    }

    /// Re-reads the backend's snapshot without rebuilding it.
    public func reload() {
        backend.reload()
        snapshot = backend.snapshot
        syncCursor()
    }

    @discardableResult
    func press(_ input: CalendarChrome.KeyInput) -> Bool {
        if pressCursorKey(input) { return true }
        switch FocusKeyRouting.route(pickerOpen: snapshot.picker != nil, input) {
        case .pass: return false
        case .swallow: return true
        case .run(let keys):
            keys.forEach(send)
            return true
        }
    }

    /// A click on a task row puts the cursor there.
    public func select(_ id: String) {
        if snapshot.cursorOrder.contains(id) { selectedTaskId = id }
    }

    /// A double-click (or the menu) opens the task's Details, as ↵ does.
    public func openDetails(_ id: String) {
        select(id)
        onIntent(.openDetails(id))
    }

    /// A click on a picker row: the picker's cursor walks there, then ↵.
    public func choosePickerRow(_ index: Int) {
        for _ in 0...snapshot.pickerRows.count {
            guard let picker = snapshot.picker, picker.selected != index else { break }
            let before = picker.selected
            send(index > before ? .pickerDown : .pickerUp)
            if snapshot.picker?.selected == before { return }
        }
        if snapshot.picker?.selected == index { send(.confirm) }
    }

    public func send(_ key: FocusKey) {
        let action = backend.handle(key)
        snapshot = backend.snapshot
        syncCursor()
        switch action {
        case .changed: break
        case .openDay: onIntent(.openDay)
        case .leave: onIntent(.leave)
        }
    }
}

// MARK: - Undo gating

private struct FocusPickerFilteringKey: FocusedValueKey {
    typealias Value = Bool
}

public extension FocusedValues {
    /// True while the Focus project picker owns the keyboard. The shell's
    /// Undo and Redo commands must be disabled while it is true (tally-shell's
    /// `undo_is_ignored_while_the_focus_picker_filters`).
    var focusPickerFiltering: Bool? {
        get { self[FocusPickerFilteringKey.self] }
        set { self[FocusPickerFilteringKey.self] = newValue }
    }
}

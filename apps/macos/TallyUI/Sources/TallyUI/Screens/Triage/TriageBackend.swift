// The Triage screen's contract: snapshot types, keys, and the backend protocol.
//
// Mirrors tally-viewmodel's `TriageViewModel` (view_model.rs): `refresh`,
// `handle(TriageKey)`, `type_char`, `backspace`, `error`, `current_task`, and
// the `*_matches` picker lists, flattened into one snapshot so the view never
// reaches into the controller. The real app adapts this over the bridge
// (Adapters/TriageAdapter.swift); `MockTriageBackend` implements it for the gallery and tests.

import Foundation

// MARK: - Snapshot

/// The task on screen, already resolved by Rust (`current_task` plus the
/// project and section names `context_line` looks up).
public struct TriageTaskModel: Identifiable, Hashable, Sendable {
    /// The task's ULID.
    public var id: String
    /// The title as typed.
    public var title: String
    /// The title parsed by `markdown::parse_title`.
    public var titleSpans: [InlineSpanModel]
    /// 1 (P1, most urgent) through 4.
    public var priority: Int
    /// Project name, when the task has one.
    public var project: String?
    /// Section name, when the task has one.
    public var section: String?
    /// The due date relative to today: "due Fri" (`i18n::due_label`).
    public var dueLabel: String?
    /// The hard deadline relative to today, worded as "due Mon".
    public var deadlineLabel: String?
    /// The task has a hard deadline (drawn with a glyph).
    public var hardDeadline: Bool
    /// The first non-blank line of the notes, shown muted under the title.
    public var notesLine: String?

    public init(
        id: String, title: String, titleSpans: [InlineSpanModel]? = nil, priority: Int = 4,
        project: String? = nil, section: String? = nil, dueLabel: String? = nil, deadlineLabel: String? = nil,
        hardDeadline: Bool? = nil, notesLine: String? = nil
    ) {
        self.id = id
        self.title = title
        self.titleSpans = titleSpans ?? [InlineSpanModel(text: title)]
        self.priority = priority
        self.project = project
        self.section = section
        self.dueLabel = dueLabel
        self.deadlineLabel = deadlineLabel
        self.hardDeadline = hardDeadline ?? (deadlineLabel != nil)
        self.notesLine = notesLine
    }
}

/// Which list an open picker chooses from (Rust `Picker`).
public enum TriagePickerKind: Hashable, Sendable {
    case project, section, person
}

/// One picker row: a project, section, or person.
public struct TriagePickerMatch: Identifiable, Hashable, Sendable {
    public var id: String
    public var name: String
    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }
}

/// An open picker (Rust `Picker` plus `project_matches` / `section_matches` /
/// `person_matches` for its query).
public struct TriagePickerModel: Hashable, Sendable {
    public var kind: TriagePickerKind
    /// Text typed into the filter.
    public var query: String
    /// Index of the highlighted match.
    public var selected: Int
    /// Matching rows, already filtered and ordered by Rust.
    public var matches: [TriagePickerMatch]
    /// For the person picker: `default_chase_date(today)` in the short format.
    public var defaultChaseOn: String?

    public init(kind: TriagePickerKind, query: String = "", selected: Int = 0, matches: [TriagePickerMatch] = [], defaultChaseOn: String? = nil) {
        self.kind = kind
        self.query = query
        self.selected = selected
        self.matches = matches
        self.defaultChaseOn = defaultChaseOn
    }
}

/// Everything the triage screen draws.
public struct TriageSnapshot: Hashable, Sendable {
    /// The task on screen, or `nil` when the inbox is empty.
    public var current: TriageTaskModel?
    /// Tasks still in the queue, including the current one.
    public var remaining: UInt32
    /// The open picker, if any.
    public var picker: TriagePickerModel?
    /// The most recent refusal (`TriageViewModel::error`).
    public var error: String?
    /// Started tasks and the cap: accepting work can take a slot (read-only here).
    public var wip: TaskList.Wip

    public init(current: TriageTaskModel? = nil, remaining: UInt32 = 0, picker: TriagePickerModel? = nil, error: String? = nil, wip: TaskList.Wip = TaskList.Wip(started: 0, cap: 3)) {
        self.current = current
        self.remaining = remaining
        self.picker = picker
        self.error = error
        self.wip = wip
    }

    /// Whether a picker owns the keyboard (the Shell also uses this to keep
    /// undo away from a filter with text focus).
    public var pickerOpen: Bool { picker != nil }
}

// MARK: - Keys

/// One keystroke the triage screen understands (Rust `TriageKey`).
public enum TriageKey: Hashable, Sendable {
    case accept
    case drop
    case snooze
    case dueToday
    /// 1 (P1) through 4 (P4).
    case priority(Int)
    case project
    case section
    case delegate
    case pickerDown
    case pickerUp
    case escape
}

/// What a keystroke should do (Rust `TriageInput`).
public enum TriageInput: Hashable, Sendable {
    case command(TriageKey)
    case backspace
    case text(String)
    case idle
}

/// What the view still has to do after a key (Rust `TriageAction`).
public enum TriageAction: Hashable, Sendable {
    /// The task, queue, or picker changed.
    case changed
    /// Leave triage and return to the list.
    case exit
    /// Snooze the task with this id until tomorrow 09:00 through the shared
    /// snooze path.
    case snooze(String)
}

/// Routes one keystroke exactly like Rust `route_triage_key`.
///
/// `key` uses the Rust key names ("enter", "escape", "up", "down", "backspace", or
/// the lowercase character); `keyChar` is the typed text, if any. While a
/// picker is open, printable text always belongs to its filter, even the
/// shortcut letters.
public func routeTriageKey(_ key: String, keyChar: String?, pickerOpen: Bool) -> TriageInput {
    if pickerOpen {
        if key == "backspace" { return .backspace }
        if let text = keyChar, text.unicodeScalars.contains(where: { $0.properties.generalCategory != .control }) {
            return .text(text)
        }
        switch key {
        case "enter": return .command(.accept)
        case "escape": return .command(.escape)
        case "down": return .command(.pickerDown)
        case "up": return .command(.pickerUp)
        default: return .idle
        }
    }
    switch key {
    case "enter": return .command(.accept)
    case "escape": return .command(.escape)
    case "1": return .command(.priority(1))
    case "2": return .command(.priority(2))
    case "3": return .command(.priority(3))
    case "4": return .command(.priority(4))
    case "t": return .command(.dueToday)
    case "s": return .command(.snooze)
    case "x": return .command(.drop)
    case "p": return .command(.project)
    case "g": return .command(.section)
    case "d": return .command(.delegate)
    default: return .idle
    }
}

// MARK: - Backend

/// The triage screen's backend, mirroring `TriageViewModel`. Every call
/// returns the snapshot to draw next.
@MainActor
public protocol TriageBackend: AnyObject {
    /// The current snapshot, without rebuilding anything.
    func snapshot() -> TriageSnapshot
    /// Rebuilds the queue from the controller (`TriageViewModel::refresh`).
    /// Called when the screen is entered; the real app also calls it after a
    /// capture or a wake while triage is visible.
    func refresh() -> TriageSnapshot
    /// Handles one key (`TriageViewModel::handle`). A refusal leaves the task
    /// in place and sets `snapshot.error`.
    func handle(_ key: TriageKey) -> (action: TriageAction?, snapshot: TriageSnapshot)
    /// Appends text to an open picker's filter, one `type_char` per
    /// non-control character.
    func typeText(_ text: String) -> TriageSnapshot
    /// Deletes the last grapheme from an open picker's filter.
    func backspace() -> TriageSnapshot
    /// Dispatches `Command::SnoozeTomorrow(id)`, then rebuilds the list rows and
    /// the queue (`TaskListView::snooze`). Throws a `BackendError` whose message
    /// is the localized refusal: exactly "Waiting tasks keep their chase date. Change the chase date instead."
    /// for `SnoozeWaiting`, otherwise a plain refusal sentence.
    func snoozeTomorrow(id: String) throws -> TriageSnapshot
    /// Leaves triage (`TallyApp::leave_triage`): closes any picker; the real app
    /// also rebuilds the list rows.
    func leave()
    /// The quick date picker (`t` / `⇧T`): sets or clears the task's due date,
    /// or its hard due date when `deadline` (`list_set_date`), then rebuilds
    /// the queue. `date` is `YYYY-MM-DD`; nil clears.
    func setDate(id: String, deadline: Bool, date: String?) -> (snapshot: TriageSnapshot, refusal: String?)
}

// The details modal's contract with the app: the snapshots it shows and the
// `DetailsBackend` protocol it calls. The protocol mirrors the Rust pieces the
// original Rust modal used: `DetailsDraft` (tally-viewmodel/src/details.rs) for saving,
// `filtered_projects`/`filtered_sections`/`filtered_persons` for the pickers,
// `i18n::parse_date`/`numeric_date` and `locale::format_month_year` for dates,
// `default_chase_date`, `markdown::parse_title`/`parse_notes`, and
// `DetailsEditor::person_commands` plus `TaskListView::delegate_details` for
// delegating. The real app adapts it over the bridge; the mock in
// MockDetailsBackend.swift behaves the same way for the gallery and tests.

import Foundation

// MARK: - Dates

/// A calendar day with no time or zone, like jiff's `civil::Date`.
public struct DetailsDate: Hashable, Comparable, Sendable, CustomStringConvertible {
    public var year: Int
    public var month: Int
    public var day: Int

    public init(year: Int, month: Int, day: Int) {
        self.year = year
        self.month = month
        self.day = day
    }

    public static func < (lhs: DetailsDate, rhs: DetailsDate) -> Bool {
        (lhs.year, lhs.month, lhs.day) < (rhs.year, rhs.month, rhs.day)
    }

    public var description: String {
        String(format: "%04d-%02d-%02d", year, month, day)
    }

    /// Today in the user's time zone.
    public static func today() -> DetailsDate {
        DetailsDate(Calendar.current.dateComponents([.year, .month, .day], from: Date()))
    }

    init(_ parts: DateComponents) {
        self.init(year: parts.year ?? 1970, month: parts.month ?? 1, day: parts.day ?? 1)
    }

    /// Day arithmetic runs on a fixed Gregorian calendar in UTC, so no
    /// daylight-saving change can skip or repeat a day.
    static let gregorian: Calendar = {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }()

    /// Noon UTC on this day, for formatters and arithmetic.
    var foundationDate: Date {
        Self.gregorian.date(from: DateComponents(year: year, month: month, day: day, hour: 12))!
    }

    func adding(days: Int = 0, months: Int = 0) -> DetailsDate {
        var date = foundationDate
        if months != 0 { date = Self.gregorian.date(byAdding: .month, value: months, to: date)! }
        if days != 0 { date = Self.gregorian.date(byAdding: .day, value: days, to: date)! }
        return DetailsDate(Self.gregorian.dateComponents([.year, .month, .day], from: date))
    }

    var firstOfMonth: DetailsDate { DetailsDate(year: year, month: month, day: 1) }

    /// Months since year zero, so two dates' difference counts whole months.
    var monthIndex: Int { year * 12 + month }

    /// 0 for Monday through 6 for Sunday.
    var mondayOffset: Int {
        (Self.gregorian.component(.weekday, from: foundationDate) + 5) % 7
    }
}

// MARK: - Snapshots

/// The task's lifecycle state, as `tally_core::State`.
public enum DetailsTaskState: String, Sendable, CaseIterable {
    case inbox, active, waiting, done, dropped

    /// The state's name in the breadcrumb (`state_label`).
    var label: String {
        switch self {
        // "Inbox" names a place; the state is "not yet triaged", so a task already
        // filed under a project never contradicts its breadcrumb.
        case .inbox: L("To triage")
        case .active: L("Active")
        case .waiting: L("Waiting")
        case .done: L("Done")
        case .dropped: L("Dropped")
        }
    }

    /// Only open work can be delegated (`can_delegate`).
    var canDelegate: Bool { self == .inbox || self == .active }
}

/// The task as the modal opens it.
public struct DetailsTask: Hashable, Sendable {
    public var id: String
    public var title: String
    public var notes: String?
    public var dueOn: DetailsDate?
    public var deadlineOn: DetailsDate?
    public var projectID: String?
    public var sectionID: String?
    /// 1 (P1) to 4 (P4).
    public var priority: Int
    public var state: DetailsTaskState
    public var assigneeID: String?
    /// The due date relative to today ("due Fri"), for a tooltip.
    public var dueRelative: String?
    /// The hard deadline relative to today, worded "due Mon", for a tooltip.
    public var deadlineRelative: String?
    /// The repeat rule's label ("every 3 days"), empty when it does not repeat.
    public var `repeat`: String
    /// The preferred block's start (minutes after midnight) and kind (`deep`,
    /// `reactive`, `admin`), or nil for none.
    public var repeatBlockStart: UInt16?
    public var repeatBlockKind: String?

    public init(id: String, title: String, notes: String? = nil, dueOn: DetailsDate? = nil,
                deadlineOn: DetailsDate? = nil, projectID: String? = nil, sectionID: String? = nil,
                priority: Int = 4, state: DetailsTaskState = .inbox, assigneeID: String? = nil,
                dueRelative: String? = nil, deadlineRelative: String? = nil, repeat: String = "",
                repeatBlockStart: UInt16? = nil, repeatBlockKind: String? = nil) {
        self.id = id
        self.title = title
        self.notes = notes
        self.dueOn = dueOn
        self.deadlineOn = deadlineOn
        self.projectID = projectID
        self.sectionID = sectionID
        self.priority = priority
        self.state = state
        self.assigneeID = assigneeID
        self.dueRelative = dueRelative
        self.deadlineRelative = deadlineRelative
        self.repeat = `repeat`
        self.repeatBlockStart = repeatBlockStart
        self.repeatBlockKind = repeatBlockKind
    }
}

public struct DetailsProject: Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public init(id: String, name: String) { self.id = id; self.name = name }
}

public struct DetailsSection: Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public init(id: String, name: String) { self.id = id; self.name = name }
}

public struct DetailsPerson: Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public init(id: String, name: String) { self.id = id; self.name = name }
}

/// The editable fields as the modal holds them before Save: Rust's
/// `DetailsDraft`. The date fields are raw text, parsed on save.
public struct DetailsDraft: Hashable, Sendable {
    public var taskID: String
    public var title: String
    public var notes: String
    public var due: String
    public var deadline: String
    /// The date picked from the grid (or the task's own), kept exactly when
    /// the field still shows its formatted text (`original_due`).
    public var originalDue: DetailsDate?
    public var originalDeadline: DetailsDate?
    public var projectID: String?
    public var sectionID: String?
    public var priority: Int
    /// Repeat field text; empty clears the rule (Rust's `DetailsDraft::repeat`).
    public var `repeat`: String
    /// The picked block, or nil for "No block".
    public var repeatBlockStart: UInt16?
    public var repeatBlockKind: String?

    public init(taskID: String, title: String, notes: String, due: String, deadline: String,
                originalDue: DetailsDate?, originalDeadline: DetailsDate?, projectID: String?,
                sectionID: String?, priority: Int, repeat: String = "",
                repeatBlockStart: UInt16? = nil, repeatBlockKind: String? = nil) {
        self.taskID = taskID
        self.title = title
        self.notes = notes
        self.due = due
        self.deadline = deadline
        self.originalDue = originalDue
        self.originalDeadline = originalDeadline
        self.projectID = projectID
        self.sectionID = sectionID
        self.priority = priority
        self.repeat = `repeat`
        self.repeatBlockStart = repeatBlockStart
        self.repeatBlockKind = repeatBlockKind
    }
}

/// The line under the Repeat field (`details_repeat_preview`): what the text
/// was understood as and the next dates, or the inline refusal.
public struct RepeatPreview: Hashable, Sendable {
    /// Whether the text is empty or a rule.
    public var ok: Bool
    /// The preview ("Every 3 days · next Thu 10 Dec, then Sun 13, Wed 16"),
    /// empty for an empty field, or the refusal when not `ok`.
    public var text: String

    public init(ok: Bool, text: String) {
        self.ok = ok
        self.text = text
    }

    /// An empty field: no rule and nothing to say.
    public static let empty = RepeatPreview(ok: true, text: "")
}

/// One Block picker row (`details_block_choices`): a start time and kind the
/// task's weekday templates hold.
public struct RepeatBlockChoice: Hashable, Sendable {
    /// Minutes after midnight.
    public var startMin: UInt16
    /// `deep`, `reactive` or `admin`.
    public var kind: String
    /// "15:00 Admin", translated.
    public var label: String
    /// No template commits this pair, so the planner may move it.
    public var flexible: Bool

    public init(startMin: UInt16, kind: String, label: String, flexible: Bool) {
        self.startMin = startMin
        self.kind = kind
        self.label = label
        self.flexible = flexible
    }

    /// The picker row's id: start and kind together.
    var id: String { Self.pickerID(startMin: startMin, kind: kind) }

    static func pickerID(startMin: UInt16, kind: String) -> String { "\(startMin):\(kind)" }
}

/// The Repeat and Block field labels, translated by Rust (`details_repeat_labels`).
public struct RepeatFieldLabels: Hashable, Sendable {
    public var `repeat`: String
    public var block: String
    /// The picker's empty choice.
    public var noBlock: String

    public init(repeat: String, block: String, noBlock: String) {
        self.repeat = `repeat`
        self.block = block
        self.noBlock = noBlock
    }
}

/// What a save did.
public enum DetailsSaveResult: Hashable, Sendable {
    /// The edit was dispatched.
    case saved
    /// The draft changed nothing, so nothing was dispatched; the modal closes.
    case unchanged
    /// Validation or the dispatch refused; the message shows on the modal.
    case refused(String)
}

/// One rendered block of notes, as `markdown::Block`.
public indirect enum DetailsNoteBlock: Hashable, Sendable {
    case paragraph([InlineSpanModel])
    /// `level` is 1 to 6.
    case heading(level: Int, spans: [InlineSpanModel])
    case codeBlock(String)
    case quote([DetailsNoteBlock])
    /// `start` is set for ordered lists.
    case list(start: Int?, items: [DetailsNoteListItem])
    case table(header: [[InlineSpanModel]], rows: [[[InlineSpanModel]]])
    case rule
}

public struct DetailsNoteListItem: Hashable, Sendable {
    /// Task-list state, when the item is a task.
    public var checked: Bool?
    public var blocks: [DetailsNoteBlock]
    public init(checked: Bool? = nil, blocks: [DetailsNoteBlock]) {
        self.checked = checked
        self.blocks = blocks
    }
}

// MARK: - Backend

/// Everything the details modal asks of the app. Editor state (focus, open
/// picker, calendar cursor) stays in `DetailsEditor`; every domain rule
/// (filtering, date parsing, validation, the commands) lives behind this.
@MainActor
public protocol DetailsBackend: AnyObject {
    /// The controller's today (`Controller::today`).
    var today: DetailsDate { get }

    /// The task to edit, or nil when it no longer exists (`open_details`).
    func task(id: String) -> DetailsTask?

    /// Non-archived projects whose names contain `query` (Unicode lowercase),
    /// sorted by name (`filtered_projects`).
    func projects(matching query: String) -> [DetailsProject]
    /// Sections of `projectID` whose names contain `query`, in position order
    /// (`filtered_sections`).
    func sections(of projectID: String, matching query: String) -> [DetailsSection]
    /// People whose names contain `query`, sorted by name (`filtered_persons`).
    func persons(matching query: String) -> [DetailsPerson]
    /// Why the person picker may not open ("There is no one to delegate to. Add someone in People first."), or nil
    /// (`Shell::open_details_person_picker`).
    func personPickerRefusal() -> String?

    /// Names for labels and the breadcrumb, including archived projects.
    func projectName(id: String) -> String?
    func sectionName(id: String) -> String?
    func personName(id: String) -> String?

    /// Natural-language, ISO or short-date text against `today` (`i18n::parse_date`).
    func parseDate(_ input: String, today: DetailsDate) -> DetailsDate?
    /// The short numeric date the fields show (`i18n::numeric_date`).
    func formatDate(_ date: DetailsDate) -> String
    /// The date as every other label names it: "tomorrow", "Fri", "12 Sep"
    /// (`i18n::relative_date`), so Details shares the core's vocabulary.
    func relativeDate(_ date: DetailsDate, today: DetailsDate) -> String
    /// The calendar's month title (`locale::format_month_year`).
    func formatMonthYear(_ date: DetailsDate) -> String
    /// When a delegated task is chased by default (`default_chase_date`).
    func defaultChaseDate(today: DetailsDate) -> DetailsDate

    /// Inline markdown of a title (`markdown::parse_title`).
    func parseTitle(_ raw: String) -> [InlineSpanModel]
    /// Block markdown of notes (`markdown::parse_notes`).
    func parseNotes(_ raw: String) -> [DetailsNoteBlock]

    /// The line under the Repeat field for `input`, against the date the Due
    /// field holds (nil when undated) (`details_repeat_preview`).
    func repeatPreview(taskID: String, input: String, due: DetailsDate?) -> RepeatPreview
    /// The Block picker's pairs for the task, by start (`details_block_choices`).
    func blockChoices(taskID: String) -> [RepeatBlockChoice]
    /// The Repeat and Block field labels (`details_repeat_labels`).
    var repeatLabels: RepeatFieldLabels { get }
    /// A stored Block pair's label, for one the picker no longer offers
    /// ("17:00 Deep", `details_block_label`).
    func blockLabel(startMin: UInt16, kind: String) -> String

    /// Validates and dispatches the draft (`TaskListView::save_details`):
    /// unchanged closes, `DetailsDraft::command` errors and dispatch errors refuse.
    func save(_ draft: DetailsDraft) -> DetailsSaveResult
    /// Delegates the task to `personID`, saving a changed draft first
    /// (`DetailsEditor::person_commands`, then each command in order). Returns
    /// the refusal message, or nil on success.
    func delegate(_ draft: DetailsDraft, to personID: String) -> String?
}

extension DetailsBackend {
    /// The rule as the mock knows it: nobody to delegate to refuses.
    public func personPickerRefusal() -> String? {
        persons(matching: "").isEmpty ? L("There is no one to delegate to. Add someone in People first.") : nil
    }
}

/// Which field a refused save is about, from the draft itself rather than the
/// refusal's wording. The save checks the title, then the notes, then the
/// dates (`DetailsDraft::command`), so the first of those that fails is the
/// field.
@MainActor
enum DetailsRefusal {
    /// The core's limits (`MAX_TITLE_GRAPHEMES`, `MAX_NOTES_GRAPHEMES`).
    static let maxTitle = 500
    static let maxNotes = 10_000

    static func field(of draft: DetailsDraft, backend: DetailsBackend) -> DetailsField? {
        let title = draft.title.trimmingCharacters(in: .whitespacesAndNewlines)
        if title.isEmpty || title.count > maxTitle { return .title }
        if draft.notes.trimmingCharacters(in: .whitespacesAndNewlines).count > maxNotes { return .notes }
        for (field, raw, original) in [(DetailsField.due, draft.due, draft.originalDue),
                                       (.deadline, draft.deadline, draft.originalDeadline)] {
            let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            if text.isEmpty { continue }
            if let original, text == backend.formatDate(original) { continue }
            if backend.parseDate(text, today: backend.today) == nil { return field }
        }
        if !backend.repeatPreview(taskID: draft.taskID, input: draft.repeat, due: dueDate(of: draft, backend: backend)).ok {
            return .repeat
        }
        return nil
    }

    /// The date the Due field holds: the picked one while its text still
    /// shows it, else the parsed text; nil when empty or unreadable.
    static func dueDate(of draft: DetailsDraft, backend: DetailsBackend) -> DetailsDate? {
        let text = draft.due.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.isEmpty { return nil }
        if let original = draft.originalDue, text == backend.formatDate(original) { return original }
        return backend.parseDate(text, today: backend.today)
    }
}

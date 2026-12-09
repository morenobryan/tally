// The editor state behind the details modal, ported from `DetailsEditor` in
// the original Rust details view and the details key routing of its
// task list (`on_details_key`,
// `on_details_navigation_key`, `dismiss_details_popovers`, `save_details`,
// `delegate_details`).
//
// It holds only view state: which field has the keyboard, which picker or
// calendar is open, the calendar's cursor, the inline error, and the draft's
// raw field values. Filtering, date parsing, validation and the commands are
// the backend's (DetailsBackend.swift). Text editing itself belongs to the
// native fields; `handle(_:isRepeat:)` only takes the keys the modal owns and
// reports the rest as unhandled so they reach the focused field.

import Foundation
import Observation

/// Which part of the modal owns the keyboard, in Tab order.
public enum DetailsField: Int, CaseIterable, Hashable, Sendable {
    case title, notes, due, deadline, `repeat`, block, project, section, person, priority

    /// Whether the field edits text, so typing and caret keys apply to it.
    public var isText: Bool {
        switch self {
        case .title, .notes, .due, .deadline, .repeat: true
        default: false
        }
    }
    var isDate: Bool { self == .due || self == .deadline }

    /// The picker a row opens: Block, Project, Section and Person are drop-downs.
    var pickerKind: DetailsPickerKind? {
        switch self {
        case .block: .block
        case .project: .project
        case .section: .section
        case .person: .person
        default: nil
        }
    }
}

/// Which text control should be first responder.
enum DetailsFocusTarget: Hashable {
    case title, notes, due, deadline, `repeat`
    /// The open picker's filter.
    case filter

    init?(_ field: DetailsField) {
        switch field {
        case .title: self = .title
        case .notes: self = .notes
        case .due: self = .due
        case .deadline: self = .deadline
        case .repeat: self = .repeat
        case .block, .project, .section, .person, .priority: return nil
        }
    }

    var field: DetailsField? {
        switch self {
        case .title: .title
        case .notes: .notes
        case .due: .due
        case .deadline: .deadline
        case .repeat: .repeat
        case .filter: nil
        }
    }
}

public enum DetailsPickerKind: Hashable, Sendable {
    case block, project, section, person

    /// The row that opens this picker.
    var field: DetailsField {
        switch self {
        case .block: .block
        case .project: .project
        case .section: .section
        case .person: .person
        }
    }
}

/// The open project, section or person picker (`view_model::Picker`).
public struct DetailsPicker: Hashable, Sendable {
    public var kind: DetailsPickerKind
    public var query = ""
    public var selected = 0
}

/// One row of an open picker; `id` is nil for `No project`/`No section`/`No block`.
struct DetailsPickerRow: Hashable {
    var id: String?
    var label: String
    /// A Block row's kind, for its colour dot.
    var kind: CalendarBlockKind? = nil
    /// Muted words after the label (a Block row's "Flexible").
    var detail: String? = nil
}

/// Why the modal closed, so the host knows whether to refresh.
public enum DetailsOutcome: Hashable, Sendable {
    /// Esc, the backdrop or ⌘↵ on a draft that changed nothing.
    case closed
    /// The edit was saved.
    case saved
    /// A second dismiss on an invalid draft: the edits were thrown away, and
    /// the host posts the editor's `notice`.
    case discarded
    /// The task was delegated to this person (after saving a changed draft).
    case delegated(personID: String)
}

/// A key the modal may take, however it was delivered.
public enum DetailsKey: Hashable, Sendable {
    case tab, backtab, enter, commandEnter, escape, space
    case up, down, left, right, pageUp, pageDown, backspace
    /// A printable character with no modifier but Shift.
    case character(String)
    /// Any other key without ⌘ or ⌃: modified arrows, forward delete, Home,
    /// dead keys. Text fields keep these; rows swallow them.
    case other
}

@MainActor
@Observable
public final class DetailsEditor {
    public let backend: DetailsBackend
    /// The task as it was opened; the draft is built over it.
    public private(set) var task: DetailsTask

    // The draft's fields.
    public private(set) var title: String
    public private(set) var notes: String
    public private(set) var due: String
    public private(set) var deadline: String
    public private(set) var selectedDue: DetailsDate?
    public private(set) var selectedDeadline: DetailsDate?
    public private(set) var projectID: String?
    public private(set) var sectionID: String?
    public private(set) var priority: Int
    /// The Repeat field's text: the rule's label, or what is being typed.
    public private(set) var repeatText: String
    /// The picked block's start and kind, or nil for "No block".
    public private(set) var blockStart: UInt16?
    public private(set) var blockKind: String?
    /// The line under Repeat, refreshed when Repeat or Due changes.
    public private(set) var repeatPreview: RepeatPreview = .empty
    /// The Repeat and Block labels, translated by the backend.
    public let repeatLabels: RepeatFieldLabels

    /// The field receiving keys.
    public private(set) var focus: DetailsField = .title
    public private(set) var picker: DetailsPicker? {
        // Rows are asked of Rust when the picker opens, changes kind or its
        // query changes; moving the highlight reuses them.
        didSet {
            if picker?.kind != oldValue?.kind || picker?.query != oldValue?.query { refreshPickerRows() }
        }
    }
    /// The open picker's rows, with the leading `No project`/`No section` row.
    private(set) var pickerRows: [DetailsPickerRow] = []
    /// The date field whose month grid is open.
    public private(set) var calendar: DetailsField?
    /// Months browsed away from the parsed date.
    private(set) var calendarOffset = 0
    /// The day the keyboard highlights; nil means the selected date, or today.
    private(set) var calendarCursor: DetailsDate?
    /// The inline error, shown until the next edit.
    public private(set) var error: String?
    /// Set once the modal should close.
    public private(set) var outcome: DetailsOutcome?
    /// What the host should tell the person after the modal closes.
    public private(set) var notice: Notice?
    /// The error the last dismiss showed. Only while `error` still holds it
    /// does the next dismiss count as asking to discard; an edit clears it,
    /// and a delegation (which may commit part of the draft) disarms it.
    private var dismissRefusal: String?
    /// Bumped whenever focus is set on purpose, so the view re-applies the
    /// first responder and moves the caret to the end (Rust `focus_field`).
    private(set) var focusRequest = 0

    /// Whether the focused text control holds IME marked text. The view
    /// installs the real check; saving is refused while it is true.
    var isComposing: () -> Bool = { false }

    /// Whether a text control holds the first responder. While a picker has
    /// just opened its filter may not have it yet: the editor takes typed
    /// characters itself until it does, so fast typing is not lost.
    var hasTextResponder: () -> Bool = { true }

    /// Opens `taskID`, or returns nil when the task no longer exists.
    public convenience init?(backend: DetailsBackend, taskID: String) {
        guard let task = backend.task(id: taskID) else { return nil }
        self.init(backend: backend, task: task)
    }

    /// Builds an editor from a task: the title is focused with its text
    /// selected; the other fields hold the task's values.
    public init(backend: DetailsBackend, task: DetailsTask) {
        self.backend = backend
        self.task = task
        title = task.title
        notes = task.notes ?? ""
        due = task.dueOn.map(backend.formatDate) ?? ""
        deadline = task.deadlineOn.map(backend.formatDate) ?? ""
        selectedDue = task.dueOn
        selectedDeadline = task.deadlineOn
        projectID = task.projectID
        sectionID = task.sectionID
        priority = task.priority
        repeatText = task.repeat
        blockStart = task.repeatBlockStart
        blockKind = task.repeatBlockKind
        repeatLabels = backend.repeatLabels
        refreshRepeatPreview()
    }

    var today: DetailsDate { backend.today }
    var canDelegate: Bool { task.state.canDelegate }

    // MARK: Draft

    /// The draft to save, the editor's fields over the task.
    public var draft: DetailsDraft {
        DetailsDraft(
            taskID: task.id, title: title, notes: notes, due: due, deadline: deadline,
            originalDue: selectedDue, originalDeadline: selectedDeadline,
            projectID: projectID, sectionID: sectionID, priority: priority,
            repeat: repeatText, repeatBlockStart: blockStart, repeatBlockKind: blockKind
        )
    }

    func text(_ field: DetailsField) -> String {
        switch field {
        case .title: title
        case .notes: notes
        case .due: due
        case .deadline: deadline
        case .repeat: repeatText
        default: ""
        }
    }

    /// A native field's edit. Any edit clears the error; a date edit re-centres
    /// the calendar on the parsed text (Rust `reset_calendar_month`).
    func setText(_ field: DetailsField, _ value: String) {
        guard value != text(field) else { return }
        switch field {
        case .title: title = value
        case .notes: notes = value
        case .due: due = value
        case .deadline: deadline = value
        case .repeat: repeatText = value
        default: return
        }
        if field.isDate {
            calendarOffset = 0
            calendarCursor = nil
        }
        if field == .repeat || field == .due { refreshRepeatPreview() }
        error = nil
    }

    // MARK: Repeat

    /// Asks the backend what the Repeat text means against the Due field.
    private func refreshRepeatPreview() {
        repeatPreview = backend.repeatPreview(taskID: task.id, input: repeatText,
                                              due: DetailsRefusal.dueDate(of: draft, backend: backend))
    }

    /// The Block field shows only once Repeat holds a rule.
    public var blockVisible: Bool {
        repeatPreview.ok && !repeatText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// The task's Block choices, asked for once per open picker.
    private var blockChoices: [RepeatBlockChoice] { backend.blockChoices(taskID: task.id) }

    /// The picked block's label ("15:00 Admin"), or nil for "No block". A
    /// stored pair the task's kind no longer fits is still named, by Rust.
    var blockLabel: String? {
        remembered(&blockLabelMemo, BlockKey(start: blockStart, kind: blockKind)) { key in
            guard let blockStart = key.start, let blockKind = key.kind else { return nil }
            if let choice = blockChoices.first(where: { $0.startMin == blockStart && $0.kind == blockKind }) {
                return choice.label
            }
            return backend.blockLabel(startMin: blockStart, kind: blockKind)
        }
    }

    // MARK: Focus

    /// The field after `focus` in the Tab cycle: Title, Notes, Due,
    /// Deadline, Repeat, then Block once Repeat parses, and the rows. Person
    /// is skipped when the task cannot be delegated.
    func nextField() -> DetailsField { field(after: focus, step: 1) }

    func prevField() -> DetailsField { field(after: focus, step: -1) }

    private func field(after start: DetailsField, step: Int) -> DetailsField {
        let count = DetailsField.allCases.count
        var raw = start.rawValue
        repeat {
            raw = (raw + step + count) % count
        } while !isReachable(DetailsField(rawValue: raw)!)
        return DetailsField(rawValue: raw)!
    }

    private func isReachable(_ field: DetailsField) -> Bool {
        switch field {
        case .person: canDelegate
        case .block: blockVisible
        default: true
        }
    }

    /// Focuses `field` with the caret at the end, closing any picker or
    /// calendar. A click on a rendered title or notes also clears the error
    /// (`focus_details_field`); Tab does not.
    func focusField(_ field: DetailsField, clearError: Bool = false) {
        focus = field
        calendar = nil
        picker = nil
        calendarOffset = 0
        calendarCursor = nil
        if clearError { error = nil }
        focusRequest += 1
    }

    /// The first responder the view should hold now.
    var focusTarget: DetailsFocusTarget? {
        picker != nil ? .filter : DetailsFocusTarget(focus)
    }

    // MARK: Pickers

    /// Opens the project picker, or closes it when it is already open.
    func openProjectPicker() {
        error = nil
        togglePicker(.project)
    }

    /// Opens the section picker, refusing without a project.
    func openSectionPicker() {
        error = nil
        guard projectID != nil else {
            error = L("Pick a project first, then press return.")
            return
        }
        togglePicker(.section)
    }

    /// Opens the person picker, refusing with no people to choose.
    func openPersonPicker() {
        error = nil
        guard canDelegate else { return }
        if let refusal = backend.personPickerRefusal() {
            error = refusal
            return
        }
        togglePicker(.person)
    }

    /// Opens the Block picker, only while Repeat holds a rule.
    func openBlockPicker() {
        error = nil
        guard blockVisible else { return }
        togglePicker(.block)
    }

    func openPicker(_ kind: DetailsPickerKind) {
        switch kind {
        case .block: openBlockPicker()
        case .project: openProjectPicker()
        case .section: openSectionPicker()
        case .person: openPersonPicker()
        }
    }

    /// Toggles a picker, replacing any different picker already open. A new
    /// picker highlights the current value, so ↑/↓ move from there.
    private func togglePicker(_ kind: DetailsPickerKind) {
        calendar = nil
        guard picker?.kind != kind else {
            picker = nil
            return
        }
        picker = DetailsPicker(kind: kind)
        let current: String? = switch kind {
        case .block: blockStart.flatMap { start in blockKind.map { RepeatBlockChoice.pickerID(startMin: start, kind: $0) } }
        case .project: projectID
        case .section: sectionID
        case .person: task.assigneeID
        }
        if let index = pickerRows.firstIndex(where: { $0.id == current }) {
            picker?.selected = index
        }
    }

    /// Opens the focused row's picker already filtered by `text`: typing on
    /// a closed Project, Section or Person row starts a search.
    private func openPicker(_ kind: DetailsPickerKind, filter text: String) {
        openPicker(kind)
        if picker?.kind == kind { setPickerQuery(text) }
    }

    func closePicker() {
        picker = nil
    }

    /// Re-asks the backend for the open picker's rows.
    private func refreshPickerRows() {
        pickerRows = makePickerRows()
    }

    private func makePickerRows() -> [DetailsPickerRow] {
        guard let picker else { return [] }
        switch picker.kind {
        case .block:
            let query = picker.query.lowercased()
            let choices = blockChoices.filter { query.isEmpty || $0.label.lowercased().contains(query) }
            return [DetailsPickerRow(id: nil, label: repeatLabels.noBlock)]
                + choices.map {
                    DetailsPickerRow(id: $0.id, label: $0.label, kind: CalendarBlockKind(rawValue: $0.kind),
                                     detail: $0.flexible ? L("Flexible") : nil)
                }
        case .project:
            return [DetailsPickerRow(id: nil, label: L("No project"))]
                + backend.projects(matching: picker.query).map { DetailsPickerRow(id: $0.id, label: $0.name) }
        case .section:
            let sections = projectID.map { backend.sections(of: $0, matching: picker.query) } ?? []
            return [DetailsPickerRow(id: nil, label: L("No section"))]
                + sections.map { DetailsPickerRow(id: $0.id, label: $0.name) }
        case .person:
            return backend.persons(matching: picker.query).map { DetailsPickerRow(id: $0.id, label: $0.name) }
        }
    }

    /// The filter field's edit: a new query moves the highlight to the first
    /// match, past `No project`/`No section`, so typing and ↵ picks it.
    func setPickerQuery(_ query: String) {
        guard var current = picker, current.query != query else { return }
        current.query = query
        current.selected = 0
        picker = current
        let rows = pickerRows
        if !query.isEmpty, rows.first?.id == nil, rows.count > 1 {
            picker?.selected = 1
        }
    }

    /// Moves the highlight by `delta`, clamped to the rows.
    func movePicker(_ delta: Int) {
        guard var current = picker else { return }
        let last = max(0, pickerRows.count - 1)
        current.selected = max(0, min(last, current.selected + delta))
        picker = current
    }

    /// Chooses a row by index and confirms it (a click on the row).
    func choosePicker(_ index: Int) {
        guard var current = picker else { return }
        current.selected = index
        picker = current
        confirmPicker()
    }

    /// Confirms the open picker. Project and section change the draft (a new
    /// project clears the section); a person delegates at once.
    func confirmPicker() {
        guard let current = picker else { return }
        let rows = pickerRows
        switch current.kind {
        case .block:
            let chosen = rows.indices.contains(current.selected) ? rows[current.selected].id : nil
            let choice = chosen.flatMap { id in blockChoices.first { $0.id == id } }
            blockStart = choice?.startMin
            blockKind = choice?.kind
            picker = nil
        case .project:
            let chosen = rows.indices.contains(current.selected) ? rows[current.selected].id : nil
            if chosen != projectID { sectionID = nil }
            projectID = chosen
            picker = nil
        case .section:
            sectionID = rows.indices.contains(current.selected) ? rows[current.selected].id : nil
            picker = nil
        case .person:
            guard rows.indices.contains(current.selected), let person = rows[current.selected].id else { return }
            picker = nil
            delegate(to: person)
        }
    }

    // MARK: Calendar

    /// Opens `field`'s month grid, focusing it. With `toggle`, a second
    /// request for the same field closes it.
    func openCalendar(_ field: DetailsField, toggle: Bool) {
        guard field.isDate else { return }
        if toggle && calendar == field {
            calendar = nil
            return
        }
        if focus != field { focusField(field) }
        picker = nil
        if calendar != field {
            calendarOffset = 0
            calendarCursor = nil
        }
        calendar = field
    }

    @discardableResult
    func closeCalendar() -> Bool {
        calendarCursor = nil
        defer { calendar = nil }
        return calendar != nil
    }

    /// Whether the focused date field's grid is open.
    var calendarIsOpen: Bool { calendar != nil && calendar == focus }

    /// The date the focused field holds: the one picked while its text still
    /// matches, else the parsed text.
    var calendarSelected: DetailsDate? {
        let picked: DetailsDate? = switch focus {
        case .due: selectedDue
        case .deadline: selectedDeadline
        default: nil
        }
        let raw = text(focus).trimmingCharacters(in: .whitespacesAndNewlines)
        if let picked, backend.formatDate(picked) == raw { return picked }
        return backend.parseDate(text(focus), today: today)
    }

    /// The first day of the month the grid shows.
    var calendarMonth: DetailsDate {
        (calendarSelected ?? today).firstOfMonth.adding(months: calendarOffset)
    }

    /// The day the keyboard highlights: the cursor, the selection, or today.
    var calendarCursorDay: DetailsDate {
        calendarCursor ?? calendarSelected ?? today
    }

    /// Moves the highlighted day by `months` then `days`, turning the grid to
    /// the month it lands in.
    func moveCalendarCursor(months: Int, days: Int) {
        let to = calendarCursorDay.adding(months: months).adding(days: days)
        let base = (calendarSelected ?? today).firstOfMonth
        calendarOffset = to.monthIndex - base.monthIndex
        calendarCursor = to
        error = nil
    }

    /// ‹ and ›: browse a month without moving the keyboard day.
    func shiftCalendar(_ delta: Int) {
        calendarOffset += delta
        calendarCursor = nil
    }

    /// Picks `date` for the focused date field and closes the grid.
    func chooseDate(_ date: DetailsDate) {
        let formatted = backend.formatDate(date)
        switch focus {
        case .due:
            selectedDue = date
            due = formatted
            refreshRepeatPreview()
        case .deadline:
            selectedDeadline = date
            deadline = formatted
        default:
            return
        }
        calendar = nil
        calendarCursor = nil
        error = nil
        focusRequest += 1
    }

    /// The 42 days of the Monday-first grid showing `calendarMonth`.
    var calendarDays: [DetailsDate] {
        let month = calendarMonth
        let start = month.adding(days: -month.mondayOffset)
        return (0..<42).map { start.adding(days: $0) }
    }

    // MARK: Priority

    /// Moves the priority one step: -1 towards P1, 1 towards P4.
    func stepPriority(_ delta: Int) {
        priority = max(1, min(4, priority + delta))
        error = nil
    }

    func setPriority(_ level: Int) {
        priority = max(1, min(4, level))
        error = nil
    }

    // MARK: Save, delegate, close

    /// Saves the draft, refusing while the focused field is composing.
    public func save() {
        guard !isComposing() else { return }
        switch backend.save(draft) {
        case .saved: outcome = .saved
        case .unchanged: outcome = .closed
        case .refused(let message): error = shown(message)
        }
    }

    /// Whether the next esc would discard the draft: an invalid draft showed
    /// its error and the person has not edited since.
    var discardPending: Bool {
        guard let refusal = dismissRefusal else { return false }
        return error == refusal
    }

    /// The field an error is about, for marking it (see `DetailsRefusal`).
    var errorField: DetailsField? {
        error == nil ? nil : DetailsRefusal.field(of: draft, backend: backend)
    }

    /// A refusal as shown: when it is about a date, it also names the forms
    /// that work, since the backend only says what it could not read.
    private func shown(_ refusal: String) -> String {
        guard let field = DetailsRefusal.field(of: draft, backend: backend), field.isDate else { return refusal }
        var sentence = refusal.trimmingCharacters(in: .whitespaces)
        while sentence.hasSuffix(".") { sentence.removeLast() }
        return "\(sentence). \(LF("Try a date like {}, tomorrow, fri or in 3 days.", backend.formatDate(today)))"
    }

    /// The footer's hints: the picker's keys while one is open, the way to
    /// work a focused drop-down, a warning while esc would discard, else how
    /// to move, save and close.
    var footerHints: [FooterHint] {
        if picker != nil { return FooterHints.pickerHints() }
        if discardPending {
            return [
                FooterHint(L("esc again discards your changes"), destructive: true),
                FooterHint(L("edit the field to keep them"), drop: 1),
                FooterHints.detailsKeys,
            ]
        }
        if focus.pickerKind != nil {
            return [
                FooterHint(L("space or ↓ choose"), drop: 1), FooterHint(L("type to filter"), drop: 3),
                FooterHint(L("esc done"), drop: 2), FooterHints.detailsKeys,
            ]
        }
        return [
            FooterHint(L("esc done"), drop: 1), FooterHint(L("tab next field"), drop: 2),
            FooterHint(L("⌘Z undo"), drop: 3), FooterHints.detailsKeys,
        ]
    }

    private func delegate(to person: String) {
        // The edit may commit before the delegation is refused, so what is on
        // screen is no longer purely unsaved: never offer to discard it.
        dismissRefusal = nil
        if let message = backend.delegate(draft, to: person) {
            error = message
        } else {
            outcome = .delegated(personID: person)
        }
    }

    /// Esc, the backdrop and ⌘↵: saves a dirty valid draft and closes a clean
    /// one. An invalid draft shows its error and stays; dismissing again
    /// discards it with a "Changes discarded" notice. Never writes a
    /// half-typed value and never discards unasked.
    ///
    /// A key repeat (a held esc) is ignored: only a fresh press can be the
    /// second one that discards.
    public func dismiss(isRepeat: Bool = false) {
        guard !isRepeat, !isComposing() else { return }
        if let refusal = dismissRefusal, error == refusal {
            notice = Notice(L("Changes discarded"), style: .info)
            outcome = .discarded
            return
        }
        dismissRefusal = nil
        switch backend.save(draft) {
        case .saved: outcome = .saved
        case .unchanged: outcome = .closed
        case .refused(let message):
            let shownMessage = shown(message)
            error = shownMessage
            dismissRefusal = shownMessage
        }
    }

    /// A click elsewhere in the modal closes an open picker or calendar.
    func dismissPopovers() {
        picker = nil
        closeCalendar()
    }

    // MARK: Keys

    /// Routes one key. Returns whether the modal took it; an unhandled key
    /// goes on to the focused native field. Mirrors `on_details_key`.
    @discardableResult
    public func handle(_ key: DetailsKey, isRepeat: Bool = false) -> Bool {
        if picker != nil {
            // An open picker owns the keyboard. Characters, Space, Backspace
            // and ←/→ go to its filter field, so input methods compose there.
            switch key {
            case .escape: closePicker()
            case .up: movePicker(-1)
            case .down: movePicker(1)
            // ⌘↵ only confirms the picker, as in Rust; it does not save.
            case .enter, .commandEnter: if !isRepeat { confirmPicker() }
            case .tab, .backtab, .pageUp, .pageDown: break
            // Until the filter field has the keyboard, typing edits the query here.
            case .character(let text) where !hasTextResponder():
                setPickerQuery((picker?.query ?? "") + text)
            case .space where !hasTextResponder():
                setPickerQuery((picker?.query ?? "") + " ")
            case .backspace where !hasTextResponder():
                setPickerQuery(String((picker?.query ?? "").dropLast()))
            case .space, .left, .right, .backspace, .character, .other: return false
            }
            return true
        }

        if handleNavigation(key, isRepeat: isRepeat) { return true }

        switch key {
        case .commandEnter:
            if !isRepeat { dismiss() }
            return true
        case .escape:
            if !closeCalendar() { dismiss(isRepeat: isRepeat) }
            return true
        case .tab, .backtab:
            if !isRepeat {
                closeCalendar()
                focusField(key == .tab ? nextField() : prevField())
            }
            return true
        case .enter:
            switch focus {
            case .notes:
                return false // a newline, from the native editor
            case .title:
                if !isRepeat { focusField(.notes) }
            case .due:
                if !isRepeat { closeCalendar(); focusField(.deadline) }
            case .deadline:
                if !isRepeat { closeCalendar(); focusField(.due) }
            default:
                break
            }
            return true
        default:
            return false
        }
    }

    /// The keys that move around without editing text: the open calendar's
    /// day cursor and the rows (`on_details_navigation_key`).
    private func handleNavigation(_ key: DetailsKey, isRepeat: Bool) -> Bool {
        if focus.isDate {
            guard calendarIsOpen else {
                if key == .down {
                    openCalendar(focus, toggle: false)
                    return true
                }
                return false
            }
            let step: (months: Int, days: Int)
            switch key {
            case .left: step = (0, -1)
            case .right: step = (0, 1)
            case .up: step = (0, -7)
            case .down: step = (0, 7)
            case .pageUp: step = (-1, 0)
            case .pageDown: step = (1, 0)
            case .enter:
                if !isRepeat { chooseDate(calendarCursorDay) }
                return true
            default: return false
            }
            moveCalendarCursor(months: step.months, days: step.days)
            return true
        }

        if let kind = focus.pickerKind {
            switch key {
            // Like a native pop-up button: ↵, space, ↓ or ↑ open the list.
            case .enter, .space, .down, .up:
                if !isRepeat { openPicker(kind) }
                return true
            // Typing opens it filtered by what was typed.
            case .character(let text):
                openPicker(kind, filter: text)
                return true
            default:
                break
            }
        }

        switch (focus, key) {
        case (.priority, .left), (.priority, .up):
            stepPriority(-1)
            return true
        case (.priority, .right), (.priority, .down):
            stepPriority(1)
            return true
        case (.priority, .character(let digit)) where ["1", "2", "3", "4"].contains(digit):
            setPriority(Int(digit)!)
            return true
        case (let field, _) where !field.isText:
            // Rows swallow text keys; Tab, esc and ⌘↵ fall through.
            return ![.tab, .backtab, .escape, .commandEnter].contains(key)
        default:
            return false
        }
    }

    // MARK: Labels

    // The card's body re-runs on every keystroke, so what it shows from Rust
    // is remembered per input: an edit to one field never re-asks Rust about
    // the others. The memos are not observed; the inputs they key on are.
    @ObservationIgnored private var titleSpansMemo: (key: String, value: [InlineSpanModel])?
    @ObservationIgnored private var noteBlocksMemo: (key: String, value: [DetailsNoteBlock])?
    @ObservationIgnored private var projectLabelMemo: (key: String?, value: String?)?
    @ObservationIgnored private var sectionLabelMemo: (key: String?, value: String?)?
    @ObservationIgnored private var assigneeLabelMemo: (key: String?, value: String?)?
    @ObservationIgnored private var blockLabelMemo: (key: BlockKey, value: String?)?

    private struct BlockKey: Equatable {
        var start: UInt16?
        var kind: String?
    }

    /// Returns `memo`'s value while its key is `key`, else computes and keeps a new one.
    private func remembered<Key: Equatable, Value>(_ memo: inout (key: Key, value: Value)?, _ key: Key,
                                                   _ make: (Key) -> Value) -> Value {
        if let memo, memo.key == key { return memo.value }
        let value = make(key)
        memo = (key, value)
        return value
    }

    /// The title's inline markdown, as Rust parses it (the idle title).
    var titleSpans: [InlineSpanModel] {
        remembered(&titleSpansMemo, title) { [backend] in backend.parseTitle($0) }
    }

    /// The notes' markdown blocks, as Rust parses them (the idle notes).
    var noteBlocks: [DetailsNoteBlock] {
        remembered(&noteBlocksMemo, notes) { [backend] in backend.parseNotes($0) }
    }

    var projectLabel: String? {
        remembered(&projectLabelMemo, projectID) { [backend] in $0.flatMap(backend.projectName) }
    }

    var sectionLabel: String? {
        remembered(&sectionLabelMemo, sectionID) { [backend] in $0.flatMap(backend.sectionName) }
    }

    var assigneeLabel: String? {
        remembered(&assigneeLabelMemo, task.assigneeID) { [backend] in $0.flatMap(backend.personName) }
    }

    /// Where the task lives, above the title: `Work / Planning`. The status
    /// is its own tag (`statusTag`), not part of the place.
    var breadcrumb: String {
        switch (projectLabel, sectionLabel) {
        case let (project?, section?): "\(project) / \(section)"
        case let (project?, nil): project
        default: L("Task details")
        }
    }

    /// The task's status, drawn as a tag beside the breadcrumb.
    var statusTag: String { task.state.label }

    /// A finished or dropped task shows its title muted, so the state reads
    /// from the title as well as the tag.
    var titleIsMuted: Bool { task.state == .done || task.state == .dropped }

    /// The tooltip of a date row: what the field means, then the relative date.
    /// Due is the planned day; hard due is the date it must be finished by.
    func dateHelp(_ field: DetailsField) -> String? {
        let relative = field == .due ? task.dueRelative : task.deadlineRelative
        let meaning = field == .due ? L("Due is when you plan to work on it.") : L("Hard due is the date it must be finished by.")
        guard field == .due || field == .deadline else { return nil }
        return relative.map { "\(meaning) · \($0)" } ?? meaning
    }

    /// The picker header around its filter: (`Project: `, ``) etc. The
    /// catalog strings stay whole; the filter's slot is cut out of them.
    var pickerHeader: (prefix: String, suffix: String) {
        let marker = "\u{1}"
        let full: String
        switch picker?.kind {
        case .person:
            // T-12: "Tue", "tomorrow", "24 Dec", the way every other label names a date.
            let chase = backend.relativeDate(backend.defaultChaseDate(today: today), today: today)
            full = LF("Person: {} · chase {}", marker, chase)
        case .section:
            full = LF("Section: {}", marker)
        case .block:
            full = LF("Block: {}", marker)
        default:
            full = LF("Project: {}", marker)
        }
        let parts = full.components(separatedBy: marker)
        return (parts.first ?? "", parts.dropFirst().joined())
    }
}

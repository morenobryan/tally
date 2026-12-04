// The details modal's local data model and editor state, ported from
// crates/tally-app/src/ui/details.rs (`DetailsEditor`) and the key routing in
// ui/task_list.rs (`on_details_key`, `on_details_navigation_key`).
//
// Spike-only: this folder owns its own model so it does not depend on the
// list contract. Wave 2 would map `DetailsDraft` onto the Rust view model.

import Foundation
import Observation

// MARK: - Data

struct DetailsProject: Identifiable, Hashable { let id: String; let name: String }
struct DetailsSection: Identifiable, Hashable { let id: String; let projectID: String; let name: String }
struct DetailsPerson: Identifiable, Hashable { let id: String; let name: String }

enum DetailsTaskState: String { case inbox = "Inbox", active = "Active", waiting = "Waiting", done = "Done", dropped = "Dropped" }

/// What the modal edits and hands back on save.
struct DetailsDraft: Equatable {
    var title: String
    var notes: String
    /// The raw text of the date fields; parsed on save, like the Rust draft.
    var due: String
    var deadline: String
    var projectID: String?
    var sectionID: String?
    var personID: String?
    /// 1...4.
    var priority: Int
    var state: DetailsTaskState
}

/// The slice of the backend the modal needs.
@MainActor
protocol DetailsBackend: AnyObject {
    var today: Date { get }
    func projects() -> [DetailsProject]
    func sections(in projectID: String) -> [DetailsSection]
    func persons() -> [DetailsPerson]
    /// Validates and stores the draft; returns an error message to show inline.
    func save(_ draft: DetailsDraft) -> String?
}

@MainActor
final class MockDetailsBackend: DetailsBackend {
    let today: Date
    private(set) var saved: [DetailsDraft] = []
    private let allProjects = [
        DetailsProject(id: "work", name: "Work"),
        DetailsProject(id: "home", name: "Home"),
        DetailsProject(id: "sync", name: "Sync engine"),
        DetailsProject(id: "garden", name: "Garden"),
        DetailsProject(id: "travel", name: "Travel 2027"),
    ]
    private let allSections = [
        DetailsSection(id: "planning", projectID: "work", name: "Planning"),
        DetailsSection(id: "reviews", projectID: "work", name: "Reviews"),
        DetailsSection(id: "hiring", projectID: "work", name: "Hiring"),
        DetailsSection(id: "repairs", projectID: "home", name: "Repairs"),
        DetailsSection(id: "admin", projectID: "home", name: "Admin"),
        DetailsSection(id: "protocol", projectID: "sync", name: "Protocol"),
    ]
    private let allPersons = [
        DetailsPerson(id: "ana", name: "Ana Souza"),
        DetailsPerson(id: "kenji", name: "Kenji Watanabe"),
        DetailsPerson(id: "lea", name: "Léa Martin"),
        DetailsPerson(id: "sam", name: "Sam Okafor"),
    ]

    init(today: Date = Date()) { self.today = Calendar.current.startOfDay(for: today) }

    func projects() -> [DetailsProject] { allProjects.sorted { $0.name.lowercased() < $1.name.lowercased() } }
    func sections(in projectID: String) -> [DetailsSection] { allSections.filter { $0.projectID == projectID } }
    func persons() -> [DetailsPerson] { allPersons }
    func save(_ draft: DetailsDraft) -> String? {
        if draft.title.trimmingCharacters(in: .whitespaces).isEmpty { return "A task needs a title." }
        let today = self.today
        for (text, name) in [(draft.due, "due"), (draft.deadline, "deadline")] where !text.trimmingCharacters(in: .whitespaces).isEmpty {
            if DetailsDates.parse(text, today: today) == nil { return "Couldn't read the \(name) date “\(text)”." }
        }
        saved.append(draft)
        return nil
    }

    static func sampleDraft(today: Date) -> DetailsDraft {
        let due = Calendar.current.date(byAdding: .day, value: 7, to: today)!
        return DetailsDraft(
            title: "Draft the Q1 roadmap for sync",
            notes: "Collect the open questions from the design review.\nKeep it to one page.",
            due: DetailsDates.format(due), deadline: "",
            projectID: "work", sectionID: "planning", personID: nil,
            priority: 2, state: .inbox
        )
    }
}

// MARK: - Editor

enum DetailsField: Int, CaseIterable, Hashable {
    case title, notes, due, deadline, project, section, person, priority
    var isText: Bool { rawValue <= DetailsField.deadline.rawValue }
    var isDate: Bool { self == .due || self == .deadline }
}

enum PickerKind: Equatable { case project, section, person }

struct PickerState: Equatable {
    var kind: PickerKind
    var query = ""
    var selected = 0
}

/// A key the modal may handle, independent of how it was delivered
/// (SwiftUI `onKeyPress` or an AppKit event monitor).
enum DetailsKey: Equatable {
    case tab, backtab, enter, commandEnter, escape, space
    case up, down, left, right, pageUp, pageDown, backspace
    case character(String)
}

/// Editor state behind the modal. Every keyboard decision lives in
/// `handle(_:)` so the views stay declarative.
@MainActor
@Observable
final class DetailsEditor {
    let backend: DetailsBackend
    private let original: DetailsDraft
    var draft: DetailsDraft
    var focus: DetailsField = .title
    var picker: PickerState?
    /// The date field whose month grid is open.
    var calendar: DetailsField?
    var calendarOffset = 0
    var calendarCursor: Date?
    var error: String?
    /// Set when the modal should go away; `saved` tells the host why.
    var closed = false
    var saved = false

    init(backend: DetailsBackend, draft: DetailsDraft) {
        self.backend = backend
        self.original = draft
        self.draft = draft
    }

    var today: Date { backend.today }
    var canDelegate: Bool { draft.state == .inbox || draft.state == .active }

    // MARK: Focus

    func nextField() -> DetailsField {
        let next = DetailsField(rawValue: (focus.rawValue + 1) % DetailsField.allCases.count)!
        return next == .person && !canDelegate ? .priority : next
    }

    func prevField() -> DetailsField {
        let count = DetailsField.allCases.count
        let prev = DetailsField(rawValue: (focus.rawValue + count - 1) % count)!
        return prev == .person && !canDelegate ? .section : prev
    }

    /// Focuses `field`, closing any picker or calendar (Rust `focus_field`).
    func focusField(_ field: DetailsField) {
        guard focus != field || picker != nil || calendar != nil else { return }
        focus = field
        picker = nil
        calendar = nil
        calendarOffset = 0
        calendarCursor = nil
    }

    // MARK: Pickers

    func togglePicker(_ kind: PickerKind) {
        calendar = nil
        let field: DetailsField = kind == .project ? .project : kind == .section ? .section : .person
        if focus != field { focus = field }
        if picker?.kind == kind { picker = nil; return }
        switch kind {
        case .section where draft.projectID == nil:
            error = "Pick a project first."; return
        case .person where backend.persons().isEmpty:
            error = "Add someone in People."; return
        case .person where !canDelegate:
            return
        default: break
        }
        error = nil
        picker = PickerState(kind: kind)
    }

    /// Rows the open picker shows, with the leading "No …" row where Rust has one.
    var pickerRows: [(id: String?, label: String)] {
        guard let picker else { return [] }
        let q = picker.query.lowercased()
        func match(_ name: String) -> Bool { q.isEmpty || name.lowercased().contains(q) }
        switch picker.kind {
        case .project:
            return [(nil, "No project")] + backend.projects().filter { match($0.name) }.map { ($0.id, $0.name) }
        case .section:
            let sections = draft.projectID.map { backend.sections(in: $0) } ?? []
            return [(nil, "No section")] + sections.filter { match($0.name) }.map { ($0.id, $0.name) }
        case .person:
            return backend.persons().filter { match($0.name) }.map { ($0.id, $0.name) }
        }
    }

    func movePicker(_ delta: Int) {
        guard var p = picker else { return }
        p.selected = max(0, min(pickerRows.count - 1, p.selected + delta))
        picker = p
    }

    func choosePicker(_ index: Int) {
        guard var p = picker else { return }
        p.selected = index
        picker = p
        confirmPicker()
    }

    func confirmPicker() {
        guard let p = picker else { return }
        let rows = pickerRows
        guard rows.indices.contains(p.selected) else { return }
        let chosen = rows[p.selected].id
        switch p.kind {
        case .project:
            if chosen != draft.projectID { draft.sectionID = nil }
            draft.projectID = chosen
        case .section:
            draft.sectionID = chosen
        case .person:
            draft.personID = chosen
        }
        picker = nil
    }

    private func editPickerQuery(_ edit: (inout String) -> Void) {
        guard var p = picker else { return }
        edit(&p.query)
        p.selected = 0
        picker = p
    }

    // MARK: Calendar

    func openCalendar(_ field: DetailsField, toggle: Bool) {
        if toggle && calendar == field { calendar = nil; calendarCursor = nil; return }
        if focus != field { focusField(field) }
        picker = nil
        if calendar != field { calendarOffset = 0; calendarCursor = nil }
        calendar = field
    }

    @discardableResult
    func closeCalendar() -> Bool {
        calendarCursor = nil
        defer { calendar = nil }
        return calendar != nil
    }

    var calendarIsOpen: Bool { calendar != nil && calendar == focus }

    func dateText(_ field: DetailsField) -> String { field == .due ? draft.due : draft.deadline }

    func setDateText(_ field: DetailsField, _ text: String) {
        if field == .due { draft.due = text } else { draft.deadline = text }
        // Typing re-centres the grid on the parsed date (Rust `reset_calendar_month`).
        calendarOffset = 0
        calendarCursor = nil
        error = nil
    }

    var calendarSelected: Date? { DetailsDates.parse(dateText(focus), today: today) }
    var calendarMonth: Date {
        DetailsDates.addMonths(calendarOffset, to: DetailsDates.firstOfMonth(calendarSelected ?? today))
    }
    var calendarCursorDay: Date { calendarCursor ?? calendarSelected ?? today }

    func moveCalendarCursor(months: Int, days: Int) {
        let cal = Calendar.current
        var to = DetailsDates.addMonths(months, to: calendarCursorDay)
        to = cal.date(byAdding: .day, value: days, to: to)!
        let base = DetailsDates.firstOfMonth(calendarSelected ?? today)
        calendarOffset = DetailsDates.monthIndex(to) - DetailsDates.monthIndex(base)
        calendarCursor = to
    }

    func shiftCalendar(_ delta: Int) { calendarOffset += delta; calendarCursor = nil }

    func chooseDate(_ date: Date) {
        guard focus.isDate else { return }
        let field = focus
        setDateText(field, DetailsDates.format(date))
        calendar = nil
        calendarCursor = nil
    }

    // MARK: Priority

    func stepPriority(_ delta: Int) { draft.priority = max(1, min(4, draft.priority + delta)) }

    // MARK: Save / close

    func save() {
        if let message = backend.save(draft) { error = message; return }
        saved = true
        closed = true
    }

    func cancel() { closed = true }

    /// A click anywhere in the modal that isn't a trigger or popover.
    func dismissPopovers() {
        picker = nil
        closeCalendar()
    }

    // MARK: Keys

    /// Routes one key press. Returns whether the modal consumed it; unhandled
    /// keys go on to the focused text field. Mirrors `on_details_key`.
    func handle(_ key: DetailsKey) -> Bool {
        // An open picker owns the keyboard.
        if picker != nil {
            switch key {
            case .escape: picker = nil
            case .up: movePicker(-1)
            case .down: movePicker(1)
            case .enter: confirmPicker()
            case .backspace: editPickerQuery { if !$0.isEmpty { $0.removeLast() } }
            case .space: editPickerQuery { $0.append(" ") }
            case .character(let s): editPickerQuery { $0.append(s) }
            case .commandEnter: confirmPicker(); save()
            case .tab, .backtab, .left, .right, .pageUp, .pageDown: break
            }
            return true
        }

        if key == .commandEnter { save(); return true }

        if focus.isDate {
            if !calendarIsOpen {
                if key == .down { openCalendar(focus, toggle: false); return true }
            } else {
                switch key {
                case .left: moveCalendarCursor(months: 0, days: -1); return true
                case .right: moveCalendarCursor(months: 0, days: 1); return true
                case .up: moveCalendarCursor(months: 0, days: -7); return true
                case .down: moveCalendarCursor(months: 0, days: 7); return true
                case .pageUp: moveCalendarCursor(months: -1, days: 0); return true
                case .pageDown: moveCalendarCursor(months: 1, days: 0); return true
                case .enter: chooseDate(calendarCursorDay); return true
                default: break
                }
            }
        }

        switch (focus, key) {
        case (_, .escape):
            if !closeCalendar() { cancel() }
            return true
        case (_, .tab):
            closeCalendar(); focus = nextField(); return true
        case (_, .backtab):
            closeCalendar(); focus = prevField(); return true
        case (.project, .enter), (.project, .space): togglePicker(.project); return true
        case (.section, .enter), (.section, .space): togglePicker(.section); return true
        case (.person, .enter), (.person, .space): togglePicker(.person); return true
        case (.priority, .left), (.priority, .up): stepPriority(-1); return true
        case (.priority, .right), (.priority, .down): stepPriority(1); return true
        case (.priority, .character(let s)) where ["1", "2", "3", "4"].contains(s):
            draft.priority = Int(s)!; return true
        case (.title, .enter): focus = .notes; return true
        case (.due, .enter): closeCalendar(); focus = .deadline; return true
        case (.deadline, .enter): closeCalendar(); focus = .due; return true
        case (let f, _) where !f.isText:
            // Rows swallow text keys so nothing leaks into a text field.
            return true
        default:
            return false
        }
    }

    // MARK: Labels

    var projectName: String? { draft.projectID.flatMap { id in backend.projects().first { $0.id == id }?.name } }
    var sectionName: String? {
        guard let p = draft.projectID, let s = draft.sectionID else { return nil }
        return backend.sections(in: p).first { $0.id == s }?.name
    }
    var personName: String? { draft.personID.flatMap { id in backend.persons().first { $0.id == id }?.name } }

    var breadcrumb: String {
        let place: String
        switch (projectName, sectionName) {
        case let (p?, s?): place = "\(p) / \(s)"
        case let (p?, nil): place = p
        default: place = "Task details"
        }
        return "\(place) · \(draft.state.rawValue)"
    }

    var isUnchanged: Bool { draft == original }
}

// MARK: - Dates

enum DetailsDates {
    private static let display: DateFormatter = {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_GB")
        f.dateFormat = "EEE d MMM"
        return f
    }()

    static let monthTitle: DateFormatter = {
        let f = DateFormatter()
        f.setLocalizedDateFormatFromTemplate("MMMM yyyy")
        return f
    }()

    /// "Fri 11 Dec", with the year only when it isn't this year's.
    static func format(_ date: Date) -> String {
        let cal = Calendar.current
        let text = display.string(from: date)
        return cal.component(.year, from: date) == cal.component(.year, from: Date())
            ? text : "\(text) \(cal.component(.year, from: date))"
    }

    /// Accepts "Fri 11 Dec", "11 Dec", "today", "tomorrow", weekday names,
    /// ISO "2026-12-11", and the locale's short numeric date.
    static func parse(_ input: String, today: Date) -> Date? {
        let text = input.trimmingCharacters(in: .whitespaces).lowercased()
        guard !text.isEmpty else { return nil }
        let cal = Calendar.current
        switch text {
        case "today", "tod": return today
        case "tomorrow", "tom": return cal.date(byAdding: .day, value: 1, to: today)
        default: break
        }
        let weekdays = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"]
        if let index = weekdays.firstIndex(where: { text.hasPrefix($0) }), !text.contains(where: \.isNumber) {
            let current = cal.component(.weekday, from: today) - 1
            let ahead = (index - current + 7) % 7
            return cal.date(byAdding: .day, value: ahead == 0 ? 7 : ahead, to: today)
        }
        let year = cal.component(.year, from: today)
        let formats: [(String, Bool)] = [
            ("yyyy-MM-dd", false), ("EEE d MMM yyyy", false), ("d MMM yyyy", false),
            ("EEE d MMM", true), ("d MMM", true), ("MMM d", true),
        ]
        for (format, needsYear) in formats {
            let f = DateFormatter()
            f.locale = Locale(identifier: "en_GB")
            f.dateFormat = format
            f.isLenient = true
            if let date = f.date(from: input.trimmingCharacters(in: .whitespaces)) {
                guard needsYear else { return cal.startOfDay(for: date) }
                var parts = cal.dateComponents([.month, .day], from: date)
                parts.year = year
                return cal.date(from: parts)
            }
        }
        let short = DateFormatter()
        short.dateStyle = .short
        if let date = short.date(from: input) { return cal.startOfDay(for: date) }
        return nil
    }

    static func firstOfMonth(_ date: Date) -> Date {
        let cal = Calendar.current
        return cal.date(from: cal.dateComponents([.year, .month], from: date))!
    }

    static func addMonths(_ months: Int, to date: Date) -> Date {
        Calendar.current.date(byAdding: .month, value: months, to: date)!
    }

    static func monthIndex(_ date: Date) -> Int {
        let parts = Calendar.current.dateComponents([.year, .month], from: date)
        return parts.year! * 12 + parts.month!
    }

    /// The 42 days of a Monday-first grid showing `month`.
    static func grid(for month: Date) -> [Date] {
        let cal = Calendar.current
        let weekday = cal.component(.weekday, from: month) // 1 = Sunday
        let mondayOffset = (weekday + 5) % 7
        let start = cal.date(byAdding: .day, value: -mondayOffset, to: month)!
        return (0..<42).map { cal.date(byAdding: .day, value: $0, to: start)! }
    }
}

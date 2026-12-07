// The quick date picker: `t` (due) or `⇧T` (hard due) on a task in the list
// or in triage. A text field reads natural language through the core's own
// parser ("fri", "next week", "in 3 days", "dec 18") with a live preview of
// the date it understood, quick choices (Today, Tomorrow, Next week, No date)
// and a month grid to click or walk with the arrow keys. ↵ applies, esc
// cancels. Today is the starting choice, so `t` ↵ still means "due today".

import SwiftUI

/// Which of a task's two dates the picker sets.
public enum QuickDateKind: Hashable, Sendable {
    /// The soft due date: when you plan to work on it.
    case due
    /// The hard deadline: when it must be finished.
    case deadline

    /// The picker's heading: the same words Details uses.
    public var title: String {
        switch self {
        case .due: L("Due")
        case .deadline: L("Hard due")
        }
    }
}

/// The date vocabulary the picker borrows from the core (`i18n::parse_date`,
/// `relative_date`, `format_month_year`). Details' backend already speaks it.
@MainActor
public protocol QuickDateService: AnyObject {
    /// The controller's today.
    var today: DetailsDate { get }
    /// Natural-language, ISO or short-date text against `today`.
    func parseDate(_ input: String, today: DetailsDate) -> DetailsDate?
    /// The short numeric date ("16/12/2026").
    func formatDate(_ date: DetailsDate) -> String
    /// "tomorrow", "Fri", "12 Sep".
    func relativeDate(_ date: DetailsDate, today: DetailsDate) -> String
    /// The grid's month title.
    func formatMonthYear(_ date: DetailsDate) -> String
}

extension MockDetailsBackend: QuickDateService {}

/// The picker's state. The host shows it for one task and gets one call
/// back: `onApply` with the date (nil clears it) or `onCancel`.
@MainActor
@Observable
public final class QuickDatePickerModel: Identifiable {
    public let id = UUID()
    public let kind: QuickDateKind
    /// The task being dated, so the host can apply to the right one.
    public let taskID: String
    @ObservationIgnored let service: QuickDateService
    @ObservationIgnored public var onApply: (DetailsDate?) -> Void = { _ in }
    @ObservationIgnored public var onCancel: () -> Void = {}

    /// What is typed. Editing it moves the grid to the date it reads.
    public var text = "" {
        didSet {
            guard text != oldValue else { return }
            error = nil
            if let parsed {
                cursor = parsed
                displayedMonth = parsed.firstOfMonth
            }
        }
    }
    /// The grid's highlighted day: today until the keys or the text move it.
    public private(set) var cursor: DetailsDate
    /// The first day of the month the grid shows.
    public private(set) var displayedMonth: DetailsDate
    /// Why ↵ did nothing, until the next edit.
    public private(set) var error: String?

    public init(kind: QuickDateKind, taskID: String, service: QuickDateService) {
        self.kind = kind
        self.taskID = taskID
        self.service = service
        let today = service.today
        cursor = today
        displayedMonth = today.firstOfMonth
    }

    var today: DetailsDate { service.today }

    private var trimmed: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    /// The date the text reads, if any.
    var parsed: DetailsDate? {
        trimmed.isEmpty ? nil : service.parseDate(trimmed, today: today)
    }

    /// "none", "no date" or "clear" (in English or the app language) clears.
    var clearsDate: Bool {
        let words = trimmed.lowercased()
        return ["none", "no date", "clear", L("No date").lowercased()].contains(words)
    }

    /// What ↵ would apply: the typed date, or the grid's day when nothing is
    /// typed. Nil while the text reads as nothing.
    var target: DetailsDate? {
        if let parsed { return parsed }
        return trimmed.isEmpty ? cursor : nil
    }

    /// The line under the field: the date ↵ would set, in words.
    var preview: String {
        if clearsDate { return L("No date") }
        guard let target else { return L("Type a date: fri, next week, dec 18") }
        return service.formatDate(target) + " · " + service.relativeDate(target, today: today)
    }

    /// The quick choices, in order, with the date each sets.
    var quickChoices: [(title: String, date: DetailsDate)] {
        [(L("Today"), today), (L("Tomorrow"), today.adding(days: 1)), (L("Next week"), today.adding(days: 7))]
    }

    /// The 42 days of the Monday-first grid showing `displayedMonth`.
    var gridDays: [DetailsDate] {
        let start = displayedMonth.adding(days: -displayedMonth.mondayOffset)
        return (0..<42).map { start.adding(days: $0) }
    }

    var monthTitle: String { service.formatMonthYear(displayedMonth) }

    // MARK: Actions

    /// An arrow key with nothing typed: walk the grid by days (← →) or weeks
    /// (↑ ↓). Returns false when text is typed, so the field keeps the key.
    @discardableResult
    func moveCursor(days: Int) -> Bool {
        guard trimmed.isEmpty else { return false }
        cursor = cursor.adding(days: days)
        displayedMonth = cursor.firstOfMonth
        error = nil
        return true
    }

    func shiftMonth(_ months: Int) {
        displayedMonth = displayedMonth.adding(months: months)
    }

    /// A day, a quick choice: applies it at once.
    func choose(_ date: DetailsDate) { onApply(date) }

    /// "No date".
    func clear() { onApply(nil) }

    /// ↵: the typed date, "none", or the grid's day.
    func submit() {
        if clearsDate { return onApply(nil) }
        guard let target else {
            error = L("Tally couldn't read that date. Try fri, next week or dec 18.")
            return
        }
        onApply(target)
    }

    func cancel() { onCancel() }
}

/// The picker's face: field, preview, quick choices, month grid.
public struct QuickDatePickerView: View {
    @Bindable var model: QuickDatePickerModel
    @FocusState private var fieldFocused: Bool

    public init(model: QuickDatePickerModel) {
        self.model = model
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(model.kind.title)
                .font(TallyType.label)
                .foregroundStyle(PaperInk.muted)
                .textCase(.uppercase)
            field
            Text(model.error ?? model.preview)
                .font(TallyType.meta)
                .foregroundStyle(model.error != nil ? PaperInk.danger : (model.target != nil || model.clearsDate ? PaperInk.text : PaperInk.muted))
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
            chips
            grid
        }
        .padding(14)
        .frame(width: 280)
        .background(PaperInk.surface)
        .onAppear { DispatchQueue.main.async { fieldFocused = true } }
    }

    private var field: some View {
        TextField(L("Type a date: fri, next week, dec 18"), text: $model.text)
            .textFieldStyle(.plain)
            .font(TallyType.body)
            .foregroundStyle(PaperInk.text)
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .background(PaperInk.background, in: RoundedRectangle(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(PaperInk.border, lineWidth: 1))
            .focused($fieldFocused)
            .onSubmit { model.submit() }
            .onExitCommand { model.cancel() }
            .onKeyPress(.leftArrow) { model.moveCursor(days: -1) ? .handled : .ignored }
            .onKeyPress(.rightArrow) { model.moveCursor(days: 1) ? .handled : .ignored }
            .onKeyPress(.upArrow) { model.moveCursor(days: -7) ? .handled : .ignored }
            .onKeyPress(.downArrow) { model.moveCursor(days: 7) ? .handled : .ignored }
            .accessibilityLabel(model.kind.title)
    }

    private var chips: some View {
        HStack(spacing: 6) {
            ForEach(model.quickChoices, id: \.title) { choice in
                QuickDateChip(title: choice.title) { model.choose(choice.date) }
            }
            QuickDateChip(title: L("No date")) { model.clear() }
        }
    }

    private var grid: some View {
        let days = model.gridDays
        let month = model.displayedMonth
        return VStack(spacing: 4) {
            HStack {
                Button { model.shiftMonth(-1) } label: { TallyIcon("tabler:chevron-left", size: 14, color: PaperInk.muted) }
                    .buttonStyle(.plain)
                    .accessibilityLabel(L("Previous month"))
                Spacer()
                Text(model.monthTitle)
                    .font(TallyType.sans(13, weight: .medium))
                    .foregroundStyle(PaperInk.text)
                Spacer()
                Button { model.shiftMonth(1) } label: { TallyIcon("tabler:chevron-right", size: 14, color: PaperInk.muted) }
                    .buttonStyle(.plain)
                    .accessibilityLabel(L("Next month"))
            }
            HStack(spacing: 2) {
                // Single-letter weekday initials, Monday first (as Details).
                ForEach(Array(["M", "T", "W", "T", "F", "S", "S"].enumerated()), id: \.offset) { _, initial in
                    Text(initial)
                        .font(TallyType.caption)
                        .foregroundStyle(PaperInk.muted)
                        .frame(maxWidth: .infinity)
                }
            }
            ForEach(0..<6, id: \.self) { week in
                HStack(spacing: 2) {
                    ForEach(0..<7, id: \.self) { column in
                        let date = days[week * 7 + column]
                        QuickDateDayCell(
                            day: date.day,
                            inMonth: date.month == month.month,
                            isCursor: date == model.cursor,
                            isToday: date == model.today
                        ) { model.choose(date) }
                    }
                }
            }
        }
    }
}

private struct QuickDateChip: View {
    let title: String
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(TallyType.caption)
                .foregroundStyle(PaperInk.text)
                .lineLimit(1)
                .fixedSize()
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
                .background(hovering ? PaperInk.hover : PaperInk.background, in: Capsule())
                .overlay(Capsule().strokeBorder(PaperInk.border, lineWidth: 1))
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
    }
}

private struct QuickDateDayCell: View {
    let day: Int
    let inMonth: Bool
    let isCursor: Bool
    let isToday: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Text("\(day)")
            .font(TallyType.sans(12, weight: isToday ? .semibold : .regular))
            .foregroundStyle(isCursor ? PaperInk.selectedText : (inMonth ? PaperInk.text : PaperInk.muted))
            .frame(maxWidth: .infinity)
            .padding(.vertical, 4)
            .background(isCursor ? PaperInk.selected : hovering ? PaperInk.hover : .clear,
                        in: RoundedRectangle(cornerRadius: 5))
            .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(isCursor ? PaperInk.accent : .clear, lineWidth: 1))
            .contentShape(Rectangle())
            .onHover { hovering = $0 }
            .onTapGesture(perform: action)
            .accessibilityAddTraits(.isButton)
    }
}

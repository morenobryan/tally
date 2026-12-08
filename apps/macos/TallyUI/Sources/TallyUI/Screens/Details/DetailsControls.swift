// The details modal's smaller pieces, ported from the original Rust
// details.rs (`property_line`, `priority_chip`, `date_calendar`,
// `picker_panel`, `picker_row`) and ui/controls.rs (`quiet_button`,
// `primary_button`).

import SwiftUI

/// The shared row frame: a small icon and label with the value beneath. A
/// clear border keeps rows from shifting when one takes the sage ring.
struct DetailsPropertyLine<Value: View>: View {
    let icon: String
    let label: String
    let ring: Bool
    let wash: Color?
    var hoverable = true
    /// The field an error is about: a danger outline and a ⚠ mark beside the
    /// label, so the cue is not colour alone.
    var invalid = false
    @ViewBuilder let value: () -> Value
    @State private var hovering = false

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 6) {
                TallyIcon(icon, size: 12, color: PaperInk.muted)
                Text(label).font(TallyType.sans(11))
                if invalid { Text(verbatim: "⚠︎").font(TallyType.sans(11)).foregroundStyle(PaperInk.danger) }
            }
            .foregroundStyle(PaperInk.muted)
            HStack(spacing: 8) { value() }
                .font(TallyType.sans(13))
                .frame(minHeight: 20)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(wash ?? (hovering && hoverable ? PaperInk.hover : .clear), in: RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(invalid ? PaperInk.danger : ring ? PaperInk.accent : .clear, lineWidth: 1))
        .onHover { hovering = $0 }
    }
}

/// One priority chip: its colour dot and digit, washed when chosen.
struct DetailsPriorityChip: View {
    let level: Int
    let active: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        HStack(spacing: 4) {
            Circle().fill(PaperInk.priority(level)).frame(width: 6, height: 6)
            // The row is labelled Priority, so the chip only needs the digit.
            Text("\(level)")
        }
        .font(TallyType.sans(12, weight: active ? .semibold : .regular))
        .foregroundStyle(active ? PaperInk.selectedText : hovering ? PaperInk.text : PaperInk.muted)
        .padding(.horizontal, 5)
        .padding(.vertical, 3)
        .background(active ? PaperInk.selected : hovering ? PaperInk.hover : .clear, in: RoundedRectangle(cornerRadius: 5))
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .onTapGesture(perform: action)
    }
}

/// The line under the Repeat field: what the text was understood as and the
/// next dates in the muted ink, or the refusal in the danger ink (the row
/// also takes the ⚠ mark, so the cue is not colour alone).
struct DetailsRepeatLine: View {
    let preview: RepeatPreview

    static func tone(_ preview: RepeatPreview) -> Color { preview.ok ? PaperInk.muted : PaperInk.danger }

    var body: some View {
        Text(preview.text)
            .font(TallyType.sans(12))
            .foregroundStyle(Self.tone(preview))
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityAddTraits(.isStaticText)
    }
}

/// The floating panel look shared by the calendar and the pickers.
private extension View {
    func detailsPopover(_ fill: Color) -> some View {
        self
            .background(fill, in: RoundedRectangle(cornerRadius: 7))
            .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(PaperInk.border, lineWidth: 1))
            .shadow(color: Color.black.opacity(0.14), radius: 6, y: 5)
    }
}

/// The month grid under a date row (`date_calendar`). It follows the date
/// parsed from the field; the keyboard's day has a sage ring.
struct DetailsCalendarView: View {
    @Bindable var editor: DetailsEditor

    var body: some View {
        let month = editor.calendarMonth
        let selected = editor.calendarSelected
        let cursor = editor.calendarCursorDay
        let days = editor.calendarDays
        VStack(spacing: 4) {
            HStack {
                Text("‹")
                    .padding(.horizontal, 8)
                    .contentShape(Rectangle())
                    .onTapGesture { editor.shiftCalendar(-1) }
                    .accessibilityElement()
                    .accessibilityLabel(L("Previous month"))
                    .accessibilityAddTraits(.isButton)
                    .accessibilityAction { editor.shiftCalendar(-1) }
                Spacer()
                Text(editor.backend.formatMonthYear(month))
                Spacer()
                Text("›")
                    .padding(.horizontal, 8)
                    .contentShape(Rectangle())
                    .onTapGesture { editor.shiftCalendar(1) }
                    .accessibilityElement()
                    .accessibilityLabel(L("Next month"))
                    .accessibilityAddTraits(.isButton)
                    .accessibilityAction { editor.shiftCalendar(1) }
            }
            .font(TallyType.sans(13))
            HStack(spacing: 2) {
                // Single-letter weekday initials.
                ForEach(Array(["M", "T", "W", "T", "F", "S", "S"].enumerated()), id: \.offset) { _, initial in
                    Text(initial)
                        .font(TallyType.caption)
                        .foregroundStyle(PaperInk.muted)
                        .frame(maxWidth: .infinity)
                }
            }
            VStack(spacing: 2) {
                ForEach(0..<6, id: \.self) { week in
                    HStack(spacing: 2) {
                        ForEach(0..<7, id: \.self) { column in
                            let date = days[week * 7 + column]
                            DetailsDayCell(
                                day: date.day,
                                inMonth: date.month == month.month,
                                isCursor: date == cursor,
                                isSelected: date == selected
                            ) { editor.chooseDate(date) }
                        }
                    }
                }
            }
        }
        .foregroundStyle(PaperInk.text)
        .padding(8)
        .detailsPopover(PaperInk.surface)
    }
}

private struct DetailsDayCell: View {
    let day: Int
    let inMonth: Bool
    let isCursor: Bool
    let isSelected: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Text("\(day)")
            .font(TallyType.sans(12))
            .foregroundStyle(inMonth ? PaperInk.text : PaperInk.muted)
            .frame(maxWidth: .infinity)
            .padding(.vertical, 4)
            .background(isSelected ? PaperInk.selected : hovering ? PaperInk.hover : .clear,
                        in: RoundedRectangle(cornerRadius: 5))
            .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(isCursor ? PaperInk.accent : .clear, lineWidth: 1))
            .contentShape(Rectangle())
            .onHover { hovering = $0 }
            .onTapGesture(perform: action)
    }
}

/// The filterable list under Project, Section or Person (`picker_panel`).
/// Its filter is a real text field, so input methods compose in it.
struct DetailsPickerPanel: View {
    @Bindable var editor: DetailsEditor
    var focused: FocusState<DetailsFocusTarget?>.Binding

    var body: some View {
        let rows = editor.pickerRows
        let selected = editor.picker?.selected ?? 0
        let start = max(0, min(selected - 4, rows.count - 8))
        let header = editor.pickerHeader
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 0) {
                Text(header.prefix)
                TextField("", text: Binding(
                    get: { editor.picker?.query ?? "" },
                    set: { editor.setPickerQuery($0) }
                ))
                .textFieldStyle(.plain)
                .focused(focused, equals: .filter)
                .fixedSize()
                .frame(minWidth: 12, alignment: .leading)
                Text(header.suffix)
                Spacer(minLength: 0)
            }
            .font(TallyType.sans(11))
            .foregroundStyle(PaperInk.muted)
            .lineLimit(1)
            .padding(.horizontal, 22)
            .padding(.vertical, 4)
            if rows.isEmpty {
                Text(L("No matches."))
                    .font(TallyType.sans(12))
                    .foregroundStyle(PaperInk.muted)
                    .padding(.horizontal, 22)
                    .padding(.vertical, 6)
            }
            ForEach(Array(rows.enumerated().dropFirst(start).prefix(8)), id: \.offset) { index, row in
                DetailsPickerRowView(row: row, selected: index == selected) {
                    editor.choosePicker(index)
                }
            }
        }
        .foregroundStyle(PaperInk.text)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .detailsPopover(PaperInk.panel)
    }
}

private struct DetailsPickerRowView: View {
    let row: DetailsPickerRow
    let selected: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        HStack(spacing: 7) {
            // A Block row: its kind's dot; the label names the kind in words.
            if let kind = row.kind {
                Circle().fill(CalendarChrome.kindColor(kind)).frame(width: 7, height: 7)
            }
            Text(row.label)
                .lineLimit(1)
            Spacer(minLength: 4)
            if let detail = row.detail {
                Text(detail)
                    .font(TallyType.sans(11))
                    .foregroundStyle(selected ? PaperInk.selectedText : PaperInk.muted)
            }
        }
            .font(TallyType.sans(13))
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 12)
            .padding(.vertical, 5)
            .background(!selected && hovering ? PaperInk.hover : .clear, in: RoundedRectangle(cornerRadius: RibbonSelection.radius))
            .ribbonSelection(selected)
            .padding(.horizontal, 8)
            .contentShape(Rectangle())
            .onHover { hovering = $0 }
            .onTapGesture(perform: action)
    }
}

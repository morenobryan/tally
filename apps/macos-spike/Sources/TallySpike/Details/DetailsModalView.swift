// The details modal's views, ported from `details_modal` and its helpers in
// crates/tally-app/src/ui/details.rs. Keyboard routing lives in
// DetailsEditor.handle(_:); delivery is in DetailsKeyRouting.swift.

import AppKit
import SwiftUI

/// The dim backdrop plus the modal. Place it over the list in a ZStack while
/// an editor is open.
struct DetailsOverlay: View {
    @Bindable var editor: DetailsEditor
    var keyDelivery: DetailsKeyDelivery = .fromEnvironment

    var body: some View {
        GeometryReader { proxy in
            let wide = proxy.size.width >= 900
            ZStack {
                Color.black.opacity(0xAA / 255.0)
                    .contentShape(Rectangle())
                    .onTapGesture { editor.cancel() }
                DetailsCard(editor: editor, wide: wide, keyDelivery: keyDelivery)
                    .frame(width: min(wide ? 800 : 560, proxy.size.width * 0.95))
                    .frame(maxHeight: proxy.size.height * 0.95)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(width: proxy.size.width, height: proxy.size.height)
            // Popovers draw at window level so the modal's edges never clip
            // them (GPUI's `deferred` + `anchored`).
            .overlayPreferenceValue(PopoverAnchorKey.self) { anchors in
                popoverLayer(anchors: anchors, proxy: proxy)
            }
        }
    }

    @ViewBuilder
    private func popoverLayer(anchors: [DetailsField: Anchor<CGRect>], proxy: GeometryProxy) -> some View {
        let open: DetailsField? = editor.calendar ?? editor.picker.map { kind -> DetailsField in
            switch kind.kind { case .project: .project; case .section: .section; case .person: .person }
        }
        if let field = open, let anchor = anchors[field] {
            let rect = proxy[anchor]
            let width: CGFloat = 250
            // The right half of a pair opens leftwards (Rust `PopoverEdge`).
            let opensLeft = field == .deadline || field == .section || field == .priority
            let x = opensLeft ? rect.maxX - width : rect.minX
            // Snap to the window like GPUI's `anchored().snap_to_window()`:
            // open upwards when there's no room below. Heights are estimated
            // from the content rather than measured, to avoid a layout pass.
            let height: CGFloat = field.isDate
                ? 214 : 38 + CGFloat(min(8, max(1, editor.pickerRows.count))) * 25
            let below = rect.maxY + 2
            let y = below + height > proxy.size.height - 8 && rect.minY - height - 2 > 8
                ? rect.minY - height - 2 : below
            ZStack(alignment: .topLeading) {
                Color.clear.allowsHitTesting(false)
                Group {
                    if field.isDate {
                        DetailsCalendar(editor: editor)
                    } else {
                        DetailsPickerPanel(editor: editor)
                    }
                }
                .frame(width: width)
                .contentShape(Rectangle())
                .onTapGesture {} // keep_popover_open
                .offset(x: max(8, min(x, proxy.size.width - width - 8)), y: y)
            }
        }
    }
}

struct PopoverAnchorKey: PreferenceKey {
    static let defaultValue: [DetailsField: Anchor<CGRect>] = [:]
    static func reduce(value: inout [DetailsField: Anchor<CGRect>], nextValue: () -> [DetailsField: Anchor<CGRect>]) {
        value.merge(nextValue()) { $1 }
    }
}

// MARK: - Card

private struct DetailsCard: View {
    @Bindable var editor: DetailsEditor
    let wide: Bool
    let keyDelivery: DetailsKeyDelivery
    @FocusState private var focused: DetailsField?
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(spacing: 0) {
            ScrollViewReader { scroller in
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        columns
                        if let error = editor.error {
                            Text(error)
                                .font(.system(size: 11.5))
                                .foregroundStyle(PaperInk.danger)
                                .padding(.horizontal, 8).padding(.vertical, 5)
                                .background(PaperInk.dangerBackground, in: RoundedRectangle(cornerRadius: 4))
                        }
                    }
                    .padding(.horizontal, wide ? 28 : 18)
                    .padding(.top, 24)
                    .padding(.bottom, 20)
                }
                .scrollBounceBehavior(.basedOnSize)
                // Keep the keyboard's row in view when the body scrolls.
                .onChange(of: editor.focus) { _, new in
                    withAnimation(.easeOut(duration: 0.12)) { scroller.scrollTo(new) }
                }
            }
            footer
        }
        .background(PaperInk.surface, in: RoundedRectangle(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(PaperInk.border, lineWidth: 1))
        .shadow(color: .black.opacity(scheme == .dark ? 0.34 : 0.11), radius: 6, y: 5)
        .foregroundStyle(PaperInk.text)
        // A click anywhere in the modal that no control claims closes any
        // open picker or calendar (Rust `dismiss_details_popovers`).
        .contentShape(Rectangle())
        .onTapGesture {
            editor.dismissPopovers()
            // AppKit resigns the text field on a click in empty space but
            // @FocusState keeps its old value, so setting it again is a
            // no-op. Bounce it to put the caret back where the editor says.
            focused = nil
            DispatchQueue.main.async { focused = editor.focus }
        }
        .focusEffectDisabled()
        .modifier(DetailsKeyModifier(editor: editor, delivery: keyDelivery))
        .onAppear { focused = editor.focus }
        .onChange(of: editor.focus) { _, new in
            if focused != new {
                focused = new
                // AppKit selects a field's whole text when it takes focus;
                // Tally puts the caret at the end instead (Rust `focus_field`).
                if new.isText { DispatchQueue.main.async { caretToEnd() } }
            }
        }
        .onChange(of: focused) { old, new in
            guard let new else {
                // SwiftUI dropped focus (e.g. a row that can't hold it);
                // re-assert the editor's choice.
                if old != nil { DispatchQueue.main.async { focused = editor.focus } }
                return
            }
            if new != editor.focus {
                // A click moved focus. Clicking a date's text opens its grid.
                editor.focusField(new)
                if new.isDate { editor.openCalendar(new, toggle: false) }
            }
        }
    }

    private func caretToEnd() {
        let window = NSApp.keyWindow ?? NSApp.windows.first { $0.isVisible }
        guard let text = window?.firstResponder as? NSTextView, !text.hasMarkedText() else { return }
        text.setSelectedRange(NSRange(location: (text.string as NSString).length, length: 0))
    }

    @ViewBuilder private var columns: some View {
        if wide {
            HStack(alignment: .top, spacing: 32) {
                document.frame(maxWidth: .infinity, alignment: .leading)
                properties.frame(width: 270).padding(.top, 30)
            }
        } else {
            VStack(alignment: .leading, spacing: 20) {
                document
                properties
            }
        }
    }

    // MARK: Document column

    private var document: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(editor.breadcrumb)
                .font(.custom(PaperInk.sans, size: 12))
                .foregroundStyle(PaperInk.muted)
            TextField("Task title", text: $editor.draft.title)
                .textFieldStyle(.plain)
                .font(.custom(PaperInk.serif, size: 26))
                .frame(minHeight: 34)
                .focused($focused, equals: .title)
                .id(DetailsField.title)
                .padding(.bottom, 2)
                .overlay(alignment: .bottom) {
                    Rectangle()
                        .fill(editor.focus == .title ? PaperInk.accent : .clear)
                        .frame(height: 1)
                }
            Rectangle().fill(PaperInk.border).frame(height: 1)
            ZStack(alignment: .topLeading) {
                TextEditor(text: $editor.draft.notes)
                    .font(.custom(PaperInk.sans, size: 13.5))
                    .scrollContentBackground(.hidden)
                    .focused($focused, equals: .notes)
                    .frame(height: 9 * 19)
                    .padding(.horizontal, -5) // TextEditor insets its text 5pt
                if editor.draft.notes.isEmpty {
                    Text("Add notes…")
                        .font(.custom(PaperInk.sans, size: 13.5))
                        .foregroundStyle(PaperInk.muted)
                        .allowsHitTesting(false)
                }
            }
            .id(DetailsField.notes)
            .padding(.horizontal, 8).padding(.vertical, 6)
            .background(editor.focus == .notes ? PaperInk.background : .clear, in: RoundedRectangle(cornerRadius: 6))
            .padding(.horizontal, -8)
        }
    }

    // MARK: Properties column

    private var properties: some View {
        VStack(alignment: .leading, spacing: 14) {
            section("Dates") {
                pair(dateRow(.due), dateRow(.deadline))
            }
            rule
            section("Organization") {
                pair(
                    pickerRow(.project, icon: "folder", label: "Project",
                              value: editor.projectName, placeholder: "No project", kind: .project),
                    pickerRow(.section, icon: "list.bullet.rectangle", label: "Section",
                              value: editor.sectionName, placeholder: "No section", kind: .section)
                )
            }
            rule
            section("Assignment") {
                pair(
                    pickerRow(.person, icon: "person", label: "Person",
                              value: editor.personName, placeholder: editor.canDelegate ? "Delegate…" : "—", kind: .person),
                    priorityRow
                )
            }
        }
    }

    private var rule: some View {
        Rectangle().fill(PaperInk.border).frame(height: 1).padding(.horizontal, 8)
    }

    private func section<Content: View>(_ heading: String, @ViewBuilder rows: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(heading.uppercased())
                .font(.custom(PaperInk.sans, size: 10).weight(.semibold))
                .foregroundStyle(PaperInk.muted)
                .padding(.horizontal, 8)
            rows()
        }
    }

    private func pair(_ left: some View, _ right: some View) -> some View {
        HStack(alignment: .top, spacing: 4) {
            left.frame(maxWidth: .infinity, alignment: .leading)
            right.frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func dateRow(_ field: DetailsField) -> some View {
        let open = editor.calendar == field
        let active = editor.focus == field
        return PropertyLine(
            icon: field == .due ? "calendar" : "hourglass",
            label: field == .due ? "Due" : "Deadline",
            ring: false,
            wash: active || open ? PaperInk.selected : nil
        ) {
            HStack(spacing: 8) {
                TextField(field == .due ? "due…" : "by…", text: Binding(
                    get: { editor.dateText(field) },
                    set: { editor.setDateText(field, $0) }
                ))
                .textFieldStyle(.plain)
                .font(.custom(PaperInk.sans, size: 12.5))
                .focused($focused, equals: field)
                Text(open ? "▴" : "▾")
                    .foregroundStyle(PaperInk.muted)
                    .contentShape(Rectangle())
                    .onTapGesture { editor.openCalendar(field, toggle: true) }
            }
        }
        .onTapGesture {} // keep_popover_open
        .id(field)
        .anchorPreference(key: PopoverAnchorKey.self, value: .bounds) { [field: $0] }
    }

    private func pickerRow(_ field: DetailsField, icon: String, label: String, value: String?,
                           placeholder: String, kind: PickerKind) -> some View {
        let open = editor.picker?.kind == kind
        let readOnly = kind == .person && !editor.canDelegate
        return PropertyLine(icon: icon, label: label, ring: editor.focus == field,
                            wash: open ? PaperInk.selected : nil, hoverable: !open && !readOnly) {
            HStack(spacing: 8) {
                Text(value ?? placeholder)
                    .font(value == nil ? .custom(PaperInk.sans, size: 12.5).italic() : .custom(PaperInk.sans, size: 12.5))
                    .foregroundStyle(value == nil ? PaperInk.muted : PaperInk.text)
                    .lineLimit(1).truncationMode(.tail)
                    .frame(maxWidth: .infinity, alignment: .leading)
                if !readOnly {
                    Text(open ? "▴" : "▾").foregroundStyle(PaperInk.muted)
                }
            }
        }
        .focusable(!readOnly)
        .focused($focused, equals: field)
        .contentShape(Rectangle())
        .onTapGesture { if !readOnly { editor.togglePicker(kind) } }
        .id(field)
        .anchorPreference(key: PopoverAnchorKey.self, value: .bounds) { [field: $0] }
    }

    private var priorityRow: some View {
        PropertyLine(icon: "flag", label: "Priority", ring: editor.focus == .priority, wash: nil, hoverable: false) {
            HStack(spacing: 2) {
                ForEach(1...4, id: \.self) { level in
                    PriorityChip(level: level, active: editor.draft.priority == level) {
                        editor.draft.priority = level
                    }
                }
            }
            .padding(.leading, -5)
        }
        .focusable()
        .focused($focused, equals: .priority)
        .contentShape(Rectangle())
        .onTapGesture { editor.focusField(.priority) }
        .id(DetailsField.priority)
    }

    // MARK: Footer

    private var footer: some View {
        HStack(spacing: 8) {
            Text("⌘↵ to save · esc to close")
                .font(.custom(PaperInk.sans, size: 12))
                .foregroundStyle(PaperInk.muted)
            Spacer()
            QuietButton(title: "Cancel") { editor.cancel() }
            PrimaryButton(title: "Save") { editor.save() }
        }
        .padding(.leading, wide ? 28 : 18)
        .padding(.trailing, 18)
        .padding(.vertical, 12)
        .overlay(alignment: .top) { Rectangle().fill(PaperInk.border).frame(height: 1) }
    }
}

// MARK: - Pieces

/// The shared row frame: a small icon and label, with the value beneath
/// (Rust `property_line`). A clear border keeps rows from shifting when one
/// takes the sage ring.
private struct PropertyLine<Value: View>: View {
    let icon: String
    let label: String
    let ring: Bool
    let wash: Color?
    var hoverable = true
    @ViewBuilder let value: () -> Value
    @State private var hovering = false

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 6) {
                Image(systemName: icon).font(.system(size: 10)).frame(width: 12, height: 12)
                Text(label).font(.custom(PaperInk.sans, size: 11))
            }
            .foregroundStyle(PaperInk.muted)
            value().frame(minHeight: 20)
        }
        .padding(.horizontal, 8).padding(.vertical, 6)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(wash ?? (hovering && hoverable ? PaperInk.hover : .clear), in: RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(ring ? PaperInk.accent : .clear, lineWidth: 1))
        .onHover { hovering = $0 }
    }
}

private struct PriorityChip: View {
    let level: Int
    let active: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        HStack(spacing: 4) {
            Circle().fill(PaperInk.priority(level)).frame(width: 6, height: 6)
            Text("\(level)")
        }
        .font(.custom(PaperInk.sans, size: 11.5).weight(active ? .semibold : .regular))
        .foregroundStyle(active ? PaperInk.selectedText : hovering ? PaperInk.text : PaperInk.muted)
        .padding(.horizontal, 5).padding(.vertical, 3)
        .background(active ? PaperInk.selected : hovering ? PaperInk.hover : .clear, in: RoundedRectangle(cornerRadius: 5))
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .onTapGesture(perform: action)
    }
}

/// The month grid (Rust `date_calendar`). The keyboard's day has a sage ring.
struct DetailsCalendar: View {
    @Bindable var editor: DetailsEditor

    var body: some View {
        let month = editor.calendarMonth
        let selected = editor.calendarSelected
        let cursor = editor.calendarCursorDay
        let days = DetailsDates.grid(for: month)
        let cal = Calendar.current
        let monthNumber = cal.component(.month, from: month)
        VStack(spacing: 4) {
            HStack {
                Text("‹").padding(.horizontal, 8).contentShape(Rectangle())
                    .onTapGesture { editor.shiftCalendar(-1) }
                Spacer()
                Text(DetailsDates.monthTitle.string(from: month))
                Spacer()
                Text("›").padding(.horizontal, 8).contentShape(Rectangle())
                    .onTapGesture { editor.shiftCalendar(1) }
            }
            .font(.custom(PaperInk.sans, size: 12.5))
            HStack(spacing: 2) {
                ForEach(Array(["M", "T", "W", "T", "F", "S", "S"].enumerated()), id: \.offset) { _, d in
                    Text(d).font(.custom(PaperInk.sans, size: 10)).foregroundStyle(PaperInk.muted)
                        .frame(maxWidth: .infinity)
                }
            }
            VStack(spacing: 2) {
                ForEach(0..<6, id: \.self) { week in
                    HStack(spacing: 2) {
                        ForEach(0..<7, id: \.self) { col in
                            let date = days[week * 7 + col]
                            DayCell(
                                day: cal.component(.day, from: date),
                                inMonth: cal.component(.month, from: date) == monthNumber,
                                isCursor: cal.isDate(date, inSameDayAs: cursor),
                                isSelected: selected.map { cal.isDate(date, inSameDayAs: $0) } ?? false
                            ) { editor.chooseDate(date) }
                        }
                    }
                }
            }
        }
        .padding(8)
        .background(PaperInk.surface, in: RoundedRectangle(cornerRadius: 7))
        .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(PaperInk.border, lineWidth: 1))
        .shadow(color: .black.opacity(0.15), radius: 6, y: 5)
    }
}

private struct DayCell: View {
    let day: Int
    let inMonth: Bool
    let isCursor: Bool
    let isSelected: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Text("\(day)")
            .font(.custom(PaperInk.sans, size: 12))
            .foregroundStyle(inMonth ? PaperInk.text : PaperInk.faint)
            .frame(maxWidth: .infinity)
            .padding(.vertical, 4)
            .background(isSelected ? PaperInk.selected : hovering ? PaperInk.hover : .clear, in: RoundedRectangle(cornerRadius: 5))
            .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(isCursor ? PaperInk.accent : .clear, lineWidth: 1))
            .contentShape(Rectangle())
            .onHover { hovering = $0 }
            .onTapGesture(perform: action)
    }
}

/// The filterable list under Project, Section or Person (Rust `picker_panel`).
struct DetailsPickerPanel: View {
    @Bindable var editor: DetailsEditor

    var body: some View {
        let rows = editor.pickerRows
        let selected = editor.picker?.selected ?? 0
        let start = max(0, min(selected - 4, rows.count - 8))
        VStack(alignment: .leading, spacing: 0) {
            Text(title)
                .font(.custom(PaperInk.sans, size: 11))
                .foregroundStyle(PaperInk.muted)
                .padding(.horizontal, 22).padding(.vertical, 4)
            if rows.isEmpty {
                Text("No matches.")
                    .font(.custom(PaperInk.sans, size: 12)).foregroundStyle(PaperInk.muted)
                    .padding(.horizontal, 22).padding(.vertical, 6)
            }
            ForEach(Array(rows.enumerated().dropFirst(start).prefix(8)), id: \.offset) { index, row in
                PickerRowView(label: row.label, selected: index == selected) { editor.choosePicker(index) }
            }
        }
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(PaperInk.panel, in: RoundedRectangle(cornerRadius: 7))
        .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(PaperInk.border, lineWidth: 1))
        .shadow(color: .black.opacity(0.15), radius: 6, y: 5)
    }

    private var title: String {
        let q = editor.picker?.query ?? ""
        switch editor.picker?.kind {
        case .person:
            let chase = Calendar.current.date(byAdding: .day, value: 3, to: editor.today)!
            return "Person: \(q) · chase \(DetailsDates.format(chase))"
        case .section: return "Section: \(q)"
        default: return "Project: \(q)"
        }
    }
}

private struct PickerRowView: View {
    let label: String
    let selected: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Text(label)
            .font(.custom(PaperInk.sans, size: 12.5))
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 12).padding(.vertical, 5)
            .background(selected ? PaperInk.selected : hovering ? PaperInk.hover : .clear, in: RoundedRectangle(cornerRadius: 5))
            .padding(.horizontal, 8)
            .contentShape(Rectangle())
            .onHover { hovering = $0 }
            .onTapGesture(perform: action)
    }
}

private struct QuietButton: View {
    let title: String
    let action: () -> Void
    @State private var hovering = false
    var body: some View {
        Text(title)
            .font(.custom(PaperInk.sans, size: 12))
            .foregroundStyle(hovering ? PaperInk.text : PaperInk.muted)
            .padding(.horizontal, 10).padding(.vertical, 5)
            .background(hovering ? PaperInk.hover : .clear, in: RoundedRectangle(cornerRadius: 5))
            .contentShape(Rectangle())
            .onHover { hovering = $0 }
            .onTapGesture(perform: action)
    }
}

private struct PrimaryButton: View {
    let title: String
    let action: () -> Void
    @State private var hovering = false
    var body: some View {
        Text(title)
            .font(.custom(PaperInk.sans, size: 12))
            .foregroundStyle(PaperInk.background)
            .padding(.horizontal, 12).padding(.vertical, 5)
            .background(PaperInk.text, in: RoundedRectangle(cornerRadius: 5))
            .opacity(hovering ? 1 : 0.94)
            .contentShape(Rectangle())
            .onHover { hovering = $0 }
            .onTapGesture(perform: action)
    }
}

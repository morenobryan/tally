// The block editor: `e` (or a double-click) on a Day block opens a popover to
// retime it and change its kind and flexibility in one undoable write. The
// times are one text field read leniently ("9–11:30", "13:00 to 14:30",
// "1-3pm", "9:15am - 10:45am"), with a live preview of what it understood.

import SwiftUI

/// A block's time range in minutes from local midnight, `start < end <= 1440`.
public struct BlockTimeRange: Equatable, Sendable {
    public var start: Int
    public var end: Int

    public init(start: Int, end: Int) {
        self.start = start
        self.end = end
    }

    /// "09:00–11:30", as Day writes every range.
    public var label: String { CalendarChrome.timeRange(start, end) }

    /// "2 h 30 min", "45 min", "1 h".
    public var durationLabel: String {
        let minutes = end - start
        let hours = minutes / 60
        let rest = minutes % 60
        switch (hours, rest) {
        case (0, _): return "\(rest) min"
        case (_, 0): return "\(hours) h"
        default: return "\(hours) h \(rest) min"
        }
    }
}

/// Reads a typed time range. 24-hour by default; `am`/`pm` on either end
/// is honoured, and a bare range in the small hours ("1-3") reads as the
/// afternoon, since blocks rarely start before 07:00.
public enum BlockTimeParser {
    public static func parse(_ text: String) -> BlockTimeRange? {
        var normalized = text.lowercased()
        for dash in ["–", "—", " to ", " until ", "until", " till "] {
            normalized = normalized.replacingOccurrences(of: dash, with: "-")
        }
        let parts = normalized.split(separator: "-", omittingEmptySubsequences: true)
            .map { $0.trimmingCharacters(in: .whitespaces) }
        guard parts.count == 2, let first = time(parts[0]), let second = time(parts[1]) else { return nil }
        var start = first.minutes
        var end = second.minutes
        switch (first.meridiem, second.meridiem) {
        case (nil, let suffix?):
            // "1-3pm": the start borrows the end's half of the day when that
            // keeps it before the end; "9-5pm" stays a morning start.
            let borrowed = apply(suffix, to: start)
            start = borrowed < end ? borrowed : start
        case (nil, nil):
            if start < 7 * 60 { start += 12 * 60 }
            if end <= start, end < 12 * 60 { end += 12 * 60 }
        default:
            break
        }
        guard start >= 0, start < end, end <= 24 * 60 else { return nil }
        return BlockTimeRange(start: start, end: end)
    }

    private enum Meridiem { case am, pm }

    /// One end: "9", "9:30", "930", "9h30", "9.30", optionally "am"/"pm".
    private static func time(_ text: String) -> (minutes: Int, meridiem: Meridiem?)? {
        var body = text.replacingOccurrences(of: " ", with: "")
        var meridiem: Meridiem?
        for (suffix, value) in [("am", Meridiem.am), ("pm", .pm), ("a", .am), ("p", .pm)] where body.hasSuffix(suffix) {
            meridiem = value
            body.removeLast(suffix.count)
            break
        }
        body = body.replacingOccurrences(of: "h", with: ":").replacingOccurrences(of: ".", with: ":")
        let hour: Int
        let minute: Int
        if body.contains(":") {
            let pieces = body.split(separator: ":", omittingEmptySubsequences: false)
            guard pieces.count == 2, let h = Int(pieces[0]) else { return nil }
            hour = h
            if pieces[1].isEmpty {
                minute = 0
            } else {
                guard pieces[1].count == 2, let m = Int(pieces[1]) else { return nil }
                minute = m
            }
        } else {
            guard !body.isEmpty, body.allSatisfy(\.isNumber), body.count <= 4, let value = Int(body) else { return nil }
            (hour, minute) = body.count <= 2 ? (value, 0) : (value / 100, value % 100)
        }
        guard minute < 60 else { return nil }
        if let meridiem {
            guard (1...12).contains(hour) else { return nil }
            return (apply(meridiem, to: hour % 12 * 60 + minute), meridiem)
        }
        guard hour <= 24, hour < 24 || minute == 0 else { return nil }
        return (hour * 60 + minute, nil)
    }

    private static func apply(_ meridiem: Meridiem, to minutes: Int) -> Int {
        switch meridiem {
        case .am: minutes % (12 * 60)
        case .pm: minutes % (12 * 60) + 12 * 60
        }
    }
}

/// The editor's state for one block. `onApply` gets the new range, kind and
/// flexibility; `onCancel` closes without a change.
@MainActor
@Observable
public final class BlockEditorModel: Identifiable {
    public let id = UUID()
    public let blockID: DayBlockID
    /// The times, as typed. Starts as the block's own range.
    public var text: String { didSet { if text != oldValue { error = nil } } }
    public var kind: CalendarBlockKind
    public var flexibility: CalendarFlexibility
    public private(set) var error: String?
    @ObservationIgnored public var onApply: (BlockTimeRange, CalendarBlockKind, CalendarFlexibility) -> Void = { _, _, _ in }
    @ObservationIgnored public var onCancel: () -> Void = {}

    public init(block: DayBlockRow) {
        blockID = block.id
        text = CalendarChrome.timeRange(block.startMin, block.endMin)
        kind = block.kind
        flexibility = block.flexibility
    }

    public var range: BlockTimeRange? { BlockTimeParser.parse(text) }

    /// The line under the field.
    public var preview: String {
        guard let range else { return L("Type a time range: 9–11:30, 13:00 to 14:30") }
        return range.label + " · " + range.durationLabel
    }

    public func submit() {
        guard let range else {
            error = L("Tally couldn't read those times. Try 9–11:30.")
            return
        }
        onApply(range, kind, flexibility)
    }

    public func cancel() { onCancel() }

    /// Shows a refusal from the core (an overlap, too small for its work)
    /// and keeps the editor open.
    public func refuse(_ message: String) { error = message }
}

/// The editor's face: times, preview, kind, flexibility, the apply button.
struct BlockEditorView: View {
    @Bindable var model: BlockEditorModel
    @FocusState private var fieldFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(L("Edit block"))
                .font(TallyType.label)
                .foregroundStyle(PaperInk.muted)
                .textCase(.uppercase)
            TextField(L("Type a time range: 9–11:30, 13:00 to 14:30"), text: $model.text)
                .textFieldStyle(.plain)
                .font(TallyType.body)
                .padding(.horizontal, 8)
                .padding(.vertical, 6)
                .background(PaperInk.background, in: RoundedRectangle(cornerRadius: 6))
                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(PaperInk.border, lineWidth: 1))
                .focused($fieldFocused)
                .onSubmit { model.submit() }
                .onExitCommand { model.cancel() }
                .accessibilityLabel(L("Edit block"))
            Text(model.error ?? model.preview)
                .font(TallyType.meta)
                .foregroundStyle(model.error != nil ? PaperInk.danger : (model.range != nil ? PaperInk.text : PaperInk.muted))
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 6) {
                ForEach([CalendarBlockKind.deep, .reactive, .admin], id: \.self) { kind in
                    BlockEditorChoice(title: kind.title, selected: model.kind == kind,
                                      tint: CalendarChrome.kindColor(kind)) { model.kind = kind }
                }
            }
            HStack(spacing: 6) {
                ForEach([CalendarFlexibility.committed, .flexible], id: \.self) { flexibility in
                    BlockEditorChoice(title: flexibility.title, selected: model.flexibility == flexibility,
                                      tint: PaperInk.accent) { model.flexibility = flexibility }
                }
                Spacer(minLength: 0)
                Button(L("Apply")) { model.submit() }
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(14)
        .frame(width: 300)
        .background(PaperInk.surface)
        .onAppear { DispatchQueue.main.async { fieldFocused = true } }
    }
}

private struct BlockEditorChoice: View {
    let title: String
    let selected: Bool
    let tint: Color
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(TallyType.caption)
                .foregroundStyle(selected ? PaperInk.selectedText : PaperInk.text)
                .padding(.horizontal, 9)
                .padding(.vertical, 4)
                .background(selected ? PaperInk.selected : PaperInk.background, in: Capsule())
                .overlay(Capsule().strokeBorder(selected ? tint : PaperInk.border, lineWidth: 1))
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

extension CalendarBlockKind {
    /// "Deep", "Reactive", "Admin", as block labels write them.
    var title: String {
        switch self {
        case .deep: L("Deep")
        case .reactive: L("Reactive")
        case .admin: L("Admin")
        }
    }
}

extension CalendarFlexibility {
    var title: String {
        switch self {
        case .committed: L("Committed")
        case .flexible: L("Flexible")
        }
    }
}

// Calendar events on the Day screen: read-only rows inside the block cards,
// rows between the cards, and the all-day line under the header. Nothing here
// can be selected, dragged or completed; the task cursor never sees these rows.

import SwiftUI

/// The event rows' type and inks, in one place so the contrast and type-scale
/// tests read what the views draw.
enum DayEventLook {
    static let timeSize: CGFloat = TallyType.metaSize
    /// Event titles use the task rows' title size, so the two read as one list.
    static let titleSize: CGFloat = 12.5
    static let noteSize: CGFloat = TallyType.captionSize
    static let calendarSize: CGFloat = TallyType.metaSize
    static let allDayLabelSize: CGFloat = TallyType.captionSize
    static let allDayTitlesSize: CGFloat = titleSize
    static var fontSizes: [CGFloat] { [timeSize, titleSize, noteSize, calendarSize, allDayLabelSize, allDayTitlesSize] }

    static let timeInk = PaperInk.muted
    static let titleInk = PaperInk.text
    static let noteInk = PaperInk.muted
    static let calendarInk = PaperInk.muted
    /// `muted`, not `faint`: the label is text and must reach 4.5:1.
    static let allDayLabelInk = PaperInk.muted
    static let allDayTitlesInk = PaperInk.muted
    static var textInks: [(String, Color)] {
        [("time", timeInk), ("title", titleInk), ("note", noteInk), ("calendar", calendarInk),
         ("all-day label", allDayLabelInk), ("all-day titles", allDayTitlesInk)]
    }

    static let dotSize: CGFloat = 7
    /// The calendar name truncates before the title does, down to this width.
    static let calendarMinWidth: CGFloat = 64

    /// `#RRGGBB` -> 0xRRGGBB; nil for anything else.
    static func rgb(hex: String) -> UInt32? {
        guard hex.hasPrefix("#"), hex.count == 7 else { return nil }
        return UInt32(hex.dropFirst(), radix: 16)
    }

    /// The calendar's own colour, unadjusted (the dot is decoration: the name
    /// beside it carries the meaning). An unreadable value draws `faint`.
    static func color(hex: String) -> Color {
        guard let rgb = rgb(hex: hex) else { return PaperInk.faint }
        return Color(nsColor: NSColor(hex: rgb))
    }
}

// MARK: - Inside a card

/// One line of a block card: a task, or an event drawn among the tasks.
enum DayCardLine: Hashable, Identifiable {
    case task(DayItemRow)
    /// `index` is the event's place in the block's `events`, so two identical
    /// events still draw as two rows.
    case event(DayEventRow, index: Int)

    var id: String {
        switch self {
        case .task(let item): item.id
        case .event(_, let index): "e:\(index)"
        }
    }
}

extension DayBlockCard {
    /// Tasks in plan order with each event drawn before the task its
    /// `beforeItem` names; an index past the last task puts it at the end.
    static func interleave(items: [DayItemRow], events: [DayBlockEvent]) -> [DayCardLine] {
        let indexed = events.enumerated().sorted { ($0.element.beforeItem, $0.offset) < ($1.element.beforeItem, $1.offset) }
        var lines: [DayCardLine] = []
        var next = indexed.startIndex
        for (position, item) in items.enumerated() {
            while next < indexed.endIndex, indexed[next].element.beforeItem <= position {
                lines.append(.event(indexed[next].element.row, index: indexed[next].offset))
                next += 1
            }
            lines.append(.task(item))
        }
        for rest in indexed[next...] { lines.append(.event(rest.element.row, index: rest.offset)) }
        return lines
    }
}

/// A calendar event's row: clock, time, title, note, and the calendar's dot and
/// name on the right. Same leading inset as the task rows; no hover, no tap, no drag.
struct DayEventRowView: View {
    /// What VoiceOver reads: "time, title, calendar, note" (no note, no trailing comma).
    static func accessibilityText(_ row: DayEventRow) -> String {
        [row.timeLabel, row.title, row.calendarName, row.note].filter { !$0.isEmpty }.joined(separator: ", ")
    }

    let row: DayEventRow

    var body: some View {
        HStack(spacing: 8) {
            // The task rows' kind stripe and ring columns, so the clock sits under the rings.
            Color.clear.frame(width: 2, height: 14)
            TallyIcon("tabler:clock", size: 14, color: PaperInk.muted)
                .frame(width: TaskRingLook.size)
            Text(row.timeLabel)
                .font(TallyType.sans(DayEventLook.timeSize))
                .monospacedDigit()
                .foregroundStyle(DayEventLook.timeInk)
                .fixedSize()
            HStack(spacing: 6) {
                dayTitle([InlineSpanModel(text: row.title)], size: DayEventLook.titleSize, color: DayEventLook.titleInk)
                if !row.note.isEmpty {
                    Text(row.note)
                        .font(TallyType.sans(DayEventLook.noteSize).italic())
                        .foregroundStyle(DayEventLook.noteInk)
                        .lineLimit(1)
                        .fixedSize()
                }
            }
            // The title keeps its width first; a long calendar name truncates instead.
            .layoutPriority(1)
            Spacer(minLength: 0)
            HStack(spacing: 6) {
                Circle()
                    .fill(DayEventLook.color(hex: row.calendarColor))
                    .frame(width: DayEventLook.dotSize, height: DayEventLook.dotSize)
                    .accessibilityHidden(true)
                Text(row.calendarName)
                    .font(TallyType.sans(DayEventLook.calendarSize))
                    .foregroundStyle(DayEventLook.calendarInk)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            // Enough for the dot and a few letters, however long the title.
            .frame(minWidth: DayEventLook.calendarMinWidth, alignment: .trailing)
        }
        .padding(.vertical, 4)
        .padding(.horizontal, 8)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Self.accessibilityText(row))
    }
}

// MARK: - Between the cards

/// One line of the timeline: a block's card, or an event between the cards.
enum DayTimelineLine: Hashable, Identifiable {
    case block(DayBlockRow)
    /// `index` is the event's place in `gapEvents`.
    case gap(DayEventRow, index: Int)

    var id: String {
        switch self {
        case .block(let block): "b:" + block.id
        case .gap(_, let index): "g:\(index)"
        }
    }
}

extension DayTimelineColumn {
    /// The cards in order, each gap event after the card its `afterBlock`
    /// names; nil goes before the first card, and an id no card has goes last
    /// rather than being lost.
    static func lines(blocks: [DayBlockRow], gaps: [DayGapEvent]) -> [DayTimelineLine] {
        let known = Set(blocks.map(\.id))
        func gapLines(after id: DayBlockID?) -> [DayTimelineLine] {
            gaps.enumerated().filter { $0.element.afterBlock == id }.map { .gap($0.element.row, index: $0.offset) }
        }
        var lines = gapLines(after: nil)
        for block in blocks {
            lines.append(.block(block))
            lines += gapLines(after: block.id)
        }
        lines += gaps.enumerated()
            .filter { gap in gap.element.afterBlock.map { !known.contains($0) } ?? false }
            .map { .gap($0.element.row, index: $0.offset) }
        return lines
    }
}

/// A vertical dashed rule: the gutter line an in-between event hangs on.
private struct DayGapRule: Shape {
    func path(in rect: CGRect) -> Path {
        Path { path in
            path.move(to: CGPoint(x: rect.midX, y: rect.minY))
            path.addLine(to: CGPoint(x: rect.midX, y: rect.maxY))
        }
    }
}

/// An event that overlaps no block: the same row, on a dashed line under the
/// cards' glyph column, between the cards it falls between.
struct DayGapEventRow: View {
    /// The line sits under the centre of a card's kind glyph (the card pads 16).
    static let lineInset: CGFloat = 16 + DayBlockGlyph.size / 2 - 1
    static let lineWidth: CGFloat = 2

    let row: DayEventRow

    var body: some View {
        HStack(spacing: 0) {
            DayGapRule()
                .stroke(PaperInk.border, style: StrokeStyle(lineWidth: Self.lineWidth, dash: [4, 3]))
                .frame(width: Self.lineWidth)
            DayEventRowView(row: row)
                .padding(.leading, 6)
        }
        .padding(.leading, Self.lineInset)
        // The calendar name lines up with the ones inside the cards.
        .padding(.trailing, 16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .fixedSize(horizontal: false, vertical: true)
    }
}

// MARK: - All day

/// "ALL DAY  Ana's birthday · Release freeze", under the header. Hidden on a
/// day with no all-day events.
struct DayAllDayLine: View {
    static func isShown(allDay: [String]) -> Bool { !allDay.isEmpty }
    static func titles(_ titles: [String]) -> String { titles.joined(separator: " · ") }

    let label: String
    let titles: [String]

    var body: some View {
        HStack(spacing: 10) {
            Text(label.uppercased())
                .font(TallyType.sans(DayEventLook.allDayLabelSize, weight: .semibold))
                .tracking(0.08 * DayEventLook.allDayLabelSize)
                .foregroundStyle(DayEventLook.allDayLabelInk)
                .fixedSize()
            dayTitle([InlineSpanModel(text: Self.titles(titles))], size: DayEventLook.allDayTitlesSize,
                     color: DayEventLook.allDayTitlesInk)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, PaperInk.gutter)
        .padding(.bottom, 8)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(label): \(titles.joined(separator: ", "))")
    }
}

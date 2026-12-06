// The week strip on Day: seven day cells between the header and the blocks.
//
// It replaces the Calendar screen and never takes focus: ←/→ and ⌥←/⌥→ are
// Day keys (`DayKeyRouting`), and a click opens that day. Everything drawn
// here arrives from Rust in `WeekStrip`; this file only lays it out.
//
// Two states, two cues, never shared: the day Day is showing gets the
// selection fill; today gets a "Today" caption under the date. The caption is
// a word, so today never relies on colour.

import SwiftUI

/// Which cues a cell draws. Pulled out of the view so a test can pin that
/// today and the shown day never share one.
struct StripCellLook: Equatable {
    /// "Today" under the date: only for today.
    var showsTodayCaption: Bool
    /// The selection fill: only for the day Day is showing.
    var fillsSelection: Bool
    /// Committed block time as a share of all block time, 0...1.
    var barFraction: Double

    init(showsTodayCaption: Bool, fillsSelection: Bool, barFraction: Double) {
        self.showsTodayCaption = showsTodayCaption
        self.fillsSelection = fillsSelection
        self.barFraction = barFraction
    }

    init(_ day: StripDay) {
        showsTodayCaption = day.isToday
        fillsSelection = day.isShown
        barFraction = day.capacityMin > 0
            ? min(max(Double(day.committedMin) / Double(day.capacityMin), 0), 1)
            : 0
    }
}

struct WeekStripView: View {
    let week: WeekStrip
    let onOpen: (String) -> Void

    var body: some View {
        // Cells and totals share a row when there is room; below that the
        // totals drop under the cells at the trailing end. Cells never shrink
        // below `StripCell.minWidth`, so no text needs a scale factor.
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .top, spacing: 24) {
                cells
                totals.frame(minWidth: 150)
            }
            VStack(alignment: .trailing, spacing: 6) {
                cells
                totals
            }
        }
        .padding(.horizontal, PaperInk.gutter)
        .padding(.bottom, 12)
        .accessibilityElement(children: .contain)
    }

    private var cells: some View {
        HStack(spacing: 6) {
            ForEach(week.days) { day in
                StripCell(day: day, onOpen: onOpen)
            }
        }
        .frame(maxWidth: 7 * StripCell.maxWidth + 6 * 6)
    }

    private var totals: some View {
        Text(week.totalsLabel)
            .font(TallyType.sans(11.5))
            .foregroundStyle(PaperInk.muted)
            .multilineTextAlignment(.trailing)
            .lineLimit(2)
            .frame(maxWidth: .infinity, alignment: .trailing)
            .padding(.top, 8)
    }
}

private struct StripCell: View {
    /// Wide enough for "12 tasks due" and "1 Dec" at 11 pt.
    static let minWidth: CGFloat = 66
    static let maxWidth: CGFloat = 96

    let day: StripDay
    let onOpen: (String) -> Void

    var body: some View {
        let look = StripCellLook(day)
        let shape = RoundedRectangle(cornerRadius: 8, style: .continuous)
        VStack(spacing: 2) {
            // On the selection fill, muted text falls under 4.5:1 in light mode.
            Text(day.weekdayLabel)
                .font(TallyType.sans(11))
                .foregroundStyle(look.fillsSelection ? PaperInk.text : PaperInk.muted)
            Text(day.dayLabel)
                .font(TallyType.sans(16, weight: .medium))
                .lineLimit(1)
                .foregroundStyle(PaperInk.text)
            // Always laid out, so cells keep one height; drawn for today only.
            Text(look.showsTodayCaption ? L("Today") : " ")
                .font(TallyType.sans(11, weight: .semibold))
                .foregroundStyle(PaperInk.text)
                .opacity(look.showsTodayCaption ? 1 : 0)
                .accessibilityHidden(!look.showsTodayCaption)
            StripBar(fraction: look.barFraction)
                .padding(.top, 3)
            Text(day.openCount > 0 ? Self.dueText(day.openCount) : " ")
                .font(TallyType.sans(11))
                .foregroundStyle(look.fillsSelection ? PaperInk.text : PaperInk.muted)
                .lineLimit(1)
                .padding(.top, 2)
                .opacity(day.openCount > 0 ? 1 : 0)
        }
        .padding(.horizontal, 4)
        .padding(.vertical, 7)
        .frame(minWidth: Self.minWidth, maxWidth: Self.maxWidth)
        .background(shape.fill(look.fillsSelection ? PaperInk.selected : Color.clear))
        .overlay(shape.strokeBorder(look.fillsSelection ? PaperInk.accent : Color.clear, lineWidth: 1))
        .contentShape(shape)
        .onTapGesture { onOpen(day.date) }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(accessibilityText)
        .accessibilityAddTraits(look.fillsSelection ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { onOpen(day.date) }
        .help(accessibilityText)
    }

    private static func dueText(_ count: Int) -> String {
        LN(count, "{} task due", "{} tasks due")
    }

    /// "Fri 4, Today, 2 tasks due, 240 min committed" spoken and shown as a tooltip.
    private var accessibilityText: String {
        var parts = ["\(day.weekdayLabel) \(day.dayLabel)"]
        if day.isToday { parts.append(L("Today")) }
        if day.openCount > 0 { parts.append(Self.dueText(day.openCount)) }
        if day.capacityMin > 0 { parts.append(LF("{} min committed", String(day.committedMin))) }
        return parts.joined(separator: ", ")
    }
}

/// The committed bar: a thin fill over a track, its width the committed share
/// of the day's block time. A day with no blocks keeps an empty track.
///
/// The fill is `accent` on a `surface` track, 3.4:1 in light and 7.2:1 in
/// dark; the old `border` track gave 2.3:1 in light. A hairline keeps the
/// light track visible on the paper background.
private struct StripBar: View {
    let fraction: Double

    var body: some View {
        GeometryReader { proxy in
            ZStack(alignment: .leading) {
                Capsule().fill(PaperInk.surface)
                Capsule().strokeBorder(PaperInk.border, lineWidth: 0.5)
                Capsule()
                    .fill(PaperInk.accent)
                    .frame(width: proxy.size.width * fraction)
            }
        }
        .frame(height: 4)
        .accessibilityHidden(true)
    }
}

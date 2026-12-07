// The week strip on Day: seven day cells between the header and the blocks.
//
// It replaces the Calendar screen and never takes focus: ←/→ and ⌥←/⌥→ are
// Day keys (`DayKeyRouting`), and a click opens that day. Everything drawn
// here arrives from Rust in `WeekStrip`; this file only lays it out.
//
// Two states, two cues, never shared: the day Day is showing gets the
// selection fill; today's weekday reads "Today". That is a word, so today
// never relies on colour, and it costs no extra line in the cell.
//
// A cell is two lines and a bar: the weekday and date, the bar (committed
// time, with its hours under it) and, apart from the hours, the count of tasks
// due that day. The totals sit beside the cells and say their scope.

import SwiftUI

/// Which cues a cell draws. Pulled out of the view so a test can pin that
/// today and the shown day never share one.
struct StripCellLook: Equatable {
    /// "Today" in place of the weekday: only for today.
    var showsTodayCaption: Bool
    /// The selection fill: only for the day Day is showing.
    var fillsSelection: Bool
    /// Committed block time as a share of all block time, 0...1.
    var barFraction: Double
    /// The weekday word: "Today" for today, so no caption line is needed.
    var weekdayText = ""
    /// Committed hours ("4 h"); empty when the day has no blocks.
    var hoursText = ""
    /// Tasks due that day ("2 due"); empty when none. Kept apart from the hours.
    var dueText = ""

    init(showsTodayCaption: Bool, fillsSelection: Bool, barFraction: Double) {
        self.showsTodayCaption = showsTodayCaption
        self.fillsSelection = fillsSelection
        self.barFraction = barFraction
    }

    init(_ day: StripDay) {
        weekdayText = day.isToday ? L("Today") : day.weekdayLabel
        hoursText = day.capacityMin > 0 ? StripCell.hoursLabel(day.committedMin) : ""
        dueText = day.openCount > 0 ? LN(Int(day.openCount), "{} due", "{} due") : ""
        showsTodayCaption = day.isToday
        fillsSelection = day.isShown
        barFraction = day.capacityMin > 0
            ? min(max(Double(day.committedMin) / Double(day.capacityMin), 0), 1)
            : 0
    }
}

struct WeekStripView: View {
    /// What the totals line counts: the hours of this week's blocks, Monday to
    /// Sunday. Work without a block is counted in the Not planned lane only.
    static var totalsHelp: String {
        L("Hours of this week's blocks, Monday to Sunday.")
    }

    let week: WeekStrip
    let onOpen: (String) -> Void

    static func hoursLabelForTesting(_ minutes: Int, locale: Locale) -> String {
        StripCell.hoursLabel(minutes, locale: locale)
    }

    var body: some View {
        // Cells and totals share a row when there is room; below that the
        // totals drop under the cells at the trailing end; below that the
        // cells lose their "N due" line and shrink; at the narrowest the
        // totals go too. Each variant keeps every cell at its own minimum
        // width, so no text needs a scale factor and the strip never scrolls.
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .center, spacing: 20) {
                cells(compact: false)
                totals.frame(minWidth: 150)
            }
            VStack(alignment: .trailing, spacing: 6) {
                cells(compact: false)
                totals
            }
            VStack(alignment: .trailing, spacing: 4) {
                cells(compact: true)
                totals
            }
            cells(compact: true)
        }
        .padding(.horizontal, PaperInk.gutter)
        .padding(.bottom, 8)
        .accessibilityElement(children: .contain)
    }

    private func cells(compact: Bool) -> some View {
        HStack(spacing: compact ? 3 : 6) {
            ForEach(week.days) { day in
                StripCell(day: day, compact: compact, onOpen: onOpen)
            }
        }
        .frame(maxWidth: 7 * StripCell.maxWidth + 6 * 6)
    }

    /// The week's date range over its totals, so paging says where it landed.
    private var totals: some View {
        VStack(alignment: .trailing, spacing: 2) {
            if let range = week.rangeLabel {
                Text(verbatim: range)
                    .font(TallyType.sans(11, weight: .semibold))
                    .foregroundStyle(PaperInk.text)
                    .lineLimit(1)
            }
            Text(week.totalsLabel)
                .font(TallyType.sans(11))
                .foregroundStyle(PaperInk.muted)
                .multilineTextAlignment(.trailing)
                .lineLimit(3)
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .help(Self.totalsHelp)
    }
}

struct StripCell: View {
    /// Wide enough for "4 h" beside "12 due", and "Today 4", at 11 pt.
    static let minWidth: CGFloat = 72
    static let maxWidth: CGFloat = 100
    /// The cell's height: weekday and date, the bar, and the hours line.
    static let height: CGFloat = 52
    static let compactHeight: CGFloat = 40
    /// The tooltip on the bar, since the bar alone does not say what it counts.
    static var barHelp: String { L("Committed time: the filled part of the bar.") }
    /// The narrow layout: no "N due" line, so only the date and "Today" set
    /// the width ("Today" at 11 pt semibold, "1 Dec" at 16 pt).
    static let compactMinWidth: CGFloat = 52
    /// The same card radius as Day's blocks and lanes.
    static let radius: CGFloat = DayBlockCard.radius

    let day: StripDay
    var compact = false
    let onOpen: (String) -> Void

    var body: some View {
        let look = StripCellLook(day)
        let shape = RoundedRectangle(cornerRadius: Self.radius, style: .continuous)
        VStack(spacing: 3) {
            // On the selection fill, muted text falls under 4.5:1 in light mode.
            HStack(alignment: .firstTextBaseline, spacing: 4) {
                Text(look.weekdayText)
                    .font(TallyType.sans(11, weight: look.showsTodayCaption ? .semibold : .regular))
                    .foregroundStyle(look.fillsSelection || look.showsTodayCaption ? PaperInk.text : PaperInk.muted)
                    .lineLimit(1)
                Text(day.dayLabel)
                    .font(TallyType.sans(13, weight: .medium))
                    .lineLimit(1)
                    .foregroundStyle(PaperInk.text)
            }
            StripBar(fraction: look.barFraction)
                .help(Self.barHelp)
            // Compact cells drop the line (the tooltip and VoiceOver keep it).
            if !compact {
                HStack(spacing: 4) {
                    Text(look.hoursText)
                        .foregroundStyle(look.fillsSelection ? PaperInk.text : PaperInk.muted)
                    Spacer(minLength: 0)
                    Text(look.dueText)
                        .foregroundStyle(PaperInk.text)
                }
                .font(TallyType.sans(11))
                .lineLimit(1)
            }
        }
        .padding(.horizontal, compact ? 4 : 6)
        .padding(.vertical, 5)
        .frame(minWidth: compact ? Self.compactMinWidth : Self.minWidth, maxWidth: Self.maxWidth)
        .frame(height: compact ? Self.compactHeight : Self.height)
        .ribbonSelection(look.fillsSelection, radius: Self.radius)
        .background(shape.fill(PaperInk.surface))
        .overlay(shape.strokeBorder(PaperInk.border, lineWidth: 1))
        .contentShape(shape)
        .onTapGesture { onOpen(day.date) }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(accessibilityText)
        .accessibilityAddTraits(look.fillsSelection ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { onOpen(day.date) }
        .help(accessibilityText)
    }

    /// Minutes as hours, one decimal at most ("4 h", "2.5 h"), like the totals
    /// the core builds, so the tooltip and the totals agree.
    static func hoursLabel(_ minutes: Int, locale: Locale = .autoupdatingCurrent) -> String {
        let tenths = (minutes * 10 + 30) / 60
        let separator = locale.decimalSeparator ?? "."
        return tenths % 10 == 0 ? "\(tenths / 10) h" : "\(tenths / 10)\(separator)\(tenths % 10) h"
    }

    private static func dueText(_ count: Int) -> String {
        LN(count, "{} task due", "{} tasks due")
    }

    /// "Fri 4, Today, 2 tasks due, 4 h committed" spoken and shown as a tooltip.
    private var accessibilityText: String {
        var parts = ["\(day.weekdayLabel) \(day.dayLabel)"]
        if day.isToday { parts.append(L("Today")) }
        if day.openCount > 0 { parts.append(Self.dueText(day.openCount)) }
        if day.capacityMin > 0 { parts.append(LF("{} committed", Self.hoursLabel(day.committedMin))) }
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

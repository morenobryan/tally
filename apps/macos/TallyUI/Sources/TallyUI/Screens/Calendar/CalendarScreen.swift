// The read-only week calendar: seven days, their blocks and open counts.
// Port of crates/tally-app/src/ui/calendar.rs. Every column, bar and count
// comes from the backend's snapshot; moving work stays in the Day view.

import SwiftUI

public struct CalendarScreen: View {
    let model: CalendarModel

    public init(model: CalendarModel) {
        self.model = model
    }

    public var body: some View {
        let snapshot = model.snapshot
        VStack(spacing: 0) {
            CalendarChrome.Header(
                kicker: snapshot.weekLabel
                    ?? "\(CalendarFormat.short(snapshot.weekStart)) – \(CalendarFormat.short(snapshot.weekStart.adding(days: 6)))",
                title: L("Calendar"),
                meta: L("read-only · move blocks in Day")
            )
            HStack(spacing: 10) {
                ForEach(Array(snapshot.days.enumerated()), id: \.element.date) { _, day in
                    CalendarDayColumn(day: day, selected: day.date == snapshot.selectedDate)
                }
            }
            .padding(.horizontal, PaperInk.gutter)
            .padding(.bottom, 18)
            .frame(maxHeight: .infinity)
            CalendarChrome.Footer(hints: [
                L("h l week"), L("j k day"), L("↵ open day"), L("t today"), L("esc list"), L("read-only"),
            ])
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PaperInk.background)
        .planningKeyboard { model.press($0) }
    }
}

private struct CalendarDayColumn: View {
    let day: CalendarDayModel
    let selected: Bool

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 8, style: .continuous)
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 3) {
                HStack {
                    Text((day.weekdayLabel ?? CalendarFormat.weekday(day.date)).uppercased())
                        .font(TallyType.sans(9.5))
                        .foregroundStyle(PaperInk.muted)
                    Spacer(minLength: 0)
                    if day.isToday {
                        Circle().fill(PaperInk.accent).frame(width: 5, height: 5)
                    }
                }
                Text(day.monthDayLabel ?? CalendarFormat.monthDay(day.date))
                    .font(TallyType.serif(19))
                    .foregroundStyle(day.isToday ? PaperInk.text : PaperInk.muted)
                    .lineLimit(1)
            }
            .padding(.horizontal, 12)
            .padding(.top, 12)
            .padding(.bottom, 10)

            ScrollView(.vertical) {
                VStack(alignment: .leading, spacing: 4) {
                    if day.blocks.isEmpty {
                        Text(L("No blocks"))
                            .font(TallyType.sans(11))
                            .foregroundStyle(PaperInk.faint)
                            .padding(.horizontal, 4)
                    } else {
                        ForEach(Array(day.blocks.enumerated()), id: \.offset) { _, block in
                            CalendarBlockBar(block: block)
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 8)
                .padding(.bottom, 8)
            }
            .scrollIndicators(.never)
            .frame(maxHeight: .infinity)

            HStack(spacing: 8) {
                Text(LN(day.openCount, "{} open", "{} open"))
                    .foregroundStyle(day.openCount > 0 ? PaperInk.text : PaperInk.faint)
                Spacer(minLength: 0)
                Text(LN(day.blockCount, "{} block", "{} blocks"))
                    .foregroundStyle(PaperInk.faint)
            }
            .font(TallyType.sans(10))
            .lineLimit(1)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .overlay(alignment: .top) { Rectangle().fill(PaperInk.border).frame(height: 1) }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(selected ? PaperInk.selected : PaperInk.surface, in: shape)
        .overlay(shape.strokeBorder(selected ? PaperInk.accent : PaperInk.border, lineWidth: 1))
        .clipShape(shape)
    }
}

private struct CalendarBlockBar: View {
    let block: CalendarBlockModel

    var body: some View {
        HStack(spacing: 6) {
            Rectangle()
                .fill(CalendarChrome.kindColor(block.kind))
                .frame(width: 2, height: 16)
            Text(CalendarChrome.minutes(block.startMin))
                .font(TallyType.sans(10.5))
                .foregroundStyle(PaperInk.muted)
                .lineLimit(1)
                .padding(.trailing, 4)
            Spacer(minLength: 0)
        }
        .background(PaperInk.hover, in: RoundedRectangle(cornerRadius: 4, style: .continuous))
        .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
    }
}

/// Local date labels for the mock and gallery. The real app takes all three
/// from the bridge (`weekLabel`, `weekdayLabel`, `monthDayLabel`), formatted
/// in Rust like GPUI: numeric dates and the weekday in the app language, the
/// month-day in the system's regional format.
enum CalendarFormat {
    private static func formatter(_ configure: (DateFormatter) -> Void) -> DateFormatter {
        let formatter = DateFormatter()
        formatter.locale = .autoupdatingCurrent
        formatter.timeZone = TimeZone(identifier: "UTC")
        configure(formatter)
        return formatter
    }

    private static let shortFormatter = formatter { $0.dateStyle = .short }
    private static let monthDayFormatter = formatter { $0.setLocalizedDateFormatFromTemplate("MMMd") }
    private static let weekdayFormatter = formatter { $0.setLocalizedDateFormatFromTemplate("EEE") }

    static func short(_ date: CalendarDate) -> String { shortFormatter.string(from: date.noonUTC) }
    static func monthDay(_ date: CalendarDate) -> String { monthDayFormatter.string(from: date.noonUTC) }
    static func weekday(_ date: CalendarDate) -> String {
        weekdayFormatter.string(from: date.noonUTC).trimmingCharacters(in: CharacterSet(charactersIn: "."))
    }
}

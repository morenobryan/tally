// Pieces the three planning read-outs share: Calendar, Focus and Overview.
// Owned by the Calendar+Focus+Overview agent. Everything is nested in
// `CalendarChrome` so other screens' type names never collide with it.
//
// Spec: the header/footer shape repeated in crates/tally-app/src/ui/calendar.rs,
// focus.rs and overview.rs, and `planning_hint` in ui/day.rs.

import SwiftUI

/// A civil date (no time zone), mirroring jiff's `civil::Date`.
public struct CalendarDate: Hashable, Comparable, Sendable, CustomStringConvertible {
    public var year: Int
    public var month: Int
    public var day: Int

    public init(year: Int, month: Int, day: Int) {
        self.year = year
        self.month = month
        self.day = day
    }

    /// Today in the current time zone.
    public static func today(_ now: Date = Date()) -> CalendarDate {
        let parts = Calendar.current.dateComponents([.year, .month, .day], from: now)
        return CalendarDate(year: parts.year ?? 1970, month: parts.month ?? 1, day: parts.day ?? 1)
    }

    public static func < (lhs: CalendarDate, rhs: CalendarDate) -> Bool {
        (lhs.year, lhs.month, lhs.day) < (rhs.year, rhs.month, rhs.day)
    }

    public var description: String {
        String(format: "%04d-%02d-%02d", year, month, day)
    }

    private static let gregorian: Calendar = {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }()

    /// Noon UTC on this date, for formatting and arithmetic only.
    var noonUTC: Date {
        Self.gregorian.date(from: DateComponents(year: year, month: month, day: day, hour: 12)) ?? Date()
    }

    /// This date moved by `days` (negative goes back).
    public func adding(days: Int) -> CalendarDate {
        let moved = Self.gregorian.date(byAdding: .day, value: days, to: noonUTC) ?? noonUTC
        let parts = Self.gregorian.dateComponents([.year, .month, .day], from: moved)
        return CalendarDate(year: parts.year ?? year, month: parts.month ?? month, day: parts.day ?? day)
    }

    /// 0 for Monday through 6 for Sunday, like jiff's `to_monday_zero_offset`.
    public var mondayOffset: Int {
        let weekday = Self.gregorian.component(.weekday, from: noonUTC) // 1 = Sunday
        return (weekday + 5) % 7
    }

    /// The Monday that starts this date's week.
    public var monday: CalendarDate { adding(days: -mondayOffset) }
}

/// Kind of work a block holds (tally-core `BlockKind`).
public enum CalendarBlockKind: String, Hashable, Sendable {
    case deep, reactive, admin
}

/// Whether the planner may move a block (tally-core `Flexibility`).
public enum CalendarFlexibility: String, Hashable, Sendable {
    case committed, flexible
}

enum CalendarChrome {
    /// `HH:MM` for a minute of the day.
    static func minutes(_ minute: Int) -> String {
        String(format: "%02d:%02d", minute / 60, minute % 60)
    }

    static func kindColor(_ kind: CalendarBlockKind) -> Color {
        switch kind {
        case .deep: PaperInk.accent
        case .reactive: PaperInk.priority(2)
        case .admin: PaperInk.faint
        }
    }

    static func kindLabel(_ kind: CalendarBlockKind) -> String {
        switch kind {
        case .deep: L("Deep")
        case .reactive: L("Reactive")
        case .admin: L("Admin")
        }
    }

    static func flexLabel(_ flexibility: CalendarFlexibility) -> String {
        switch flexibility {
        case .committed: L("Committed")
        case .flexible: L("Flexible")
        }
    }

    /// Picks the singular or plural template. Placeholder for Rust's `tn`,
    /// whose PT-BR rule also treats 0 as singular; the bridge should expose it.
    static func plural(_ count: Int, one: String, other: String) -> String {
        (count == 1 ? one : other).replacingOccurrences(of: "{}", with: String(count))
    }

    /// The uppercase structural label (`theme::label`).
    struct Label: View {
        let text: String
        init(_ text: String) { self.text = text }
        var body: some View {
            Text(text.uppercased())
                .font(TallyType.label)
                .foregroundStyle(PaperInk.muted)
                .lineLimit(1)
        }
    }

    /// Kicker + 38pt serif title on the left, meta on the right.
    struct Header: View {
        let kicker: String
        let title: String
        let meta: String
        var bottom: CGFloat = 16

        var body: some View {
            HStack(alignment: .bottom, spacing: 24) {
                VStack(alignment: .leading, spacing: 4) {
                    Label(kicker)
                    Text(title)
                        .font(TallyType.screenTitle)
                        .foregroundStyle(PaperInk.text)
                        .lineLimit(1)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Text(meta)
                    .font(TallyType.meta)
                    .foregroundStyle(PaperInk.muted)
                    .fixedSize()
            }
            .padding(.horizontal, PaperInk.gutter)
            .padding(.top, 4)
            .padding(.bottom, bottom)
        }
    }

    /// The hint legend along the bottom edge.
    struct Footer: View {
        let hints: [String]

        var body: some View {
            HStack(spacing: 18) {
                ForEach(Array(hints.enumerated()), id: \.offset) { _, hint in
                    Text(hint).lineLimit(1)
                }
                Spacer(minLength: 0)
            }
            .font(TallyType.sans(11))
            .foregroundStyle(PaperInk.faint)
            .padding(.horizontal, PaperInk.gutter)
            .padding(.vertical, 10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .overlay(alignment: .top) { Rectangle().fill(PaperInk.border).frame(height: 1) }
        }
    }

    /// One keystroke in the shape tally-app's key mappers expect: GPUI key
    /// names ("h", "left", "enter", "escape", "backspace") plus modifiers.
    struct KeyInput: Equatable {
        var key: String
        /// The text the key typed, with Shift applied ("H").
        var characters: String
        var command = false
        var control = false
        var option = false
        var isRepeat = false

        init(key: String, characters: String? = nil, command: Bool = false, control: Bool = false, option: Bool = false, isRepeat: Bool = false) {
            self.key = key
            self.characters = characters ?? key
            self.command = command
            self.control = control
            self.option = option
            self.isRepeat = isRepeat
        }

        init(_ press: KeyPress) {
            let name: String
            switch press.key {
            case .leftArrow: name = "left"
            case .rightArrow: name = "right"
            case .upArrow: name = "up"
            case .downArrow: name = "down"
            case .return: name = "enter"
            case .escape: name = "escape"
            case .delete: name = "backspace"
            case .tab: name = "tab"
            case .space: name = "space"
            default: name = String(press.key.character).lowercased()
            }
            self.init(
                key: name,
                characters: press.characters,
                command: press.modifiers.contains(.command),
                control: press.modifiers.contains(.control),
                option: press.modifiers.contains(.option),
                isRepeat: press.phase == .repeat
            )
        }
    }

    /// What a screen does with one keystroke.
    enum Route<Key: Equatable>: Equatable {
        /// Not this screen's key; let menus and the shell have it.
        case pass
        /// This screen's key, but a repeat it ignores: swallow it.
        case swallow
        case run(Key)
    }
}

extension View {
    /// Makes a screen own the keyboard while it is shown: focusable without a
    /// focus ring, focused on appear, and fed every key down and repeat.
    func planningKeyboard(_ handler: @escaping (CalendarChrome.KeyInput) -> Bool) -> some View {
        modifier(PlanningKeyboard(handler: handler))
    }
}

private struct PlanningKeyboard: ViewModifier {
    let handler: (CalendarChrome.KeyInput) -> Bool
    @FocusState private var focused: Bool

    func body(content: Content) -> some View {
        content
            .focusable()
            .focusEffectDisabled()
            .focused($focused)
            .onKeyPress(phases: [.down, .repeat]) { press in
                handler(CalendarChrome.KeyInput(press)) ? .handled : .ignored
            }
            .onAppear { focused = true }
    }
}

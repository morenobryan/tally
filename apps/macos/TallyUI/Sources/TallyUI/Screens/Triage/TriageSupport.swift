// Small helpers shared by the Triage and Waiting screens (both owned by the
// Triage + Waiting agent): Rust-style key names from SwiftUI key presses, and
// the civil-date arithmetic the mocks need to mirror tally-core.

import Foundation
import SwiftUI

// MARK: - Key names

/// A key press translated to the Rust key vocabulary, so the Swift routing reads
/// exactly like the Rust routing (`route_triage_key`, `waiting_key_for`).
struct TriageWaitingKeystroke: Equatable {
    /// "enter", "escape", "up", "down", "backspace", "tab", or the lowercase
    /// character.
    var key: String
    /// Typed text; `nil` for named keys (Rust's `key_char`).
    var keyChar: String?
    var command: Bool
    var control: Bool
    var alt: Bool
    var shift: Bool
    /// Auto-repeat.
    var isRepeat: Bool

    init(key: String, keyChar: String? = nil, command: Bool = false, control: Bool = false, alt: Bool = false, shift: Bool = false, isRepeat: Bool = false) {
        self.shift = shift
        self.key = key
        self.keyChar = keyChar
        self.command = command
        self.control = control
        self.alt = alt
        self.isRepeat = isRepeat
    }

    init(_ press: KeyPress) {
        let named: String? = switch press.key {
        case .return: "enter"
        case .escape: "escape"
        case .upArrow: "up"
        case .downArrow: "down"
        case .delete: "backspace"
        case .tab: "tab"
        case .leftArrow: "left"
        case .rightArrow: "right"
        default: nil
        }
        let characters = press.characters
        self.init(
            key: named ?? String(press.key.character).lowercased(),
            keyChar: named == nil && !characters.isEmpty ? characters : nil,
            command: press.modifiers.contains(.command),
            control: press.modifiers.contains(.control),
            alt: press.modifiers.contains(.option),
            shift: press.modifiers.contains(.shift),
            isRepeat: press.phase == .repeat
        )
    }
}

// MARK: - Civil dates for the mocks

/// A local calendar date, like jiff's `civil::Date`, for the mock backends.
public struct TriageWaitingDay: Hashable, Comparable, Sendable {
    public var year: Int
    public var month: Int
    public var day: Int

    public init(_ year: Int, _ month: Int, _ day: Int) {
        self.year = year
        self.month = month
        self.day = day
    }

    private static let calendar: Calendar = {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }()

    var date: Date {
        Self.calendar.date(from: DateComponents(year: year, month: month, day: day))!
    }

    init(date: Date) {
        let parts = Self.calendar.dateComponents([.year, .month, .day], from: date)
        self.init(parts.year!, parts.month!, parts.day!)
    }

    /// Today in the local time zone.
    public static func today() -> TriageWaitingDay {
        var local = Calendar.current
        local.timeZone = .current
        let parts = local.dateComponents([.year, .month, .day], from: Date())
        return TriageWaitingDay(parts.year!, parts.month!, parts.day!)
    }

    public func adding(days: Int) -> TriageWaitingDay {
        TriageWaitingDay(date: Self.calendar.date(byAdding: .day, value: days, to: date)!)
    }

    /// Whole days from `other` to `self`.
    public func days(since other: TriageWaitingDay) -> Int {
        Self.calendar.dateComponents([.day], from: other.date, to: date).day ?? 0
    }

    var isWorkingDay: Bool {
        let weekday = Self.calendar.component(.weekday, from: date)
        return weekday != 1 && weekday != 7
    }

    /// tally-core `add_working_days`.
    public func addingWorkingDays(_ count: Int) -> TriageWaitingDay {
        var result = self
        var added = 0
        while added < count {
            result = result.adding(days: 1)
            if result.isWorkingDay { added += 1 }
        }
        return result
    }

    /// The short weekday name in the interface language ("Fri").
    var weekdayShort: String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: Localization.isPortuguese ? "pt_BR" : "en_US")
        formatter.timeZone = Self.calendar.timeZone
        formatter.setLocalizedDateFormatFromTemplate("EEE")
        return formatter.string(from: date)
    }

    /// The day relative to `today`, without a prefix (Rust `relative_date`).
    func relative(to today: TriageWaitingDay) -> String {
        switch days(since: today) {
        case -1: return L("yesterday")
        case 0: return L("today")
        case 1: return L("tomorrow")
        case 2...6: return weekdayShort
        default:
            let formatter = DateFormatter()
            formatter.locale = Locale(identifier: Localization.isPortuguese ? "pt_BR" : "en_US")
            formatter.timeZone = Self.calendar.timeZone
            formatter.setLocalizedDateFormatFromTemplate("dMMM")
            return formatter.string(from: date)
        }
    }

    /// A past day without a prefix: "yesterday", a weekday 2 to 6 days back, else the date
    /// (Rust `since_date`).
    func relativeSince(_ today: TriageWaitingDay) -> String {
        let days = days(since: today)
        if days == -1 || days < -6 { return relative(to: today) }
        return weekdayShort
    }

    /// "due Fri" (Rust `due_label`).
    func dueLabel(today: TriageWaitingDay) -> String {
        LF("due {}", relative(to: today))
    }

    /// "hard due Fri" (Rust `hard_due_label`).
    func hardDueLabel(today: TriageWaitingDay) -> String {
        LF("hard due {}", relative(to: today))
    }

    /// "chase Fri" / "to chase since Tue" (Rust `chase_label`).
    func chaseLabel(today: TriageWaitingDay) -> String {
        let days = days(since: today)
        if days < 0 { return LF("to chase since {}", relativeSince(today)) }
        if days == 0 { return L("chase today") }
        if days == 1 { return L("chase tomorrow") }
        return LF("chase {}", relative(to: today))
    }

    /// tally-core `default_chase_date`: two working days ahead.
    public var defaultChaseDate: TriageWaitingDay { addingWorkingDays(2) }

    /// `i18n::numeric_date`: the locale's short date format.
    public var formatted: String {
        let formatter = DateFormatter()
        formatter.locale = .autoupdatingCurrent
        formatter.timeZone = TimeZone(identifier: "UTC")
        formatter.dateStyle = .short
        formatter.timeStyle = .none
        return formatter.string(from: date)
    }

    public static func < (lhs: TriageWaitingDay, rhs: TriageWaitingDay) -> Bool {
        (lhs.year, lhs.month, lhs.day) < (rhs.year, rhs.month, rhs.day)
    }
}

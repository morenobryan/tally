// Small helpers shared by the Triage and Waiting screens (both owned by the
// Triage + Waiting agent): GPUI-style key names from SwiftUI key presses, and
// the civil-date arithmetic the mocks need to mirror tally-core.

import Foundation
import SwiftUI

// MARK: - Key names

/// A key press translated to GPUI's vocabulary, so the Swift routing reads
/// exactly like the Rust routing (`route_triage_key`, `waiting_key_for`).
struct TriageWaitingKeystroke: Equatable {
    /// "enter", "escape", "up", "down", "backspace", "tab", or the lowercase
    /// character.
    var key: String
    /// Typed text; `nil` for named keys (GPUI's `key_char`).
    var keyChar: String?
    var command: Bool
    var control: Bool
    var alt: Bool
    /// Auto-repeat (GPUI `is_held || native_key_is_repeat()`).
    var isRepeat: Bool

    init(key: String, keyChar: String? = nil, command: Bool = false, control: Bool = false, alt: Bool = false, isRepeat: Bool = false) {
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

// MARK: - Title rendering

/// Renders a task title. Plain text for now: swap the body for the List
/// agent's shared inline-markdown view (`Shared/Markdown/`) once it lands.
func triageWaitingTitle(_ spans: [InlineSpanModel]) -> Text {
    Text(verbatim: spans.map(\.text).joined())
}

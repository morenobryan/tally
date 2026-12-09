// An in-memory `CalendarSettingsBackend` for the gallery and tests. Like the
// core it marks calendars `new` only on `load()`, never in a setter's snapshot.

@testable import TallyUI
import Foundation

@MainActor
public final class MockCalendarSettingsBackend: CalendarSettingsBackend {
    public struct EnabledCall: Equatable, Sendable {
        public var id: String
        public var on: Bool
        public init(id: String, on: Bool) {
            self.id = id
            self.on = on
        }
    }

    /// Tests set it to stand for a change made in System Settings.
    public var access: CalendarAccess
    /// What `requestAccess()` resolves to.
    public var accessAfterRequest: CalendarAccess = .granted
    public private(set) var groups: [CalendarSettingsGroup]
    public private(set) var showAllDay: Bool
    public private(set) var showDeclined: Bool
    public let labels: CalendarSettingsLabels

    public private(set) var enabledCalls: [EnabledCall] = []
    public private(set) var allDayCalls: [Bool] = []
    public private(set) var declinedCalls: [Bool] = []
    public private(set) var privacyOpened = 0
    public private(set) var loadCount = 0
    public private(set) var lastSnapshot: CalendarSettingsSnapshot

    public init(access: CalendarAccess, labels: CalendarSettingsLabels, groups: [CalendarSettingsGroup], showAllDay: Bool = true,
                showDeclined: Bool = false) {
        self.access = access
        self.groups = groups
        self.showAllDay = showAllDay
        self.showDeclined = showDeclined
        self.labels = labels
        lastSnapshot = CalendarSettingsSnapshot(groups: [], showAllDay: showAllDay, showDeclined: showDeclined, labels: labels)
    }

    public func load() -> CalendarSettingsSnapshot {
        loadCount += 1
        return snapshot(keepingNew: true)
    }

    public func requestAccess() async -> CalendarAccess {
        access = accessAfterRequest
        return access
    }

    public func setEnabled(_ id: String, _ on: Bool) -> CalendarSettingsSnapshot {
        enabledCalls.append(EnabledCall(id: id, on: on))
        groups = groups.map { group in
            var group = group
            group.calendars = group.calendars.map { row in
                var row = row
                if row.id == id { row.on = on }
                return row
            }
            return group
        }
        return snapshot(keepingNew: false)
    }

    public func setShowAllDay(_ on: Bool) -> CalendarSettingsSnapshot {
        allDayCalls.append(on)
        showAllDay = on
        return snapshot(keepingNew: false)
    }

    public func setShowDeclined(_ on: Bool) -> CalendarSettingsSnapshot {
        declinedCalls.append(on)
        showDeclined = on
        return snapshot(keepingNew: false)
    }

    public func openPrivacySettings() { privacyOpened += 1 }

    /// Tests call it to stand for a calendar added on this Mac.
    public func add(_ row: CalendarSettingsRow, to account: String) {
        groups = groups.map { group in
            var group = group
            if group.account == account { group.calendars.append(row) }
            return group
        }
    }

    private func snapshot(keepingNew: Bool) -> CalendarSettingsSnapshot {
        let shown = access == .granted ? groups : []
        let result = CalendarSettingsSnapshot(
            groups: shown.map { group in
                var group = group
                group.calendars = group.calendars.map { row in
                    var row = row
                    if !keepingNew { row.new = false }
                    return row
                }
                return group
            },
            showAllDay: showAllDay, showDeclined: showDeclined, labels: labels)
        // Once a load has reported a calendar as new, it is no longer new.
        // Without access the core is passed no calendars, so none are spent.
        if keepingNew, access == .granted {
            groups = groups.map { group in
                var group = group
                group.calendars = group.calendars.map { row in
                    var row = row
                    row.new = false
                    return row
                }
                return group
            }
        }
        lastSnapshot = result
        return result
    }
}

extension CalendarSettingsLabels {
    /// The core's English copy, for the gallery and tests.
    static let sample = CalendarSettingsLabels(
        title: "Calendar",
        showAllDay: "Show all-day events",
        showDeclined: "Show events I declined",
        new: "New",
        footnote: "Events are only shown. Tally never changes your calendar, and the planner doesn't count them.",
        requestExplanation: "Tally can show events from the calendars on this Mac next to your blocks. It only reads them.",
        requestButton: "Allow calendar access…",
        deniedExplanation: "Calendar access is off. Turn it on in System Settings › Privacy & Security › Calendars.",
        deniedButton: "Open System Settings")
}

extension MockCalendarSettingsBackend {
    /// Two accounts; iCloud's Gym is new.
    static func sample(access: CalendarAccess) -> MockCalendarSettingsBackend {
        typealias Row = CalendarSettingsRow
        return MockCalendarSettingsBackend(access: access, labels: .sample, groups: [
            CalendarSettingsGroup(account: "Google · work account", calendars: [
                Row(id: "work", title: "Work", color: "#3F7BC4", on: true),
                Row(id: "ooo", title: "Team out of office", color: "#8C6BB1", on: true),
                Row(id: "holidays", title: "Holidays in Brazil", color: "#C4793F", on: false),
            ]),
            CalendarSettingsGroup(account: "iCloud", calendars: [
                Row(id: "personal", title: "Personal", color: "#4F9A5B", on: true),
                Row(id: "family", title: "Family", color: "#B54A6A", on: false),
                Row(id: "gym", title: "Gym", color: "#5A8F96", on: false, new: true),
            ]),
        ])
    }
}

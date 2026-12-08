// What the Calendar settings pane paints, mirroring the bridge's snapshot
// without depending on it: the App maps one onto the other.

import Foundation

public enum CalendarAccess: Sendable, Equatable {
    case notDetermined, denied, granted
}

public struct CalendarSettingsRow: Hashable, Sendable, Identifiable {
    public var id: String
    public var title: String
    /// "#RRGGBB".
    public var color: String
    public var on: Bool
    /// Offered for the first time in this load.
    public var new: Bool

    public init(id: String, title: String, color: String, on: Bool, new: Bool = false) {
        self.id = id
        self.title = title
        self.color = color
        self.on = on
        self.new = new
    }
}

public struct CalendarSettingsGroup: Hashable, Sendable, Identifiable {
    public var account: String
    public var calendars: [CalendarSettingsRow]
    public var id: String { account }

    public init(account: String, calendars: [CalendarSettingsRow]) {
        self.account = account
        self.calendars = calendars
    }
}

/// Every word the pane shows; the core owns the copy.
public struct CalendarSettingsLabels: Hashable, Sendable {
    public var title: String
    public var showAllDay: String
    public var showDeclined: String
    public var new: String
    public var footnote: String
    public var requestExplanation: String
    public var requestButton: String
    public var deniedExplanation: String
    public var deniedButton: String

    public init(title: String, showAllDay: String, showDeclined: String, new: String, footnote: String,
                requestExplanation: String, requestButton: String, deniedExplanation: String, deniedButton: String) {
        self.title = title
        self.showAllDay = showAllDay
        self.showDeclined = showDeclined
        self.new = new
        self.footnote = footnote
        self.requestExplanation = requestExplanation
        self.requestButton = requestButton
        self.deniedExplanation = deniedExplanation
        self.deniedButton = deniedButton
    }
}

public struct CalendarSettingsSnapshot: Hashable, Sendable {
    public var groups: [CalendarSettingsGroup]
    public var showAllDay: Bool
    public var showDeclined: Bool
    public var labels: CalendarSettingsLabels

    public init(groups: [CalendarSettingsGroup], showAllDay: Bool, showDeclined: Bool, labels: CalendarSettingsLabels) {
        self.groups = groups
        self.showAllDay = showAllDay
        self.showDeclined = showDeclined
        self.labels = labels
    }
}

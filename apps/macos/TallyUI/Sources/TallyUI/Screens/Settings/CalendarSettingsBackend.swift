// The Calendar pane's backend: the App wires it to EventKit and the Rust
// bridge, the gallery and tests to `MockCalendarSettingsBackend`.

import Foundation

@MainActor
public protocol CalendarSettingsBackend: AnyObject {
    var access: CalendarAccess { get }
    func load() -> CalendarSettingsSnapshot
    func requestAccess() async -> CalendarAccess
    func setEnabled(_ id: String, _ on: Bool) -> CalendarSettingsSnapshot
    func setShowAllDay(_ on: Bool) -> CalendarSettingsSnapshot
    func setShowDeclined(_ on: Bool) -> CalendarSettingsSnapshot
    func openPrivacySettings()
}

/// The pane's state. It remembers which calendars were new at load, because
/// later snapshots say `new = false` while the window should keep the tag.
@MainActor
@Observable
public final class CalendarSettingsModel {
    @ObservationIgnored private let backend: CalendarSettingsBackend
    public private(set) var state: CalendarAccess
    public private(set) var snapshot: CalendarSettingsSnapshot
    private var newIds: Set<String> = []

    public init(backend: CalendarSettingsBackend) {
        self.backend = backend
        state = backend.access
        snapshot = backend.load()
        newIds = Self.newIds(in: snapshot)
    }

    public var groups: [CalendarSettingsGroup] { snapshot.groups }
    public var labels: CalendarSettingsLabels { snapshot.labels }
    public var showAllDay: Bool { snapshot.showAllDay }
    public var showDeclined: Bool { snapshot.showDeclined }

    public func isNew(_ id: String) -> Bool { newIds.contains(id) }

    public func load() {
        state = backend.access
        snapshot = backend.load()
        newIds = Self.newIds(in: snapshot)
    }

    public func requestAccess() async {
        _ = await backend.requestAccess()
        load()
    }

    public func setEnabled(_ id: String, _ on: Bool) { snapshot = backend.setEnabled(id, on) }
    public func setShowAllDay(_ on: Bool) { snapshot = backend.setShowAllDay(on) }
    public func setShowDeclined(_ on: Bool) { snapshot = backend.setShowDeclined(on) }
    public func openPrivacySettings() { backend.openPrivacySettings() }

    private static func newIds(in snapshot: CalendarSettingsSnapshot) -> Set<String> {
        Set(snapshot.groups.flatMap(\.calendars).filter(\.new).map(\.id))
    }
}

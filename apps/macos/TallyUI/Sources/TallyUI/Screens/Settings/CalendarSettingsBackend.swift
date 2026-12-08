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

/// The pane's state. It remembers which calendars were new at this
/// appearance's first load, because later snapshots say `new = false` while
/// the window should keep the tag until it closes.
@MainActor
@Observable
public final class CalendarSettingsModel {
    @ObservationIgnored private let backend: CalendarSettingsBackend
    public private(set) var state: CalendarAccess
    /// `nil` until `appear()` has loaded; nothing is read from the backend before that.
    public private(set) var snapshot: CalendarSettingsSnapshot?
    private var newIds: Set<String> = []
    /// Between `appear()` and `disappear()`.
    @ObservationIgnored private var visible = false

    /// Cheap: a view's init may run many times, and `load()` is not idempotent
    /// (it spends the "new" flags), so loading waits for `appear()`.
    public init(backend: CalendarSettingsBackend) {
        self.backend = backend
        state = .notDetermined
    }

    /// The window appeared: reads the calendars once per appearance (the
    /// Settings scene may keep this model across close and reopen), and
    /// shows only this read's "New" tags.
    public func appear() {
        guard !visible else { return }
        visible = true
        load(firstOfAppearance: true)
    }

    public func disappear() { visible = false }

    /// Re-reads access (the app became active, perhaps back from System
    /// Settings) and reloads only when it changed since the last load, so an
    /// unchanged window keeps its "New" tags.
    public func refreshAccess() {
        guard visible, backend.access != state else { return }
        load()
    }

    public var groups: [CalendarSettingsGroup] { snapshot?.groups ?? [] }
    public var labels: CalendarSettingsLabels? { snapshot?.labels }
    public var showAllDay: Bool { snapshot?.showAllDay ?? false }
    public var showDeclined: Bool { snapshot?.showDeclined ?? false }

    public func isNew(_ id: String) -> Bool { newIds.contains(id) }

    private func load(firstOfAppearance: Bool = false) {
        state = backend.access
        let loaded = backend.load()
        snapshot = loaded
        if firstOfAppearance {
            newIds = Self.newIds(in: loaded)
        } else {
            // Only grows within one appearance: a second load (the grant noticed
            // both by `refreshAccess()` and by `requestAccess()`) reports nothing as new.
            newIds.formUnion(Self.newIds(in: loaded))
        }
    }

    /// Asks for access, then reloads unless `refreshAccess()` already did.
    public func requestAccess() async {
        _ = await backend.requestAccess()
        guard backend.access != state else { return }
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

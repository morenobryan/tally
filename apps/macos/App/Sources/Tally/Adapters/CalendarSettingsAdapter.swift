// The Settings window's Calendar pane: conforms TallyUI's
// `CalendarSettingsBackend` to EventKit (`CalendarSource`) and the
// `calendar_*` methods of crates/tally-ffi/src/screens/calendar.rs.
//
// - `load()` passes the calendars on this Mac to the core only when access is
//   granted; otherwise it passes none, which still returns the pane's labels.
//   The core marks calendars known on the first load that lists them.
// - The setters take a `CalendarInfo`, so the adapter keeps the list the last
//   load passed.
// - Every change reaches the Day screen at once through `core.calendarChanged()`
//   (the core already re-filtered the open day's events).

import AppKit
import TallyFFI
import TallyUI

@MainActor
final class CalendarSettingsAdapter: CalendarSettingsBackend {
    private let core: TallyCore
    /// The calendars the last `load()` passed to the core.
    private var calendars: [CalendarInfo] = []

    init(core: TallyCore) {
        self.core = core
    }

    private var session: TallySession { core.session }

    var access: CalendarAccess { core.calendarSource.access }

    func load() -> TallyUI.CalendarSettingsSnapshot {
        calendars = access == .granted ? core.calendarSource.calendars() : []
        return Self.map(session.calendarSettings(calendars: calendars))
    }

    func requestAccess() async -> CalendarAccess {
        let access = await core.calendarSource.requestAccess()
        core.calendarFeed.refreshAccess()
        return access
    }

    func setEnabled(_ id: String, _ on: Bool) -> TallyUI.CalendarSettingsSnapshot {
        guard let calendar = calendars.first(where: { $0.id == id }) else {
            return Self.map(session.calendarSettings(calendars: calendars))
        }
        return changed(session.calendarSetEnabled(calendar: calendar, on: on))
    }

    func setShowAllDay(_ on: Bool) -> TallyUI.CalendarSettingsSnapshot {
        changed(session.calendarSetShowAllDay(on: on))
    }

    func setShowDeclined(_ on: Bool) -> TallyUI.CalendarSettingsSnapshot {
        changed(session.calendarSetShowDeclined(on: on))
    }

    func openPrivacySettings() {
        guard let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars") else { return }
        NSWorkspace.shared.open(url)
    }

    private func changed(_ snapshot: TallyFFI.CalendarSettingsSnapshot) -> TallyUI.CalendarSettingsSnapshot {
        core.calendarChanged()
        return Self.map(snapshot)
    }

    static func map(_ snapshot: TallyFFI.CalendarSettingsSnapshot) -> TallyUI.CalendarSettingsSnapshot {
        let text = snapshot.labels
        return TallyUI.CalendarSettingsSnapshot(
            groups: snapshot.groups.map { group in
                CalendarSettingsGroup(account: group.account, calendars: group.calendars.map {
                    CalendarSettingsRow(id: $0.id, title: $0.title, color: $0.color, on: $0.on, new: $0.new)
                })
            },
            showAllDay: snapshot.showAllDay,
            showDeclined: snapshot.showDeclined,
            labels: CalendarSettingsLabels(
                title: text.title, showAllDay: text.showAllDay, showDeclined: text.showDeclined, new: text.new,
                footnote: text.footnote, requestExplanation: text.requestExplanation,
                requestButton: text.requestButton, deniedExplanation: text.deniedExplanation,
                deniedButton: text.deniedButton
            )
        )
    }
}

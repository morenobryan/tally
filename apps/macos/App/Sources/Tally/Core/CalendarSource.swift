// Reads the Mac's calendars through EventKit, read-only, for the Day screen
// (`CalendarFeed`) and the Settings window (`CalendarSettingsAdapter`).
//
// Swift only reads here: Rust places, filters (enabled calendars, all-day,
// declined), orders and labels the events. `events(on:)` returns every
// event of the day on every calendar; the core keeps the ones to show.

import AppKit
import EventKit
import TallyFFI
import TallyUI

/// What the feed and the settings adapter need from EventKit.
protocol CalendarReading: AnyObject {
    var access: CalendarAccess { get }
    func requestAccess() async -> CalendarAccess
    func calendars() -> [CalendarInfo]
    func events(on date: String) async -> [CalendarEventInput]
}

/// EventKit over one `EKEventStore`. The store is safe to read from any
/// thread; `events(on:)` runs off the main actor.
///
/// A store made before access was granted can keep answering with no
/// calendars when the grant happens in System Settings while Tally runs, so
/// the first query after such a grant resets the store. A grant through
/// `requestAccess()` needs no reset.
final class CalendarSource: CalendarReading, @unchecked Sendable {
    private let store = EKEventStore()
    private let lock = NSLock()
    /// The access the store last saw; guarded by `lock`.
    private var storeAccess = CalendarAccess.notDetermined

    init() {
        storeAccess = access
    }

    var access: CalendarAccess {
        switch EKEventStore.authorizationStatus(for: .event) {
        case .fullAccess: .granted
        case .notDetermined: .notDetermined
        // Denied, restricted, write-only: nothing to read.
        default: .denied
        }
    }

    func requestAccess() async -> CalendarAccess {
        _ = try? await store.requestFullAccessToEvents()
        let now = access
        lock.withLock { storeAccess = now }
        return now
    }

    /// Resets the store once, on the first query after access turned granted
    /// outside `requestAccess()`. Returns whether access is granted.
    private func readyToRead() -> Bool {
        let now = access
        let reset = lock.withLock {
            defer { storeAccess = now }
            return now == .granted && storeAccess != .granted
        }
        if reset { store.reset() }
        return now == .granted
    }

    func calendars() -> [CalendarInfo] {
        guard readyToRead() else { return [] }
        return store.calendars(for: .event).map(Self.info)
    }

    /// Every event that overlaps `date` (`YYYY-MM-DD`), local midnight to the
    /// next; empty without access or for a malformed date.
    func events(on date: String) async -> [CalendarEventInput] {
        guard readyToRead(), let start = Self.midnight(date),
              let end = Calendar.current.date(byAdding: .day, value: 1, to: start) else { return [] }
        let predicate = store.predicateForEvents(withStart: start, end: end, calendars: nil)
        return store.events(matching: predicate).map { event in
            let calendar = Self.info(event.calendar)
            return CalendarEventInput(
                calendarId: calendar.id,
                calendarAccount: calendar.account,
                calendarTitle: calendar.title,
                calendarColor: calendar.color,
                title: event.title ?? "",
                startEpochS: Int64(event.startDate.timeIntervalSince1970),
                endEpochS: Int64(event.endDate.timeIntervalSince1970),
                allDay: event.isAllDay,
                declined: event.attendees?.first(where: \.isCurrentUser)?.participantStatus == .declined
            )
        }
    }

    private static func info(_ calendar: EKCalendar) -> CalendarInfo {
        CalendarInfo(id: calendar.calendarIdentifier, account: calendar.source?.title ?? "",
                     title: calendar.title, color: hex(calendar.cgColor))
    }

    /// The colour as sRGB `#RRGGBB`; mid grey when EventKit has none.
    private static func hex(_ color: CGColor?) -> String {
        guard let color, let rgb = NSColor(cgColor: color)?.usingColorSpace(.sRGB) else { return "#808080" }
        let channel = { (value: CGFloat) in Int((min(max(value, 0), 1) * 255).rounded()) }
        return String(format: "#%02X%02X%02X", channel(rgb.redComponent), channel(rgb.greenComponent),
                      channel(rgb.blueComponent))
    }

    /// Local midnight starting `date` (`YYYY-MM-DD`).
    private static func midnight(_ date: String) -> Date? {
        let parts = date.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3 else { return nil }
        return Calendar.current.date(from: DateComponents(year: parts[0], month: parts[1], day: parts[2]))
    }
}

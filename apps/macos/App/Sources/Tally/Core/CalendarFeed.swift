// Keeps the Day screen's calendar events current: reads EventKit for the open
// date and hands the events to the core (`day_set_calendar_events`).
//
// - `show(date:)`: the Day adapter calls it when the snapshot's date changes.
//   The read waits 100 ms (holding a key down steps through days quickly),
//   then runs off the main actor; its result lands only if the date is still
//   the one asked for (the core refuses another date as well).
// - `.EKEventStoreChanged` (an event added or moved in Calendar.app, a sync):
//   refetch the current date, debounced 300 ms.
// - The app becoming active, or the Settings window's Allow button: re-check
//   access. Newly granted fetches the current date; newly lost clears it.
// - Without access nothing is read and the Day screen shows no warning.

import AppKit
import EventKit
import TallyFFI
import TallyUI

@MainActor
final class CalendarFeed {
    private let session: TallySession
    private let source: CalendarReading
    private let onChange: () -> Void
    /// The last date asked for, `YYYY-MM-DD`.
    private var date: String?
    private var access: CalendarAccess
    private var fetch: Task<Void, Never>?
    private var debounce: Task<Void, Never>?
    private var observers: [NSObjectProtocol] = []

    init(session: TallySession, source: CalendarReading, onChange: @escaping () -> Void) {
        self.session = session
        self.source = source
        self.onChange = onChange
        access = source.access
        let center = NotificationCenter.default
        observers = [
            center.addObserver(forName: .EKEventStoreChanged, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.storeChanged() }
            },
            center.addObserver(forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.refreshAccess() }
            },
        ]
    }

    deinit {
        for observer in observers { NotificationCenter.default.removeObserver(observer) }
    }

    /// Reads the events of `date` (`YYYY-MM-DD`) for the Day screen.
    func show(date: String) {
        guard !date.isEmpty else { return }
        self.date = date
        fetchSoon(after: .milliseconds(100))
    }

    /// Re-reads access; acts only when it changed since the last check.
    func refreshAccess() {
        let now = source.access
        guard now != access else { return }
        access = now
        if now == .granted {
            fetchCurrent()
        } else if let date {
            fetch?.cancel()
            _ = session.daySetCalendarEvents(date: date, events: [])
            onChange()
        }
    }

    private func storeChanged() {
        fetchSoon(after: .milliseconds(300))
    }

    /// Fetches the current date after `delay`, unless asked again before then.
    private func fetchSoon(after delay: Duration) {
        debounce?.cancel()
        debounce = Task { [weak self] in
            try? await Task.sleep(for: delay)
            guard !Task.isCancelled else { return }
            self?.fetchCurrent()
        }
    }

    private func fetchCurrent() {
        guard let date, access == .granted else { return }
        fetch?.cancel()
        let source = source
        fetch = Task { [weak self] in
            let events = await source.events(on: date)
            guard !Task.isCancelled, let self, self.date == date else { return }
            _ = session.daySetCalendarEvents(date: date, events: events)
            onChange()
        }
    }
}

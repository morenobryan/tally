// The main-actor wrapper over the Rust session: the one place the app talks
// to TallySession, publishing the shell snapshot for SwiftUI.
//
// Rules from tally-shell (docs/superpowers/plans/2026-12-04-swiftui-rewrite-integration-notes.md):
// - The shell never repaints: re-read snapshots after every mutating call.
// - Wakes: check when the window first opens, whenever the app becomes
//   active, then after each returned delay; refresh when `changed`.
// - Quit: close the vault on terminate; the session keeps the vault lock
//   until the process exits.
//
// Bridge calls are synchronous (each a hop to the Rust worker thread and
// back, well under a millisecond for shell calls).

import AppKit
import Observation
import TallyFFI
import TallyUI

@MainActor
@Observable
final class TallyCore {
    let session: TallySession
    /// The dev vault's database path, or nil for the real vault.
    let devVaultPath: String?
    /// Window-level state: mode, notices, undo availability, sidebar.
    private(set) var shell: TallyFFI.ShellSnapshot
    /// Visible list rows (the temporary root shows the count).
    private(set) var listRowCount = 0
    /// Advances on every `refresh()`, so screens that cache their own
    /// snapshot (Calendar, Focus, Overview) re-read it after a wake, undo,
    /// capture or navigation.
    private(set) var revision = 0

    @ObservationIgnored let list: ListAdapter
    @ObservationIgnored private var wakeTask: Task<Void, Never>?
    @ObservationIgnored private var activeObserver: NSObjectProtocol?
    @ObservationIgnored private var closed = false

    init(_ opened: OpenedSession) {
        session = opened.session
        devVaultPath = opened.devVaultPath
        list = ListAdapter(session: opened.session)
        shell = opened.session.shellSnapshot()
        refresh()
    }

    /// The current screen, as TallyUI's AppMode.
    var mode: AppMode { AppMode(shell.mode) }

    /// Advances on every `refresh()`: screens holding their own adapter
    /// observe it to re-read their snapshot after a wake, undo or mode switch.
    private(set) var revision: UInt64 = 0

    /// A screen wrote to the vault: refresh the sidebar, the list and every
    /// screen observing `revision`.
    func dataChanged() { refresh() }

    /// Re-reads every snapshot the window shows.
    func refresh() {
        revision &+= 1
        shell = session.shellSnapshot()
        list.refresh()
        listRowCount = list.rows.count
        revision &+= 1
    }

    /// Switches screens with the shell's notice rule (⌘1–⌘6, View menu).
    func show(_ mode: AppMode) {
        shell = session.shellShow(mode: BridgeAppMode(mode))
        refresh()
    }

    /// ⌘Z. A refusal still changes the notice, so always re-read.
    func undo(isRepeat: Bool = false) {
        _ = session.shellUndo(repeat: isRepeat)
        refresh()
    }

    func redo(isRepeat: Bool = false) {
        _ = session.shellRedo(repeat: isRepeat)
        refresh()
    }

    func backUpVault(isRepeat: Bool = false) {
        if session.shellBackUpVault(repeat: isRepeat) { refresh() }
    }

    /// Files one line from the global capture panel into the inbox.
    func capture(_ text: String) throws {
        do {
            try session.shellCapture(text: text)
        } catch let BridgeError.Refused(message) {
            throw BackendError(message: message)
        }
        refresh()
    }

    // MARK: - Wakes

    /// Starts the wake schedule: one tick now, one whenever the app becomes
    /// active, and one after each delay the shell returns. Idempotent.
    func startWakes() {
        guard activeObserver == nil else { return }
        // AppKit: SwiftUI's scenePhase does not report app activation on
        // macOS reliably for a single Window scene; the notification does.
        activeObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.wakeTick() }
        }
        wakeTick()
    }

    /// Runs one wake tick and schedules the next.
    func wakeTick() {
        guard !closed else { return }
        let wake = session.shellCheckWakes()
        if wake.changed { refresh() }
        wakeTask?.cancel()
        let delay = max(wake.delayMs, 50)
        wakeTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(Int64(clamping: delay)))
            guard !Task.isCancelled else { return }
            self?.wakeTick()
        }
    }

    // MARK: - Quit

    /// Commits animating completions and closes the vault. The lock stays
    /// held by the session until the process exits.
    func closeForQuit() {
        guard !closed else { return }
        closed = true
        wakeTask?.cancel()
        if let activeObserver { NotificationCenter.default.removeObserver(activeObserver) }
        session.shellCloseForQuit()
    }
}

extension AppMode {
    init(_ mode: BridgeAppMode) {
        switch mode {
        case .list: self = .list
        case .day: self = .day
        case .calendar: self = .calendar
        case .focus: self = .focus
        case .overview: self = .overview
        case .waiting: self = .waiting
        case .triage: self = .triage
        }
    }
}

extension BridgeAppMode {
    init(_ mode: AppMode) {
        switch mode {
        case .list: self = .list
        case .day: self = .day
        case .calendar: self = .calendar
        case .focus: self = .focus
        case .overview: self = .overview
        case .waiting: self = .waiting
        case .triage: self = .triage
        }
    }
}

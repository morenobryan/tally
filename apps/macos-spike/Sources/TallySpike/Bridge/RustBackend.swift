// The Rust backend: adapts UniFFI's generated `SpikeSession` (crates/tally-ffi,
// over tally-viewmodel's TaskListViewModel) to the `TallyBackend` contract.
//
// Row revisions: every Rust call takes the row revision this adapter holds
// and returns the rows only when they changed since. Selection moves, clicks
// and no-op sidebar choices therefore cross the boundary without a single
// row, and the adapter hands the views the same cached `[TaskRowModel]`.
// When rows did change, they arrive against a row table both sides keep: only
// rows new to the table carry text, the rest is a list of slot numbers.
// TALLY_SPIKE_BRIDGE_FULL=1 always passes revision 0 (reset the table, send
// every row), to measure what this saves.
//
// TALLY_SPIKE_FIRST_PAGE=N (prototype, E2): the launch snapshot carries only
// the first N rows; the rest is fetched and applied right after launch is
// interactive (first frame with the window key). Any other call before then
// gets every row at once. Until the rest arrives the header's count shows N.
//
// Prerequisite: `scripts/build-ffi.sh` (see Package.swift).

import Foundation
import TallyFFI

@MainActor
final class RustBackend: TallyBackend {
    let session: SpikeSession
    private let alwaysFull: Bool
    private var revision: UInt64 = 0
    private var rows: [TaskRowModel] = []
    /// Every row the session has sent, by slot (see crates/tally-ffi/src/list.rs).
    private var table: [TaskRowModel] = []
    private var headingsSource: [BridgeHeading] = []
    private var headings: [HeadingModel] = []
    private var sidebarSource: [BridgeSidebarItem] = []
    private var sidebar: [SidebarItemModel] = []
    /// TALLY_SPIKE_FIRST_PAGE: rows in the launch snapshot, until the rest is in.
    private var firstPage: UInt32?
    private var partial: ListSnapshot?

    init(session: SpikeSession, alwaysFull: Bool = false, firstPage: UInt32? = nil) {
        self.session = session
        self.alwaysFull = alwaysFull
        self.firstPage = firstPage
    }

    // MARK: - Opening

    struct Options {
        /// The spike directory; empty for ~/Library/Application Support/TallySpike.
        var dir = ""
        /// Tasks to seed when the vault is empty (or when reseeding).
        var seed: UInt32 = 200
        /// Replace the vault with a fresh seed before opening.
        var reseed = false
        var alwaysFull = false
        var firstPage: UInt32?

        /// TALLY_SPIKE_SEED=N (default 200), TALLY_SPIKE_RESEED=1,
        /// TALLY_SPIKE_BRIDGE_FULL=1.
        static func fromEnvironment() -> Options {
            let environment = ProcessInfo.processInfo.environment
            var options = Options()
            if let raw = environment["TALLY_SPIKE_SEED"] {
                if let count = UInt32(raw) {
                    options.seed = count
                } else {
                    Trace.log("bridge: ignoring TALLY_SPIKE_SEED=\(raw); using 200")
                }
            }
            options.reseed = environment["TALLY_SPIKE_RESEED"] == "1"
            options.alwaysFull = environment["TALLY_SPIKE_BRIDGE_FULL"] == "1"
            options.firstPage = environment["TALLY_SPIKE_FIRST_PAGE"].flatMap { UInt32($0) }
            return options
        }
    }

    /// Opens the spike vault (seeding or reseeding it as asked) and prints the
    /// open timings to stderr.
    static func open(_ options: Options) throws -> RustBackend {
        if options.reseed {
            let report = try seedSpikeVault(dir: options.dir, count: options.seed)
            Trace.log("bridge: reseeded \(report.taskCount) tasks in \(report.elapsedMs)ms")
        }
        let session = try SpikeSession(dir: options.dir, seedCount: options.seed)
        let timing = session.openTiming()
        let seeded = session.wasSeeded() ? ", seeded" : ""
        Trace.log(
            "bridge open: store \(timing.storeMs)ms · index \(timing.indexMs)ms"
                + " · startup writes \(timing.startupWritesMs)ms · view model \(timing.viewModelMs)ms"
                + " · total \(timing.totalMs)ms (\(session.taskCount()) tasks\(seeded)) \(session.vaultPath())"
        )
        for warning in session.startupWarnings() {
            Trace.log("bridge warning: \(warning)")
        }
        return RustBackend(session: session, alwaysFull: options.alwaysFull, firstPage: options.firstPage)
    }

    // MARK: - TallyBackend

    private var known: UInt64 { alwaysFull ? 0 : revision }

    func snapshot() -> ListSnapshot {
        if let limit = firstPage {
            if let partial { return partial }
            let page = adapt(session.firstPage(limit: limit))
            partial = page
            LaunchTimer.whenInteractive { [weak self] in self?.finishFirstPage() }
            return page
        }
        return adapt(session.snapshot(knownRevision: known))
    }

    /// Fetches every row and hands it to the views, once launch is interactive.
    private func finishFirstPage() {
        guard firstPage != nil else { return }
        settle()
        let start = Trace.now()
        DevProbe.refresh()
        let applied = Trace.now()
        let count = rows.count
        FrameClock.shared.nextFrame { timing in
            Trace.log("first page: rest applied in \(Trace.ms(applied - start)) (\(count) rows) · on screen \(Trace.ms(timing.presented - start)) after interactive")
        }
    }

    /// Any call but the launch snapshot ends the first-page mode.
    private func settle() {
        firstPage = nil
        partial = nil
    }

    func send(_ key: ListKey) -> ListSnapshot {
        settle()
        return adapt(session.send(key: Self.bridgeKey(key), knownRevision: known))
    }

    func select(id: String) -> ListSnapshot {
        settle()
        return adapt(session.select(id: id, knownRevision: known))
    }

    func chooseSidebar(id: String) -> ListSnapshot {
        settle()
        return adapt(session.chooseSidebar(id: id, knownRevision: known))
    }

    func setQuery(_ query: String) -> ListSnapshot {
        settle()
        return adapt(session.setQuery(query: query, knownRevision: known))
    }

    func capture(_ text: String) throws -> ListSnapshot {
        settle()
        do {
            return adapt(try session.capture(text: text, knownRevision: known))
        } catch let error as SpikeError {
            throw BackendError(message: Self.message(of: error))
        }
    }

    func complete(id: String) -> ListSnapshot {
        settle()
        return adapt(session.complete(id: id, knownRevision: known))
    }

    // MARK: - Adapting

    private func adapt(_ snapshot: BridgeSnapshot) -> ListSnapshot {
        if let change = snapshot.rows {
            if change.reset { table.removeAll(keepingCapacity: true) }
            for entry in change.added {
                let row = entry.row
                let model = TaskRowModel(id: row.id, title: row.title, meta: row.meta, priority: Int(row.priority))
                let slot = Int(entry.slot)
                if slot == table.count {
                    table.append(model)
                } else if slot < table.count {
                    table[slot] = model
                } else if change.reset {
                    // Never expected; a fresh table cannot be repaired by asking again.
                    Trace.log("bridge: slot \(slot) out of order in a full row table; skipped")
                } else {
                    // Never expected: the session hands slots out in order.
                    Trace.log("bridge: row table out of step (slot \(slot), table \(table.count)); resyncing")
                    revision = 0
                    return adapt(session.snapshot(knownRevision: 0))
                }
            }
            let count = UInt32(table.count)
            if change.order.allSatisfy({ $0 < count }) {
                rows = change.order.map { table[Int($0)] }
            } else if !change.reset {
                Trace.log("bridge: row order names a slot the table lacks; resyncing")
                revision = 0
                return adapt(session.snapshot(knownRevision: 0))
            } else {
                Trace.log("bridge: a full row table is inconsistent; showing no rows")
                rows = []
            }
            revision = snapshot.rowsRevision
        }
        if snapshot.headings != headingsSource {
            headingsSource = snapshot.headings
            headings = snapshot.headings.map { HeadingModel(beforeIndex: Int($0.beforeIndex), name: $0.name) }
        }
        if snapshot.sidebar != sidebarSource {
            sidebarSource = snapshot.sidebar
            sidebar = snapshot.sidebar.map(Self.sidebarItem)
        }
        return ListSnapshot(
            rows: rows,
            headings: headings,
            selectedID: snapshot.selectedId,
            title: snapshot.title,
            query: snapshot.query,
            sidebar: sidebar,
            activeSidebarID: snapshot.activeSidebarId,
            wip: (snapshot.wipStarted, snapshot.wipCap),
            error: snapshot.error
        )
    }

    private static func sidebarItem(_ item: BridgeSidebarItem) -> SidebarItemModel {
        let kind: SidebarKindModel = switch item.kind {
        case .inbox: .inbox
        case .today: .today
        case .waiting: .waiting
        case .all: .all
        case let .project(id): .project(id: id)
        case let .folder(id): .folder(id: id)
        case .heading: .heading
        }
        return SidebarItemModel(
            id: item.id, kind: kind, label: item.label, count: item.count,
            depth: item.depth, color: item.color
        )
    }

    private static func bridgeKey(_ key: ListKey) -> BridgeKey {
        switch key {
        case .up: .up
        case .down: .down
        case .enter: .enter
        case .escape: .escape
        case .start: .start
        case .snooze: .snooze
        case .drop: .drop
        }
    }

    static func message(of error: Error) -> String {
        guard let error = error as? SpikeError else { return String(describing: error) }
        switch error {
        case let .Vault(message): return "spike vault: \(message)"
        case let .Seed(message): return "seeding: \(message)"
        case let .Load(message): return "loading: \(message)"
        case let .Capture(message): return message
        }
    }
}

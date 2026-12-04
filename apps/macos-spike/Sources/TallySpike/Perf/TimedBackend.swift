// Wraps any backend and times every call. In wave 2 this is the bridge cost:
// Swift → UniFFI → Rust view model → snapshot back.
//
// Calls that can change rows (complete, setQuery, chooseSidebar, capture) are
// also timed to the end of their run loop turn ("idle": SwiftUI update, table
// reload and Core Animation commit done) and to the frame that shows them
// ("frame"). For a completion this is commit → frame: the call is made when
// the 460 ms animation ends, so the animation's deliberate duration is not in
// the number.

import QuartzCore

@MainActor
final class TimedBackend: TallyBackend {
    /// Backend calls made so far, across every instance; key latency uses it to
    /// tell whether a key reached the backend.
    static private(set) var callCount = 0
    static private(set) var calls: [String: Samples] = [:]
    static private(set) var callToIdle: [String: Samples] = [:]
    static private(set) var callToFrame: [String: Samples] = [:]
    /// Sidebar ids from the last snapshot, for the autopilot's `sidebar:` steps.
    static private(set) var sidebarIDs: [String] = []
    /// Rows in the last snapshot.
    static private(set) var rowCount = 0

    private let inner: any TallyBackend

    init(_ inner: any TallyBackend) {
        self.inner = inner
    }

    private func timed(_ name: String, toFrame: Bool = false, _ body: () throws -> ListSnapshot) rethrows -> ListSnapshot {
        let start = CACurrentMediaTime()
        if toFrame {
            FrameClock.shared.nextFrame { timing in
                Self.callToIdle[name, default: Samples()].add(timing.idle - start)
                Self.callToFrame[name, default: Samples()].add(timing.presented - start)
            }
        }
        defer {
            Self.calls[name, default: Samples()].add(CACurrentMediaTime() - start)
            Self.callCount += 1
        }
        let snapshot = try body()
        Self.sidebarIDs = snapshot.sidebar.map(\.id)
        Self.rowCount = snapshot.rows.count
        return snapshot
    }

    /// "backend: send p50 … · select p50 …", or nil before any call.
    static func report() -> String? {
        guard !calls.isEmpty else { return nil }
        var parts = calls.keys.sorted().map { "\($0) \(calls[$0]!.summary(precise: true))" }
        for name in callToFrame.keys.sorted() {
            parts.append("\(name) call→idle \(callToIdle[name]!.summary()) call→frame \(callToFrame[name]!.summary())")
        }
        return "backend calls: " + parts.joined(separator: " · ")
    }

    func snapshot() -> ListSnapshot { timed("snapshot") { inner.snapshot() } }
    func send(_ key: ListKey) -> ListSnapshot { timed("send") { inner.send(key) } }
    func select(id: String) -> ListSnapshot { timed("select") { inner.select(id: id) } }
    func chooseSidebar(id: String) -> ListSnapshot {
        timed("chooseSidebar", toFrame: true) { inner.chooseSidebar(id: id) }
    }
    func setQuery(_ query: String) -> ListSnapshot { timed("setQuery", toFrame: true) { inner.setQuery(query) } }
    func capture(_ text: String) throws -> ListSnapshot {
        try timed("capture", toFrame: true) { try inner.capture(text) }
    }
    func complete(id: String) -> ListSnapshot { timed("complete", toFrame: true) { inner.complete(id: id) } }
}

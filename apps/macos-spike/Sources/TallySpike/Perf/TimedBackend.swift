// Wraps any backend and times every call. In wave 2 this is the bridge cost:
// Swift → UniFFI → Rust view model → snapshot back.

import QuartzCore

@MainActor
final class TimedBackend: TallyBackend {
    /// Backend calls made so far, across every instance; key latency uses it to
    /// tell whether a key reached the backend.
    static private(set) var callCount = 0
    static private(set) var calls: [String: Samples] = [:]

    private let inner: any TallyBackend

    init(_ inner: any TallyBackend) {
        self.inner = inner
    }

    private func timed<T>(_ name: String, _ body: () throws -> T) rethrows -> T {
        let start = CACurrentMediaTime()
        defer {
            Self.calls[name, default: Samples()].add(CACurrentMediaTime() - start)
            Self.callCount += 1
        }
        return try body()
    }

    /// "backend: send p50 … · select p50 …", or nil before any call.
    static func report() -> String? {
        guard !calls.isEmpty else { return nil }
        let parts = calls.keys.sorted().map { "\($0) \(calls[$0]!.summary(precise: true))" }
        return "backend calls: " + parts.joined(separator: " · ")
    }

    func snapshot() -> ListSnapshot { timed("snapshot") { inner.snapshot() } }
    func send(_ key: ListKey) -> ListSnapshot { timed("send") { inner.send(key) } }
    func select(id: String) -> ListSnapshot { timed("select") { inner.select(id: id) } }
    func chooseSidebar(id: String) -> ListSnapshot { timed("chooseSidebar") { inner.chooseSidebar(id: id) } }
    func setQuery(_ query: String) -> ListSnapshot { timed("setQuery") { inner.setQuery(query) } }
    func capture(_ text: String) throws -> ListSnapshot { try timed("capture") { try inner.capture(text) } }
    func complete(id: String) -> ListSnapshot { timed("complete") { inner.complete(id: id) } }
}

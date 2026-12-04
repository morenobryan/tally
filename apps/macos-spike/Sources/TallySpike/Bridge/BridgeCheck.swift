// TALLY_SPIKE_BRIDGECHECK=1: drives RustBackend headlessly (no window) through
// a scripted session at several vault sizes, checks the results and prints
// per-call timings, then exits.
//
//   TALLY_SPIKE_BRIDGECHECK_SIZES=200,5000,50000   vault sizes (the default)
//
// Each size is seeded fresh into ~/Library/Application Support/TallySpike/
// bridgecheck (never the default spike vault) and run twice: once with the
// row-revision cache ("cached", what the app uses) and once asking for every
// row on every call ("full", the cost without the cache).

import Foundation
import QuartzCore
import TallyFFI

@MainActor
enum BridgeCheck {
    static var requested: Bool {
        ProcessInfo.processInfo.environment["TALLY_SPIKE_BRIDGECHECK"] == "1"
    }

    private static var failures = 0

    private static func check(_ condition: Bool, _ message: String) {
        if !condition {
            failures += 1
            Trace.log("bridgecheck FAIL: \(message)")
        }
    }

    /// Runs the check and returns the process exit code.
    static func run() -> Int32 {
        let raw = ProcessInfo.processInfo.environment["TALLY_SPIKE_BRIDGECHECK_SIZES"] ?? "200,5000,50000"
        let sizes = raw.split(separator: ",").compactMap { UInt32($0.trimmingCharacters(in: .whitespaces)) }
        let dir: String
        do {
            dir = try defaultSpikeDir() + "/bridgecheck"
        } catch {
            Trace.log("bridgecheck: \(RustBackend.message(of: error))")
            return 1
        }
        for size in sizes {
            for full in [false, true] {
                do {
                    try runOnce(size: size, full: full, dir: dir)
                } catch {
                    failures += 1
                    Trace.log("bridgecheck FAIL: \(size) tasks: \(RustBackend.message(of: error))")
                }
            }
        }
        Trace.log("bridgecheck: \(failures == 0 ? "ok" : "\(failures) failure(s)")")
        return failures == 0 ? 0 : 1
    }

    private static func runOnce(size: UInt32, full: Bool, dir: String) throws {
        let mode = full ? "full" : "cached"
        var options = RustBackend.Options()
        options.dir = dir
        options.seed = size
        options.reseed = true
        options.alwaysFull = full
        let backend = try RustBackend.open(options)
        var timings: [(String, Samples)] = []
        func timed<T>(_ name: String, _ body: () throws -> T) rethrows -> T {
            let start = CACurrentMediaTime()
            let result = try body()
            let elapsed = CACurrentMediaTime() - start
            if let index = timings.firstIndex(where: { $0.0 == name }) {
                timings[index].1.add(elapsed)
            } else {
                var samples = Samples()
                samples.add(elapsed)
                timings.append((name, samples))
            }
            return result
        }

        var snap = timed("snapshot") { backend.snapshot() }
        let initial = snap.rows
        check(snap.title == "All tasks", "starts on All tasks")
        check(snap.sidebar.prefix(4).map(\.id) == ["inbox", "today", "waiting", "all"], "fixed sidebar rows first")
        check(snap.selectedID == initial.first?.id, "first row selected")
        let allCount = snap.sidebar.first { $0.id == "all" }?.count ?? 0
        check(Int(allCount) == initial.count, "All count \(allCount) matches \(initial.count) rows")

        for _ in 0..<100 { snap = timed("send(down)") { backend.send(.down) } }
        let expected = initial[min(100, initial.count - 1)].id
        check(snap.selectedID == expected, "down ×100 lands on row 100")
        for _ in 0..<20 { snap = timed("send(up)") { backend.send(.up) } }
        for index in stride(from: 0, to: min(initial.count, 400), by: 40) {
            snap = timed("select") { backend.select(id: initial[index].id) }
        }

        // Completion as the views do it: select the next row, then commit.
        for _ in 0..<5 {
            guard let current = snap.selectedID,
                  let position = snap.rows.firstIndex(where: { $0.id == current }),
                  position + 1 < snap.rows.count else { break }
            let next = snap.rows[position + 1].id
            snap = timed("select") { backend.select(id: next) }
            snap = timed("complete") { backend.complete(id: current) }
            check(!snap.rows.contains { $0.id == current }, "completed row is gone")
            check(snap.selectedID == next, "selection stays on the row the view chose")
        }

        // Sidebar: every project, then back to All.
        let projects = snap.sidebar.filter { if case .project = $0.kind { true } else { false } }
        for project in projects {
            snap = timed("chooseSidebar") { backend.chooseSidebar(id: project.id) }
            check(snap.activeSidebarID == project.id, "\(project.label) is active")
            check(snap.title == project.label, "title is \(project.label)")
            for _ in 0..<10 { snap = timed("send(down)") { backend.send(.down) } }
        }
        if let home = projects.first(where: { $0.label == "Home" }) {
            snap = backend.chooseSidebar(id: home.id)
            let before = snap.rows.count
            snap = try timed("capture") { try backend.capture("Bridge check in Home p2") }
            check(snap.rows.count == before + 1, "capture lands in the project on screen")
        }
        snap = timed("chooseSidebar") { backend.chooseSidebar(id: "inbox") }
        snap = timed("chooseSidebar") { backend.chooseSidebar(id: "all") }

        // Search, typed one character at a time, then cleared.
        var typed = ""
        for character in "invoice" {
            typed.append(character)
            snap = timed("setQuery") { backend.setQuery(typed) }
        }
        check(!snap.rows.isEmpty && snap.rows.allSatisfy { $0.title.contains("invoice") }, "search filters")
        for _ in 0..<20 { snap = timed("send(down)") { backend.send(.down) } }
        snap = timed("send(escape)") { backend.send(.escape) }
        check(snap.query.isEmpty, "escape clears the search")

        snap = try timed("capture") { try backend.capture("Bridge check task") }
        do {
            _ = try backend.capture("   ")
            check(false, "blank capture is refused")
        } catch let error as BackendError {
            check(error.message.hasPrefix("could not capture the task"), "capture error wording: \(error.message)")
        }

        let parts = timings.map { "\($0.0) \($0.1.summary(precise: true))" }
        Trace.log("bridgecheck \(size) tasks [\(mode)]: " + parts.joined(separator: " · "))
    }
}

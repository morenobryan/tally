// TALLY_SPIKE_SELFTEST=1: checks the mock's behaviour against the Rust view
// model's rules and times its operations at TALLY_SPIKE_ROWS, then exits
// without opening a window. The package has no test target (it is a spike);
// this keeps the mock honest without one.

import Foundation
import QuartzCore

@MainActor
enum MockSelfTest {
    static var requested: Bool {
        ProcessInfo.processInfo.environment["TALLY_SPIKE_SELFTEST"] == "1"
    }

    private static var failures = 0

    private static func check(_ condition: Bool, _ message: String) {
        if !condition {
            failures += 1
            Trace.log("selftest FAIL: \(message)")
        }
    }

    private static func time<T>(_ label: String, _ body: () throws -> T) rethrows -> T {
        let start = CACurrentMediaTime()
        let result = try body()
        Trace.log("selftest time: \(label) \(String(format: "%.3fms", (CACurrentMediaTime() - start) * 1000))")
        return result
    }

    /// Runs the checks and returns the process exit code.
    static func run() -> Int32 {
        let rows = MockBackend.requestedRowCount()
        let mock = time("build \(rows) tasks") { MockBackend(rowCount: rows) }
        var snap = time("snapshot") { mock.snapshot() }
        check(snap.title == "All tasks", "starts on All tasks")
        check(snap.activeSidebarID == "all", "All tasks is active")
        check(snap.sidebar.prefix(4).map(\.id) == ["inbox", "today", "waiting", "all"], "fixed sidebar rows first")
        check(snap.sidebar.contains { $0.kind == .heading }, "a heading above unfiled projects")
        let allCount = snap.sidebar.first { $0.id == "all" }!.count
        check(Int(allCount) == snap.rows.count, "All count matches rows")
        check(snap.selectedID == snap.rows.first?.id, "first row selected")
        check(snap.rows.allSatisfy { (1...4).contains($0.priority) }, "priorities in 1...4")
        check(Set(snap.rows.map(\.id)).count == snap.rows.count, "ids unique")
        guard snap.rows.count >= 3 else {
            Trace.log("selftest: need at least 3 rows; set TALLY_SPIKE_ROWS")
            return 1
        }

        // Up and down move the selection and clamp at the ends.
        snap = time("send(.down)") { mock.send(.down) }
        check(snap.selectedID == snap.rows[1].id, "down moves to row 1")
        snap = mock.send(.up)
        snap = mock.send(.up)
        check(snap.selectedID == snap.rows[0].id, "up clamps at the top")

        // Enter completes and the next row takes the selection.
        snap = mock.send(.down)
        let completing = snap.rows[1].id
        let following = snap.rows[2].id
        let before = snap.rows.count
        snap = time("send(.enter)") { mock.send(.enter) }
        check(snap.rows.count == before - 1, "enter removes the row")
        check(!snap.rows.contains { $0.id == completing }, "completed row gone")
        check(snap.selectedID == following, "selection moves to the next row")
        check(snap.sidebar.first { $0.id == "all" }!.count == allCount - 1, "All count drops")

        // Completing the last row selects the new last row.
        _ = mock.select(id: snap.rows.last!.id)
        let newLast = snap.rows[snap.rows.count - 2].id
        snap = mock.send(.enter)
        check(snap.selectedID == newLast, "completing the last row selects the new last row")

        // Drop and snooze hide the task.
        _ = mock.select(id: snap.rows[0].id)
        let dropped = snap.rows[0].id
        snap = mock.send(.drop)
        check(!snap.rows.contains { $0.id == dropped }, "drop removes the row")
        let snoozed = snap.rows[0].id
        snap = mock.send(.snooze)
        check(!snap.rows.contains { $0.id == snoozed }, "snooze hides the row")

        // Start counts against WIP and refuses at the cap.
        var refused = false
        for _ in 0..<20 {
            snap = mock.send(.start)
            if let error = snap.error {
                if error.hasSuffix("it is already started") {
                    snap = mock.send(.down)
                    continue
                }
                refused = error.hasPrefix("could not start the task: cannot start another task")
                break
            }
            check(snap.rows.first { $0.id == snap.selectedID }?.meta.hasPrefix("Started") == true, "started row says so")
            snap = mock.send(.down)
        }
        check(refused, "start refuses at the WIP cap")
        check(snap.wip.started == UInt32(snap.wip.cap), "WIP full at the cap")
        snap = mock.send(.down)
        check(snap.error == nil, "the next key clears the error")

        // Search is case-insensitive; escape clears it.
        let probe = snap.rows[snap.rows.count / 2].title
        let word = String(probe.split(separator: " ").max { $0.count < $1.count } ?? "")
        snap = time("setQuery(\"\(word.uppercased())\")") { mock.setQuery(word.uppercased()) }
        check(!snap.rows.isEmpty, "search finds rows")
        check(snap.rows.allSatisfy { $0.title.lowercased().contains(word.lowercased()) }, "search matches titles")
        check(snap.query == word.uppercased(), "query echoed")
        snap = time("send(.escape)") { mock.send(.escape) }
        check(snap.query.isEmpty, "escape clears the query")

        // Project views get headings, the title and the active id.
        snap = time("chooseSidebar(project:planning)") { mock.chooseSidebar(id: "project:planning") }
        check(snap.title == "Planning", "project title")
        check(snap.activeSidebarID == "project:planning", "project active")
        check(!snap.headings.isEmpty, "project view has section headings")
        check(snap.headings.map(\.beforeIndex) == snap.headings.map(\.beforeIndex).sorted(), "headings ordered")
        check(snap.headings.allSatisfy { $0.beforeIndex < snap.rows.count }, "headings precede rows")
        check(snap.rows.allSatisfy { $0.meta.contains("Planning") }, "only Planning tasks")

        // Completing the only row of a section drops its heading.
        if let heading = snap.headings.first(where: { _ in true }) {
            var section = snap
            var guardCount = 0
            while guardCount < 100_000 {
                guardCount += 1
                let start = section.headings.first { $0.name == heading.name }
                guard let start else { break }
                section = mock.complete(id: section.rows[start.beforeIndex].id)
            }
            check(!section.headings.contains { $0.name == heading.name }, "emptied section heading removed")
            check(section.headings.allSatisfy { $0.beforeIndex < section.rows.count }, "headings still valid")
            snap = section
        }

        // Capture files into the current project, or the inbox.
        let projectCount = snap.rows.count
        snap = try! time("capture") { try mock.capture("Write the spike results p1") }
        check(snap.rows.count == projectCount + 1, "capture adds a row in the project")
        let captured = snap.rows.first { $0.title == "Write the spike results" }
        check(captured?.priority == 1, "p1 parsed")
        check(snap.selectedID == captured?.id, "captured task selected")
        do {
            _ = try mock.capture("   ")
            check(false, "empty capture throws")
        } catch let error as BackendError {
            check(error.message.contains("empty"), "empty capture message")
        } catch {
            check(false, "empty capture throws BackendError")
        }
        snap = mock.chooseSidebar(id: "inbox")
        let inboxBefore = snap.rows.count
        snap = try! mock.capture("Call the bank")
        check(snap.rows.count == inboxBefore + 1, "capture lands in the inbox")
        check(snap.sidebar.first { $0.id == "inbox" }!.count == UInt32(inboxBefore + 1), "inbox count rises")

        snap = time("chooseSidebar(all)") { mock.chooseSidebar(id: "all") }
        snap = time("chooseSidebar(today)") { mock.chooseSidebar(id: "today") }
        check(snap.title == "Today", "today title")
        snap = mock.chooseSidebar(id: "folder:work")
        check(snap.rows.allSatisfy { $0.meta.contains("Work / ") }, "folder shows its projects")
        let unchanged = mock.chooseSidebar(id: "heading:0")
        check(unchanged.activeSidebarID == "folder:work", "headings are not clickable")

        snap = mock.chooseSidebar(id: "all")
        let middle = snap.rows[snap.rows.count / 2].id
        snap = time("complete(id:) mid-list") { mock.complete(id: middle) }
        check(!snap.rows.contains { $0.id == middle }, "complete(id:) removes the row")
        time("100 × send(.down)") { for _ in 0..<100 { _ = mock.send(.down) } }

        Trace.log(failures == 0 ? "selftest: all checks passed (\(rows) tasks)" : "selftest: \(failures) failures")
        return failures == 0 ? 0 : 1
    }
}

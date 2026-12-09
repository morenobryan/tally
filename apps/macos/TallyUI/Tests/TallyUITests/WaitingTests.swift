import AppKit
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

@MainActor
final class WaitingTests: XCTestCase {
    private let day = TriageWaitingDay(2026, 11, 25)

    /// The Rust `waiting_controller` fixture.
    private func backend() -> MockWaitingBackend {
        MockWaitingBackend(tasks: [
            .init(id: "S0", title: "sam overdue", person: "Sam", delegatedOn: day.adding(days: -10), chaseOn: day.adding(days: -2)),
            .init(id: "P1", title: "priya overdue", person: "Priya", delegatedOn: day.adding(days: -5), chaseOn: day.adding(days: -1)),
            .init(id: "S2", title: "sam today", person: "Sam", delegatedOn: day.adding(days: -1), chaseOn: day),
            .init(id: "P3", title: "priya later", person: "Priya", delegatedOn: day.adding(days: -2), chaseOn: day.adding(days: 2)),
        ], today: day)
    }

    private func key(_ k: String, repeat isRepeat: Bool = false, control: Bool = false) -> TriageWaitingKeystroke {
        TriageWaitingKeystroke(key: k, keyChar: k, control: control, isRepeat: isRepeat)
    }

    func testTwoIdenticalUndoNoticesThreeSecondsApartBothShow() {
        let model = WaitingScreenModel(backend: backend())
        let text = "Undid: delegate"
        var shell: String? = text
        model.onDismissAppNotice = { shell = nil; model.appNoticeChanged(nil) }
        XCTAssertNotNil(model.displayedNotice(appNotice: shell))
        model.dismissNotice(appNotice: shell)
        XCTAssertNil(shell, "the shell notice is cleared when the timer fires")
        shell = text
        XCTAssertNotNil(model.displayedNotice(appNotice: shell), "the second identical undo shows")
    }

    func testRowsCarryPriorityStartedAndProjectName() {
        let b = MockWaitingBackend(tasks: [
            .init(id: "S0", title: "sam", person: "Sam", delegatedOn: day.adding(days: -3), chaseOn: day, priority: 1, projectName: "Launch"),
        ], today: day)
        let row = b.snapshot().rows[0]
        XCTAssertEqual(row.priority, 1)
        XCTAssertFalse(row.started)
        XCTAssertEqual(row.projectName, "Launch")
        XCTAssertEqual(b.snapshot().wip, TaskList.Wip(started: 0, cap: 3), "the header shows WIP read-only")
    }

    func testKeysMapAndIgnoreChords() {
        XCTAssertEqual(waitingKey(for: "j", control: false, alt: false), .next)
        XCTAssertEqual(waitingKey(for: "down", control: false, alt: false), .next)
        XCTAssertEqual(waitingKey(for: "k", control: false, alt: false), .prev)
        XCTAssertEqual(waitingKey(for: "up", control: false, alt: false), .prev)
        XCTAssertEqual(waitingKey(for: "r", control: false, alt: false), .resume)
        XCTAssertEqual(waitingKey(for: "p", control: false, alt: false), .push)
        XCTAssertEqual(waitingKey(for: "escape", control: false, alt: false), .escape)
        XCTAssertNil(waitingKey(for: "j", control: true, alt: false))
        XCTAssertNil(waitingKey(for: "r", control: false, alt: true))
        XCTAssertNil(waitingKey(for: "x", control: false, alt: false))
        XCTAssertTrue(WaitingKey.next.acceptsRepeat)
        XCTAssertFalse(WaitingKey.resume.acceptsRepeat)
    }

    func testRowsGroupByPersonAndOrderGroupsByEarliestChase() {
        let snap = backend().snapshot()
        XCTAssertEqual(snap.rows.map(\.id), ["S0", "S2", "P1", "P3"], "Sam's day-2 chase beats Priya's day-1 chase")
        XCTAssertEqual(snap.groups.map(\.person), ["Sam", "Priya"])
        XCTAssertEqual(snap.dueCount, 3)
        XCTAssertEqual(snap.rows[0].daysWaiting, 10)
        XCTAssertEqual(snap.rows[0].chase, .overdue)
        XCTAssertEqual(snap.rows[1].chase, .today)
        XCTAssertEqual(snap.rows[3].chase, .upcoming)
        // Relative wording only: no absolute dates reach the rows.
        XCTAssertEqual(snap.rows[0].waitedLabel, "waiting 10 days")
        XCTAssertEqual(snap.rows[0].chaseLabel, "to chase since \(day.adding(days: -2).weekdayShort)")
        XCTAssertEqual(snap.rows[1].waitedLabel, "waiting 1 day")
        XCTAssertEqual(snap.rows[1].chaseLabel, "chase today")
        XCTAssertEqual(snap.rows[3].chaseLabel, "chase \(day.adding(days: 2).weekdayShort)")
        for row in snap.rows {
            XCTAssertFalse(row.chaseLabel.contains("/") || row.chaseLabel.contains("."), row.chaseLabel)
        }
        XCTAssertEqual(snap.selected, "S0")
    }

    /// The longest pt-BR labels must fit the 90 and 190 pt columns at 11 pt.
    func testLongestPortugueseLabelsFitTheColumns() {
        let font = NSFont(name: "Instrument Sans", size: 11) ?? NSFont.systemFont(ofSize: 11)
        func width(_ text: String) -> CGFloat { (text as NSString).size(withAttributes: [.font: font]).width }
        XCTAssertLessThan(width("cobrança atrasada há 100 dias"), 190)
        XCTAssertLessThan(width("cobrar em 30 set"), 190)
        XCTAssertLessThan(width("100 dias"), 90)
    }

    func testSelectionClampsAndWraps() {
        let mock = backend()
        _ = mock.handle(.prev)
        XCTAssertEqual(mock.snapshot().selected, "S0", "clamped at the first row")
        for _ in 0..<6 { _ = mock.handle(.next) }
        XCTAssertEqual(mock.snapshot().selected, "P3", "clamped at the last row")
    }

    func testPushChaseMovesTheRowAndKeepsTheSelection() {
        let mock = backend()
        _ = mock.handle(.next)
        _ = mock.handle(.next)
        XCTAssertEqual(mock.snapshot().selected, "P1")
        XCTAssertEqual(mock.handle(.push).action, .changed)
        XCTAssertEqual(mock.task("P1")?.chaseOn, day.defaultChaseDate)
        let snap = mock.snapshot()
        XCTAssertEqual(snap.rows.map(\.id), ["S0", "S2", "P3", "P1"])
        XCTAssertEqual(snap.selected, "P1")
        XCTAssertEqual(snap.rows.last?.due, false)
    }

    func testResumeMovesTheSelectionToTheRowThatTookItsPlace() {
        let mock = backend()
        _ = mock.handle(.next)
        _ = mock.handle(.resume)
        XCTAssertEqual(mock.task("S2")?.state, .active)
        XCTAssertEqual(mock.snapshot().rows.map(\.id), ["S0", "P1", "P3"])
        XCTAssertEqual(mock.snapshot().selected, "P1")
    }

    func testResumeOfTheLastRowClearsTheSelection() {
        let mock = MockWaitingBackend(tasks: [.init(id: "A", title: "only", person: "Priya", delegatedOn: day, chaseOn: day)], today: day)
        _ = mock.handle(.resume)
        XCTAssertTrue(mock.snapshot().rows.isEmpty)
        XCTAssertNil(mock.snapshot().selected)
    }

    func testChaseLessRowIsKeptAndCounted() {
        let mock = MockWaitingBackend(tasks: [.init(id: "A", title: "legacy", person: "Priya", delegatedOn: day, chaseOn: nil)], today: day)
        let snap = mock.snapshot()
        XCTAssertEqual(snap.rows.count, 1)
        XCTAssertEqual(snap.rows[0].chase, WaitingChase.none)
        XCTAssertFalse(snap.rows[0].due)
        XCTAssertEqual(snap.selected, "A")
    }

    func testResumeAtTheWipCapRefusesAndKeepsTheRow() {
        let mock = MockWaitingBackend(tasks: [.init(id: "A", title: "started", person: "Priya", delegatedOn: day, chaseOn: day, started: true)], today: day, startedElsewhere: 3, wipCap: 3)
        _ = mock.handle(.resume)
        XCTAssertEqual(mock.snapshot().rows.count, 1)
        XCTAssertEqual(mock.snapshot().error, "Could not resume the task. You already have 3 started and the cap is 3. Finish or drop one first. Press esc for the List: started tasks have a half-filled ring.")
        _ = mock.handle(.next)
        XCTAssertNil(mock.snapshot().error, "any key clears the refusal")
    }

    func testRefusedPushReportsTheError() {
        let mock = backend()
        mock.refuseWritesWith = "disk full"
        _ = mock.handle(.push)
        XCTAssertEqual(mock.snapshot().error, "Could not push the chase. disk full")
        XCTAssertEqual(mock.task("S0")?.chaseOn, day.adding(days: -2))
    }

    // MARK: Screen model (on_waiting_key / handle_waiting / show_waiting)

    func testScreenModelEscapeLeavesAndClearsTheRefusal() {
        let mock = backend()
        mock.refuseWritesWith = "disk full"
        let model = WaitingScreenModel(backend: mock)
        var left = 0
        model.onLeave = { left += 1 }
        model.enter()
        XCTAssertTrue(model.press(key("r")))
        XCTAssertNotNil(model.snapshot.error)
        XCTAssertTrue(model.press(key("escape")))
        XCTAssertEqual(left, 1)
        XCTAssertNil(mock.snapshot().error, "the list never inherits the refusal")
    }

    func testScreenModelEnterNeverReusesAnEarlierRefusal() {
        let mock = backend()
        mock.refuseWritesWith = "disk full"
        _ = mock.handle(.push)
        let model = WaitingScreenModel(backend: mock)
        model.enter()
        XCTAssertNil(model.snapshot.error)
    }

    func testScreenModelRepeatsMovesButNotResumeOrPush() {
        let model = WaitingScreenModel(backend: backend())
        model.enter()
        XCTAssertTrue(model.press(key("j", repeat: true)))
        XCTAssertEqual(model.snapshot.selected, "S2")
        XCTAssertTrue(model.press(key("r", repeat: true)))
        XCTAssertEqual(model.snapshot.rows.count, 4, "a held r does not resume")
        XCTAssertTrue(model.press(key("p", repeat: true)))
        XCTAssertEqual(model.snapshot.rows.map(\.id), ["S0", "S2", "P1", "P3"], "a held p does not push")
    }

    func testScreenModelIgnoresChordsAndUnknownKeys() {
        let model = WaitingScreenModel(backend: backend())
        model.enter()
        XCTAssertFalse(model.press(key("j", control: true)))
        XCTAssertFalse(model.press(TriageWaitingKeystroke(key: "j", keyChar: "j", command: true)))
        XCTAssertFalse(model.press(key("x")))
        XCTAssertFalse(model.press(key("tab")))
    }

    // MARK: Now strip (calm wayfinding)

    func test_waitingHeaderCarriesTheNowStrip() {
        let strip = NowStrip.canned(.current)
        let header = WaitingHeader(total: 3, due: 1, wip: TaskList.Wip(started: 1, cap: 3), nowStrip: strip).header
        XCTAssertEqual(header.nowStrip, strip)
        XCTAssertNil(header.onAdjustWip, "without a host adjust the gauge has no cap menu")
        var deltas: [Int8] = []
        let wired = WaitingHeader(total: 3, due: 1, wip: TaskList.Wip(started: 1, cap: 3), nowStrip: strip,
                                  onAdjustWip: { deltas.append($0) }).header
        wired.onAdjustWip?(1)
        XCTAssertEqual(deltas, [1], "R10: the strip's gauge carries the cap menu on Waiting, as on the List")
        XCTAssertTrue(header.texts.contains("3 delegated · 1 to chase"), "the count stays beside the title")
        XCTAssertTrue(header.texts.contains(strip.lineOne))
        XCTAssertEqual(WaitingScreenModel(backend: backend()).nowStrip, .empty, "the host feeds the strip")
    }

    func test_rowsShowTheSnapshotsChaseWording() {
        let rows = backend().snapshot().rows
        XCTAssertEqual(rows.first { $0.id == "S0" }?.chaseLabel, "to chase since Mon")
        XCTAssertEqual(rows.first { $0.id == "S2" }?.chaseLabel, "chase today")
    }
}

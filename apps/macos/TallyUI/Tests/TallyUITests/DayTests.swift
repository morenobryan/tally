// Day screen: key routing (`day_key_for`), the screen model, and the mock's
// fidelity to the DayViewModel tests in tally-viewmodel/src/view_model.rs.

import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

@MainActor
final class DayKeyRoutingTests: XCTestCase {
    func testNormalModeMapMatchesDayKeyFor() {
        let expected: [String: DayKey] = [
            "a": .acceptAll, "enter": .acceptBlock, "j": .nextTask, "k": .prevTask,
            "down": .nextBlock, "]": .nextBlock, "up": .prevBlock, "[": .prevBlock,
            "t": .cycleKind, "u": .unplanTask, "c": .toggleFlexibility, "h": .holdSelected,
            "n": .newBlock, "d": .deleteBlock, "escape": .escape,
        ]
        for (key, dayKey) in expected {
            XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: false, key: key), dayKey, key)
        }
        XCTAssertNil(DayKeyRouting.dayKey(heldFocused: false, key: "f"))
        XCTAssertNil(DayKeyRouting.dayKey(heldFocused: false, key: "s"))
    }

    func testHeldModeNeverOffersDAsDeferOrKindKeys() {
        XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: true, key: "f"), .resolveDefer)
        XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: true, key: "s"), .resolveSwap)
        XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: true, key: "x"), .resolveDismiss)
        XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: true, key: "j"), .nextHeld)
        XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: true, key: "up"), .prevHeld)
        XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: true, key: "h"), .holdSelected)
        for key in ["d", "t", "u", "c", "a", "n", "enter"] {
            XCTAssertNil(DayKeyRouting.dayKey(heldFocused: true, key: key), key)
        }
    }

    func testRepeatsOnlyForNavigationAndModifiersPass() {
        XCTAssertEqual(DayKeyRouting.route(key: .downArrow, characters: "", modifiers: [], isRepeat: true, heldFocused: false),
                       .run(.nextBlock))
        XCTAssertEqual(DayKeyRouting.route(key: KeyEquivalent("a"), characters: "a", modifiers: [], isRepeat: true, heldFocused: false),
                       .swallow)
        XCTAssertEqual(DayKeyRouting.route(key: KeyEquivalent("1"), characters: "1", modifiers: .command, isRepeat: false, heldFocused: false),
                       .pass)
        XCTAssertEqual(DayKeyRouting.route(key: .return, characters: "\r", modifiers: [], isRepeat: false, heldFocused: false),
                       .run(.acceptBlock))
        XCTAssertEqual(DayKeyRouting.route(key: KeyEquivalent("z"), characters: "z", modifiers: [], isRepeat: false, heldFocused: false),
                       .pass)
    }
}

@MainActor
final class DayMockTests: XCTestCase {
    typealias T = MockDayBackend.Task
    let today = "2026-12-04" // Friday

    private func backend(tasks: [T] = [], held: [MockDayBackend.Held] = []) -> MockDayBackend {
        let backend = MockDayBackend(today: today, nowMin: 600, tasks: tasks, held: held)
        XCTAssertEqual(backend.open(date: today), .success(true))
        return backend
    }

    func testDayItemsCarryPriorityStartedAndTheBlockKind() {
        let backend = MockDayBackend(today: "2026-12-04", nowMin: 600, tasks: [
            .init(id: "a", title: "A", kind: .deep, estimate: 60, started: true, priority: 1),
            .init(id: "b", title: "B", kind: .reactive, estimate: 15),
        ])
        backend.open(date: "2026-12-04")
        let items = backend.snapshot.timeline.blocks.flatMap(\.items) + backend.snapshot.timeline.unplanned
        XCTAssertEqual(items.first { $0.taskId == "a" }?.priority, 1)
        XCTAssertEqual(items.first { $0.taskId == "a" }?.started, true)
        XCTAssertEqual(items.first { $0.taskId == "b" }?.priority, 4)
        XCTAssertEqual(items.first { $0.taskId == "b" }?.started, false)
        let kinds = backend.snapshot.timeline.blocks.map(\.kind)
        XCTAssertEqual(kinds, backend.blocksOn("2026-12-04").map { MockDayBackend.calendarKind($0.kind) })
        XCTAssertGreaterThan(Set(kinds).count, 1, "the Friday template mixes kinds")
        XCTAssertEqual(dayTitleColor(proposed: true), PaperInk.muted)
        XCTAssertEqual(dayTitleColor(proposed: false), PaperInk.text)
    }

    func testOpeningMaterialisesTheWeekdayTemplateOnceAndFollowsToday() {
        let backend = backend()
        let day = backend.snapshot
        XCTAssertTrue(day.followsToday)
        XCTAssertEqual(day.timeline.blocks.map(\.label), [
            "09:00–11:00 · Deep · Committed", "11:00–12:00 · Reactive · Flexible",
            "13:00–15:00 · Deep · Committed", "15:00–17:00 · Admin · Flexible",
        ])
        XCTAssertEqual(day.selectedBlock, day.timeline.blocks.first?.id)
        XCTAssertEqual(backend.open(date: today), .success(false))
        XCTAssertEqual(backend.snapshot.timeline.blocks.count, 4)
    }

    func testOtherDatesPinWeekendsAreEmptyAndPastDatesNeverMaterialise() {
        let backend = backend()
        XCTAssertEqual(backend.open(date: "2026-12-05"), .success(true))
        XCTAssertFalse(backend.snapshot.followsToday)
        XCTAssertTrue(backend.snapshot.timeline.blocks.isEmpty)
        XCTAssertEqual(backend.open(date: "2026-12-03"), .success(false))
        XCTAssertTrue(backend.snapshot.timeline.blocks.isEmpty)
    }

    func testTemplateFailureReportsTheNotice() {
        let backend = MockDayBackend(today: today)
        backend.failTemplate = "disk full"
        XCTAssertEqual(backend.open(date: today),
                       .failure(BackendError(message: "Could not create 2026-12-04's template blocks. disk full")))
    }

    func testAcceptAllMovesEveryProposedTaskIntoItsBlock() {
        let backend = backend(tasks: [T(id: "a", title: "A", kind: .deep, estimate: 60),
                                      T(id: "b", title: "B", kind: .reactive, estimate: 15)])
        let first = backend.snapshot.timeline.blocks[0]
        XCTAssertEqual(first.items.map(\.proposed), [true])
        XCTAssertEqual(backend.handle(.acceptAll), .changed)
        XCTAssertEqual(backend.snapshot.timeline.blocks[0].items.map(\.proposed), [false])
        XCTAssertEqual(backend.snapshot.timeline.blocks[1].items.map(\.taskId), ["b"])
        XCTAssertEqual(backend.snapshot.selectedBlock, first.id, "selection survives the refresh")
    }

    func testAcceptBlockPlansOnlyTheSelectedBlock() {
        let backend = backend(tasks: [T(id: "a", title: "A", kind: .deep, estimate: 60),
                                      T(id: "b", title: "B", kind: .reactive, estimate: 15)])
        backend.handle(.nextBlock)
        XCTAssertEqual(backend.handle(.acceptBlock), .changed)
        XCTAssertEqual(backend.snapshot.timeline.blocks[0].items.map(\.proposed), [true])
        XCTAssertEqual(backend.snapshot.timeline.blocks[1].items.map(\.proposed), [false])
    }

    func testNewBlockTakesTheFirstFreeHourAndSelectsIt() {
        let backend = backend()
        XCTAssertEqual(backend.handle(.newBlock), .changed)
        let day = backend.snapshot
        let created = day.timeline.blocks.first { $0.id == day.selectedBlock }
        XCTAssertEqual(created?.label, "07:00–08:00 · Admin · Flexible")
        backend.handle(.newBlock)
        XCTAssertEqual(backend.snapshot.timeline.blocks.first { $0.id == backend.snapshot.selectedBlock }?.startMin, 480)
    }

    func testNewBlockReportsWhenNoHourIsFree() {
        let backend = MockDayBackend(today: today, blocks: [
            MockDayBackend.Block(id: "all", date: today, start: 420, end: 1260, kind: .deep, flexibility: .flexible),
        ])
        backend.open(date: today)
        XCTAssertNil(backend.handle(.newBlock))
        XCTAssertEqual(backend.snapshot.notice, "No free 60-minute slot left today.")
    }

    func testKindCyclesAndFlexibilityToggles() {
        let backend = backend()
        backend.handle(.cycleKind)
        XCTAssertEqual(backend.snapshot.timeline.blocks[0].label, "09:00–11:00 · Reactive · Committed")
        backend.handle(.toggleFlexibility)
        XCTAssertEqual(backend.snapshot.timeline.blocks[0].label, "09:00–11:00 · Reactive · Flexible")
        backend.handle(.cycleKind)
        backend.handle(.cycleKind)
        XCTAssertEqual(backend.snapshot.timeline.blocks[0].label, "09:00–11:00 · Deep · Flexible")
    }

    func testDeletingEmptyWorksPopulatedIsRefusedAndSelectionTakesTheNextRow() {
        let backend = backend(tasks: [T(id: "a", title: "A", kind: .deep, estimate: 60)])
        backend.handle(.acceptAll)
        XCTAssertNil(backend.handle(.deleteBlock))
        XCTAssertEqual(backend.snapshot.notice, "Could not delete the block. This block has planned tasks. Unplan them, then delete the block.")
        backend.handle(.nextBlock)
        let third = backend.snapshot.timeline.blocks[2].id
        XCTAssertEqual(backend.handle(.deleteBlock), .changed)
        XCTAssertEqual(backend.snapshot.selectedBlock, third, "the middle delete selects the block that took its place")
        backend.handle(.nextBlock)
        backend.handle(.nextBlock)
        let previousLast = backend.snapshot.timeline.blocks[1].id
        backend.handle(.deleteBlock)
        XCTAssertEqual(backend.snapshot.selectedBlock, previousLast)
    }

    func testTaskCursorNavigatesPlannedWorkClampsAndResetsPerBlock() {
        let backend = backend(tasks: [T(id: "a", title: "A", kind: .deep, estimate: 30),
                                      T(id: "b", title: "B", kind: .deep, estimate: 30),
                                      T(id: "c", title: "C", kind: .reactive, estimate: 15)])
        backend.handle(.acceptAll)
        XCTAssertEqual(backend.snapshot.selectedTask, "a", "the refresh puts the cursor on the first planned task")
        backend.handle(.prevTask)
        XCTAssertEqual(backend.snapshot.selectedTask, "a", "clamped at the top")
        backend.handle(.nextTask)
        backend.handle(.nextTask)
        XCTAssertEqual(backend.snapshot.selectedTask, "b", "clamped")
        backend.handle(.nextBlock)
        XCTAssertEqual(backend.snapshot.selectedTask, "c", "restarts on the new block")
        backend.handle(.nextBlock)
        XCTAssertNil(backend.snapshot.selectedTask, "empty block has no cursor")
    }

    func testUnplanMovesTheCursorAndLeavesTheBlock() {
        let backend = backend(tasks: [T(id: "a", title: "A", kind: .deep, estimate: 30),
                                      T(id: "b", title: "B", kind: .deep, estimate: 30)])
        backend.handle(.acceptAll)
        XCTAssertEqual(backend.snapshot.selectedTask, "a")
        XCTAssertEqual(backend.handle(.unplanTask), .changed)
        let block = backend.snapshot.timeline.blocks[0]
        XCTAssertEqual(block.plannedTaskIds, ["b"])
        XCTAssertEqual(backend.snapshot.selectedTask, "b")
        XCTAssertEqual(backend.snapshot.timeline.blocks.count, 4)
    }

    func testPastDatesAreReadOnlyButNavigable() {
        let backend = backend()
        backend.open(date: "2026-12-01")
        for key in [DayKey.acceptAll, .newBlock, .deleteBlock, .cycleKind, .resolveDismiss] {
            XCTAssertNil(backend.handle(key))
            XCTAssertEqual(backend.snapshot.notice, "Past days are read-only. Nothing was changed.")
        }
        XCTAssertNil(backend.handle(.nextBlock))
        XCTAssertNil(backend.snapshot.notice)
        XCTAssertTrue(backend.log.isEmpty)
    }

    func testFailedWriteShowsTheMessageAndChangesNothing() {
        let backend = backend(tasks: [T(id: "a", title: "A", kind: .deep, estimate: 30)])
        backend.failNextWrite = "the vault is locked"
        XCTAssertNil(backend.handle(.acceptAll))
        XCTAssertEqual(backend.snapshot.notice, "Could not accept the plan. the vault is locked")
        XCTAssertEqual(backend.snapshot.timeline.blocks[0].plannedTaskIds, [])
    }

    func testEscapeLeaves() {
        XCTAssertEqual(backend().handle(.escape), .leave)
    }

    // MARK: Held lane

    private func heldBackend() -> MockDayBackend {
        backend(
            tasks: [T(id: "p1", title: "Planned 1", kind: .reactive, estimate: 30),
                    T(id: "p2", title: "Planned 2", kind: .reactive, estimate: 15),
                    T(id: "h", title: "Urgent", kind: .reactive, estimate: 40),
                    T(id: "big", title: "Too big", kind: .deep, estimate: 600),
                    T(id: "free", title: "Fits", kind: .admin, estimate: 10)],
            held: [MockDayBackend.Held(id: "H1", taskId: "h", action: .swap),
                   MockDayBackend.Held(id: "H2", taskId: "big", action: .defer),
                   MockDayBackend.Held(id: "H3", taskId: "free", action: .swap)]
        )
    }

    func testHeldCostReportsNoFitFreeFitAndDisplacement() {
        let backend = heldBackend()
        // Fill the reactive block (11–12) completely.
        backend.handle(.acceptAll)
        let rows = backend.snapshot.held
        XCTAssertEqual(backend.snapshot.heldCount, 3)
        XCTAssertEqual(rows.map(\.actionLabel), ["swap", "defer", "swap"])
        XCTAssertEqual(rows[1].cost, .noFit)
        XCTAssertEqual(rows[1].detailLabel, "no swap fits — defer")
        XCTAssertEqual(rows[2].cost, .fitsFree)
        XCTAssertEqual(rows[2].detailLabel, "fits without displacing")
        if case .displaces = rows[0].cost {} else { XCTFail("expected displacement, got \(rows[0].cost)") }
    }

    func testHeldPanelOpensSelectsMovesAndCloses() {
        let backend = heldBackend()
        backend.handle(.holdSelected)
        XCTAssertTrue(backend.snapshot.heldFocused)
        XCTAssertEqual(backend.snapshot.selectedHeld, "H1")
        backend.handle(.nextHeld)
        backend.handle(.nextHeld)
        backend.handle(.nextHeld)
        XCTAssertEqual(backend.snapshot.selectedHeld, "H3", "clamped")
        backend.handle(.prevHeld)
        XCTAssertEqual(backend.snapshot.selectedHeld, "H2")
        backend.handle(.holdSelected)
        XCTAssertFalse(backend.snapshot.heldFocused)
    }

    func testKindFlexibilityAndUnplanDoNothingWhileHeldOwnsKeys() {
        let backend = heldBackend()
        backend.handle(.acceptAll)
        backend.handle(.holdSelected)
        let before = backend.snapshot.timeline
        XCTAssertNil(backend.handle(.cycleKind))
        XCTAssertNil(backend.handle(.toggleFlexibility))
        XCTAssertNil(backend.handle(.unplanTask))
        XCTAssertEqual(backend.snapshot.timeline, before)
    }

    func testSwapPreviewsThenConfirmsAndEscapeUnwindsInOrder() {
        let backend = heldBackend()
        backend.handle(.acceptAll)
        backend.handle(.holdSelected)
        XCTAssertNil(backend.handle(.resolveSwap))
        let preview = try! XCTUnwrap(backend.snapshot.heldPreview)
        XCTAssertEqual(preview.heldId, "H1")
        XCTAssertGreaterThan(preview.freedMin, 0)
        XCTAssertFalse(preview.rows.isEmpty)
        // Escape cancels the preview, then closes the panel, then leaves.
        XCTAssertNil(backend.handle(.escape))
        XCTAssertNil(backend.snapshot.heldPreview)
        XCTAssertTrue(backend.snapshot.heldFocused)
        backend.handle(.resolveSwap)
        XCTAssertEqual(backend.handle(.resolveSwap), .changed)
        XCTAssertEqual(backend.snapshot.held.map(\.id), ["H2", "H3"])
        XCTAssertTrue(backend.snapshot.timeline.blocks.flatMap(\.items).contains { $0.taskId == "h" && !$0.proposed })
        XCTAssertNil(backend.handle(.escape))
        XCTAssertFalse(backend.snapshot.heldFocused)
        XCTAssertEqual(backend.handle(.escape), .leave)
    }

    func testMovingTheHeldSelectionClosesThePreview() {
        let backend = heldBackend()
        backend.handle(.acceptAll)
        backend.handle(.holdSelected)
        backend.handle(.resolveSwap)
        backend.handle(.nextHeld)
        XCTAssertNil(backend.snapshot.heldPreview)
    }

    func testSwapWithNoFitSuggestsDefer() {
        let backend = heldBackend()
        backend.handle(.holdSelected)
        backend.handle(.nextHeld)
        XCTAssertNil(backend.handle(.resolveSwap))
        XCTAssertEqual(backend.snapshot.notice, "No swap fits today. Defer instead.")
    }

    func testDeferWithNoFitLeavesTheTaskUnplannedWithANotice() {
        let backend = heldBackend()
        backend.handle(.holdSelected)
        backend.handle(.nextHeld)
        XCTAssertEqual(backend.handle(.resolveDefer), .changed)
        XCTAssertEqual(backend.snapshot.notice, "No compatible block today or tomorrow. Left unplanned.")
        XCTAssertEqual(backend.snapshot.held.map(\.id), ["H1", "H3"])
        XCTAssertTrue(backend.snapshot.timeline.unplanned.contains { $0.taskId == "big" })
    }

    func testDismissChangesNoPlan() {
        let backend = heldBackend()
        backend.handle(.holdSelected)
        let before = backend.snapshot.timeline.blocks.map(\.plannedTaskIds)
        XCTAssertEqual(backend.handle(.resolveDismiss), .changed)
        XCTAssertEqual(backend.snapshot.held.map(\.id), ["H2", "H3"])
        XCTAssertEqual(backend.snapshot.selectedHeld, "H2")
        XCTAssertEqual(backend.snapshot.timeline.blocks.map(\.plannedTaskIds), before)
    }

    func testAFailedResolutionKeepsTheItemAndSelection() {
        let backend = heldBackend()
        backend.handle(.acceptAll)
        backend.handle(.holdSelected)
        backend.handle(.resolveSwap)
        backend.failNextWrite = "write failed"
        XCTAssertNil(backend.handle(.resolveSwap))
        XCTAssertEqual(backend.snapshot.notice, "Could not resolve the held item. write failed")
        XCTAssertEqual(backend.snapshot.selectedHeld, "H1")
        XCTAssertEqual(backend.snapshot.held.count, 3)
        XCTAssertNil(backend.snapshot.heldPreview)
    }

    func testHeldPanelCanOpenEmpty() {
        let backend = backend()
        backend.handle(.holdSelected)
        XCTAssertTrue(backend.snapshot.heldFocused)
        XCTAssertNil(backend.snapshot.selectedHeld)
        XCTAssertNil(backend.handle(.escape))
        XCTAssertEqual(backend.handle(.escape), .leave)
    }
}

@MainActor
final class DayScreenModelTests: XCTestCase {
    func testPressRoutesThroughTheBackendAndLeaveCallsTheShell() {
        let backend = DayGallery.fixture()
        var left = false
        let model = DayScreenModel(backend: backend, onLeave: { left = true })
        XCTAssertTrue(model.press(key: KeyEquivalent("h"), characters: "h", modifiers: [], isRepeat: false))
        XCTAssertTrue(model.snapshot.heldFocused)
        XCTAssertFalse(model.press(key: KeyEquivalent("1"), characters: "1", modifiers: .command, isRepeat: false))
        _ = model.press(key: .escape, characters: "\u{1b}", modifiers: [], isRepeat: false)
        XCTAssertFalse(left)
        _ = model.press(key: .escape, characters: "\u{1b}", modifiers: [], isRepeat: false)
        XCTAssertTrue(left)
    }

    func testTodayKeyIsSwallowedWhileASwapPreviewIsOpen() {
        typealias T = MockDayBackend.Task
        let backend = MockDayBackend(
            today: "2026-12-04", nowMin: 600,
            tasks: [T(id: "p1", title: "Planned 1", kind: .reactive, estimate: 30),
                    T(id: "h", title: "Urgent", kind: .reactive, estimate: 40)],
            held: [MockDayBackend.Held(id: "H1", taskId: "h", action: .swap)])
        _ = backend.open(date: "2026-12-04")
        backend.handle(.acceptAll)
        let model = DayScreenModel(backend: backend, onLeave: {})
        XCTAssertTrue(model.press(key: KeyEquivalent("h"), characters: "h", modifiers: [], isRepeat: false))
        XCTAssertTrue(model.press(key: KeyEquivalent("s"), characters: "s", modifiers: [], isRepeat: false))
        XCTAssertNotNil(model.snapshot.heldPreview, "the swap preview is open")
        XCTAssertTrue(model.press(key: KeyEquivalent("g"), characters: "g", modifiers: [], isRepeat: false),
                      "g is consumed, like the arrows, while a preview is open")
        XCTAssertNotNil(model.snapshot.heldPreview, "g must not discard the open preview")
    }

    func testAppNoticeWinsAndAKeyClearsIt() {
        let backend = DayGallery.fixture()
        let model = DayScreenModel(backend: backend)
        backend.setNotice("view notice")
        model.reload()
        model.appNotice = "Undid: complete"
        XCTAssertEqual(model.bannerText, "Undid: complete")
        model.send(.nextBlock)
        XCTAssertNil(model.appNotice)
        XCTAssertNil(model.bannerText)
    }

    func test_dayAcceptAll_postsInfoNotice() {
        let backend = MockDayBackend(today: "2026-12-04", nowMin: 600, tasks: [
            .init(id: "a", title: "A", kind: .deep, estimate: 60),
            .init(id: "b", title: "B", kind: .reactive, estimate: 15),
        ])
        backend.open(date: "2026-12-04")
        let model = DayScreenModel(backend: backend)
        let proposed = model.snapshot.timeline.blocks.flatMap(\.items).filter(\.proposed).count
        XCTAssertEqual(proposed, 2)
        model.send(.acceptAll)
        XCTAssertEqual(model.notice, Notice("Accepted 2 tasks · ⌘Z", style: .info))
        model.send(.nextBlock)
        XCTAssertNil(model.notice, "the next key drops the confirmation")
    }

    func testAcceptedCountUsesTheSingularForOne() {
        let backend = MockDayBackend(today: "2026-12-04", nowMin: 600, tasks: [
            .init(id: "a", title: "A", kind: .deep, estimate: 60),
        ])
        backend.open(date: "2026-12-04")
        let model = DayScreenModel(backend: backend)
        model.send(.acceptAll)
        XCTAssertEqual(model.notice, Notice("Accepted 1 task · ⌘Z", style: .info))
    }

    func testAcceptWithNothingProposedStaysQuiet() {
        let backend = MockDayBackend(today: "2026-12-04", nowMin: 600)
        backend.open(date: "2026-12-04")
        let model = DayScreenModel(backend: backend)
        model.send(.acceptAll)
        XCTAssertNil(model.notice)
    }

    func test_undoFeedback_isInfoNotError() {
        let model = DayScreenModel(backend: DayGallery.fixture())
        model.appNoticeStyle = .info
        model.appNotice = "Undid: accept plan"
        XCTAssertEqual(model.notice, Notice("Undid: accept plan", style: .info))
        model.appNotice = "Redid: accept plan"
        XCTAssertEqual(model.notice?.style, .info)
        model.appNoticeStyle = .error
        model.appNotice = "Could not back up: disk full. Check the folder and try again."
        XCTAssertEqual(model.notice?.style, .error)
    }

    func testViewRefusalsAreErrorsAndATimedOutInfoNoticeHides() {
        let backend = DayGallery.fixture()
        let model = DayScreenModel(backend: backend)
        backend.setNotice("No swap fits today. Defer instead.")
        model.reload()
        XCTAssertEqual(model.notice, Notice("No swap fits today. Defer instead.", style: .error))
        backend.setNotice(nil)
        model.reload()
        model.appNotice = "Undid: accept plan"
        model.dismissNotice()
        XCTAssertNil(model.notice)
        model.appNotice = nil
        model.appNotice = "Undid: accept plan"
        XCTAssertNotNil(model.notice, "a later identical notice shows again")
    }

    func testTwoIdenticalUndoNoticesThreeSecondsApartBothShow() {
        let model = DayScreenModel(backend: DayGallery.fixture())
        // The shell drops its notice when told one timed out.
        model.onDismissAppNotice = { model.appNotice = nil }
        model.appNotice = "Undid: accept plan"
        XCTAssertNotNil(model.notice)
        model.dismissNotice()  // the 3 s timer
        XCTAssertNil(model.notice)
        model.appNotice = "Undid: accept plan"
        XCTAssertNotNil(model.notice, "the second identical undo shows")
    }

    func testGalleryScenariosBuild() {
        XCTAssertTrue(DayGallery.fixture(scenario: "held").snapshot.heldFocused)
        XCTAssertNotNil(DayGallery.fixture(scenario: "preview").snapshot.heldPreview)
        XCTAssertTrue(DayGallery.fixture(scenario: "empty").snapshot.timeline.blocks.isEmpty)
        XCTAssertEqual(DayGallery.fixture(scenario: "past").snapshot.notice, "Past days are read-only. Nothing was changed.")
        XCTAssertFalse(DayGallery.fixture(scenario: "pinned").snapshot.followsToday)
    }
}

@MainActor
final class DayIntegrationShapeTests: XCTestCase {
    func testRowsDragTheSharedTaskPayload() {
        let payload = dayDragPayload("01ABC", title: "Write **report**")
        XCTAssertEqual(payload, TaskList.DraggedTask(id: "01ABC", title: "Write **report**"))
    }

    func testAChangedKeyCallsOnChangedAndLeaveCallsOnLeave() {
        let model = DayScreenModel(backend: DayGallery.fixture(scenario: "full"))
        var changed = 0
        var left = 0
        model.onChanged = { changed += 1 }
        model.onLeave = { left += 1 }
        model.send(.acceptAll)
        XCTAssertEqual(changed, 1)
        model.send(.escape)
        XCTAssertEqual(left, 1)
    }

    func testThePreviewCarriesItsLabels() {
        let preview = DayGallery.fixture(scenario: "preview").snapshot.heldPreview
        XCTAssertEqual(preview?.targetLabel.isEmpty, false)
        XCTAssertEqual(preview?.costLabel.isEmpty, false)
    }
}

// MARK: - Week strip

@MainActor
final class DayWeekStripTests: XCTestCase {
    func testArrowsMoveDaysAndOptionArrowsMoveWeeks() {
        for held in [false, true] {
            XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: held, key: "left"), .prevDay)
            XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: held, key: "right"), .nextDay)
            XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: held, key: "alt-left"), .prevWeek)
            XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: held, key: "alt-right"), .nextWeek)
        }
        XCTAssertEqual(DayKeyRouting.route(key: .leftArrow, characters: "", modifiers: [], isRepeat: false, heldFocused: false),
                       .run(.prevDay))
        XCTAssertEqual(DayKeyRouting.route(key: .rightArrow, characters: "", modifiers: [], isRepeat: true, heldFocused: false),
                       .swallow, "a held arrow must not open (and template) a run of days")
        XCTAssertEqual(DayKeyRouting.route(key: .leftArrow, characters: "", modifiers: [], isRepeat: true, heldFocused: true),
                       .swallow)
        XCTAssertEqual(DayKeyRouting.route(key: .leftArrow, characters: "", modifiers: .option, isRepeat: false, heldFocused: false),
                       .run(.prevWeek))
        XCTAssertEqual(DayKeyRouting.route(key: .rightArrow, characters: "", modifiers: .option, isRepeat: false, heldFocused: true),
                       .run(.nextWeek))
        XCTAssertEqual(DayKeyRouting.route(key: .rightArrow, characters: "", modifiers: .option, isRepeat: true, heldFocused: false),
                       .swallow, "a held week jump fires once")
        XCTAssertEqual(DayKeyRouting.route(key: .leftArrow, characters: "", modifiers: .command, isRepeat: false, heldFocused: false),
                       .pass)
        XCTAssertEqual(DayKeyRouting.route(key: .leftArrow, characters: "", modifiers: [.option, .command], isRepeat: false, heldFocused: false),
                       .pass)
        XCTAssertEqual(DayKeyRouting.route(key: KeyEquivalent("a"), characters: "a", modifiers: .option, isRepeat: false, heldFocused: false),
                       .pass, "other ⌥ chords still belong to the system")
        XCTAssertEqual(DayKeyRouting.route(key: .return, characters: "\r", modifiers: [], isRepeat: false, heldFocused: false),
                       .run(.acceptBlock), "↵ keeps accepting the block")
        for key in [DayKey.prevDay, .nextDay, .prevWeek, .nextWeek] {
            XCTAssertFalse(key.acceptsRepeat, "\(key)")
        }
    }

    func testTheStripTooltipReadsInHoursLikeTheTotals() {
        let en = Locale(identifier: "en_US")
        XCTAssertEqual(WeekStripView.hoursLabelForTesting(240, locale: en), "4 h")
        XCTAssertEqual(WeekStripView.hoursLabelForTesting(150, locale: en), "2.5 h")
        XCTAssertEqual(WeekStripView.hoursLabelForTesting(150, locale: Locale(identifier: "pt_BR")), "2,5 h")
    }

    func testTheGalleryWeekHasSevenCellsWithTodayAndShownApart() {
        let backend = DayGallery.fixture()
        var week = backend.snapshot.week
        XCTAssertEqual(week.days.map(\.weekdayLabel), ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"])
        XCTAssertEqual(week.days.map(\.dayLabel), ["30", "1 Dec", "2", "3", "4", "5", "6"],
                       "the first of a month names its month")
        XCTAssertEqual(week.days.filter(\.isToday).map(\.date), ["2026-12-04"])
        XCTAssertEqual(week.days.filter(\.isShown).map(\.date), ["2026-12-04"])
        XCTAssertEqual(week.totalsLabel, "Week: 15 h committed · 11 h flexible")

        backend.open(date: "2026-12-03")
        week = backend.snapshot.week
        XCTAssertEqual(week.days.filter(\.isToday).map(\.date), ["2026-12-04"])
        XCTAssertEqual(week.days.filter(\.isShown).map(\.date), ["2026-12-03"])
    }

    func testDayAndWeekKeysOpenTheNeighbourAtOnce() {
        let backend = DayGallery.fixture()
        let model = DayScreenModel(backend: backend)
        XCTAssertNil(model.send(.nextDay))
        XCTAssertEqual(model.snapshot.date, "2026-12-05")
        XCTAssertFalse(model.snapshot.followsToday)
        XCTAssertEqual(model.snapshot.week.days.filter(\.isShown).map(\.date), ["2026-12-05"])
        // Sat → Sun, then Sun → Mon crosses into the next week.
        model.send(.nextDay)
        model.send(.nextDay)
        XCTAssertEqual(model.snapshot.date, "2026-12-07")
        XCTAssertEqual(model.snapshot.week.days.first?.date, "2026-12-07")
        XCTAssertEqual(model.snapshot.week.days.first?.isShown, true)
        model.send(.prevWeek)
        XCTAssertEqual(model.snapshot.date, "2026-11-30")
        model.send(.nextWeek)
        XCTAssertEqual(model.snapshot.date, "2026-12-07")
        // Back on today, the view follows the clock again.
        model.send(.prevWeek)
        model.send(.nextWeek)
        model.send(.prevDay)
        model.send(.prevDay)
        model.send(.prevDay)
        XCTAssertEqual(model.snapshot.date, "2026-12-04")
        XCTAssertTrue(model.snapshot.followsToday)
    }

    func testHeaderDateDropsTheYearOnlyInTheCurrentYear() {
        let backend = DayGallery.fixture()
        XCTAssertEqual(backend.snapshot.dateLabel, "Friday, December 4")
        backend.open(date: "2027-01-04")
        XCTAssertEqual(backend.snapshot.dateLabel, "Monday, January 4, 2027")
    }

    func testDayHopsWaitWhileASwapPreviewIsOpen() {
        let backend = DayGallery.fixture(scenario: "preview")
        XCTAssertNotNil(backend.snapshot.heldPreview)
        for key in [DayKey.nextDay, .prevDay, .nextWeek, .prevWeek] {
            XCTAssertNil(backend.handle(key))
            XCTAssertEqual(backend.snapshot.date, "2026-12-04", "\(key)")
            XCTAssertNotNil(backend.snapshot.heldPreview, "\(key) kept the preview")
        }
        backend.handle(.escape)
        backend.handle(.nextDay)
        XCTAssertEqual(backend.snapshot.date, "2026-12-05")
    }

    func testClickingACellOpensThatDay() {
        let model = DayScreenModel(backend: DayGallery.fixture())
        model.appNotice = "Undid: complete"
        model.openDay("2026-12-02")
        XCTAssertEqual(model.snapshot.date, "2026-12-02")
        XCTAssertNil(model.appNotice)
        XCTAssertEqual(model.snapshot.week.days.filter(\.isShown).map(\.date), ["2026-12-02"])
    }

    func testClickFailureSurfacesTheTemplateNotice() {
        let backend = DayGallery.fixture()
        backend.failTemplate = "disk full"
        let model = DayScreenModel(backend: backend)
        model.openDay("2026-12-08")
        XCTAssertEqual(model.snapshot.notice, "Could not create 2026-12-08's template blocks. disk full")
    }

    func testTodayAndShownNeverShareACue() {
        let plain = StripDay(date: "2026-12-01", weekdayLabel: "Tue", dayLabel: "1", committedMin: 0, capacityMin: 0, openCount: 0, isToday: false, isShown: false)
        var today = plain
        today.isToday = true
        var shown = plain
        shown.isShown = true
        var both = today
        both.isShown = true

        XCTAssertFalse(StripCellLook(plain).showsTodayCaption)
        XCTAssertFalse(StripCellLook(plain).fillsSelection)
        XCTAssertEqual(StripCellLook(plain).barFraction, 0)
        XCTAssertTrue(StripCellLook(today).showsTodayCaption)
        XCTAssertFalse(StripCellLook(today).fillsSelection, "today alone is not the selection")
        XCTAssertTrue(StripCellLook(shown).fillsSelection)
        XCTAssertFalse(StripCellLook(shown).showsTodayCaption, "the shown day alone is not today")
        XCTAssertTrue(StripCellLook(both).showsTodayCaption && StripCellLook(both).fillsSelection)
    }

    func testTheDueTextUsesThePluralHelper() {
        func day(_ n: Int) -> StripDay {
            StripDay(date: "2026-12-01", weekdayLabel: "Tue", dayLabel: "1", committedMin: 0, capacityMin: 0, openCount: n, isToday: false, isShown: false)
        }
        let saved = Localization.pluralizer
        defer { Localization.pluralizer = saved }
        Localization.pluralizer = { count, _, _ in count <= 1 ? "\(count) vence" : "\(count) vencem" }
        XCTAssertEqual(StripCellLook(day(1)).dueText, "1 vence")
        XCTAssertEqual(StripCellLook(day(2)).dueText, "2 vencem")
        XCTAssertEqual(StripCellLook(day(0)).dueText, "")
    }

    func testTheCommittedBarIsTheRatioToCapacityAndEmptyWithoutBlocks() {
        func look(_ committed: Int, _ capacity: Int) -> StripCellLook {
            StripCellLook(StripDay(date: "d", weekdayLabel: "", dayLabel: "", committedMin: committed, capacityMin: capacity,
                                   openCount: 0, isToday: false, isShown: false))
        }
        XCTAssertEqual(look(240, 420).barFraction, 240.0 / 420.0, accuracy: 0.0001)
        XCTAssertEqual(look(0, 300).barFraction, 0)
        XCTAssertEqual(look(300, 300).barFraction, 1)
        XCTAssertEqual(look(0, 0).barFraction, 0, "no blocks: nothing to divide by")
    }
}

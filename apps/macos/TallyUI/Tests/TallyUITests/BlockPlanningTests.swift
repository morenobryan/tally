import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

/// Planning tasks into Day blocks: the block picker (`b` in the list and
/// triage), the list row's block label, and drops on the Day screen.
@MainActor
final class BlockPlanningTests: XCTestCase {
    /// A service with two days of blocks and the core's fit rules in small.
    final class Service: BlockPlanService {
        let today = DetailsDate(year: 2026, month: 12, day: 7)
        var planned: [String: String] = [:]
        var calls: [String] = []
        var refuseNext: String?

        func blockChoices(taskID: String, date: DetailsDate) -> BlockChoiceDay {
            let blocks: [BlockChoice]
            if date == today {
                blocks = [
                    choice("deep", 540, 660, .deep, taskID),
                    choice("full", 660, 690, .deep, taskID, state: .full),
                    choice("admin", 780, 840, .admin, taskID, state: .wrongKind),
                ]
            } else if date == today.adding(days: 1) {
                blocks = [choice("tomorrow", 600, 720, .deep, taskID)]
            } else {
                blocks = []
            }
            let current = planned[taskID].map { "Today \($0)" }
            return BlockChoiceDay(date: date, dateLabel: date.description, isPast: date < today,
                                  blocks: blocks, currentLabel: current)
        }

        private func choice(_ id: String, _ start: Int, _ end: Int, _ kind: CalendarBlockKind, _ task: String,
                            state: BlockChoiceState = .open) -> BlockChoice {
            BlockChoice(id: id, startMin: start, endMin: end, kind: kind, capacityMin: end - start,
                        state: planned[task] == id ? .current : state, title: id, detail: "\(state)")
        }

        func planTask(_ taskID: String, into blockID: String) -> String? {
            calls.append("plan \(taskID) \(blockID)")
            if let refusal = refuseNext {
                refuseNext = nil
                return refusal
            }
            planned[taskID] = blockID
            return nil
        }

        func unplanTask(_ taskID: String) -> String? {
            calls.append("unplan \(taskID)")
            planned[taskID] = nil
            return nil
        }
    }

    // MARK: Picker

    func testThePickerStartsOnTheFirstOpenBlockAndWalksRowsAndDays() {
        let service = Service()
        let picker = BlockPickerModel(taskID: "t", service: service)
        XCTAssertEqual(picker.entries.count, 3, "an unplanned task gets no Not planned row")
        XCTAssertEqual(picker.cursor, 0)
        XCTAssertFalse(picker.canGoBack, "never before today")
        picker.shiftDay(-1)
        XCTAssertEqual(picker.day.date, service.today)
        picker.move(5)
        XCTAssertEqual(picker.cursor, 2, "clamped")
        picker.shiftDay(1)
        XCTAssertEqual(picker.day.date, service.today.adding(days: 1))
        XCTAssertEqual(picker.cursor, 0)
        XCTAssertTrue(picker.canGoBack)
        picker.shiftDay(1)
        picker.submit()
        XCTAssertNil(picker.error, "a day without blocks says so once, above the rows")
        XCTAssertTrue(service.calls.isEmpty)
    }

    func testChoosingAnOpenBlockPlansAndARefusedOneSaysWhy() {
        let service = Service()
        let picker = BlockPickerModel(taskID: "t", service: service)
        var done = 0
        picker.onDone = { done += 1 }
        picker.move(1)
        picker.submit()
        XCTAssertEqual(picker.error?.hasPrefix("That block has no room"), true, "a full block is not planned into")
        XCTAssertTrue(service.calls.isEmpty)
        service.refuseNext = "No room."
        picker.move(-1)
        picker.submit()
        XCTAssertEqual(picker.error, "No room.", "a core refusal keeps it open")
        XCTAssertEqual(done, 0)
        picker.submit()
        XCTAssertEqual(service.planned["t"], "deep")
        XCTAssertEqual(done, 1)
    }

    func testAPlannedTaskStartsOnItsBlockAndCanBeUnplanned() {
        let service = Service()
        service.planned["t"] = "deep"
        let picker = BlockPickerModel(taskID: "t", service: service)
        var done = 0
        var cancelled = 0
        picker.onDone = { done += 1 }
        picker.onCancel = { cancelled += 1 }
        XCTAssertEqual(picker.entries.last, .unplan)
        XCTAssertEqual(picker.day.currentLabel, "Today deep")
        picker.submit()
        XCTAssertEqual(cancelled, 1, "its own block is no change")
        picker.choose(.unplan)
        XCTAssertNil(service.planned["t"])
        XCTAssertEqual(done, 1)
    }

    // MARK: List

    func testBOpensThePickerForTheSelectedRowAndPlanningReloads() {
        let backend = MockListBackend(taskCount: 0)
        let task = backend.addTask("write the brief")
        backend.reload()
        let model = TaskListScreenModel(backend: backend)
        var intents: [TaskListIntent] = []
        model.onIntent = { intents.append($0) }
        model.select(task)
        XCTAssertEqual(ListKeyRouting.routeList(ListKeyEvent(.other, characters: "b"), pickerOpen: false), .blockPicker)
        XCTAssertFalse(model.handleListKey(ListKeyEvent(.other, characters: "b")), "no service, no picker")
        let service = Service()
        model.blockService = service
        XCTAssertTrue(model.handleListKey(ListKeyEvent(.other, characters: "b")))
        let picker = try! XCTUnwrap(model.blockPicker)
        XCTAssertEqual(picker.taskID, task)
        XCTAssertTrue(model.editingText, "undo stands aside while it is open")
        XCTAssertFalse(model.handleListKey(ListKeyEvent(.other, characters: "x")), "keys go to the picker")
        picker.submit()
        XCTAssertNil(model.blockPicker)
        XCTAssertEqual(service.planned[task], "deep")
        XCTAssertTrue(intents.contains(.dataChanged))
        model.openBlockPicker(for: task)
        model.closeBlockPicker()
        XCTAssertNil(model.blockPicker)
        XCTAssertEqual(model.focus, .list)
    }

    func testAPlannedRowLeadsItsMetaWithTheBlock() {
        var row = TaskList.Row(id: "r", title: "t", titleSpans: [], meta: "Work", priority: "P2")
        XCTAssertEqual(TaskRowCell.metaText(row), "Work")
        row.blockLabel = "Today 09:00"
        row.blockKind = .deep
        XCTAssertEqual(TaskRowCell.metaText(row), "● Today 09:00 · Work")
        XCTAssertTrue(TaskRowCell.hasMetaLine(TaskList.Row(id: "r", title: "t", titleSpans: [], meta: "",
                                                           priority: "P2", blockLabel: "Fri 14:00")))
    }

    // MARK: Triage

    func testTriageBPlansTheCardsTaskAndTheQueueMovesOn() {
        let day = TriageWaitingDay(2026, 12, 7)
        let mock = MockTriageBackend(tasks: [.init(id: "A", title: "a", createdAt: 1)], today: day)
        let model = TriageScreenModel(backend: mock)
        model.enter()
        XCTAssertFalse(model.press(TriageWaitingKeystroke(key: "b", keyChar: "b")), "no block service")
        let service = Service()
        model.blockService = service
        XCTAssertTrue(model.press(TriageWaitingKeystroke(key: "b", keyChar: "b")))
        let picker = try! XCTUnwrap(model.blockPicker)
        XCTAssertEqual(picker.taskID, "A")
        picker.submit()
        XCTAssertNil(model.blockPicker)
        XCTAssertEqual(service.planned["A"], "deep")
        XCTAssertEqual(model.displayedNotice()?.text, "Planned · ⌘Z")
    }

    // MARK: Day drops

    func testDroppingATaskOnABlockPlansItAndOnTheLaneUnplansIt() {
        let today = "2026-12-04"
        let backend = MockDayBackend(today: today)
        backend.blocks = [
            .init(id: "deep", date: today, start: 1200, end: 1260, kind: .deep, flexibility: .committed),
            .init(id: "admin", date: today, start: 1290, end: 1320, kind: .admin, flexibility: .committed),
        ]
        backend.tasks = [.init(id: "write", title: "write", kind: .deep, estimate: 45)]
        backend.held = []
        _ = backend.open(date: today)
        let model = DayScreenModel(backend: backend)
        var changed = 0
        model.onChanged = { changed += 1 }
        XCTAssertEqual(model.snapshot.timeline.unplanned.map(\.taskId), ["write"], "a suggested task is in the lane")
        XCTAssertTrue(model.snapshot.timeline.unplanned[0].explanation.hasPrefix("Suggested for 20:00"))

        XCTAssertFalse(model.dropTask("write", on: "admin"), "another kind is refused")
        XCTAssertNotNil(model.notice)
        XCTAssertTrue(model.dropTask("write", on: "deep"))
        XCTAssertEqual(backend.tasks.first?.blockId, "deep")
        XCTAssertTrue(model.snapshot.timeline.unplanned.isEmpty)
        XCTAssertEqual(model.notice?.text, "Planned · ⌘Z")
        XCTAssertFalse(model.dropTask("write", on: "deep"), "already there")

        XCTAssertTrue(model.dropTaskOnUnplanned("write"))
        XCTAssertNil(backend.tasks.first?.blockId)
        XCTAssertFalse(model.dropTaskOnUnplanned("write"), "an unplanned task stays put")
        XCTAssertEqual(changed, 2)
    }
}

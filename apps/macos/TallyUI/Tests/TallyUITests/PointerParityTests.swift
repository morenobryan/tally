// Mouse parity: clickable key labels send the keys they show, and clicks on
// Day and Waiting rows walk the keyboard cursor there before acting.

import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

@MainActor
final class KeyLabelTests: XCTestCase {
    func testPlainAndNamedKeys() {
        XCTAssertEqual(KeyLabel.stroke("j"), KeyStroke(key: "j"))
        XCTAssertEqual(KeyLabel.stroke("↵"), KeyStroke(key: "enter"))
        XCTAssertEqual(KeyLabel.stroke("esc"), KeyStroke(key: "escape"))
        XCTAssertEqual(KeyLabel.stroke("tab"), KeyStroke(key: "tab"))
        XCTAssertEqual(KeyLabel.stroke("space"), KeyStroke(key: "space"))
        XCTAssertEqual(KeyLabel.stroke("−"), KeyStroke(key: "-"))
        XCTAssertEqual(KeyLabel.stroke("?"), KeyStroke(key: "?"))
    }

    func testModifiers() {
        XCTAssertEqual(KeyLabel.stroke("⇧T"), KeyStroke(key: "t", shift: true))
        XCTAssertEqual(KeyLabel.stroke("⇧p"), KeyStroke(key: "p", shift: true))
        XCTAssertEqual(KeyLabel.stroke("⌘K"), KeyStroke(key: "k", command: true), "a menu's ⌘K is not ⇧⌘K")
        XCTAssertEqual(KeyLabel.stroke("⇧⌥↑"), KeyStroke(key: "up", option: true, shift: true))
        XCTAssertEqual(KeyLabel.stroke("⌃⇧Tab"), KeyStroke(key: "tab", shift: true, control: true))
        XCTAssertNil(KeyLabel.stroke("⌥Space"), "the global hotkey never reaches a window")
        XCTAssertNil(KeyLabel.stroke("filter"), "words are not keys")
    }

    func testSegmentsSplitAlternativesRangesAndArrowPairs() {
        XCTAssertEqual(KeyLabel.strokes("j / ↓").map(\.key), ["j", "down"])
        XCTAssertEqual(KeyLabel.strokes("1–4").map(\.key), ["1", "2", "3", "4"])
        XCTAssertEqual(KeyLabel.strokes("↑↓").map(\.key), ["up", "down"])
        XCTAssertEqual(KeyLabel.strokes("← →").map(\.key), ["left", "right"])
        XCTAssertEqual(KeyLabel.segments("t / ⇧T").count, 3)
    }

    func testEveryFooterHintKeyIsClickable() {
        let row = TaskList.Row(id: "a", title: "a", titleSpans: [], meta: "", priority: "P2")
        var hints = FooterHints.list(selected: row) + FooterHints.list(selected: nil)
        hints += FooterHints.triage(hasTask: true, pickerOpen: false) + FooterHints.triage(hasTask: false, pickerOpen: true)
        hints += FooterHints.waiting(hasRows: true) + FooterHints.focus(hasProject: true, pickerOpen: false)
        hints += FooterHints.day(DaySnapshot())
        for hint in hints where !hint.keyPart.isEmpty {
            XCTAssertFalse(KeyLabel.strokes(hint.keyPart).isEmpty, hint.text)
        }
    }

    func testReferenceRowsOfTheCurrentScreenAreClickable() {
        let day = ShortcutReference.groups(for: .day)
        XCTAssertTrue(ShortcutReference.isClickable(day[0], on: .day))
        XCTAssertTrue(ShortcutReference.isClickable(day.first { $0.scope == "Global" }!, on: .day))
        XCTAssertFalse(ShortcutReference.isClickable(day.first { $0.scope == "List" }!, on: .day),
                       "the List's d delegates; on Day it would delete a block")
        XCTAssertFalse(ShortcutReference.isClickable(day.first { $0.scope == "Management" }!, on: .day))
        for group in ShortcutReference.groups where group.scope != "Management" {
            for row in group.rows where row.keys != "⌥Space" {
                XCTAssertFalse(KeyLabel.strokes(row.keys).isEmpty, "\(group.scope): \(row.keys)")
            }
        }
    }
}

@MainActor
final class DayPointerTests: XCTestCase {
    private let today = "2026-12-04"

    private func model() -> (DayScreenModel, MockDayBackend) {
        let backend = MockDayBackend(today: today, tasks: [
            .init(id: "w1", title: "write", kind: .deep, estimate: 30, blockId: "deep"),
            .init(id: "w2", title: "edit", kind: .deep, estimate: 30, blockId: "deep"),
            .init(id: "m1", title: "mail", kind: .admin, estimate: 15, blockId: "admin"),
        ], blocks: [
            .init(id: "deep", date: today, start: 1200, end: 1320, kind: .deep, flexibility: .committed),
            .init(id: "admin", date: today, start: 1330, end: 1390, kind: .admin, flexibility: .flexible),
            .init(id: "late", date: today, start: 1400, end: 1430, kind: .reactive, flexibility: .flexible),
        ])
        _ = backend.open(date: today)
        return (DayScreenModel(backend: backend), backend)
    }

    func testClickSelectsAnyBlockInEitherDirection() {
        let (model, _) = model()
        XCTAssertTrue(model.selectBlock("late"))
        XCTAssertEqual(model.snapshot.selectedBlock, "late")
        XCTAssertTrue(model.selectBlock("deep"))
        XCTAssertEqual(model.snapshot.selectedBlock, "deep")
        XCTAssertFalse(model.selectBlock("nope"))
    }

    func testClickSelectsAPlannedTask() {
        let (model, _) = model()
        XCTAssertTrue(model.selectTask("w2", in: "deep"))
        XCTAssertEqual(model.snapshot.selectedBlock, "deep")
        XCTAssertEqual(model.snapshot.selectedTask, "w2")
        XCTAssertTrue(model.selectTask("m1", in: "admin"))
        XCTAssertEqual(model.snapshot.selectedTask, "m1")
    }

    func testBlockMenuDeletesTheClickedBlockNotTheSelectedOne() {
        let (model, backend) = model()
        model.selectBlock("deep")
        model.blockAction("late", .deleteBlock)
        XCTAssertEqual(backend.blocks.map(\.id).sorted(), ["admin", "deep"])
    }

    func testBlockMenuSetsKindAndFlexibilityInOneWrite() {
        let (model, _) = model()
        model.setBlock("admin", kind: .deep)
        var block = model.snapshot.timeline.blocks.first { $0.id == "admin" }
        XCTAssertEqual(block?.kind, .deep)
        XCTAssertEqual(block?.flexibility, .flexible, "only the kind changed")
        model.setBlock("admin", flexibility: .committed)
        block = model.snapshot.timeline.blocks.first { $0.id == "admin" }
        XCTAssertEqual(block?.flexibility, .committed)
        XCTAssertEqual(block?.kind, .deep)
    }

    func testClickingABlockLeavesTheNotPlannedLane() {
        let (model, backend) = model()
        backend.tasks.append(.init(id: "free", title: "free", kind: .reactive, estimate: 15))
        backend.refresh()
        model.reload()
        model.selectUnplanned("free")
        XCTAssertTrue(model.snapshot.unplannedFocused)
        XCTAssertTrue(model.selectBlock("admin"))
        XCTAssertFalse(model.snapshot.unplannedFocused)
        XCTAssertEqual(model.snapshot.selectedBlock, "admin")
    }

    func testPlaceFromTheLanePlansTheClickedTask() {
        let (model, backend) = model()
        backend.tasks.append(.init(id: "free", title: "free", kind: .reactive, estimate: 15))
        backend.refresh()
        model.reload()
        model.placeUnplanned("free")
        XCTAssertNotNil(backend.tasks.first { $0.id == "free" }?.blockId)
        XCTAssertFalse(model.snapshot.timeline.unplanned.contains { $0.taskId == "free" })
    }

    func testPastDayIgnoresClicks() {
        let (model, _) = model()
        model.openDay("2026-12-01")
        XCTAssertTrue(model.snapshot.isPast)
        XCTAssertFalse(model.selectBlock("deep"))
    }
}

@MainActor
final class WaitingPointerTests: XCTestCase {
    func testMenuActsOnTheClickedRow() {
        let day = TriageWaitingDay(2026, 11, 25)
        let backend = MockWaitingBackend(tasks: [
            .init(id: "A", title: "a", person: "Ana", delegatedOn: day.adding(days: -3), chaseOn: day),
            .init(id: "B", title: "b", person: "Ana", delegatedOn: day.adding(days: -3), chaseOn: day),
        ], today: day)
        let model = WaitingScreenModel(backend: backend)
        model.enter()
        XCTAssertTrue(model.select("B"))
        XCTAssertEqual(model.snapshot.selected, "B")
        model.act("A", .pushWeek)
        XCTAssertEqual(backend.tasks.first { $0.id == "A" }?.chaseOn, day.adding(days: 7))
        XCTAssertEqual(backend.tasks.first { $0.id == "B" }?.chaseOn, day)
    }
}

import AppKit
import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

@MainActor
final class FocusTests: XCTestCase {
    private typealias Key = CalendarChrome.KeyInput

    func testChromeFormatting() {
        XCTAssertEqual(CalendarChrome.minutes(540), "09:00")
        XCTAssertEqual(CalendarChrome.minutes(605), "10:05")
    }

    private func world() -> MockFocusBackend {
        MockFocusBackend(
            projects: [
                .init(id: "A", name: "Alpha"),
                .init(id: "B", name: "Beta"),
                .init(id: "H", name: "Hidden", archived: true),
            ],
            sections: [
                .init(id: "S2", projectId: "A", name: "Second", position: 1),
                .init(id: "S1", projectId: "A", name: "First", position: 0),
            ],
            tasks: [
                .init(id: "a1", title: "alpha one", projectId: "A", sectionId: "S2"),
                .init(id: "a2", title: "alpha two", projectId: "A", sectionId: "S1"),
                .init(id: "a3", title: "alpha three", projectId: "A"),
                .init(id: "a4", title: "alpha four", projectId: "A"),
                .init(id: "b1", title: "beta task", projectId: "B"),
                .init(id: "h1", title: "hidden task", projectId: "H"),
            ],
            blocks: [
                .init(id: "B1", startMin: 540, endMin: 660, kind: .deep, flexibility: .committed, taskIds: ["a1", "b1", "a2"]),
                .init(id: "B2", startMin: 780, endMin: 840, kind: .admin, taskIds: ["a3"]),
            ],
            proposal: [.init("b1", "due today"), .init("a1"), .init("a2"), .init("h1"), .init("a3", "project focus"), .init("a4")],
            nowMinute: 700,
            wipStarted: 1,
            wipCap: 3
        )
    }

    func testFocusRowsCarryPriorityAndStarted() {
        let backend = MockFocusBackend(
            projects: [.init(id: "A", name: "Alpha")],
            tasks: [.init(id: "a1", title: "one", projectId: "A", priority: 2, started: true, dueLabel: "due Fri", hardDeadline: true),
                    .init(id: "a2", title: "two", projectId: "A")],
            blocks: [.init(id: "B1", startMin: 540, endMin: 660, kind: .deep, taskIds: ["a1", "a2"])],
            proposal: [.init("a1")]
        )
        backend.show(project: "A")
        let rows = backend.snapshot.next + backend.snapshot.sections.flatMap(\.tasks)
        XCTAssertEqual(rows.first { $0.taskId == "a1" }?.priority, 2)
        XCTAssertEqual(rows.first { $0.taskId == "a1" }?.started, true)
        let sectionRow = backend.snapshot.sections.flatMap(\.tasks).first { $0.taskId == "a1" }
        XCTAssertEqual(sectionRow?.dueLabel, "due Fri")
        XCTAssertEqual(sectionRow?.hardDeadline, true)
        XCTAssertEqual(rows.first { $0.taskId == "a2" }?.dueLabel, "")
        XCTAssertEqual(rows.first { $0.taskId == "a2" }?.priority, 4)
        XCTAssertEqual(rows.first { $0.taskId == "a2" }?.started, false)
    }

    func testNeverListsOtherWork() {
        let backend = world()
        backend.show(project: "A")
        let snapshot = backend.snapshot
        XCTAssertEqual(snapshot.projectName, "Alpha")
        let ids = snapshot.next.map(\.taskId) + snapshot.sections.flatMap { $0.tasks.map(\.taskId) }
        XCTAssertFalse(ids.contains("b1"))
        XCTAssertFalse(ids.contains("h1"))
    }

    func testNextTakesTheTopThreeWithReasons() {
        let backend = world()
        backend.show(project: "A")
        XCTAssertEqual(backend.snapshot.next.map(\.taskId), ["a1", "a2", "a3"])
        XCTAssertEqual(backend.snapshot.next.map(\.explanation), ["", "", "project focus"])
    }

    func testSectionsFollowPositionWithUnsectionedLast() {
        let backend = world()
        backend.show(project: "A")
        XCTAssertEqual(backend.snapshot.sections.map(\.name), ["First", "Second", L("No section")])
        XCTAssertEqual(backend.snapshot.sections.map(\.section), ["S1", "S2", nil])
    }

    func testCurrentBlockIsTheOneContainingNowOrTheNext() {
        let backend = world()
        backend.show(project: "A")
        XCTAssertEqual(backend.snapshot.currentBlock?.id, "B2", "between blocks: the next one")
        backend.nowMinute = 600
        backend.refresh()
        XCTAssertEqual(backend.snapshot.currentBlock?.id, "B1")
        backend.nowMinute = 900
        backend.refresh()
        XCTAssertNil(backend.snapshot.currentBlock)
    }

    func test_sectionsColumnNeverRepeatsATaskTheNextCardShows() {
        let backend = world()
        backend.show(project: "A")
        let snapshot = backend.snapshot
        XCTAssertEqual(snapshot.next.map(\.taskId), ["a1", "a2", "a3"])
        XCTAssertEqual(snapshot.sections.flatMap { $0.tasks.map(\.taskId) }.sorted(), ["a1", "a2", "a3"])
        // Everything planned is already in the priorities card: no section card repeats it.
        XCTAssertTrue(snapshot.remainingSections.isEmpty)

        // With work beyond the top three, only that work is left, under its section.
        func item(_ id: String) -> FocusItem { snapshot.next.first { $0.taskId == id } ?? snapshot.next[0] }
        var extra = item("a1"); extra.taskId = "x9"
        var partial = snapshot
        partial.sections = [
            FocusSection(section: "S1", name: "First", tasks: [item("a2"), extra]),
            FocusSection(section: "S2", name: "Second", tasks: [item("a1")]),
        ]
        XCTAssertEqual(partial.remainingSections.map(\.name), ["First"])
        XCTAssertEqual(partial.remainingSections.flatMap { $0.tasks.map(\.taskId) }, ["x9"])
        let listed = partial.next.map(\.taskId) + partial.remainingSections.flatMap { $0.tasks.map(\.taskId) }
        XCTAssertEqual(listed.count, Set(listed).count, "no task appears twice")
    }

    func test_blockSummaryMergesNowAndNextIntoTheHeader() {
        let block = FocusBlock(id: "B", startMin: 540, endMin: 660, kind: .deep, flexibility: .committed)
        XCTAssertEqual(block.summary, "09:00–11:00 · Deep · Committed")
    }

    func testWithoutAProjectPromptsAndClears() {
        let backend = world()
        backend.show(project: nil)
        XCTAssertNil(backend.snapshot.projectName)
        XCTAssertTrue(backend.snapshot.next.isEmpty)
        XCTAssertTrue(backend.snapshot.sections.isEmpty)
        XCTAssertNil(backend.snapshot.currentBlock)
    }

    func testArchivedRetainedProjectFallsBackToThePrompt() {
        let backend = world()
        backend.show(project: "A")
        backend.projects[0].archived = true
        backend.refresh()
        XCTAssertNil(backend.snapshot.project)
        XCTAssertTrue(backend.snapshot.next.isEmpty)
    }

    /// Mirrors `focus_picker_filters_moves_and_confirms_a_project`.
    func testPickerFiltersMovesAndConfirms() {
        var intents: [FocusIntent] = []
        let model = FocusModel(backend: world()) { intents.append($0) }
        model.show(project: nil)
        XCTAssertFalse(model.press(Key(key: "x")), "letters are not Focus keys without the picker")
        model.press(Key(key: "p"))
        XCTAssertEqual(model.snapshot.pickerRows.map(\.name), ["Alpha", "Beta"])
        XCTAssertTrue(model.snapshot.pickerFiltering)

        model.press(Key(key: "b", characters: "B"))
        XCTAssertEqual(model.snapshot.picker?.query, "B")
        XCTAssertEqual(model.snapshot.pickerRows.map(\.id), ["B"], "case-folded match")
        model.press(Key(key: "backspace", characters: "\u{7F}"))
        XCTAssertEqual(model.snapshot.picker?.query, "")
        model.press(Key(key: "down", characters: "\u{F701}"))
        XCTAssertEqual(model.snapshot.picker?.selected, 1)
        model.press(Key(key: "down", characters: "\u{F701}"))
        XCTAssertEqual(model.snapshot.picker?.selected, 1, "clamped, no wrap")
        model.press(Key(key: "up", characters: "\u{F700}"))
        XCTAssertEqual(model.snapshot.picker?.selected, 0)
        model.press(Key(key: "enter", characters: "\r"))
        XCTAssertEqual(model.snapshot.project, "A")
        XCTAssertNil(model.snapshot.picker)
        XCTAssertTrue(intents.isEmpty)

        model.press(Key(key: "p"))
        model.press(Key(key: "escape", characters: "\u{1B}"))
        XCTAssertNil(model.snapshot.picker)
        XCTAssertTrue(intents.isEmpty, "escape closes only the picker")
        model.press(Key(key: "escape", characters: "\u{1B}"))
        XCTAssertEqual(intents, [.leave])
        model.press(Key(key: "d"))
        XCTAssertEqual(intents, [.leave, .openDay], "d opens the day; ↵ opens a task's Details")
    }

    func testPickerOwnsLettersAndIgnoresChords() {
        let model = FocusModel(backend: world())
        model.show(project: "A")
        model.press(Key(key: "p"))
        model.press(Key(key: "j"))
        model.press(Key(key: "k"))
        XCTAssertEqual(model.snapshot.picker?.query, "jk", "j and k are text while filtering")
        XCTAssertEqual(model.snapshot.pickerRows, [])
        model.press(Key(key: "enter", characters: "\r"))
        XCTAssertNotNil(model.snapshot.picker, "↵ with no matches does nothing")
        XCTAssertFalse(model.press(Key(key: "z", command: true)), "⌘Z passes to the (gated) menu")
        XCTAssertFalse(model.press(Key(key: "a", control: true)))
        XCTAssertEqual(model.snapshot.picker?.query, "jk")
    }

    func testEnterWithoutAProjectDoesNothing() {
        var intents: [FocusIntent] = []
        let model = FocusModel(backend: world()) { intents.append($0) }
        model.show(project: nil)
        model.press(Key(key: "enter"))
        XCTAssertTrue(intents.isEmpty)
    }

    func testKeyMappingAndRepeat() {
        XCTAssertEqual(FocusKeyRouting.key(pickerOpen: false, Key(key: "p")), .openPicker)
        XCTAssertNil(FocusKeyRouting.key(pickerOpen: false, Key(key: "p", control: true)))
        XCTAssertNil(FocusKeyRouting.key(pickerOpen: false, Key(key: "enter", option: true)))
        XCTAssertNil(FocusKeyRouting.key(pickerOpen: true, Key(key: "j", control: true)))
        XCTAssertEqual(FocusKeyRouting.key(pickerOpen: true, Key(key: "backspace")), .backspace)
        XCTAssertEqual(FocusKeyRouting.route(pickerOpen: true, Key(key: "down", characters: "\u{F701}", isRepeat: true)), .run([.pickerDown]))
        XCTAssertEqual(FocusKeyRouting.route(pickerOpen: false, Key(key: "p", isRepeat: true)), .swallow)
        XCTAssertEqual(FocusKeyRouting.route(pickerOpen: true, Key(key: "tab", characters: "\t")), .pass)
    }

    // MARK: Now strip (calm wayfinding)

    func test_focusHeaderCarriesTheNowStrip() {
        let snapshot = FocusSnapshot(project: "A", projectName: "Alpha")
        let strip = NowStrip.canned(.current)
        let header = FocusScreen.header(snapshot, strip: strip)
        XCTAssertEqual(header.nowStrip, strip)
        XCTAssertNil(header.onAdjustWip, "without a host adjust the gauge has no cap menu")
        var deltas: [Int8] = []
        let wired = FocusScreen.header(snapshot, strip: strip, adjust: { deltas.append($0) })
        wired.onAdjustWip?(-1)
        XCTAssertEqual(deltas, [-1], "R10: the strip's gauge carries the cap menu on Focus, as on the List")
        XCTAssertTrue(header.texts.contains(strip.lineOne), "the strip's lines replace the header's WIP text")
        XCTAssertEqual(FocusModel(backend: MockFocusBackend.sample()).nowStrip, .empty, "the host feeds the strip")
    }

    func test_nextPanelDropsTheBlockHeadingLine() {
        // No `block:` input: the strip shows where the day is, so the card is only its title and tasks.
        let item = FocusItem(taskId: "a1", title: "alpha one", explanation: "due today")
        XCTAssertEqual(FocusNextPanel.headerTexts, ["Next priorities"])
        let host = NSHostingView(rootView: FocusNextPanel(next: [item], selected: "a1").frame(width: 500))
        XCTAssertGreaterThan(host.fittingSize.height, 0)
    }
}

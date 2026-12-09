import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

/// Calendar events on the Day screen: where their rows go among the tasks and
/// the cards, and that a day without events draws exactly as before.
@MainActor
final class DayEventTests: XCTestCase {
    private func task(_ id: String) -> DayItemRow {
        DayItemRow(taskId: id, title: "Task \(id)", minutes: 30, proposed: false)
    }

    private func event(_ title: String, note: String = "") -> DayEventRow {
        DayEventRow(timeLabel: "10:00–10:30", title: title, calendarName: "Work", calendarColor: "#3F7BC4", note: note)
    }

    private func block(_ id: String) -> DayBlockRow {
        DayBlockRow(id: id, startMin: 540, endMin: 600, label: "09:00–10:00", usedMin: 0, capacityMin: 60, items: [])
    }

    func testInterleavePutsEventBeforeItsTask() {
        let (a, b, standup) = (task("a"), task("b"), event("Standup"))
        let lines = DayBlockCard.interleave(items: [a, b], events: [DayBlockEvent(beforeItem: 1, row: standup)])
        XCTAssertEqual(lines, [.task(a), .event(standup, index: 0), .task(b)])
    }

    func testInterleaveAppendsLateEvents() {
        let (a, b, standup) = (task("a"), task("b"), event("Standup"))
        let lines = DayBlockCard.interleave(items: [a, b], events: [DayBlockEvent(beforeItem: 2, row: standup)])
        XCTAssertEqual(lines, [.task(a), .task(b), .event(standup, index: 0)])
    }

    func testInterleaveKeepsEventsInOrderAndGivesEachItsOwnIdentity() {
        let a = task("a")
        let (first, second) = (event("Standup"), event("Standup"))
        let lines = DayBlockCard.interleave(items: [a], events: [DayBlockEvent(beforeItem: 0, row: first),
                                                                 DayBlockEvent(beforeItem: 0, row: second)])
        XCTAssertEqual(lines, [.event(first, index: 0), .event(second, index: 1), .task(a)])
        XCTAssertEqual(Set(lines.map(\.id)).count, 3, "two identical events still draw as two rows")
    }

    func testGapRowsFollowTheirBlock() {
        let (morning, afternoon) = (block("b1"), block("b2"))
        let (early, dentist) = (event("Breakfast"), event("Dentist"))
        let lines = DayTimelineColumn.lines(blocks: [morning, afternoon],
                                            gaps: [DayGapEvent(afterBlock: nil, row: early),
                                                   DayGapEvent(afterBlock: "b1", row: dentist)])
        XCTAssertEqual(lines, [.gap(early, index: 0), .block(morning), .gap(dentist, index: 1), .block(afternoon)])
    }

    func testEmptyDayStillListsEvents() {
        let (dentist, gym) = (event("Dentist"), event("Gym"))
        let lines = DayTimelineColumn.lines(blocks: [], gaps: [DayGapEvent(afterBlock: nil, row: dentist),
                                                               DayGapEvent(afterBlock: nil, row: gym)])
        XCTAssertEqual(lines, [.gap(dentist, index: 0), .gap(gym, index: 1)])

        let day = DayGallery.fixture(scenario: "emptyEvents").snapshot
        XCTAssertTrue(day.timeline.blocks.isEmpty)
        XCTAssertFalse(day.timeline.gapEvents.isEmpty, "the gallery's empty day lists its events")
    }

    func testDayWithoutEventsMatchesToday() {
        let day = DayGallery.fixture(scenario: "full").snapshot
        let blocks = day.timeline.blocks
        XCTAssertFalse(blocks.isEmpty)
        XCTAssertTrue(day.timeline.gapEvents.isEmpty)
        XCTAssertEqual(DayTimelineColumn.lines(blocks: blocks, gaps: day.timeline.gapEvents), blocks.map { .block($0) })
        for block in blocks {
            XCTAssertTrue(block.events.isEmpty)
            XCTAssertEqual(DayBlockCard.interleave(items: block.items, events: block.events), block.items.map { .task($0) })
        }
        XCTAssertFalse(DayAllDayLine.isShown(allDay: day.timeline.allDay), "no all-day line without all-day events")
    }

    func testGalleryDayWithEventsPlacesThemInsideBetweenAndAllDay() {
        let day = DayGallery.fixture(scenario: "events").snapshot
        XCTAssertTrue(day.timeline.blocks.contains { !$0.events.isEmpty }, "an event sits inside a block")
        XCTAssertFalse(day.timeline.gapEvents.isEmpty, "an event falls between blocks")
        XCTAssertTrue(DayAllDayLine.isShown(allDay: day.timeline.allDay))
        XCTAssertFalse(day.timeline.allDayLabel.isEmpty)
        let notes = day.timeline.blocks.flatMap(\.events).map(\.row.note)
        XCTAssertTrue(notes.contains("continues after"), "an event running past its block says so")
    }

    func testAllDayLineJoinsTitles() {
        XCTAssertEqual(DayAllDayLine.titles(["Ana's birthday", "Release freeze"]), "Ana's birthday · Release freeze")
    }

    func testEventRowReadsTimeTitleCalendarAndNote() {
        XCTAssertEqual(DayEventRowView.accessibilityText(event("Lunch with Ana", note: "continues after")),
                       "10:00–10:30, Lunch with Ana, Work, continues after")
        XCTAssertEqual(DayEventRowView.accessibilityText(event("Standup")), "10:00–10:30, Standup, Work")
    }

    func testCalendarColourParsesHexAndFallsBackToFaint() {
        XCTAssertEqual(DayEventLook.rgb(hex: "#3F7BC4"), 0x3F7BC4)
        XCTAssertEqual(DayEventLook.rgb(hex: "#3f7bc4"), 0x3F7BC4)
        XCTAssertNil(DayEventLook.rgb(hex: "3F7BC4"), "missing #")
        XCTAssertNil(DayEventLook.rgb(hex: "#GGGGGG"))
        XCTAssertNil(DayEventLook.rgb(hex: "#3F7BC4AA"))
        XCTAssertNil(DayEventLook.rgb(hex: ""))
        XCTAssertEqual(DayEventLook.color(hex: "#GGGGGG"), PaperInk.faint, "an unreadable colour draws faint")
    }

    func testEventTypeMeetsFloor() {
        XCTAssertFalse(DayEventLook.fontSizes.isEmpty)
        for size in DayEventLook.fontSizes {
            XCTAssertGreaterThanOrEqual(size, TallyType.floor, "event text at \(size) pt")
        }
        // Titles share the task rows' title size; everything else sits on the scale.
        XCTAssertEqual(DayEventLook.titleSize, 12.5)
        for size in DayEventLook.fontSizes where size != DayEventLook.titleSize {
            XCTAssertTrue(TallyType.scale.contains(size), "event text at \(size) pt is off the scale")
        }
    }
}

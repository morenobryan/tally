// Round 2, task 4: Day and Focus structure (PL-01, 02, 08, 09, 10, 12, 13, 14,
// 15, 16, 19, 21, 23, and the PL28 "↵ place" lane).

import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

@MainActor
final class DayFocusStructureTests: XCTestCase {
    typealias T = MockDayBackend.Task

    // MARK: PL-15 date-aware empty copy and a visible add action

    func test_emptyCopyNamesTheWeekday() {
        // 2026-12-05 is a Saturday.
        XCTAssertEqual(DayEmptyCopy.text(date: "2026-12-05", isPast: false), "Nothing planned for Saturday.")
        XCTAssertEqual(DayEmptyCopy.text(date: "2026-12-07", isPast: false), "Nothing planned for Monday.")
        XCTAssertEqual(DayEmptyCopy.text(date: "2026-12-02", isPast: true), "Nothing was planned for Wednesday.")
        for date in ["2026-12-05", "2026-12-04"] {
            let text = DayEmptyCopy.text(date: date, isPast: false).lowercased()
            XCTAssertFalse(text.contains("afternoon"), text)
            XCTAssertFalse(text.contains("today"), text)
        }
    }

    func test_emptyDayOffersAVisibleAddActionExceptInThePast() {
        XCTAssertTrue(DayEmptyCopy.offersAdd(isPast: false))
        XCTAssertFalse(DayEmptyCopy.offersAdd(isPast: true), "a past day is read-only")
        XCTAssertEqual(DayEmptyCopy.addLabel, "Add a block")
        // The action is the `n` key's: it creates a block on an empty day.
        let backend = MockDayBackend(today: "2026-12-04")
        backend.open(date: "2026-12-05")
        XCTAssertTrue(backend.snapshot.timeline.blocks.isEmpty)
        let model = DayScreenModel(backend: backend)
        XCTAssertEqual(model.send(.newBlock), .changed)
        XCTAssertEqual(backend.snapshot.timeline.blocks.count, 1)
    }

    // MARK: PL-10 totals scope and one word for "not planned"

    func test_totalsSayTheirScopeAndUseTheTabsWord() {
        let backend = DayGallery.fixture()
        let totals = backend.snapshot.week.totalsLabel
        XCTAssertTrue(totals.hasPrefix("Week: "), totals)
        XCTAssertEqual(totals, "Week: 15 h committed · 11 h flexible")
        XCTAssertFalse(totals.lowercased().contains("not planned"), "Not planned is the lane's word alone")
        XCTAssertFalse(totals.contains("unscheduled"))
        XCTAssertEqual(DaySideTabs.notPlannedTitle, "Not planned")
    }

    func test_tooltipsNameTheDayAndTheScope() {
        XCTAssertTrue(WeekStripView.totalsHelp.contains("this week"))
        let saturday = DaySnapshot(date: "2026-12-05")
        let help = DaySideTabs.notPlannedHelp(day: saturday)
        XCTAssertTrue(help.contains("no block on Saturday"), help)
        XCTAssertFalse(help.contains("today"), "a future day is not today")
        XCTAssertEqual(DayUnplannedColumn.emptyText(date: "2026-12-05"), "Every active task is in a block.")
    }

    // MARK: PL-14 one lane width

    func test_bothSideLanesShareOneWidth() {
        XCTAssertEqual(DaySideLane.width, 300)
        XCTAssertGreaterThanOrEqual(DaySideLane.width, 280)
    }

    // MARK: PL-01 / PL-13 block heading and one time formatter

    func test_blockHeadingSplitsTimeFromQuieterDetail() {
        let parts = DayBlockHeading.parts("09:00–11:00 · Deep · Committed")
        XCTAssertEqual(parts.time, "09:00–11:00")
        XCTAssertEqual(parts.detail, "Deep · Committed")
        XCTAssertEqual(DayBlockHeading.parts("09:00–11:00").detail, "")
        XCTAssertLessThanOrEqual(DayBlockHeading.timeSize, 16, "a block heading must not outweigh its tasks")
        XCTAssertGreaterThanOrEqual(DayBlockHeading.timeSize, 15)
        XCTAssertLessThan(DayBlockHeading.detailSize, DayBlockHeading.timeSize)
    }

    func test_dayAndFocusFormatTimeThroughOneFormatter() {
        XCTAssertEqual(CalendarChrome.timeRange(540, 660), "09:00–11:00")
        let block = FocusBlock(id: "B", startMin: 540, endMin: 660, kind: .deep, flexibility: .committed)
        XCTAssertEqual(block.summary, "09:00–11:00 · Deep · Committed")
        // Day's label (built by Rust, mirrored by the mock) has the same shape.
        let backend = MockDayBackend(today: "2026-12-04", blocks: [
            .init(id: "b", date: "2026-12-04", start: 540, end: 660, kind: .deep, flexibility: .committed),
        ])
        backend.open(date: "2026-12-04")
        XCTAssertEqual(backend.snapshot.timeline.blocks.first?.label, block.summary)
    }

    // MARK: PL-02 / PL-09 compact strip, labelled bar, separate due count

    func test_stripCellIsCompactAndKeepsHoursApartFromDue() {
        XCTAssertLessThanOrEqual(StripCell.height, 56)
        let day = StripDay(date: "2026-12-04", weekdayLabel: "Fri", dayLabel: "4", committedMin: 240,
                           capacityMin: 480, openCount: 2, isToday: true, isShown: true)
        let look = StripCellLook(day)
        XCTAssertEqual(look.hoursText, "4 h")
        XCTAssertEqual(look.dueText, "2 due")
        XCTAssertEqual(look.weekdayText, "Today", "today is a word in the cell, so no extra caption line")
        let quiet = StripDay(date: "2026-12-05", weekdayLabel: "Sat", dayLabel: "5", committedMin: 0,
                             capacityMin: 0, openCount: 0, isToday: false, isShown: false)
        XCTAssertEqual(StripCellLook(quiet).hoursText, "")
        XCTAssertEqual(StripCellLook(quiet).dueText, "")
        XCTAssertEqual(StripCellLook(quiet).weekdayText, "Sat")
        XCTAssertEqual(StripCell.barHelp, "Committed time: the filled part of the bar.")
    }

    // MARK: Card language (calm wayfinding)

    func test_dayHeaderShowsTheCompactGaugeWithAdjust() {
        var deltas: [Int8] = []
        let header = DayHeader(day: DaySnapshot(wipStarted: 2, wipCap: 3), adjust: { deltas.append($0) }).header
        XCTAssertNil(header.nowStrip, "Day has no Now strip, so the title row carries the gauge")
        XCTAssertEqual(header.wip?.started, 2)
        XCTAssertEqual(header.wip?.cap, 3)
        header.onAdjustWip?(1)
        XCTAssertEqual(deltas, [1], "the gauge's cap menu reaches DayScreen.adjustWipCap")
    }

    func test_currentBlockIsStillNamedAsNow() {
        let block = DayBlockRow(id: "b", startMin: 540, endMin: 660, label: "09:00–11:00 · Deep · Committed",
                                usedMin: 0, capacityMin: 120, items: [])
        XCTAssertEqual(DayBlockCard.accessibilityName(block, timing: .current), "Now, 09:00–11:00 · Deep · Committed")
        XCTAssertEqual(DayBlockCard.accessibilityName(block, timing: .upcoming), "09:00–11:00 · Deep · Committed")
        XCTAssertEqual(DayNowTag.text, "Now")
    }

    func test_eachKindGlyphShowsItsInitial() {
        func row(_ kind: CalendarBlockKind, _ initial: String? = nil) -> DayBlockRow {
            DayBlockRow(id: "b", startMin: 0, endMin: 60, label: "x", kind: kind, initial: initial, usedMin: 0,
                        capacityMin: 60, items: [])
        }
        XCTAssertEqual(row(.deep).initial, "D")
        XCTAssertEqual(row(.reactive).initial, "R")
        XCTAssertEqual(row(.admin).initial, "A")
        XCTAssertEqual(row(.deep, "P").initial, "P", "the core's localised initial wins")
    }

    func test_onlyTheCurrentBlockGlyphIsFilledWithMark() {
        XCTAssertTrue(DayBlockGlyph.isFilled(timing: .current))
        XCTAssertFalse(DayBlockGlyph.isFilled(timing: .upcoming))
        XCTAssertFalse(DayBlockGlyph.isFilled(timing: .past))
    }

    func test_cardsShareTheTwelvePointRadius() {
        XCTAssertEqual(DayBlockCard.radius, 12)
        XCTAssertEqual(StripCell.radius, DayBlockCard.radius)
    }

    func test_currentBlockGetsTheRibbonAndSelectedBlockTheFill() {
        XCTAssertTrue(DayBlockCard.showsRibbon(timing: .current))
        XCTAssertFalse(DayBlockCard.showsRibbon(timing: .upcoming))
        XCTAssertTrue(DayBlockCard.fillsSelected(selected: true, quiet: false, timing: .upcoming))
        XCTAssertFalse(DayBlockCard.fillsSelected(selected: true, quiet: true, timing: .upcoming))
        XCTAssertTrue(DayBlockCard.fillsSelected(selected: false, quiet: false, timing: .current))
    }

    // MARK: PL-08 no look-alike held button

    func test_theHeldCountLivesOnlyInTheTab() {
        XCTAssertFalse(DayHeader.showsHeldPill, "the tab already shows Held and its count")
    }

    // MARK: PL-16 swap preview

    func test_swapPreviewComesFirstAndItsTitleIsSmall() {
        XCTAssertEqual(DayHeldColumn.parts(hasPreview: true), [.tabs, .preview, .rows])
        XCTAssertEqual(DayHeldColumn.parts(hasPreview: false), [.tabs, .rows])
        XCTAssertLessThanOrEqual(DayHeldPreviewBox.titleSize, 16)
    }

    // MARK: PL-23 suggestion wording

    func test_heldCardSaysSuggestAndNeverContradictsItsDetail() {
        let swap = DayHeldRow(id: "h", taskId: "t", title: "x", proposedAction: .swap, cost: .displaces(30),
                              actionLabel: "swap", detailLabel: "displaces 30 min")
        XCTAssertEqual(DayHeldCard.suggestion(swap), "Suggest: swap")
        // The action stored when the task was held can be stale; the live cost wins.
        let stale = DayHeldRow(id: "h", taskId: "t", title: "x", proposedAction: .defer, cost: .fitsFree,
                               actionLabel: "defer", detailLabel: "fits without displacing")
        XCTAssertEqual(DayHeldCard.suggestion(stale), "Suggest: swap", "fits without displacing is a swap")
        let none = DayHeldRow(id: "h", taskId: "t", title: "x", proposedAction: .swap, cost: .noFit,
                              actionLabel: "swap", detailLabel: "no swap fits — defer")
        XCTAssertEqual(DayHeldCard.suggestion(none), "Suggest: defer", "no swap fits, so the suggestion is to defer")
    }

    // MARK: PL28 the Not planned lane and ↵ place

    private func crowded() -> MockDayBackend {
        let backend = MockDayBackend(today: "2026-12-04", nowMin: 480, tasks: [
            T(id: "a", title: "first", kind: .deep, estimate: 60, priority: 1),
            T(id: "b", title: "second", kind: .deep, estimate: 30, priority: 4),
        ], blocks: [
            .init(id: "blk", date: "2026-12-04", start: 600, end: 660, kind: .deep, flexibility: .committed),
        ])
        backend.open(date: "2026-12-04")
        return backend
    }

    func test_pFocusesTheLaneAndTheLaneKeysRoute() {
        XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: false, key: "p"), .focusUnplanned)
        XCTAssertNil(DayKeyRouting.dayKey(heldFocused: true, key: "p"))
        XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: false, unplannedFocused: true, key: "enter"), .placeTask)
        XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: false, unplannedFocused: true, key: "j"), .nextUnplanned)
        XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: false, unplannedFocused: true, key: "up"), .prevUnplanned)
        XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: false, unplannedFocused: true, key: "escape"), .escape)
        XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: false, unplannedFocused: true, key: "left"), .prevDay)
        XCTAssertNil(DayKeyRouting.dayKey(heldFocused: false, unplannedFocused: true, key: "d"), "the timeline's keys stay off")
        XCTAssertNil(DayKeyRouting.dayKey(heldFocused: false, unplannedFocused: true, key: "a"))
        XCTAssertTrue(DayKey.nextUnplanned.acceptsRepeat)
        XCTAssertFalse(DayKey.placeTask.acceptsRepeat, "↵ place does not auto-repeat")
    }

    func test_placePutsTheRowInTheFirstBlockItFitsInOneWrite() {
        let backend = crowded()
        let model = DayScreenModel(backend: backend)
        XCTAssertEqual(backend.snapshot.timeline.unplanned.map(\.taskId), ["a", "b"],
                       "the suggested task, then the one nothing fits")
        XCTAssertNil(model.send(.focusUnplanned))
        XCTAssertTrue(backend.snapshot.unplannedFocused)
        model.send(.nextUnplanned)
        XCTAssertEqual(backend.snapshot.selectedUnplanned, "b")
        let writes = backend.log.count
        XCTAssertEqual(model.send(.placeTask), .changed)
        XCTAssertEqual(backend.log.count, writes + 1)
        XCTAssertEqual(backend.log.last, "PlaceTask(b)")
        XCTAssertTrue(backend.snapshot.timeline.blocks[0].items.contains { $0.taskId == "b" && !$0.proposed })
    }

    func test_placeWithNoRoomSaysWhy() {
        let backend = MockDayBackend(today: "2026-12-04", tasks: [T(id: "a", title: "deep", kind: .deep, estimate: 30)], blocks: [
            .init(id: "blk", date: "2026-12-04", start: 600, end: 660, kind: .reactive, flexibility: .committed),
        ])
        backend.open(date: "2026-12-04")
        let model = DayScreenModel(backend: backend)
        model.send(.focusUnplanned)
        XCTAssertNil(model.send(.placeTask))
        XCTAssertEqual(backend.snapshot.notice,
                       "Could not place the task. No block has room for this task. Make a block longer or add one.")
    }

    func test_laneKeysThroughTheModelRouter() {
        let model = DayScreenModel(backend: crowded())
        XCTAssertTrue(model.press(key: KeyEquivalent("p"), characters: "p", modifiers: [], isRepeat: false))
        XCTAssertTrue(model.snapshot.unplannedFocused)
        XCTAssertFalse(model.press(key: KeyEquivalent("d"), characters: "d", modifiers: [], isRepeat: false),
                       "d must not delete a block while the lane owns the keys")
        XCTAssertTrue(model.press(key: .escape, characters: "", modifiers: [], isRepeat: false))
        XCTAssertFalse(model.snapshot.unplannedFocused)
    }

    func test_footerOffersPlaceInTheLaneWithinSixHints() {
        var day = DaySnapshot(date: "2026-12-04", followsToday: true, selectedBlock: "b",
                              timeline: DayTimeline(blocks: [], unplanned: [
                                  DayItemRow(taskId: "x", title: "x", minutes: 30, proposed: true),
                              ]))
        day.unplannedFocused = true
        day.selectedUnplanned = "x"
        let lane = FooterHints.day(day)
        let texts = lane.map(\.text)
        XCTAssertTrue(texts.contains("↵ place"), "\(texts)")
        XCTAssertTrue(texts.contains("j k move"))
        XCTAssertLessThanOrEqual(lane.count, FooterHints.limit)
        XCTAssertEqual(lane.last, FooterHints.keys)
        XCTAssertFalse(texts.contains("d delete"), "timeline keys are off while the lane owns the keys")
        XCTAssertEqual(texts.first, "j k move")
        // Footers drop in rank order: ↵ place goes last.
        let variants = FooterHints.variants(lane).map { $0.map(\.text) }
        for variant in variants.dropLast() { XCTAssertTrue(variant.contains("↵ place"), "\(variant)") }
        // The timeline footer points at the lane when there is something in it.
        day.unplannedFocused = false
        let timeline = FooterHints.day(day).map(\.text)
        XCTAssertTrue(timeline.contains("p place"), "\(timeline)")
        XCTAssertLessThanOrEqual(timeline.count, FooterHints.limit)
        XCTAssertFalse(FooterHints.day(DaySnapshot(selectedBlock: "b")).map(\.text).contains("p place"),
                       "an empty lane offers nothing")
    }

    // MARK: PL-12 / PL-19 / PL-21 Focus

    func test_focusTitleIsFocusAndTheProjectIsSideText() {
        let named = FocusSnapshot(project: "P1", projectName: "Alpha")
        XCTAssertEqual(FocusScreen.headerTitle(named), "Focus")
        XCTAssertEqual(FocusScreen.headerSide(named), "Alpha")
        let none = FocusSnapshot()
        XCTAssertEqual(FocusScreen.headerTitle(none), "Focus")
        XCTAssertNil(FocusScreen.headerSide(none))
    }

    func test_focusColumnIsLabelledAndThePrimaryCardIsFilled() {
        XCTAssertEqual(FocusScreen.sectionColumnLabel, "Also planned")
        XCTAssertTrue(FocusScreen.nextCardIsFilled)
    }

    func test_pickerMarksTheFocusedProjectAndShowsACaret() {
        XCTAssertEqual(FocusPickerPanel.marker(for: FocusProjectRow(id: "P1", name: "A"), current: "P1"), "focused")
        XCTAssertNil(FocusPickerPanel.marker(for: FocusProjectRow(id: "P2", name: "B"), current: "P1"))
        XCTAssertTrue(FocusPickerPanel.fieldShowsCaret)
        XCTAssertLessThanOrEqual(FocusPrompt.headingSize, 18, "the empty prompt must not shout")
    }

    // MARK: Review fixes

    func test_aPastDayFooterStaysReadOnlyEvenIfTheLaneHadTheKeys() {
        var past = DaySnapshot(date: "2026-12-02", selectedBlock: "b", isPast: true)
        past.unplannedFocused = true
        past.selectedUnplanned = "x"
        let texts = FooterHints.day(past).map(\.text)
        XCTAssertFalse(texts.contains("↵ place"), "\(texts)")
        XCTAssertFalse(texts.contains("p place"))
        XCTAssertTrue(texts.contains("← → day"))
    }

    func test_pastDayRefusesTheLaneAndHopsClearIt() {
        let backend = crowded()
        let model = DayScreenModel(backend: backend)
        model.send(.focusUnplanned)
        XCTAssertTrue(backend.snapshot.unplannedFocused)
        model.send(.prevDay)
        XCTAssertFalse(backend.snapshot.unplannedFocused)
        model.send(.focusUnplanned)
        XCTAssertFalse(backend.snapshot.unplannedFocused)
        XCTAssertEqual(backend.snapshot.notice, "Past days are read-only. Nothing was changed.")
    }

    func test_pastDayChipDropsTheAcceptKey() {
        let block = DayBlockRow(id: "b", startMin: 0, endMin: 60, label: "x", usedMin: 0, capacityMin: 60,
                                items: [DayItemRow(taskId: "t", title: "t", minutes: 5, proposed: true)])
        XCTAssertEqual(DayBlockCard.proposedChip(block, selected: true), "proposed · ↵ accept")
        XCTAssertEqual(DayBlockCard.proposedChip(block, selected: true, isPast: true), "proposed")
    }

    func test_placeAlwaysPostsANoticeNamingWhatItDisplaced() {
        let backend = crowded()
        let model = DayScreenModel(backend: backend)
        model.send(.focusUnplanned)
        model.send(.nextUnplanned)
        model.send(.placeTask)
        XCTAssertEqual(model.notice?.text, "Placed 'second' in 10:00–11:00. 'first' moved to Not planned. ⌘Z undoes.")

        // A plain confirmation when nothing is displaced.
        let day = DaySnapshot(timeline: DayTimeline(blocks: [
            DayBlockRow(id: "b", startMin: 600, endMin: 660, label: "10:00–11:00 · Deep · Committed", usedMin: 30,
                        capacityMin: 60, items: [DayItemRow(taskId: "x", title: "x", minutes: 30, proposed: false)]),
        ]))
        let plain = DayScreenModel.placeNotice(.init(taskId: "x", title: "x", proposed: []), after: day)
        XCTAssertEqual(plain, "Placed 'x' in 10:00–11:00. ⌘Z undoes.")
    }

    func test_cursorMovesToTheRowAfterThePlacedOne() {
        let backend = MockDayBackend(today: "2026-12-04", nowMin: 480, tasks: [
            T(id: "a", title: "a", kind: .deep, estimate: 30, priority: 1),
            T(id: "b", title: "b", kind: .deep, estimate: 30, priority: 2),
            T(id: "c", title: "c", kind: .deep, estimate: 30, priority: 3),
            T(id: "d", title: "d", kind: .deep, estimate: 30, priority: 4),
        ], blocks: [
            .init(id: "blk", date: "2026-12-04", start: 600, end: 630, kind: .deep, flexibility: .committed),
        ])
        backend.open(date: "2026-12-04")
        let model = DayScreenModel(backend: backend)
        let lane = backend.snapshot.timeline.unplanned.map(\.taskId)
        XCTAssertEqual(lane.count, 4, "the suggested task and the three nothing fits")
        model.send(.focusUnplanned)
        model.send(.placeTask)
        let after = backend.snapshot.timeline.unplanned.map(\.taskId)
        XCTAssertEqual(backend.snapshot.selectedUnplanned, lane[1], "the row after the placed one, in \(after)")
    }

    func test_clickingALaneRowSelectsIt() {
        let backend = MockDayBackend(today: "2026-12-04", nowMin: 480, tasks: [
            T(id: "a", title: "a", kind: .deep, estimate: 30, priority: 1),
            T(id: "b", title: "b", kind: .deep, estimate: 30, priority: 2),
            T(id: "c", title: "c", kind: .deep, estimate: 30, priority: 3),
        ], blocks: [
            .init(id: "blk", date: "2026-12-04", start: 600, end: 630, kind: .deep, flexibility: .committed),
        ])
        backend.open(date: "2026-12-04")
        let model = DayScreenModel(backend: backend)
        let lane = backend.snapshot.timeline.unplanned.map(\.taskId)
        model.selectUnplanned(lane[1])
        XCTAssertTrue(backend.snapshot.unplannedFocused)
        XCTAssertEqual(backend.snapshot.selectedUnplanned, lane[1])
        model.selectUnplanned(lane[0])
        XCTAssertEqual(backend.snapshot.selectedUnplanned, lane[0])
    }

    func test_focusPickerShowsCountsAndTodayMarkers() {
        let row = FocusProjectRow(id: "P", name: "A", openCount: 5, plannedToday: 2)
        XCTAssertEqual(FocusPickerPanel.counts(for: row), "5 open · 2 planned today")
        XCTAssertEqual(FocusPickerPanel.counts(for: FocusProjectRow(id: "P", name: "A", openCount: 3)), "3 open")
        XCTAssertEqual(FocusScreen.summaryLine(open: 8, planned: 3), "3 of 8 open tasks planned today")
        let backend = MockFocusBackend.sample()
        backend.show(project: nil)
        _ = backend.handle(.openPicker)
        XCTAssertTrue(backend.snapshot.pickerRows.contains { $0.openCount > 0 })
        backend.show(project: "P1")
        XCTAssertGreaterThan(backend.snapshot.openCount, 0)
    }
}

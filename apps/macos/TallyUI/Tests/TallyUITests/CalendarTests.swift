import XCTest
@testable import TallyUI

@MainActor
final class CalendarTests: XCTestCase {
    private typealias Key = CalendarChrome.KeyInput
    private let today = CalendarDate(year: 2026, month: 11, day: 25) // a Wednesday
    private let monday = CalendarDate(year: 2026, month: 11, day: 23)

    func testDateArithmeticFindsMondays() {
        XCTAssertEqual(today.mondayOffset, 2)
        XCTAssertEqual(today.monday, monday)
        XCTAssertEqual(CalendarDate(year: 2026, month: 11, day: 29).monday, monday)
        XCTAssertEqual(CalendarDate(year: 2026, month: 11, day: 30).monday, CalendarDate(year: 2026, month: 11, day: 30))
        XCTAssertEqual(monday.adding(days: 8), CalendarDate(year: 2026, month: 12, day: 1))
    }

    func testKeyMappingMatchesCalendarKeyFor() {
        XCTAssertEqual(CalendarKeyRouting.key(for: Key(key: "h")), .prevWeek)
        XCTAssertEqual(CalendarKeyRouting.key(for: Key(key: "left")), .prevWeek)
        XCTAssertEqual(CalendarKeyRouting.key(for: Key(key: "l")), .nextWeek)
        XCTAssertEqual(CalendarKeyRouting.key(for: Key(key: "right")), .nextWeek)
        XCTAssertEqual(CalendarKeyRouting.key(for: Key(key: "j")), .nextDay)
        XCTAssertEqual(CalendarKeyRouting.key(for: Key(key: "down")), .nextDay)
        XCTAssertEqual(CalendarKeyRouting.key(for: Key(key: "k")), .prevDay)
        XCTAssertEqual(CalendarKeyRouting.key(for: Key(key: "up")), .prevDay)
        XCTAssertEqual(CalendarKeyRouting.key(for: Key(key: "t")), .today)
        XCTAssertEqual(CalendarKeyRouting.key(for: Key(key: "enter")), .open)
        XCTAssertEqual(CalendarKeyRouting.key(for: Key(key: "escape")), .escape)
        XCTAssertNil(CalendarKeyRouting.key(for: Key(key: "h", control: true)))
        XCTAssertNil(CalendarKeyRouting.key(for: Key(key: "l", option: true)))
        XCTAssertNil(CalendarKeyRouting.key(for: Key(key: "x")))
        XCTAssertEqual(CalendarKeyRouting.route(Key(key: "3", command: true)), .pass, "⌘ chords go to the menus")
    }

    func testOnlyMovementAcceptsRepeat() {
        XCTAssertEqual(CalendarKeyRouting.route(Key(key: "j", isRepeat: true)), .run(.nextDay))
        XCTAssertEqual(CalendarKeyRouting.route(Key(key: "h", isRepeat: true)), .run(.prevWeek))
        XCTAssertEqual(CalendarKeyRouting.route(Key(key: "enter", isRepeat: true)), .swallow)
        XCTAssertEqual(CalendarKeyRouting.route(Key(key: "t", isRepeat: true)), .swallow)
    }

    /// Mirrors `calendar_counts_match_the_blocks_and_open_tasks_due_that_day`.
    func testCountsSelectionClampAndWeekMoves() {
        let block = CalendarBlockModel(startMin: 540, endMin: 600, kind: .deep, flexibility: .committed)
        let backend = MockCalendarBackend(
            today: today,
            blocks: [monday: [block], today: [block, block], monday.adding(days: 5): [block]],
            tasks: [.init(dueOn: monday), .init(dueOn: monday), .init(dueOn: today), .init(dueOn: today, open: false)]
        )
        backend.show()
        let snapshot = backend.snapshot
        XCTAssertEqual(snapshot.weekStart, monday)
        XCTAssertEqual(snapshot.days.count, 7)
        XCTAssertEqual(snapshot.days[6].date, CalendarDate(year: 2026, month: 11, day: 29))
        XCTAssertEqual(snapshot.selectedDate, today)
        XCTAssertEqual(snapshot.days.map(\.blockCount), [1, 0, 2, 0, 0, 1, 0])
        XCTAssertEqual(snapshot.days.map(\.openCount), [2, 0, 1, 0, 0, 0, 0])
        XCTAssertEqual(snapshot.days.map(\.isToday), [false, false, true, false, false, false, false])

        for _ in 0..<10 { _ = backend.handle(.nextDay) }
        XCTAssertEqual(backend.snapshot.selectedDate, CalendarDate(year: 2026, month: 11, day: 29))
        for _ in 0..<10 { _ = backend.handle(.prevDay) }
        XCTAssertEqual(backend.snapshot.selectedDate, monday)
        XCTAssertEqual(backend.handle(.nextWeek), .changed)
        XCTAssertEqual(backend.snapshot.weekStart, CalendarDate(year: 2026, month: 11, day: 30))
        XCTAssertEqual(backend.snapshot.selectedDate, CalendarDate(year: 2026, month: 11, day: 30))
        XCTAssertFalse(backend.snapshot.following)

        backend.today = CalendarDate(year: 2026, month: 12, day: 9)
        backend.refresh()
        XCTAssertEqual(backend.snapshot.weekStart, CalendarDate(year: 2026, month: 11, day: 30), "a moved week stays put")

        backend.today = today
        XCTAssertEqual(backend.handle(.today), .changed)
        XCTAssertTrue(backend.snapshot.following)
        XCTAssertEqual(backend.snapshot.weekStart, monday)
        XCTAssertEqual(backend.snapshot.selectedDate, today)
    }

    func testDayMovesDoNotRebuildTheWeek() {
        let backend = MockCalendarBackend(today: today)
        backend.show()
        let before = backend.refreshCount
        XCTAssertEqual(backend.handle(.nextDay), .selectionChanged)
        XCTAssertEqual(backend.refreshCount, before)
    }

    /// Mirrors `calendar_enter_opens_the_selected_date_and_t_returns_to_today`.
    func testEnterRaisesOpenDayForTheSelectedDateAndEscapeLeaves() {
        var intents: [CalendarIntent] = []
        let model = CalendarModel(backend: MockCalendarBackend(today: today)) { intents.append($0) }
        model.show()
        XCTAssertTrue(model.press(Key(key: "l")))
        XCTAssertEqual(model.snapshot.weekStart, CalendarDate(year: 2026, month: 11, day: 30))
        XCTAssertEqual(model.snapshot.selectedDate, CalendarDate(year: 2026, month: 12, day: 2))
        model.press(Key(key: "enter"))
        XCTAssertEqual(intents, [.openDay(CalendarDate(year: 2026, month: 12, day: 2))])
        model.press(Key(key: "t"))
        XCTAssertEqual(model.snapshot.selectedDate, today)
        model.press(Key(key: "escape"))
        XCTAssertEqual(intents.last, .leave)
        XCTAssertFalse(model.press(Key(key: "z", command: true)))
    }

    func testFollowingWeekReanchorsAcrossMonday() {
        let backend = MockCalendarBackend(today: CalendarDate(year: 2026, month: 11, day: 29))
        backend.show()
        XCTAssertEqual(backend.snapshot.weekStart, monday)
        backend.today = CalendarDate(year: 2026, month: 11, day: 30)
        backend.refresh()
        XCTAssertEqual(backend.snapshot.weekStart, backend.today)
        XCTAssertTrue(backend.snapshot.days[0].isToday)
    }

    func testChromeFormatting() {
        XCTAssertEqual(CalendarChrome.minutes(540), "09:00")
        XCTAssertEqual(CalendarChrome.minutes(605), "10:05")
        // The default pluralizer is English; the app installs Rust's `tn`.
        XCTAssertEqual(LN(1, "{} block", "{} blocks"), "1 block")
        XCTAssertEqual(LN(0, "{} block", "{} blocks"), "0 blocks")
    }
}

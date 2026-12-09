import XCTest
@testable import TallyUI
@testable import TallyUIMocks

/// The quick date picker (`t` / `⇧T`) and its hosts, the list and triage.
@MainActor
final class QuickDatePickerTests: XCTestCase {
    private let today = DetailsDate(year: 2026, month: 12, day: 4)
    private var service: MockDetailsBackend!

    override func setUp() async throws {
        service = MockDetailsBackend(today: today)
    }

    private func picker(_ kind: QuickDateKind = .due) -> (QuickDatePickerModel, () -> [DetailsDate?]) {
        let model = QuickDatePickerModel(kind: kind, taskID: "t1", service: service)
        var applied: [DetailsDate?] = []
        model.onApply = { applied.append($0) }
        return (model, { applied })
    }

    // MARK: Model

    func testTodayIsPreselectedSoReturnSetsDueToday() {
        let (model, applied) = picker()
        XCTAssertEqual(model.cursor, today)
        XCTAssertEqual(model.target, today)
        model.submit()
        XCTAssertEqual(applied(), [today])
    }

    func testTypedNaturalLanguageMovesTheGridAndPreviews() {
        let (model, applied) = picker()
        model.text = "next week"
        XCTAssertEqual(model.target, today.adding(days: 7))
        XCTAssertEqual(model.cursor, today.adding(days: 7), "the grid follows the text")
        XCTAssertTrue(model.preview.hasSuffix(" · 11 Dec"), model.preview)
        model.submit()
        XCTAssertEqual(applied(), [today.adding(days: 7)])
    }

    func testUnreadableTextShowsAHintAndReturnDoesNothing() {
        let (model, applied) = picker()
        model.text = "someday maybe"
        XCTAssertNil(model.target)
        XCTAssertEqual(model.preview, "Type a date: fri, next week, dec 18")
        model.submit()
        XCTAssertEqual(applied().count, 0)
        XCTAssertNotNil(model.error)
        model.text = "tomorrow"
        XCTAssertNil(model.error, "an edit clears the error")
    }

    func testArrowsWalkTheGridOnlyWithNothingTyped() {
        let (model, applied) = picker()
        XCTAssertTrue(model.moveCursor(days: 1))
        XCTAssertTrue(model.moveCursor(days: 7))
        XCTAssertEqual(model.cursor, today.adding(days: 8))
        model.submit()
        XCTAssertEqual(applied(), [today.adding(days: 8)])
        model.text = "fri"
        XCTAssertFalse(model.moveCursor(days: 1), "with text the field keeps the arrows")
    }

    func testNoneClearsAndChoicesApplyAtOnce() {
        let (model, applied) = picker(.deadline)
        model.text = "none"
        XCTAssertEqual(model.preview, "No date")
        model.submit()
        model.text = ""
        model.choose(today.adding(days: 3))
        model.clear()
        XCTAssertEqual(applied(), [nil, today.adding(days: 3), nil])
        XCTAssertEqual(model.quickChoices.map(\.date), [today, today.adding(days: 1), today.adding(days: 7)])
        XCTAssertEqual(model.kind.title, "Hard due")
    }

    func testTheGridIsSixMondayFirstWeeks() {
        let (model, _) = picker()
        XCTAssertEqual(model.gridDays.count, 42)
        XCTAssertEqual(model.gridDays.first?.mondayOffset, 0)
        XCTAssertTrue(model.gridDays.contains(today))
        model.shiftMonth(1)
        XCTAssertEqual(model.displayedMonth, DetailsDate(year: 2027, month: 1, day: 1))
    }

    // MARK: List

    func testTAndShiftTRouteToTheDatePicker() {
        XCTAssertEqual(ListKeyRouting.routeList(ListKeyEvent(.other, characters: "t"), pickerOpen: false), .datePicker(.due))
        XCTAssertEqual(ListKeyRouting.routeList(ListKeyEvent(.other, characters: "T"), pickerOpen: false), .datePicker(.deadline))
        XCTAssertEqual(ListKeyRouting.routeList(ListKeyEvent(.other, characters: "t", isRepeat: true), pickerOpen: false), .swallow)
    }

    func testTheListOpensThePickerForTheSelectedTaskAndApplies() {
        let backend = MockListBackend(taskCount: 0)
        let task = backend.addTask("pay rent")
        backend.reload()
        let model = TaskListScreenModel(backend: backend)
        var intents: [TaskListIntent] = []
        model.onIntent = { intents.append($0) }
        model.openDatePicker(.due)
        XCTAssertNil(model.datePicker, "no date service, no picker")
        model.dateService = service
        model.select(task)
        XCTAssertTrue(model.handleListKey(ListKeyEvent(.other, characters: "t")))
        let picker = try! XCTUnwrap(model.datePicker)
        XCTAssertEqual(picker.taskID, task)
        XCTAssertTrue(model.editingText, "undo stands aside while it is open")
        XCTAssertFalse(model.handleListKey(ListKeyEvent(.other, characters: "s")), "keys go to the field")
        picker.text = "tomorrow"
        picker.submit()
        XCTAssertNil(model.datePicker)
        XCTAssertEqual(backend.tasks[task]?.dueOn, 1, "the mock's today is day 0")
        XCTAssertTrue(intents.contains(.dataChanged))
    }

    func testAHardDueDateBeforeTheDueDateClearsItAndARefusalShows() {
        let backend = MockListBackend(taskCount: 0)
        let task = backend.addTask("ship", dueOn: 10)
        backend.reload()
        let model = TaskListScreenModel(backend: backend)
        model.dateService = service
        model.select(task)
        model.openDatePicker(.deadline)
        model.datePicker?.choose(DetailsDate(year: 2026, month: 12, day: 8))
        XCTAssertEqual(backend.tasks[task]?.deadlineOn, 4)
        XCTAssertNil(backend.tasks[task]?.dueOn, "an earlier hard due date wins")
        model.openDatePicker(.due)
        model.datePicker?.choose(DetailsDate(year: 2026, month: 12, day: 20))
        XCTAssertEqual(model.notice, "The due date is after the hard due date.")
        model.openDatePicker(.due)
        model.closeDatePicker()
        XCTAssertNil(model.datePicker)
        XCTAssertEqual(model.focus, .list)
    }

    // MARK: Triage

    func testTriageTOpensThePickerAndAppliesToTheCardsTask() {
        let day = TriageWaitingDay(2026, 12, 4)
        let mock = MockTriageBackend(tasks: [.init(id: "A", title: "a", createdAt: 1)], today: day)
        let model = TriageScreenModel(backend: mock)
        model.enter()
        XCTAssertFalse(model.press(TriageWaitingKeystroke(key: "t", keyChar: "t")), "no date service")
        model.dateService = service
        XCTAssertTrue(model.press(TriageWaitingKeystroke(key: "t", keyChar: "T", shift: true)))
        XCTAssertEqual(model.datePicker?.kind, .deadline)
        model.closeDatePicker()
        XCTAssertTrue(model.press(TriageWaitingKeystroke(key: "t", keyChar: "t")))
        XCTAssertEqual(model.datePicker?.kind, .due)
        model.datePicker?.submit()
        XCTAssertNil(model.datePicker)
        XCTAssertEqual(mock.tasks.first?.dueOn, day, "t ↵ is still due today")
    }
}

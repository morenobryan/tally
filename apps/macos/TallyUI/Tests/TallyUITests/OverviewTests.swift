import XCTest
@testable import TallyUI

@MainActor
final class OverviewTests: XCTestCase {
    private typealias Key = CalendarChrome.KeyInput
    private let today = CalendarDate(year: 2026, month: 11, day: 25)

    private func world() -> MockOverviewBackend {
        let yesterday = today.adding(days: -1)
        return MockOverviewBackend(
            today: today,
            projects: [
                .init(id: "b", name: "beta"),
                .init(id: "a", name: "Alpha"),
                .init(id: "h", name: "Hidden", archived: true),
            ],
            tasks: [
                .init(projectId: "a"),
                .init(projectId: "a", waiting: true),
                .init(projectId: "a", dueOn: yesterday),
                .init(projectId: "a", deadlineOn: yesterday),
                .init(projectId: "a", open: false, dueOn: yesterday),
                .init(projectId: "b", dueOn: today),
                .init(projectId: "h"),
            ],
            blocks: [
                today.monday: [(minutes: 60, flexibility: .committed), (minutes: 30, flexibility: .flexible)],
                today.adding(days: 1): [(minutes: 45, flexibility: .flexible)],
                today.monday.adding(days: 7): [(minutes: 999, flexibility: .committed)],
            ],
            unscheduled: 4,
            wipStarted: 2,
            wipCap: 3
        )
    }

    func testCountsMatchAndArchivedProjectsHide() {
        let backend = world()
        backend.refresh()
        XCTAssertEqual(backend.snapshot.rows, [
            OverviewProjectRow(project: "a", name: "Alpha", open: 4, overdue: 2, waiting: 1),
            OverviewProjectRow(project: "b", name: "beta", open: 1, overdue: 0, waiting: 0),
        ])
        XCTAssertEqual(backend.snapshot.unscheduled, 4)
        XCTAssertEqual(backend.snapshot.wipStarted, 2)
    }

    func testWeekTotalsEqualTheBlockSums() {
        let backend = world()
        backend.refresh()
        XCTAssertEqual(backend.snapshot.week, OverviewWeekSummary(committedMin: 60, flexibleMin: 75, blockCount: 3))
    }

    func testSelectionClampsAndAnEmptyTableSelectsNothing() {
        let backend = world()
        backend.refresh()
        XCTAssertEqual(backend.snapshot.selected, "a")
        backend.moveSelection(5)
        XCTAssertEqual(backend.snapshot.selected, "b")
        backend.moveSelection(-5)
        XCTAssertEqual(backend.snapshot.selected, "a")

        let empty = MockOverviewBackend(today: today, projects: [])
        empty.refresh()
        empty.moveSelection(1)
        XCTAssertNil(empty.snapshot.selected)
        XCTAssertEqual(empty.snapshot.selectedIndex, 0)
    }

    func testSelectionIsByIdAndSurvivesRefresh() {
        let backend = world()
        backend.refresh()
        backend.moveSelection(1)
        XCTAssertEqual(backend.snapshot.selected, "b")
        backend.projects.append(.init(id: "c", name: "Aardvark"))
        backend.refresh()
        XCTAssertEqual(backend.snapshot.selected, "b", "kept by id though its index moved")
        XCTAssertEqual(backend.snapshot.selectedIndex, 2)
        backend.projects.removeAll { $0.id == "b" }
        backend.refresh()
        XCTAssertEqual(backend.snapshot.selected, "c", "falls back to the first row")
    }

    /// Mirrors `overview_enter_opens_focus_for_the_selected_project`.
    func testKeysMoveOpenAndLeave() {
        var intents: [OverviewIntent] = []
        let model = OverviewModel(backend: world()) { intents.append($0) }
        model.show()
        model.press(Key(key: "j"))
        XCTAssertEqual(model.snapshot.selected, "b")
        model.press(Key(key: "down"))
        XCTAssertEqual(model.snapshot.selected, "b")
        model.press(Key(key: "k"))
        XCTAssertEqual(model.snapshot.selected, "a")
        model.press(Key(key: "enter"))
        XCTAssertEqual(intents, [.openFocus(project: "a")])
        model.press(Key(key: "escape"))
        XCTAssertEqual(intents.last, .leave)
        XCTAssertFalse(model.press(Key(key: "j", control: true)))
        XCTAssertFalse(model.press(Key(key: "5", command: true)))
    }

    /// esc asks the backend (Rust in the real app) before leaving, so the
    /// key reaches the same handler as j/k/↵.
    func testEscapeLeavesThroughTheBackend() {
        final class Recording: OverviewBackend {
            let inner: MockOverviewBackend
            var leaves = 0
            var refuse = false
            init(_ inner: MockOverviewBackend) { self.inner = inner }
            var snapshot: OverviewSnapshot { inner.snapshot }
            func refresh() { inner.refresh() }
            func moveSelection(_ delta: Int) { inner.moveSelection(delta) }
            func leave() -> OverviewIntent? {
                leaves += 1
                return refuse ? nil : .leave
            }
        }
        var intents: [OverviewIntent] = []
        let backend = Recording(MockOverviewBackend(today: today, projects: []))
        let model = OverviewModel(backend: backend) { intents.append($0) }
        model.press(Key(key: "escape"))
        XCTAssertEqual(backend.leaves, 1)
        XCTAssertEqual(intents, [.leave])
        backend.refuse = true
        model.press(Key(key: "escape"))
        XCTAssertEqual(backend.leaves, 2)
        XCTAssertEqual(intents, [.leave], "a refused esc stays on the screen")
    }

    func testEnterOnAnEmptyTableDoesNothing() {
        var intents: [OverviewIntent] = []
        let model = OverviewModel(backend: MockOverviewBackend(today: today, projects: [])) { intents.append($0) }
        model.show()
        model.press(Key(key: "enter"))
        XCTAssertTrue(intents.isEmpty)
    }

    func testOnlyMovementRepeats() {
        XCTAssertEqual(OverviewKeyRouting.route(Key(key: "j", isRepeat: true)), .run(.next))
        XCTAssertEqual(OverviewKeyRouting.route(Key(key: "enter", isRepeat: true)), .swallow)
        XCTAssertEqual(OverviewKeyRouting.route(Key(key: "escape", isRepeat: true)), .swallow)
    }
}

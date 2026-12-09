import AppKit
import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

@MainActor
final class ListScreenModelTests: XCTestCase {
    private var backend: MockListBackend!
    private var model: TaskListScreenModel!
    private var intents: [TaskListIntent] = []
    private var commits: [() -> Void] = []

    override func setUp() async throws {
        backend = MockListBackend(taskCount: 0)
        intents = []
        commits = []
    }

    /// Builds the model after fixtures are in place.
    private func makeModel() {
        backend.reload()
        model = TaskListScreenModel(backend: backend)
        model.onIntent = { [unowned self] in self.intents.append($0) }
        model.scheduleCompletion = { [unowned self] commit in self.commits.append(commit) }
        // Search sends at once unless a test holds the sends to fire by hand.
        model.scheduleSearch = { send in send() }
    }

    /// Holds every scheduled search send instead of running it.
    private func holdSearches() -> () -> [() -> Void] {
        var held: [() -> Void] = []
        model.scheduleSearch = { send in held.append(send) }
        return { held }
    }

    private func press(_ event: ListKeyEvent) { model.handleListKey(event) }
    private var titles: [String] { model.rows.map(\.title) }
    private var selectedTitle: String? { model.selected.flatMap { id in model.rows.first { $0.id == id }?.title } }

    // MARK: Completion

    func testEnterAnimatesThenCommitsAndMovesTheCursorAtOnce() {
        let a = backend.addTask("a", priority: 1)
        let b = backend.addTask("b", priority: 2)
        makeModel()
        XCTAssertEqual(model.selected, a)

        press(ListKeyEvent(.returnKey))
        XCTAssertEqual(model.completing, [a], "the row stays while the strike plays")
        XCTAssertEqual(titles, ["a", "b"])
        XCTAssertEqual(model.selected, b, "the cursor moves on at once")
        XCTAssertNotNil(model.completionStarts[a])
        XCTAssertEqual(backend.log, [])

        commits.removeFirst()()
        XCTAssertEqual(backend.log, ["complete \(a)"])
        XCTAssertEqual(titles, ["b"])
        XCTAssertTrue(model.completing.isEmpty)
        XCTAssertTrue(intents.contains(.dataChanged))
    }

    func testARunOfEntersCompletesARunOfTasks() {
        for title in ["a", "b", "c"] { backend.addTask(title) }
        makeModel()
        press(ListKeyEvent(.returnKey))
        press(ListKeyEvent(.returnKey))
        XCTAssertEqual(model.completing.count, 2)
        XCTAssertEqual(selectedTitle, "c")
        commits.forEach { $0() }
        XCTAssertEqual(titles, ["c"])
    }

    func testReduceMotionCompletesAtOnceThroughTheViewModel() {
        let a = backend.addTask("a")
        backend.addTask("b")
        makeModel()
        model.reduceMotion = true
        press(ListKeyEvent(.returnKey))
        XCTAssertTrue(commits.isEmpty)
        XCTAssertEqual(backend.log, ["complete \(a)"])
        XCTAssertEqual(titles, ["b"])

        // The circle and the menu complete at once too (`act_on_task`).
        model.complete(model.rows[0].id)
        XCTAssertTrue(model.rows.isEmpty)
    }

    func testFlushBeforeUndoCommitsOnceAndTheLateTimerDoesNothing() {
        let a = backend.addTask("a")
        makeModel()
        press(ListKeyEvent(.returnKey))
        model.flushCompletions()
        XCTAssertEqual(backend.log, ["complete \(a)"])
        commits.forEach { $0() }
        XCTAssertEqual(backend.log, ["complete \(a)"], "no second completion behind an undo")
        XCTAssertNil(model.notice)
    }

    func testAFailedCommitShowsTheNotice() {
        backend.addTask("a")
        makeModel()
        press(ListKeyEvent(.returnKey))
        backend.failNextWrite = "disk full"
        commits.removeFirst()()
        XCTAssertEqual(model.notice, "Could not complete the task. disk full")
        XCTAssertEqual(titles, ["a"], "a refused completion leaves the task visible")
    }

    func testCircleClickCompletesTheClickedRowWithoutMovingTheCursor() {
        let a = backend.addTask("a", priority: 1)
        let b = backend.addTask("b", priority: 2)
        makeModel()
        model.complete(b)
        XCTAssertEqual(model.completing, [b])
        XCTAssertEqual(model.selected, a)
    }

    // MARK: Keys

    func testArrowsMoveAndClamp() {
        for title in ["a", "b", "c"] { backend.addTask(title) }
        makeModel()
        press(ListKeyEvent(.up))
        XCTAssertEqual(selectedTitle, "a")
        press(.char("j"))
        press(ListKeyEvent(.down, isRepeat: true))
        press(ListKeyEvent(.down, isRepeat: true))
        XCTAssertEqual(selectedTitle, "c")
        press(.char("k"))
        XCTAssertEqual(selectedTitle, "b")
    }

    func testFirstMoveAfterAFilterChangeLandsOnTheNearEnd() {
        for title in ["a", "b", "c"] { backend.addTask(title, project: "pr-home") }
        makeModel()
        model.chooseFilter(.project("pr-home"))
        XCTAssertNil(model.selected, "a filter change clears the selection")
        press(ListKeyEvent(.up))
        XCTAssertEqual(selectedTitle, "c")
    }

    func testStartAtTheCapShowsTheRefusal() {
        backend.cap = 1
        backend.addTask("started", started: true)
        backend.addTask("next")
        makeModel()
        press(ListKeyEvent(.down))
        press(ListKeyEvent(.space, characters: " "))
        // The cap is known up front (L17): a plain info notice, nothing sent to the store.
        XCTAssertEqual(model.displayedNotice, Notice("At the limit: finish or drop one first.", style: .info))
        // A held space does nothing.
        press(ListKeyEvent(.space, characters: " ", isRepeat: true))
        XCTAssertEqual(backend.log, [])
    }

    func testStartCountsAgainstTheMeter() {
        backend.addTask("a")
        makeModel()
        press(ListKeyEvent(.space, characters: " "))
        XCTAssertEqual(model.wip.started, 1)
        XCTAssertNil(model.notice)
    }

    func testShowSnoozedListsSnoozedRowsLastDimmedAndLabelled() {
        _ = backend.addTask("a", priority: 2)
        let napping = backend.addTask("napping", priority: 1, snoozedUntilDay: 5)
        _ = backend.addTask("b", priority: 3)
        makeModel()
        XCTAssertEqual(titles, ["a", "b"])
        XCTAssertFalse(model.showSnoozed)
        XCTAssertEqual(model.summary, "2 open tasks · 1 snoozed", "hidden snoozed tasks are still counted")
        XCTAssertEqual(model.openSummary, "2 open tasks")

        model.toggleShowSnoozed()
        XCTAssertTrue(model.showSnoozed)
        XCTAssertEqual(titles, ["a", "b", "napping"], "snoozed rows follow every awake row, whatever the priority")
        XCTAssertEqual(model.rows.map(\.snoozedLabel), ["", "", "snoozed until Wed 09:00"])
        XCTAssertEqual(model.snoozedCount, 1)
        XCTAssertEqual(model.summary, "2 open tasks · 1 snoozed")
        XCTAssertTrue(intents.contains(.dataChanged))

        model.toggleShowSnoozed()
        XCTAssertEqual(titles, ["a", "b"])
        XCTAssertEqual(model.summary, "2 open tasks · 1 snoozed")
        XCTAssertNil(model.selected.flatMap { $0 == napping ? $0 : nil })
    }

    func testSnoozeKeyWakesASnoozedRow() {
        let napping = backend.addTask("napping", priority: 1, snoozedUntilDay: 5)
        _ = backend.addTask("awake", priority: 2)
        makeModel()
        model.toggleShowSnoozed()
        model.select(napping)
        intents = []

        press(.char("s"))

        XCTAssertEqual(backend.log, ["wake \(napping)"])
        XCTAssertEqual(model.rows.map(\.snoozedLabel), ["", ""])
        XCTAssertEqual(model.snoozedCount, 0)
        XCTAssertNil(model.notice)
        XCTAssertTrue(intents.contains(.dataChanged), "the sidebar counts change")
        // On an awake row `s` snoozes again, and the row drops to the bottom.
        press(.char("s"))
        XCTAssertEqual(model.rows.last?.id, napping)
        XCTAssertEqual(model.snoozedCount, 1)
    }

    func testSnoozeWordingAndSuccess() {
        let waiting = backend.addTask("waiting", state: .waiting, priority: 1)
        let started = backend.addTask("started", started: true, priority: 2)
        let plain = backend.addTask("plain", priority: 3)
        makeModel()
        // Started work leads the list, so the started task is first.
        XCTAssertEqual(model.selected, started)
        press(.char("s"))
        XCTAssertEqual(model.notice, "A started task cannot be snoozed. Complete or drop it first.")
        press(ListKeyEvent(.down))
        XCTAssertNil(model.notice, "a key clears the old notice")
        XCTAssertEqual(model.selected, waiting)
        press(.char("s"))
        XCTAssertEqual(model.notice, "Waiting tasks keep their chase date. Change the chase date instead.")
        press(ListKeyEvent(.down))
        XCTAssertEqual(model.selected, plain)
        press(.char("s"))
        XCTAssertNil(model.notice)
        XCTAssertFalse(titles.contains("plain"))
    }

    func testDropRemovesTheRowAndRefreshes() {
        let a = backend.addTask("a")
        backend.addTask("b")
        makeModel()
        press(.char("x"))
        XCTAssertEqual(backend.log, ["drop \(a)"])
        XCTAssertEqual(titles, ["b"])
        XCTAssertEqual(selectedTitle, "b")
        press(.char("x", isRepeat: true))
        XCTAssertEqual(titles, ["b"], "held x drops once")
    }

    func testPlainKeysClearTheAppNotice() {
        backend.addTask("a")
        makeModel()
        model.appNotice = "Undid: complete task"
        press(ListKeyEvent(.down))
        XCTAssertNil(model.appNotice)
        XCTAssertTrue(intents.contains(.clearAppNotice))
    }

    func testShellKeysBecomeIntents() {
        backend.addTask("a")
        makeModel()
        press(ListKeyEvent(.tab, characters: "\t"))
        press(ListKeyEvent(.other, characters: "?", shift: true))
        XCTAssertEqual(intents.filter { $0 != .clearAppNotice }, [.toggleTriage, .toggleShortcuts])
        XCTAssertFalse(model.handleListKey(ListKeyEvent(.other, characters: "s", control: true)))
    }

    // MARK: Search

    func testSearchFlow() {
        backend.addTask("buy milk")
        backend.addTask("call ana")
        makeModel()
        press(ListKeyEvent(.other, characters: "k", command: true))
        XCTAssertEqual(model.focus, .search)
        XCTAssertTrue(model.editingText)

        model.searchText = "milk"
        model.searchTextChanged("milk")
        XCTAssertEqual(titles, ["buy milk"])

        // ↵ in search returns to the list and never completes (R26).
        model.submitSearch()
        XCTAssertEqual(model.focus, .list)
        XCTAssertEqual(titles, ["buy milk"])
        XCTAssertTrue(commits.isEmpty)

        model.focusSearch()
        model.cancelSearch()
        XCTAssertEqual(model.focus, .list)
        XCTAssertEqual(model.query, "")
        XCTAssertEqual(model.searchText, "")
        XCTAssertEqual(titles.count, 2)
    }

    func testArrowsWhileSearchingMoveTheList() {
        backend.addTask("a")
        backend.addTask("b")
        makeModel()
        model.focusSearch()
        XCTAssertTrue(model.handleSearchKey(ListKeyEvent(.down)))
        XCTAssertEqual(selectedTitle, "b")
        XCTAssertEqual(model.focus, .search)
        XCTAssertFalse(model.handleSearchKey(.char("j")), "letters type into the field")
    }

    func testTypingRefiltersOnceWhenTheFieldRests() {
        backend.addTask("buy milk")
        backend.addTask("call ana")
        makeModel()
        let held = holdSearches()
        model.focusSearch()
        for text in ["m", "mi", "mil", "milk"] {
            model.searchText = text
            model.searchTextChanged(text)
        }
        XCTAssertEqual(model.searchText, "milk", "the field shows every keystroke")
        XCTAssertEqual(model.query, "", "nothing is sent while typing")
        XCTAssertEqual(titles.count, 2)
        XCTAssertEqual(held().count, 4)

        held().dropLast().forEach { $0() }
        XCTAssertEqual(model.query, "", "a superseded send does nothing")
        XCTAssertEqual(titles.count, 2)
        held().last?()
        XCTAssertEqual(model.query, "milk")
        XCTAssertEqual(titles, ["buy milk"])
    }

    func testKeysInSearchActOnTextNotYetSent() {
        backend.addTask("buy milk")
        backend.addTask("call ana")
        backend.addTask("call bo")
        makeModel()
        let held = holdSearches()
        model.focusSearch()
        model.searchText = "call"
        model.searchTextChanged("call")
        XCTAssertTrue(model.handleSearchKey(ListKeyEvent(.down)))
        XCTAssertEqual(model.query, "call", "the arrow sent the waiting text first")
        XCTAssertEqual(titles, ["call ana", "call bo"])
        XCTAssertEqual(selectedTitle, "call bo")

        model.searchText = "call a"
        model.searchTextChanged("call a")
        model.submitSearch()
        XCTAssertEqual(model.focus, .list)
        XCTAssertEqual(titles, ["call ana"], "↵ sent it too")
        XCTAssertTrue(commits.isEmpty, "and completed nothing")
        held().forEach { $0() }
        XCTAssertEqual(titles, ["call ana"], "the held sends are spent")
    }

    func testEscDropsTextNotYetSent() {
        backend.addTask("buy milk")
        backend.addTask("call ana")
        makeModel()
        let held = holdSearches()
        model.focusSearch()
        model.searchText = "zzz"
        model.searchTextChanged("zzz")
        model.cancelSearch()
        XCTAssertEqual(model.focus, .list)
        XCTAssertEqual(model.searchText, "", "the field empties")
        XCTAssertEqual(model.query, "")
        held().forEach { $0() }
        XCTAssertEqual(model.query, "", "the dropped text is never sent")
        XCTAssertEqual(titles.count, 2)
    }

    func testTypingBackToTheShownQuerySendsNothing() {
        backend.addTask("buy milk")
        backend.addTask("call ana")
        makeModel()
        let held = holdSearches()
        model.searchText = "m"
        model.searchTextChanged("m")
        model.searchText = ""
        model.searchTextChanged("")
        held().forEach { $0() }
        XCTAssertEqual(model.query, "")
        XCTAssertEqual(titles.count, 2)
    }

    func testEmptySearchResultMakesTheSearchingEmptyState() {
        backend.addTask("a")
        makeModel()
        model.searchTextChanged("zzz")
        XCTAssertTrue(model.rows.isEmpty)
        XCTAssertTrue(model.searching)
    }

    // MARK: Composer

    func testComposerFilesIntoTheViewedProject() {
        backend.addTask("existing", project: "pr-home")
        makeModel()
        model.chooseFilter(.project("pr-home"))
        press(.char("n"))
        XCTAssertEqual(model.focus, .composer)
        model.composerText = "fix the tap"
        model.submitComposer()
        XCTAssertEqual(model.composerText, "")
        XCTAssertEqual(model.focus, .composer, "stays ready for the next line")
        XCTAssertTrue(backend.log.last!.hasPrefix("capture-in pr-home"))
        XCTAssertTrue(titles.contains("fix the tap"), "the new task shows in the project view")
    }

    func testComposerOutsideAProjectIsAPlainCapture() {
        makeModel()
        model.composerText = "buy milk"
        model.submitComposer()
        XCTAssertTrue(backend.log.last!.hasPrefix("capture "))
    }

    func testIdleComposerDoesNothing() {
        makeModel()
        model.composerText = "   "
        model.submitComposer()
        model.composerText = "half typed"
        model.submitComposer(isComposing: true)
        XCTAssertEqual(backend.log, [])
        XCTAssertEqual(model.composerText, "half typed")
    }

    func testComposerRefusalClearsTheTextAndShowsWhy() {
        makeModel()
        backend.failNextWrite = "disk full"
        model.composerText = "x"
        model.submitComposer()
        XCTAssertEqual(model.composerText, "")
        XCTAssertEqual(model.notice, "disk full")
    }

    func testEscapeInTheComposerClearsAndReturnsToTheList() {
        makeModel()
        model.focusComposer()
        model.composerText = "draft"
        model.cancelComposer()
        XCTAssertEqual(model.composerText, "")
        XCTAssertEqual(model.focus, .list)
    }

    // MARK: Delegate picker

    func testDelegatePickerFlow() {
        let a = backend.addTask("delegate me")
        makeModel()
        press(.char("d"))
        XCTAssertNotNil(model.delegatePicker)
        XCTAssertTrue(model.editingText)
        XCTAssertEqual(model.delegatePicker?.matches.map(\.name), ["Ana", "Dmitri", "Priya", "Sam Okafor"])

        // Keys go to the picker, not the list.
        press(.char("s"))
        XCTAssertEqual(model.delegatePicker?.query, "s")
        XCTAssertEqual(model.delegatePicker?.matches.map(\.name), ["Sam Okafor"])
        press(ListKeyEvent(.delete, characters: "\u{7f}"))
        XCTAssertEqual(model.delegatePicker?.query, "")
        press(ListKeyEvent(.down))
        press(ListKeyEvent(.down))
        press(ListKeyEvent(.up))
        XCTAssertEqual(model.delegatePicker?.selected, 1)
        for _ in 0..<10 { press(ListKeyEvent(.down, isRepeat: true)) }
        XCTAssertEqual(model.delegatePicker?.selected, 3, "clamped to the last match")
        press(ListKeyEvent(.up))
        press(ListKeyEvent(.up))
        press(ListKeyEvent(.returnKey, isRepeat: true))
        XCTAssertNotNil(model.delegatePicker, "a held ↵ does not confirm")
        press(ListKeyEvent(.returnKey))
        XCTAssertNil(model.delegatePicker)
        XCTAssertEqual(backend.log, ["delegate \(a) p-dmitri"])
        XCTAssertTrue(intents.contains(.dataChanged))
        XCTAssertEqual(model.rows.first?.displayMeta.contains("→ Dmitri"), true)
    }

    func testDelegateRefusals() {
        let waiting = backend.addTask("w", state: .waiting)
        makeModel()
        XCTAssertEqual(model.selected, waiting)
        press(.char("d"))
        XCTAssertNil(model.delegatePicker)
        XCTAssertEqual(model.notice, "That task is already waiting on someone. Pick another task.")

        backend.persons = []
        backend.addTask("active", priority: 1)
        backend.reload()
        model.reload()
        press(ListKeyEvent(.up))
        press(.char("d"))
        XCTAssertEqual(model.notice, "There is no one to delegate to. Add someone in People first.")

        backend.persons = [TaskList.Person(id: "p", name: "P")]
        model.chooseFilter(.inbox)
        press(.char("d"))
        XCTAssertEqual(model.notice, "Select a task first.")
    }

    func testEscapeCancelsThePickerAndTheShellCanCloseIt() {
        backend.addTask("a")
        makeModel()
        press(.char("d"))
        press(ListKeyEvent(.escape))
        XCTAssertNil(model.delegatePicker)
        press(.char("d"))
        model.closeDelegatePicker()
        XCTAssertNil(model.delegatePicker)
        XCTAssertFalse(model.editingText)
    }

    // MARK: WIP meter

    func testWipMeterStepsClampsAndReportsRefusals() {
        makeModel()
        model.adjustCap(1)
        XCTAssertEqual(model.wip.cap, 4)
        backend.cap = 32
        backend.reload()
        model.reload()
        model.adjustCap(1)
        XCTAssertEqual(model.wip.cap, 32, "clamped to 32, no write")
        backend.failNextWrite = "store is read-only"
        model.adjustCap(-1)
        XCTAssertEqual(model.wip.cap, 32)
        XCTAssertEqual(model.notice, "Could not change the WIP cap. store is read-only")
        backend.cap = 1
        backend.reload()
        model.reload()
        model.adjustCap(-1)
        XCTAssertEqual(model.wip.cap, 1)
    }

    // MARK: Drop

    func testDropOntoTargets() {
        let task = backend.addTask("report", project: "pr-planning", section: "se-roadmap")
        makeModel()

        XCTAssertEqual(model.drop(taskID: task, on: .project("pr-planning")), .unchanged)
        XCTAssertEqual(model.drop(taskID: task, on: .project("pr-old")), .refused("That project is archived. Restore it first."))
        XCTAssertEqual(model.displayedNotice?.style, .error, "a refused drop stays an error")
        XCTAssertEqual(model.appNotice, "That project is archived. Restore it first.")

        XCTAssertEqual(model.drop(taskID: task, on: .project("pr-sync")), .moved(notice: nil))
        XCTAssertNil(model.appNotice)
        XCTAssertEqual(backend.tasks[task]?.project, "pr-sync")
        XCTAssertNil(backend.tasks[task]?.section, "a drop leaves the old section")

        XCTAssertEqual(model.drop(taskID: task, on: .inbox), .moved(notice: "Removed from Sync; still open under All"))
        XCTAssertEqual(model.notice, "Removed from Sync; still open under All")
        XCTAssertEqual(model.displayedNotice?.style, .info, "a successful drop is a confirmation, not an error")
        XCTAssertEqual(model.drop(taskID: task, on: .inbox), .unchanged)
        XCTAssertEqual(model.drop(taskID: "missing", on: .inbox), .unchanged)
    }

    func testDraggedTaskRoundTripsThroughThePasteboardEncoding() throws {
        let payload = TaskList.DraggedTask(id: "01X", title: "**a**")
        let data = try XCTUnwrap(payload.pasteboardData())
        XCTAssertEqual(try JSONDecoder().decode(TaskList.DraggedTask.self, from: data), payload)
    }

    /// What the AppKit drag source writes is what SwiftUI's
    /// `dropDestination(for: DraggedTask.self)` decodes (it loads through an
    /// item provider with the `CodableRepresentation`).
    func testDropDestinationDecodesTheDragSourcePayload() async throws {
        let payload = TaskList.DraggedTask(id: "01X", title: "Write *report*")
        let data = try XCTUnwrap(payload.pasteboardData())
        let provider = NSItemProvider()
        provider.registerDataRepresentation(forTypeIdentifier: TaskList.DraggedTask.pasteboardType.rawValue, visibility: .all) { completion in
            completion(data, nil)
            return nil
        }
        let decoded: TaskList.DraggedTask = try await withCheckedThrowingContinuation { continuation in
            _ = provider.loadTransferable(type: TaskList.DraggedTask.self) { continuation.resume(with: $0) }
        }
        XCTAssertEqual(decoded, payload)
    }

    // MARK: Menus and intents

    func testTaskMenuCommands() {
        let a = backend.addTask("a", priority: 4)
        makeModel()
        model.taskMenu(a, .setPriority(1))
        XCTAssertEqual(model.rows.first?.priority, "P1")
        model.taskMenu(a, .setDueToday)
        XCTAssertEqual(model.rows.first?.dueLabel, "Today")
        XCTAssertEqual(model.rows.first?.dueTone, .today)
        XCTAssertFalse(model.rows.first!.meta.contains("due"), "the date is its own field now")
        model.taskMenu(a, .complete)
        XCTAssertEqual(model.completing, [a], "Complete animates from the menu too")
        commits.forEach { $0() }
        XCTAssertTrue(model.rows.isEmpty)
    }

    func testDoubleClickAndHeaderActionsRaiseIntents() {
        let a = backend.addTask("a")
        makeModel()
        model.openDetails(a)
        model.send(.openSectionEditor(projectID: "pr-home"))
        model.send(.changeIcon(.section("se-roadmap")))
        XCTAssertEqual(intents.filter { $0 != .clearAppNotice }, [
            .openDetails(taskID: a), .openSectionEditor(projectID: "pr-home"), .changeIcon(.section("se-roadmap")),
        ])
    }

    func testProjectColour() {
        makeModel()
        model.setProjectColor("pr-home", color: "#7A5C7E")
        XCTAssertEqual(backend.projects.first { $0.id == "pr-home" }?.color, "#7A5C7E")
        model.setProjectColor("pr-home", color: nil)
        XCTAssertNil(backend.projects.first { $0.id == "pr-home" }?.color)
    }

    // MARK: Snapshot handling

    func testProjectViewInterleavesHeadingsAndCountsSlots() {
        backend.addTask("loose", project: "pr-planning")
        backend.addTask("hire", project: "pr-planning", section: "se-hiring")
        backend.addTask("plan", project: "pr-planning", section: "se-roadmap")
        makeModel()
        model.chooseFilter(.project("pr-planning"))
        XCTAssertEqual(model.title, "Planning")
        XCTAssertEqual(model.projectHeader?.folder, "Work")
        XCTAssertEqual(titles, ["plan", "hire", "loose"], "section order, unsectioned last")
        // The empty Reviews section keeps its heading, and an "Add section"
        // gap sits at every boundary between sections.
        XCTAssertEqual(model.slots, [
            .addSection(after: nil),
            .heading(TaskList.HeadingRow(at: 0, section: "se-roadmap", name: "Roadmap", icon: "tabler:route")),
            .task(0),
            .addSection(after: "se-roadmap"),
            .heading(TaskList.HeadingRow(at: 1, section: "se-reviews", name: "Reviews", icon: "tabler:eye")),
            .addSection(after: "se-reviews"),
            .heading(TaskList.HeadingRow(at: 1, section: "se-hiring", name: "Hiring", icon: nil)),
            .task(1),
            .addSection(after: "se-hiring"),
            .heading(TaskList.HeadingRow(at: 2, section: nil, name: "No section", icon: nil)),
            .task(2),
        ])
        XCTAssertEqual(model.summary, "3 open tasks", "the header counts task rows, never headings")
    }

    func testProjectHeaderCountsOnlyTasksWithTwoSectionsAndAnUnsectionedTask() {
        backend.addTask("a", project: "pr-planning", section: "se-roadmap")
        backend.addTask("b", project: "pr-planning", section: "se-roadmap")
        backend.addTask("c", project: "pr-planning", section: "se-hiring")
        backend.addTask("d", project: "pr-planning", section: "se-hiring")
        backend.addTask("loose", project: "pr-planning")
        makeModel()
        model.chooseFilter(.project("pr-planning"))
        XCTAssertEqual(model.slots.filter { !$0.isSectionInsert }.count, 9,
                       "5 tasks and 4 headings (3 sections, one empty, and No section)")
        XCTAssertEqual(model.summary, "5 open tasks")
    }

    // MARK: Composer on Today

    func testTheTodayComposerDatesTasksTodayAndOtherListsDoNot() {
        makeModel()
        model.chooseFilter(.today)
        model.composerText = "ring the plumber"
        model.submitComposer()
        let today = backend.tasks.values.first { $0.title == "ring the plumber" }
        XCTAssertEqual(today?.dueOn, backend.today)
        XCTAssertTrue(titles.contains("ring the plumber"), "it shows on Today")
        model.chooseFilter(.all)
        model.composerText = "ring the electrician"
        model.submitComposer()
        XCTAssertNil(backend.tasks.values.first { $0.title == "ring the electrician" }?.dueOn)
    }

    // MARK: Inline sections

    func testSectionGapsShowOnlyInAProjectViewAndNotWhileSearching() {
        backend.addTask("hire", project: "pr-planning", section: "se-hiring")
        makeModel()
        XCTAssertFalse(model.slots.contains { $0.isSectionInsert }, "flat views have no gaps")
        model.chooseFilter(.project("pr-planning"))
        XCTAssertTrue(model.slots.contains(.addSection(after: nil)))
        model.searchTextChanged("hire")
        XCTAssertFalse(model.slots.contains { $0.isSectionInsert }, "a search hides the gaps")
        XCTAssertEqual(model.headings.map(\.name), ["Hiring"], "and the empty sections")
    }

    func testAGapOpensTheFieldAndEnterAddsTheSectionThere() {
        backend.addTask("hire", project: "pr-planning", section: "se-hiring")
        makeModel()
        model.chooseFilter(.project("pr-planning"))
        let before = model.slotsRevision
        model.beginSectionDraft(after: "se-roadmap")
        XCTAssertNotEqual(model.slotsRevision, before, "the table reloads for the field")
        XCTAssertTrue(model.slots.contains(.sectionDraft(after: "se-roadmap")))
        XCTAssertFalse(model.slots.contains(.addSection(after: "se-roadmap")), "the field replaces its gap")
        XCTAssertTrue(model.editingText, "undo stands aside while naming")

        XCTAssertTrue(model.commitSectionDraft("  Budget "))
        XCTAssertNil(model.sectionDraft)
        XCTAssertFalse(model.editingText)
        XCTAssertEqual(model.focus, .list, "the keyboard goes back to the list")
        XCTAssertEqual(model.headings.compactMap { $0.section == nil ? nil : $0.name },
                       ["Roadmap", "Budget", "Reviews", "Hiring"])
        XCTAssertTrue(intents.contains(.dataChanged))
    }

    func testARefusedNameKeepsTheFieldOpenWithTheReason() {
        makeModel()
        model.chooseFilter(.project("pr-planning"))
        model.beginSectionDraft(after: nil)
        XCTAssertFalse(model.commitSectionDraft("roadmap"), "names are unique ignoring case")
        XCTAssertEqual(model.sectionDraft, TaskList.SectionPlace(after: nil))
        XCTAssertEqual(model.notice, "A section with that name already exists. Pick another name.")
        XCTAssertTrue(model.commitSectionDraft("Next  week"))
        XCTAssertNil(model.notice)
        XCTAssertEqual(model.headings.first?.name, "Next week", "spaces are fine; runs collapse")
    }

    func testEscapeOrAnEmptyNameClosesTheFieldWithoutASection() {
        makeModel()
        model.chooseFilter(.project("pr-planning"))
        let count = model.headings.count
        model.beginSectionDraft(after: nil)
        model.cancelSectionDraft()
        XCTAssertNil(model.sectionDraft)
        model.beginSectionDraft(after: nil)
        XCTAssertTrue(model.commitSectionDraft("   "))
        XCTAssertNil(model.sectionDraft)
        XCTAssertEqual(model.headings.count, count)
    }

    func testTheHeaderButtonOpensTheFieldAfterTheLastSection() {
        makeModel()
        model.chooseFilter(.project("pr-planning"))
        model.beginSectionDraftAtEnd()
        XCTAssertEqual(model.sectionDraft, TaskList.SectionPlace(after: "se-hiring"))
        XCTAssertEqual(model.slots.last, .sectionDraft(after: "se-hiring"))
        model.chooseFilter(.project("pr-sync"))
        XCTAssertNil(model.sectionDraft, "a draft belongs to its project")
    }

    func testAProjectWithoutSectionsGetsOneGapAtTheTop() {
        backend.addTask("loose", project: "pr-home")
        makeModel()
        model.chooseFilter(.project("pr-home"))
        XCTAssertEqual(model.slots, [.addSection(after: nil), .task(0)])
        model.beginSectionDraftAtEnd()
        XCTAssertEqual(model.slots, [.sectionDraft(after: nil), .task(0)])
    }

    // MARK: Completion sound

    func testCompletingATaskSoundsOnceAtTheMomentOfCompletion() {
        let a = backend.addTask("a", priority: 1)
        let b = backend.addTask("b", priority: 2)
        makeModel()
        var sounds = 0
        model.onComplete = { sounds += 1 }
        model.complete(a)
        XCTAssertEqual(sounds, 1, "before the animation commits")
        model.complete(a)
        XCTAssertEqual(sounds, 1, "a row already completing stays quiet")
        model.reduceMotion = true
        model.complete(b)
        XCTAssertEqual(sounds, 2, "Reduce Motion completes at once, with the sound")
    }

    // MARK: Drag and drop in a project view

    func testADraggedSectionLandsOnTheNearestBoundary() {
        let h = { (at: Int, section: String?) in TaskList.HeadingRow(at: at, section: section, name: section ?? "No section") }
        // [gap] A t0 [gap] B t1 t2 [gap] (No section) t3
        let slots: [TaskList.Slot] = [
            .addSection(after: nil), .heading(h(0, "A")), .task(0),
            .addSection(after: "A"), .heading(h(1, "B")), .task(1), .task(2),
            .addSection(after: "B"), .heading(h(3, nil)), .task(3),
        ]
        XCTAssertEqual(TaskList.sectionDrop(slots: slots, proposedRow: 0, dragged: "B").map { [$0.row, $0.position] }, [1, 0],
                       "at the top: before A")
        XCTAssertEqual(TaskList.sectionDrop(slots: slots, proposedRow: 9, dragged: "A").map { [$0.row, $0.position] }, [8, 1],
                       "near No section: after B, never past it")
        XCTAssertEqual(TaskList.sectionDrop(slots: slots, proposedRow: 5, dragged: "A").map { [$0.row, $0.position] }, [4, 0],
                       "the dragged section is not counted")
        XCTAssertNil(TaskList.sectionDrop(slots: [.addSection(after: nil), .task(0)], proposedRow: 0, dragged: "A"))
        // Without No section the end is a boundary too.
        let open: [TaskList.Slot] = [.heading(h(0, "A")), .task(0), .heading(h(1, "B")), .task(1)]
        XCTAssertEqual(TaskList.sectionDrop(slots: open, proposedRow: 4, dragged: "A").map { [$0.row, $0.position] }, [4, 1])
    }

    func testADroppedTaskJoinsTheSectionAboveIt() {
        let h = { (at: Int, section: String?) in TaskList.HeadingRow(at: at, section: section, name: section ?? "No section") }
        let slots: [TaskList.Slot] = [
            .addSection(after: nil), .heading(h(0, "A")), .task(0),
            .addSection(after: "A"), .heading(h(1, nil)), .task(1),
        ]
        XCTAssertNil(TaskList.taskDropSection(slots: slots, row: 0), "above every heading: nowhere")
        XCTAssertEqual(TaskList.taskDropSection(slots: slots, row: 1)?.section, "A")
        XCTAssertEqual(TaskList.taskDropSection(slots: slots, row: 3)?.section, "A", "a gap belongs to the section above")
        XCTAssertEqual(TaskList.taskDropSection(slots: slots, row: 5)?.section.flatMap { $0 }, nil)
        XCTAssertEqual(TaskList.taskDropSection(slots: slots, row: 99)?.row, 5, "clamped to the list")
    }

    func testDraggingATaskOffersNoSectionWhenEveryTaskHasOne() {
        let task = backend.addTask("hire", project: "pr-planning", section: "se-hiring")
        makeModel()
        model.chooseFilter(.project("pr-planning"))
        let isNoSection: (TaskList.Slot) -> Bool = { if case let .heading(h) = $0 { h.section == nil } else { false } }
        XCTAssertFalse(model.slots.contains(where: isNoSection), "no loose tasks, no No section")
        model.draggingTaskID = task
        XCTAssertTrue(model.slots.last.map(isNoSection) ?? false, "the drag adds it at the end")
        let row = model.slots.count - 1
        XCTAssertEqual(TaskList.taskDropSection(slots: model.slots, row: row)?.section.flatMap { $0 }, nil)
        model.assignSection(task: task, section: nil)
        XCTAssertNil(backend.tasks[task]?.section)
        XCTAssertNil(model.draggingTaskID)
        XCTAssertEqual(model.slots.filter(isNoSection).count, 1, "now real loose work has its heading")
    }

    func testMoveSectionAndAssignSectionGoThroughTheBackend() {
        let task = backend.addTask("hire", project: "pr-planning", section: "se-hiring")
        makeModel()
        model.chooseFilter(.project("pr-planning"))
        model.moveSection("se-hiring", to: 0)
        XCTAssertEqual(model.headings.compactMap(\.section), ["se-hiring", "se-roadmap", "se-reviews"])
        model.assignSection(task: task, section: "se-reviews")
        XCTAssertEqual(backend.tasks[task]?.section, "se-reviews")
        model.assignSection(task: task, section: nil)
        XCTAssertNil(backend.tasks[task]?.section)
        XCTAssertTrue(intents.contains(.dataChanged))
    }

    func testRenameProjectGoesThroughTheBackend() {
        makeModel()
        XCTAssertNil(model.renameProject("pr-home", to: " House "))
        XCTAssertEqual(backend.projects.first { $0.id == "pr-home" }?.name, "House")
        XCTAssertNil(model.renameProject("pr-home", to: "Big house"))
        XCTAssertEqual(backend.projects.first { $0.id == "pr-home" }?.name, "Big house")
        XCTAssertNotNil(model.renameProject("pr-home", to: "   "))
    }

    func testFilterTitlesAndSummary() {
        XCTAssertEqual(TaskList.title(for: .all, project: nil), "All tasks")
        XCTAssertEqual(TaskList.title(for: .inbox, project: nil), "Inbox")
        XCTAssertEqual(TaskList.title(for: .today, project: nil), "Today")
        XCTAssertEqual(TaskList.title(for: .waiting, project: nil), "Waiting")
        XCTAssertEqual(TaskList.summary(count: 0), "No open tasks")
        XCTAssertEqual(TaskList.summary(count: 1), "1 open task")
    }

    func testRowMetaIsShownAsRustBuiltIt() {
        func row(_ meta: String) -> TaskList.Row {
            TaskList.Row(id: "1", title: "t", titleSpans: [], meta: meta, priority: "P2")
        }
        XCTAssertEqual(row("").displayMeta, "")
        XCTAssertEqual(row("by Fri · Work").displayMeta, "by Fri · Work")
        XCTAssertEqual(row("P2 Launch").displayMeta, "P2 Launch", "a project may start with P2")
        XCTAssertEqual(row("P2").priorityLevel, 2)
    }

    func testSnapshotFieldsOnlyChangeWhenTheBackendChangesThem() {
        backend.addTask("a")
        makeModel()
        let revision = model.rowsRevision
        model.reload()
        XCTAssertEqual(model.rowsRevision, revision, "an unchanged snapshot does not reload rows")
        press(ListKeyEvent(.down))
        XCTAssertEqual(model.rowsRevision, revision, "a selection move does not reload rows")
    }

    func testClickSelectsAndLeavesSearch() {
        backend.addTask("a")
        let b = backend.addTask("b")
        makeModel()
        model.focusSearch()
        model.select(b)
        XCTAssertEqual(model.selected, b)
        XCTAssertEqual(model.focus, .list)
        model.select("missing")
        XCTAssertEqual(model.selected, b)
    }

    func testFiftyThousandRowsBuildAndMove() {
        let big = MockListBackend(taskCount: 50_000)
        let model = TaskListScreenModel(backend: big)
        XCTAssertEqual(model.rows.count, 50_000)
        let start = Date()
        for _ in 0..<200 { model.handleListKey(ListKeyEvent(.down, isRepeat: true)) }
        XCTAssertLessThan(Date().timeIntervalSince(start) / 200, 0.005, "a selection move stays cheap at 50k")
    }

    func testListHeaderDrawsTheNowStripOnProjectAndPlainFilters() {
        backend.addTask("a")
        makeModel()
        model.nowStrip = .canned(.current)
        for filter: TaskList.ViewFilter in [.all, .today, .project("pr-planning")] {
            model.chooseFilter(filter)
            model.nowStrip = .canned(.current)
            // Baseline: the same header with no strip.
            let host = NSHostingView(rootView: ListHeader(model: model).frame(width: 900))
            host.frame = NSRect(x: 0, y: 0, width: 900, height: 400)
            host.layoutSubtreeIfNeeded()
            let plain = NSHostingView(rootView: ScreenHeader(title: model.title).frame(width: 900))
            plain.frame = host.frame
            plain.layoutSubtreeIfNeeded()
            XCTAssertGreaterThan(host.fittingSize.height, plain.fittingSize.height + 40,
                                 "\(filter): the strip (76 pt minimum) sits above the title")
        }
    }

    // MARK: Repeat

    func testTheRepeatLabelPassesThroughToTheRow() {
        let water = backend.addTask("Water the plants", repeatLabel: "every 3 days")
        let taxes = backend.addTask("File the taxes")
        makeModel()
        XCTAssertEqual(model.rows.first { $0.id == water }?.repeatLabel, "every 3 days")
        XCTAssertEqual(model.rows.first { $0.id == taxes }?.repeatLabel, "")
    }

    func testARepeatingRowDrawsTheIconAndRuleAfterTheBlockAndProject() {
        let row = TaskList.Row(
            id: "1", title: "Water the plants", titleSpans: [InlineSpanModel(text: "Water the plants")],
            meta: "Home", priority: "P3", blockLabel: "Today 15:00", blockKind: .admin, repeatLabel: "every 3 days")
        let cell = TaskRowCell(frame: NSRect(x: 0, y: 0, width: 800, height: PaperInk.listRowHeight))
        cell.configure(.init(row: row, selected: false, completingSince: nil))
        XCTAssertEqual(cell.drawnTexts.meta, "● Today 15:00 · Home · \u{FFFC} every 3 days",
                       "the repeat icon, then the rule, after the block and the project")
        XCTAssertTrue(TaskRowCell.hasMetaLine(row))
        var bare = row
        bare.meta = ""
        bare.blockLabel = ""
        XCTAssertTrue(TaskRowCell.hasMetaLine(bare), "the rule alone earns the second line")
        XCTAssertNotNil(TablerIcons.image(TaskRowCell.repeatIcon), "the Tabler repeat icon exists")
    }

    func testARowWithAnEmptyRepeatLabelDrawsNoRepeatElement() {
        let row = TaskList.Row(
            id: "1", title: "File the taxes", titleSpans: [InlineSpanModel(text: "File the taxes")],
            meta: "Home", priority: "P3", blockLabel: "Today 15:00", blockKind: .admin)
        XCTAssertEqual(row.repeatLabel, "")
        let cell = TaskRowCell(frame: NSRect(x: 0, y: 0, width: 800, height: PaperInk.listRowHeight))
        cell.configure(.init(row: row, selected: false, completingSince: nil))
        XCTAssertEqual(cell.drawnTexts.meta, "● Today 15:00 · Home", "exactly as before")
        XCTAssertFalse(cell.drawnTexts.meta.contains("\u{FFFC}"))
        var bare = row
        bare.meta = ""
        bare.blockLabel = ""
        XCTAssertFalse(TaskRowCell.hasMetaLine(bare))
    }

    func testDayItemsCarryTheRepeatLabelAndDrawTheIconOnlyWhenSet() {
        let item = DayItemRow(taskId: "a", title: "Water the plants", minutes: 15, proposed: false,
                              repeatLabel: "every 3 days")
        XCTAssertTrue(DayItemRowView.showsRepeat(item))
        let plain = DayItemRow(taskId: "b", title: "File the taxes", minutes: 15, proposed: false)
        XCTAssertEqual(plain.repeatLabel, "")
        XCTAssertFalse(DayItemRowView.showsRepeat(plain))
    }
}

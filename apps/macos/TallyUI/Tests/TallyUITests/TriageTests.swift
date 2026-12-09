import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

@MainActor
final class TriageTests: XCTestCase {
    private let day = TriageWaitingDay(2026, 11, 25)

    private func backend(persons: [MockTriageBackend.Person] = [], projects: [MockTriageBackend.Project] = [], sections: [MockTriageBackend.Section] = []) -> MockTriageBackend {
        MockTriageBackend(
            tasks: [
                .init(id: "A", title: "first", createdAt: 1),
                .init(id: "B", title: "second", createdAt: 2),
            ],
            projects: projects, sections: sections, persons: persons, today: day
        )
    }

    private func key(_ k: String, _ ch: String? = nil, repeat isRepeat: Bool = false) -> TriageWaitingKeystroke {
        TriageWaitingKeystroke(key: k, keyChar: ch, isRepeat: isRepeat)
    }

    // MARK: Routing (route_triage_key)

    func testShortcutsRouteWithThePickerClosed() {
        let expected: [(String, TriageKey)] = [
            ("enter", .accept), ("escape", .escape), ("1", .priority(1)), ("4", .priority(4)),
            ("t", .dueToday), ("s", .snooze), ("x", .drop), ("p", .project), ("g", .section), ("d", .delegate),
        ]
        for (k, command) in expected {
            XCTAssertEqual(routeTriageKey(k, keyChar: k, pickerOpen: false), .command(command), k)
        }
        XCTAssertEqual(routeTriageKey("up", keyChar: nil, pickerOpen: false), .idle)
        XCTAssertEqual(routeTriageKey("q", keyChar: "q", pickerOpen: false), .idle)
    }

    func test_triage_s_snoozes_g_section_n_unbound() {
        XCTAssertEqual(routeTriageKey("s", keyChar: "s", pickerOpen: false), .command(.snooze))
        XCTAssertEqual(routeTriageKey("g", keyChar: "g", pickerOpen: false), .command(.section))
        XCTAssertEqual(routeTriageKey("n", keyChar: "n", pickerOpen: false), .idle)
        // Through the screen: `s` snoozes (and advances), `n` does nothing.
        let model = TriageScreenModel(backend: backend())
        model.enter()
        XCTAssertFalse(model.press(key("n", "n")))
        XCTAssertEqual(model.snapshot.current?.id, "A")
        XCTAssertTrue(model.press(key("s", "s")))
        XCTAssertEqual(model.snapshot.current?.id, "B")
    }

    func testPickerOwnsPrintableKeysIncludingShortcutLetters() {
        for k in ["p", "s", "g", "d", "x", "1"] {
            XCTAssertEqual(routeTriageKey(k, keyChar: k, pickerOpen: true), .text(k))
        }
        XCTAssertEqual(routeTriageKey("backspace", keyChar: nil, pickerOpen: true), .backspace)
        XCTAssertEqual(routeTriageKey("enter", keyChar: "\r", pickerOpen: true), .command(.accept))
        XCTAssertEqual(routeTriageKey("escape", keyChar: nil, pickerOpen: true), .command(.escape))
        XCTAssertEqual(routeTriageKey("down", keyChar: nil, pickerOpen: true), .command(.pickerDown))
        XCTAssertEqual(routeTriageKey("up", keyChar: nil, pickerOpen: true), .command(.pickerUp))
    }

    // MARK: Mock mirrors TriageViewModel

    func testQueueStartsAtTheOldestVisibleTaskAndHidesFutureSnoozes() {
        let mock = MockTriageBackend(tasks: [
            .init(id: "N", title: "newer", createdAt: 20),
            .init(id: "H", title: "hidden", createdAt: 1, snoozedUntil: day.adding(days: 1)),
            .init(id: "O", title: "oldest", createdAt: 5),
        ], today: day)
        let snap = mock.refresh()
        XCTAssertEqual(snap.current?.id, "O")
        XCTAssertEqual(snap.remaining, 2)
    }

    func testAcceptAndDropAdvance() {
        let mock = backend()
        XCTAssertEqual(mock.handle(.accept).action, .changed)
        XCTAssertEqual(mock.task("A")?.state, .active)
        XCTAssertEqual(mock.snapshot().current?.id, "B")
        XCTAssertEqual(mock.handle(.drop).action, .changed)
        XCTAssertEqual(mock.task("B")?.state, .dropped)
        XCTAssertNil(mock.snapshot().current)
        XCTAssertEqual(mock.snapshot().remaining, 0)
    }

    func testSnoozeIsReturnedForTheViewToDispatch() {
        let mock = backend()
        XCTAssertEqual(mock.handle(.snooze).action, .snooze("A"))
        XCTAssertEqual(mock.snapshot().current?.id, "A", "the view model must not dispatch snooze")
        XCTAssertEqual(try mock.snoozeTomorrow(id: "A").current?.id, "B")
    }

    func testFailedCommandKeepsTheTaskAndReportsTheError() {
        let mock = backend()
        mock.refuseWritesWith = "disk full"
        XCTAssertNil(mock.handle(.accept).action)
        let snap = mock.snapshot()
        XCTAssertEqual(snap.current?.id, "A")
        XCTAssertEqual(snap.remaining, 2)
        XCTAssertEqual(snap.error, "Could not keep the task. disk full")
        XCTAssertNil(mock.handle(.drop).action)
        XCTAssertEqual(mock.snapshot().error, "Could not drop the task. disk full")
    }

    func testSectionWithoutProjectAsksForAProjectFirst() {
        let mock = backend()
        XCTAssertNil(mock.handle(.section).action)
        XCTAssertNil(mock.snapshot().picker)
        XCTAssertEqual(mock.snapshot().error, "Pick a project first, then press return.")
    }

    func testDelegateWithoutPeoplePromptsToAddSomeone() {
        let mock = backend()
        XCTAssertNil(mock.handle(.delegate).action)
        XCTAssertNil(mock.snapshot().picker)
        XCTAssertEqual(mock.snapshot().error, "There is no one to delegate to. Add someone in People first.")
    }

    func testProjectPickerFiltersFoldsCaseClampsAndAssigns() {
        let mock = backend(projects: [
            .init(id: "w", name: "Work"), .init(id: "ws", name: "Workshop"),
            .init(id: "e", name: "Équipe"), .init(id: "z", name: "Zzz", archived: true),
        ])
        XCTAssertEqual(mock.handle(.project).action, .changed)
        XCTAssertEqual(mock.snapshot().picker?.matches.map(\.name), ["Équipe", "Work", "Workshop"].sorted { $0.lowercased() < $1.lowercased() })
        _ = mock.typeText("éq")
        XCTAssertEqual(mock.snapshot().picker?.matches.map(\.name), ["Équipe"])
        _ = mock.backspace()
        _ = mock.backspace()
        _ = mock.typeText("WORK")
        XCTAssertEqual(mock.snapshot().picker?.matches.map(\.name), ["Work", "Workshop"])
        _ = mock.handle(.pickerUp)
        XCTAssertEqual(mock.snapshot().picker?.selected, 0, "clamped at the top")
        _ = mock.handle(.pickerDown)
        _ = mock.handle(.pickerDown)
        XCTAssertEqual(mock.snapshot().picker?.selected, 1, "clamped at the bottom")
        _ = mock.typeText("s")
        XCTAssertEqual(mock.snapshot().picker?.selected, 0, "typing resets the highlight")
        XCTAssertEqual(mock.handle(.accept).action, .changed)
        XCTAssertEqual(mock.task("A")?.projectID, "ws")
        XCTAssertNil(mock.snapshot().picker)
        XCTAssertEqual(mock.snapshot().current?.id, "A", "still inbox")
        XCTAssertEqual(mock.snapshot().current?.project, "Workshop")
    }

    func testFailedPickerAssignKeepsThePickerAndHighlight() {
        let mock = backend(projects: [.init(id: "w", name: "Work"), .init(id: "ws", name: "Workshop")])
        _ = mock.handle(.project)
        _ = mock.handle(.pickerDown)
        mock.refuseWritesWith = "disk full"
        XCTAssertNil(mock.handle(.accept).action)
        XCTAssertEqual(mock.snapshot().picker?.selected, 1)
        XCTAssertEqual(mock.snapshot().error, "Could not assign the project. disk full")
    }

    func testSectionPickerListsOnlyTheTasksProjectByPosition() {
        let mock = MockTriageBackend(
            tasks: [.init(id: "A", title: "a", projectID: "w", createdAt: 1)],
            projects: [.init(id: "w", name: "Work"), .init(id: "o", name: "Other")],
            sections: [
                .init(id: "s2", projectID: "w", name: "Later", position: 1),
                .init(id: "s1", projectID: "w", name: "Ops", position: 0),
                .init(id: "x", projectID: "o", name: "Elsewhere", position: 0),
            ],
            today: day
        )
        _ = mock.handle(.section)
        XCTAssertEqual(mock.snapshot().picker?.matches.map(\.name), ["Ops", "Later"])
        _ = mock.handle(.pickerDown)
        _ = mock.handle(.accept)
        XCTAssertEqual(mock.task("A")?.sectionID, "s2")
        XCTAssertEqual(mock.snapshot().current?.section, "Later")
    }

    func testPersonPickerDelegatesWithTheDefaultChaseAndAdvances() {
        let mock = backend(persons: [.init(id: "p", name: "Priya"), .init(id: "s", name: "Sam")])
        _ = mock.handle(.delegate)
        let picker = mock.snapshot().picker
        XCTAssertEqual(picker?.kind, .person)
        XCTAssertEqual(picker?.defaultChaseOn, day.defaultChaseDate.relative(to: day), "named, not numeric (T-12)")
        _ = mock.typeText("p")
        XCTAssertEqual(mock.snapshot().picker?.matches.map(\.name), ["Priya"])
        XCTAssertEqual(mock.handle(.accept).action, .changed)
        XCTAssertEqual(mock.task("A")?.state, .waiting)
        XCTAssertEqual(mock.task("A")?.assigneeID, "p")
        XCTAssertEqual(mock.task("A")?.chaseOn, TriageWaitingDay(2026, 11, 27))
        XCTAssertEqual(mock.snapshot().current?.id, "B")
    }

    func testEscapeClosesThePickerThenLeaves() {
        let mock = backend(projects: [.init(id: "w", name: "Work")])
        _ = mock.handle(.project)
        XCTAssertEqual(mock.handle(.escape).action, .changed)
        XCTAssertNil(mock.snapshot().picker)
        XCTAssertNil(mock.task("A")?.projectID)
        XCTAssertEqual(mock.handle(.escape).action, .exit)
    }

    func testPickerNavigationIsIgnoredWithoutAPicker() {
        XCTAssertNil(backend().handle(.pickerDown).action)
    }

    func testHardDeadlineGlyphIsARegisteredRenderableIcon() {
        XCTAssertTrue(TablerIcons.has("flag"))
        XCTAssertNotNil(TablerIcons.image("flag"))
    }

    func testCardCarriesRelativeDueLabelsAndTheHardDeadlineFlag() {
        let mock = MockTriageBackend(tasks: [
            .init(id: "A", title: "a", dueOn: day.adding(days: 1), deadlineOn: day, createdAt: 1),
            .init(id: "B", title: "b", dueOn: day.adding(days: -1), createdAt: 2),
        ], today: day)
        let first = mock.snapshot().current
        XCTAssertEqual(first?.dueLabel, "due tomorrow")
        XCTAssertEqual(first?.deadlineLabel, "hard due today")
        XCTAssertEqual(first?.hardDeadline, true)
        _ = mock.handle(.drop)
        let second = mock.snapshot().current
        XCTAssertEqual(second?.dueLabel, "due yesterday")
        XCTAssertNil(second?.deadlineLabel)
        XCTAssertEqual(second?.hardDeadline, false)
    }

    func testDueTodayRefusalAfterTheDeadline() {
        let mock = MockTriageBackend(tasks: [.init(id: "A", title: "a", deadlineOn: day.adding(days: -1), createdAt: 1)], today: day)
        XCTAssertNil(mock.handle(.dueToday).action)
        XCTAssertTrue(mock.snapshot().error?.hasPrefix("Could not set the due date. The due date") ?? false)
    }

    // MARK: Screen model (on_triage_key / apply_triage / snooze)

    func testScreenModelTypesShortcutLettersIntoAnOpenPicker() {
        let model = TriageScreenModel(backend: backend(projects: [.init(id: "pe", name: "Personal"), .init(id: "w", name: "Work")]))
        model.enter()
        XCTAssertTrue(model.press(key("p", "p")))
        XCTAssertEqual(model.snapshot.picker?.kind, .project)
        for ch in "personal" { XCTAssertTrue(model.press(key(String(ch), String(ch)))) }
        XCTAssertEqual(model.snapshot.picker?.query, "personal")
        XCTAssertEqual(model.snapshot.picker?.matches.map(\.name), ["Personal"])
        XCTAssertTrue(model.press(key("backspace")))
        XCTAssertEqual(model.snapshot.picker?.query, "persona")
    }

    func testScreenModelIgnoresRepeatedCommandsButRepeatsFilterText() {
        let model = TriageScreenModel(backend: backend(projects: [.init(id: "w", name: "Work")]))
        model.enter()
        XCTAssertTrue(model.press(key("enter", repeat: true)))
        XCTAssertEqual(model.snapshot.current?.id, "A", "a held Enter does not accept")
        _ = model.press(key("p", "p"))
        _ = model.press(key("w", "w", repeat: true))
        XCTAssertEqual(model.snapshot.picker?.query, "w")
    }

    func testScreenModelLeavesTabAndCommandChordsToTheShell() {
        let model = TriageScreenModel(backend: backend())
        model.enter()
        XCTAssertFalse(model.press(key("tab")))
        XCTAssertFalse(model.press(TriageWaitingKeystroke(key: "z", keyChar: "z", command: true)))
        XCTAssertFalse(model.press(key("q", "q")))
    }

    func testScreenModelShowsRefusalsAndClearsThemOnTheNextKey() {
        let model = TriageScreenModel(backend: backend())
        model.enter()
        _ = model.press(key("g", "g"))
        XCTAssertEqual(model.notice, "Pick a project first, then press return.")
        _ = model.press(key("2", "2"))
        XCTAssertNil(model.notice)
        XCTAssertEqual(model.snapshot.current?.priority, 2)
    }

    func testScreenModelSnoozesThroughTheBackendAndReportsSnoozeRefusals() {
        let mock = backend()
        let model = TriageScreenModel(backend: mock)
        model.enter()
        _ = model.press(key("s", "s"))
        XCTAssertEqual(model.snapshot.current?.id, "B")
        XCTAssertNil(model.notice)
        mock.refuseWritesWith = "disk full"
        _ = model.press(key("s", "s"))
        XCTAssertEqual(model.notice, "disk full")
    }

    func test_triageSnooze_postsInfoNotice() {
        let model = TriageScreenModel(backend: backend())
        model.enter()
        _ = model.press(key("s", "s"))
        XCTAssertEqual(model.displayedNotice(), Notice("Snoozed · ⌘Z", style: .info))
        _ = model.press(key("1", "1"))
        XCTAssertNil(model.displayedNotice(), "the next command drops the confirmation")
    }

    func testTriageAcceptDropAndDelegatePostInfoNotices() {
        let model = TriageScreenModel(backend: backend(persons: [.init(id: "pe", name: "Pat")]))
        model.enter()
        _ = model.press(key("enter", "\r"))
        XCTAssertEqual(model.displayedNotice(), Notice("Kept · ⌘Z", style: .info))
        _ = model.press(key("x", "x"))
        XCTAssertEqual(model.displayedNotice(), Notice("Dropped · ⌘Z", style: .info))
        let again = TriageScreenModel(backend: backend(persons: [.init(id: "pe", name: "Pat")]))
        again.enter()
        _ = again.press(key("d", "d"))
        XCTAssertNil(again.displayedNotice(), "opening the picker is not a change")
        _ = again.press(key("enter", "\r"))
        XCTAssertEqual(again.displayedNotice(), Notice("Delegated · ⌘Z", style: .info))
    }

    func testIdenticalUndoTextShowsAgainAfterTheFirstTimedOutAndWasCleared() {
        let model = TriageScreenModel(backend: backend())
        let text = "Undid: accept task"
        XCTAssertEqual(model.displayedNotice(appNotice: text, appNoticeStyle: .info)?.style, .info)
        model.dismissNotice(appNotice: text)
        XCTAssertNil(model.displayedNotice(appNotice: text, appNoticeStyle: .info), "dismissed while it stays posted")
        model.appNoticeChanged(nil)
        XCTAssertEqual(model.displayedNotice(appNotice: text, appNoticeStyle: .info), Notice(text, style: .info))
    }

    func testTwoIdenticalUndoNoticesThreeSecondsApartBothShow() {
        let model = TriageScreenModel(backend: backend())
        let text = "Undid: accept task"
        var shell: String? = text
        model.onDismissAppNotice = { shell = nil; model.appNoticeChanged(nil) }
        XCTAssertNotNil(model.displayedNotice(appNotice: shell))
        model.dismissNotice(appNotice: shell)
        XCTAssertNil(shell, "the shell notice is cleared when the timer fires")
        shell = text
        XCTAssertNotNil(model.displayedNotice(appNotice: shell), "the second identical undo shows")
    }

    func testTriageRefusalStaysAnErrorAndWinsOverNothingElse() {
        let mock = backend()
        mock.refuseWritesWith = "disk full"
        let model = TriageScreenModel(backend: mock)
        model.enter()
        _ = model.press(key("enter", "\r"))
        XCTAssertEqual(model.displayedNotice()?.style, .error)
    }

    func testScreenModelEscapeExitsAndClosesThePicker() {
        let model = TriageScreenModel(backend: backend(projects: [.init(id: "w", name: "Work")]))
        var exited = 0
        model.onExit = { exited += 1 }
        model.enter()
        _ = model.press(key("p", "p"))
        _ = model.press(key("escape"))
        XCTAssertEqual(exited, 0, "the first Escape only closes the picker")
        _ = model.press(key("escape"))
        XCTAssertEqual(exited, 1)
    }

    func testScreenModelClearsTheAppNoticeBeforeACommand() {
        let model = TriageScreenModel(backend: backend())
        var cleared = 0
        model.onClearAppNotice = { cleared += 1 }
        model.enter()
        _ = model.press(key("3", "3"))
        XCTAssertEqual(cleared, 1)
    }

    // MARK: Picker window

    func testPickerWindowKeepsTheHighlightInView() {
        XCTAssertEqual(TriagePickerPanel.visibleRange(selected: 0, count: 3), 0..<3)
        XCTAssertEqual(TriagePickerPanel.visibleRange(selected: 0, count: 20), 0..<8)
        XCTAssertEqual(TriagePickerPanel.visibleRange(selected: 10, count: 20), 6..<14)
        XCTAssertEqual(TriagePickerPanel.visibleRange(selected: 19, count: 20), 12..<20)
        XCTAssertEqual(TriagePickerPanel.visibleRange(selected: 0, count: 0), 0..<0)
    }

    // MARK: Calendar helpers mirror tally-core

    func testDefaultChaseDateSkipsWeekends() {
        XCTAssertEqual(TriageWaitingDay(2026, 11, 27).defaultChaseDate, TriageWaitingDay(2026, 12, 1))
        XCTAssertEqual(TriageWaitingDay(2026, 11, 28).defaultChaseDate, TriageWaitingDay(2026, 12, 1))
        XCTAssertEqual(TriageWaitingDay(2026, 12, 31).defaultChaseDate, TriageWaitingDay(2027, 1, 4))
    }

    // MARK: Picker overlay (T11)

    func test_pickerFooter_isArrowsEnterEsc() {
        XCTAssertEqual(FooterHints.triage(hasTask: true, pickerOpen: true).map(\.text), ["↑↓", "↵ select", "esc cancel"])
        XCTAssertFalse(FooterHints.triage(hasTask: true, pickerOpen: true).contains { $0.text == "? keys" })
    }

    func test_pickerDoesNotMoveTheCard() throws {
        let task = TriageTaskModel(id: "A", title: "first", priority: 2)
        func cardFrame(picker: TriagePickerModel?) -> CGRect {
            var frame = CGRect.zero
            let stage = TriageStage(task: task, picker: picker, onCardFrame: { frame = $0 })
                .frame(width: 900, height: 600)
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 900, height: 600), styleMask: [.titled], backing: .buffered, defer: false)
            let host = NSHostingView(rootView: stage)
            window.contentView = host
            window.isReleasedWhenClosed = false
            window.orderFrontRegardless()
            defer { window.close() }
            host.frame = NSRect(x: 0, y: 0, width: 900, height: 600)
            host.layoutSubtreeIfNeeded()
            RunLoop.main.run(until: Date().addingTimeInterval(0.3))
            host.layoutSubtreeIfNeeded()
            return frame
        }
        let closed = cardFrame(picker: nil)
        XCTAssertGreaterThan(closed.width, 0)
        let open = cardFrame(picker: TriagePickerModel(kind: .project, matches: [.init(id: "w", name: "Work"), .init(id: "h", name: "Home")]))
        XCTAssertEqual(open, closed, "the picker floats over the card")
        let person = cardFrame(picker: TriagePickerModel(kind: .person, matches: [.init(id: "p", name: "Priya")], defaultChaseOn: "Mon 8 Dec"))
        XCTAssertEqual(person, closed)
    }

    func test_personPicker_chaseDateHasItsOwnRow() {
        let person = TriagePickerModel(kind: .person, defaultChaseOn: "Mon 8 Dec")
        XCTAssertEqual(TriagePickerPanel.chaseLabel(person), "Chase Mon 8 Dec")
        XCTAssertEqual(TriagePickerPanel.title(person), "Person", "the chase date is no longer in the title")
        XCTAssertNil(TriagePickerPanel.chaseLabel(TriagePickerModel(kind: .project)))
        XCTAssertEqual(TriagePickerPanel.placeholder(TriagePickerModel(kind: .project)), "Filter projects…")
    }
}

// The details editor's routing and state, ported from the editor tests in
// the original Rust details view and its tests.

import AppKit
import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

@MainActor
final class DetailsEditorTests: XCTestCase {
    private let today = DetailsDate(year: 2026, month: 12, day: 4)

    private func make(_ task: DetailsTask) -> (MockDetailsBackend, DetailsEditor) {
        let backend = MockDetailsBackend(today: today, tasks: [task])
        return (backend, DetailsEditor(backend: backend, task: task))
    }

    private func draftTask(state: DetailsTaskState = .inbox) -> DetailsTask {
        DetailsTask(id: "t", title: "draft", state: state)
    }

    func testOpensOnTheTitleAndAMissingTaskIsANoOp() {
        let (backend, editor) = make(draftTask())
        XCTAssertEqual(editor.focus, .title)
        XCTAssertEqual(editor.focusTarget, .title)
        XCTAssertNil(DetailsEditor(backend: backend, taskID: "gone"))
    }

    func testTabVisitsEveryFieldInReadingOrderAndBack() {
        let (_, editor) = make(draftTask())
        // Repeat follows Deadline; Block joins only once Repeat parses.
        let order: [DetailsField] = [.title, .notes, .due, .deadline, .repeat, .project, .section, .person, .priority]
        var seen = [editor.focus]
        for _ in order { editor.handle(.tab); seen.append(editor.focus) }
        XCTAssertEqual(Array(seen.prefix(order.count)), order)
        XCTAssertEqual(seen.last, .title, "Tab wraps")
        for expected in order.reversed() {
            editor.handle(.backtab)
            XCTAssertEqual(editor.focus, expected)
        }
    }

    func testTabSkipsPersonWhenTheTaskCannotBeDelegated() {
        let (_, editor) = make(draftTask(state: .done))
        editor.focusField(.section)
        editor.handle(.tab)
        XCTAssertEqual(editor.focus, .priority)
        editor.handle(.backtab)
        XCTAssertEqual(editor.focus, .section)
    }

    func testHeldTabAndEnterDoNotRepeat() {
        let (_, editor) = make(draftTask())
        XCTAssertTrue(editor.handle(.tab, isRepeat: true))
        XCTAssertEqual(editor.focus, .title)
        XCTAssertTrue(editor.handle(.enter, isRepeat: true))
        XCTAssertEqual(editor.focus, .title)
    }

    func testEnterMovesThroughSingleLineFieldsAndNotesKeepsIt() {
        let (_, editor) = make(draftTask())
        editor.handle(.enter)
        XCTAssertEqual(editor.focus, .notes)
        XCTAssertFalse(editor.handle(.enter), "notes take ↵ as a newline")
        editor.focusField(.due)
        editor.handle(.enter)
        XCTAssertEqual(editor.focus, .deadline)
        editor.handle(.enter)
        XCTAssertEqual(editor.focus, .due)
    }

    func testTextFieldsKeepTheirKeys() {
        let (_, editor) = make(draftTask())
        for key: DetailsKey in [.character("a"), .space, .backspace, .left, .right, .up, .down, .other] {
            XCTAssertFalse(editor.handle(key), "\(key) belongs to the title field")
        }
    }

    func testRowsSwallowTextKeysButNotTabEscOrSave() {
        // The drop-down rows open on typing (see
        // testTypingOnAClosedDropDownOpensItFiltered); Priority swallows.
        let (_, editor) = make(draftTask())
        editor.focusField(.priority)
        for key: DetailsKey in [.character("x"), .space, .backspace, .other] {
            XCTAssertTrue(editor.handle(key))
        }
        XCTAssertNil(editor.picker)
        XCTAssertEqual(editor.title, "draft")
        XCTAssertEqual(editor.priority, 4, "unchanged")
        editor.focusField(.project)
        for key: DetailsKey in [.backspace, .left, .right, .other] {
            XCTAssertTrue(editor.handle(key))
        }
        XCTAssertNil(editor.picker, "keys that do not open the list are swallowed")
    }

    // `the_details_modal_is_fully_keyboard_driven`
    func testTheModalIsFullyKeyboardDriven() {
        let (backend, editor) = make(draftTask())
        editor.handle(.tab); editor.handle(.tab)
        XCTAssertEqual(editor.focus, .due)
        editor.handle(.down); editor.handle(.right); editor.handle(.enter)
        XCTAssertEqual(editor.due, backend.formatDate(today.adding(days: 1)))
        XCTAssertNil(editor.calendar)

        editor.handle(.tab); editor.handle(.tab)
        XCTAssertEqual(editor.focus, .repeat)
        editor.handle(.tab)
        XCTAssertEqual(editor.focus, .project)
        editor.handle(.enter)
        XCTAssertEqual(editor.picker?.kind, .project)
        XCTAssertEqual(editor.focusTarget, .filter)
        editor.handle(.escape)
        XCTAssertNil(editor.picker)
        XCTAssertNil(editor.outcome)

        editor.handle(.tab); editor.handle(.tab); editor.handle(.tab)
        XCTAssertEqual(editor.focus, .priority)
        editor.handle(.character("1"))
        XCTAssertEqual(editor.priority, 1)
        editor.handle(.right); editor.handle(.right)
        XCTAssertEqual(editor.priority, 3)

        editor.handle(.tab)
        XCTAssertEqual(editor.focus, .title)
        XCTAssertEqual(editor.title, "draft")
    }

    func testPriorityStepsStopAtEitherEnd() {
        let (_, editor) = make(draftTask())
        editor.focusField(.priority)
        editor.handle(.character("2"))
        editor.handle(.up)
        XCTAssertEqual(editor.priority, 1)
        editor.handle(.left)
        XCTAssertEqual(editor.priority, 1)
        for expected in [2, 3, 4, 4] {
            editor.handle(.down)
            XCTAssertEqual(editor.priority, expected)
        }
    }

    func testEscapeClosesThePickerThenTheCalendarThenTheModal() {
        let (_, editor) = make(draftTask())
        editor.focusField(.due)
        editor.handle(.down)
        XCTAssertEqual(editor.calendar, .due)
        editor.handle(.escape)
        XCTAssertNil(editor.calendar)
        XCTAssertNil(editor.outcome)
        editor.openProjectPicker()
        editor.handle(.escape)
        XCTAssertNil(editor.picker)
        XCTAssertNil(editor.outcome)
        editor.handle(.escape)
        XCTAssertEqual(editor.outcome, .closed)
    }

    func testCalendarCursorWalksDaysAndWeeksAndTurnsTheMonth() {
        var task = draftTask()
        task.dueOn = DetailsDate(year: 2026, month: 12, day: 30)
        let (_, editor) = make(task)
        editor.openCalendar(.due, toggle: false)
        XCTAssertEqual(editor.calendarCursorDay, DetailsDate(year: 2026, month: 12, day: 30))
        editor.handle(.right)
        editor.handle(.down)
        XCTAssertEqual(editor.calendarCursorDay, DetailsDate(year: 2027, month: 1, day: 7))
        XCTAssertEqual(editor.calendarMonth, DetailsDate(year: 2027, month: 1, day: 1))
        editor.handle(.pageUp)
        XCTAssertEqual(editor.calendarCursorDay, DetailsDate(year: 2026, month: 12, day: 7))
        XCTAssertEqual(editor.calendarMonth, DetailsDate(year: 2026, month: 12, day: 1))
        editor.handle(.enter)
        XCTAssertFalse(editor.calendarIsOpen)
        XCTAssertEqual(editor.selectedDue, DetailsDate(year: 2026, month: 12, day: 7))
    }

    func testCalendarCursorStartsOnTodayForAnEmptyField() {
        let (_, editor) = make(draftTask())
        editor.openCalendar(.deadline, toggle: false)
        XCTAssertEqual(editor.calendarCursorDay, today)
        editor.handle(.up)
        XCTAssertEqual(editor.calendarMonth, DetailsDate(year: 2026, month: 11, day: 1))
    }

    func testCalendarGridIsSixMondayFirstWeeks() {
        let (_, editor) = make(draftTask())
        editor.openCalendar(.due, toggle: false)
        let days = editor.calendarDays
        XCTAssertEqual(days.count, 42)
        XCTAssertEqual(days.first, DetailsDate(year: 2026, month: 11, day: 30))
        XCTAssertEqual(days.first?.mondayOffset, 0)
    }

    func testTypingADateRecentresTheGrid() {
        let (_, editor) = make(draftTask())
        editor.openCalendar(.due, toggle: false)
        editor.shiftCalendar(3)
        editor.setText(.due, "2027-02-14")
        XCTAssertEqual(editor.calendarMonth, DetailsDate(year: 2027, month: 2, day: 1))
        XCTAssertEqual(editor.calendarCursorDay, DetailsDate(year: 2027, month: 2, day: 14))
    }

    func testDateDropdownTogglesSwitchesAndClosesOnChoice() {
        let (backend, editor) = make(draftTask())
        editor.openCalendar(.due, toggle: true)
        XCTAssertEqual(editor.calendar, .due)
        editor.openCalendar(.due, toggle: true)
        XCTAssertNil(editor.calendar)
        editor.openCalendar(.due, toggle: false)
        editor.openCalendar(.deadline, toggle: true)
        XCTAssertEqual(editor.calendar, .deadline)
        XCTAssertEqual(editor.focus, .deadline)
        let day = DetailsDate(year: 2026, month: 12, day: 18)
        editor.chooseDate(day)
        XCTAssertNil(editor.calendar)
        XCTAssertEqual(editor.draft.deadline, backend.formatDate(day))
        XCTAssertEqual(editor.draft.due, "", "only the focused date changes")
    }

    func testAPickedDateIsKeptWhileItsTextStillShows() {
        let (_, editor) = make(draftTask())
        editor.focusField(.due)
        let day = DetailsDate(year: 2027, month: 3, day: 9)
        editor.chooseDate(day)
        XCTAssertEqual(editor.draft.originalDue, day)
        XCTAssertEqual(editor.calendarSelected, day)
    }

    func testProjectPickerClearsTheSectionWhenTheProjectChanges() {
        var task = draftTask()
        task.projectID = "work"
        task.sectionID = "planning"
        let (_, editor) = make(task)
        editor.openProjectPicker()
        // Rows: No project, Garden, Home, Sync engine, Travel 2027, Work.
        XCTAssertEqual(editor.pickerRows.map(\.label), ["No project", "Garden", "Home", "Sync engine", "Travel 2027", "Work"])
        editor.choosePicker(2)
        XCTAssertEqual(editor.projectID, "home")
        XCTAssertNil(editor.sectionID)
        XCTAssertNil(editor.picker)
    }

    func testNoProjectAndNoSectionRows() {
        var task = draftTask()
        task.projectID = "work"
        task.sectionID = "planning"
        var (_, editor) = make(task)
        editor.openProjectPicker()
        editor.choosePicker(0)
        XCTAssertNil(editor.projectID)
        XCTAssertNil(editor.sectionID)

        (_, editor) = make(task)
        editor.openSectionPicker()
        XCTAssertEqual(editor.pickerRows.map(\.label), ["No section", "Planning", "Reviews", "Hiring"])
        editor.choosePicker(0)
        XCTAssertEqual(editor.projectID, "work")
        XCTAssertNil(editor.sectionID)
    }

    func testPickerOwnsTheKeyboardAndFiltersThroughItsField() {
        let (_, editor) = make(draftTask())
        editor.openProjectPicker()
        XCTAssertFalse(editor.handle(.character("h")), "characters go to the filter field")
        XCTAssertFalse(editor.handle(.backspace))
        XCTAssertTrue(editor.handle(.tab), "Tab does nothing while a picker is open")
        XCTAssertEqual(editor.focus, .title)
        editor.handle(.down)
        editor.handle(.down)
        XCTAssertEqual(editor.picker?.selected, 2)
        editor.setPickerQuery("o")
        XCTAssertEqual(editor.picker?.selected, 1, "a new filter highlights its first match")
        XCTAssertEqual(editor.pickerRows.map(\.label), ["No project", "Home", "Work"])
        for _ in 0..<10 { editor.handle(.down) }
        XCTAssertEqual(editor.picker?.selected, 2, "the highlight is clamped")
        editor.handle(.up)
        XCTAssertEqual(editor.picker?.selected, 1)
    }

    func testArrowsSpaceAndEnterOpenAFocusedDropDown() {
        for key in [DetailsKey.down, .up, .space, .enter] {
            let (_, editor) = make(draftTask())
            editor.focusField(.project)
            XCTAssertTrue(editor.handle(key))
            XCTAssertEqual(editor.picker?.kind, .project, "\(key) opens the project list")
            XCTAssertEqual(editor.focusTarget, .filter)
        }
        let (_, editor) = make(draftTask())
        editor.focusField(.project)
        editor.handle(.down, isRepeat: true)
        XCTAssertNil(editor.picker, "a held arrow does not open it")
    }

    func testAKeyboardOnlyProjectAndSectionChoice() {
        var task = draftTask()
        task.projectID = "work"
        let (_, editor) = make(task)
        editor.focusField(.project)
        editor.handle(.down)
        XCTAssertEqual(editor.picker?.selected, 5, "the current project is highlighted")
        editor.handle(.up)
        editor.handle(.enter)
        XCTAssertEqual(editor.projectID, "travel")
        editor.handle(.tab)
        XCTAssertEqual(editor.focus, .section)
        editor.handle(.space)
        XCTAssertEqual(editor.picker?.kind, .section)
        XCTAssertEqual(editor.picker?.selected, 0, "no section yet: No section is highlighted")
    }

    func testTypingOnAClosedDropDownOpensItFiltered() {
        let (_, editor) = make(draftTask())
        editor.hasTextResponder = { false }
        editor.focusField(.project)
        XCTAssertTrue(editor.handle(.character("h")))
        XCTAssertEqual(editor.picker?.query, "h")
        // The filter field has not taken the keyboard yet: the editor keeps typing.
        XCTAssertTrue(editor.handle(.character("o")))
        XCTAssertTrue(editor.handle(.character("x")))
        XCTAssertTrue(editor.handle(.backspace))
        XCTAssertEqual(editor.picker?.query, "ho")
        XCTAssertEqual(editor.pickerRows.map(\.label), ["No project", "Home"])
        // Once it has, characters go to it natively.
        editor.hasTextResponder = { true }
        XCTAssertFalse(editor.handle(.character("m")))
        XCTAssertEqual(editor.picker?.selected, 1, "the first match, not No project")
        editor.handle(.enter)
        XCTAssertEqual(editor.projectID, "home")
    }

    func testTypingOnTheSectionRowWithoutAProjectRefuses() {
        let (_, editor) = make(draftTask())
        editor.focusField(.section)
        editor.handle(.character("p"))
        XCTAssertNil(editor.picker)
        XCTAssertNotNil(editor.error)
    }

    func testCommandEnterWithAPickerOpenOnlyConfirmsIt() {
        let (backend, editor) = make(draftTask())
        editor.openProjectPicker()
        editor.handle(.down)
        editor.handle(.commandEnter)
        XCTAssertNil(editor.picker)
        XCTAssertEqual(editor.projectID, "garden")
        XCTAssertNil(editor.outcome, "it does not save")
        XCTAssertEqual(backend.dispatched, [])
        editor.handle(.commandEnter)
        XCTAssertEqual(editor.outcome, .saved)
    }

    func testSectionAndPersonPickersRefuse() {
        let (backend, editor) = make(draftTask())
        editor.focusField(.section)
        editor.handle(.space)
        XCTAssertNil(editor.picker)
        XCTAssertEqual(editor.error, "Pick a project first, then press return.")
        backend.persons = []
        editor.openPersonPicker()
        XCTAssertNil(editor.picker)
        XCTAssertEqual(editor.error, "There is no one to delegate to. Add someone in People first.")
    }

    func testClickingAPickerAgainClosesItAndAnotherReplacesIt() {
        let (_, editor) = make(draftTask())
        editor.openProjectPicker()
        editor.setPickerQuery("a")
        editor.openProjectPicker()
        XCTAssertNil(editor.picker)
        editor.openProjectPicker()
        editor.openPersonPicker()
        XCTAssertEqual(editor.picker?.kind, .person)
        editor.openPersonPicker()
        XCTAssertNil(editor.picker)
    }

    func testClosingThePickerLeavesTheDraftUntouched() {
        let (_, editor) = make(draftTask())
        editor.setText(.title, "edited")
        editor.openProjectPicker()
        editor.setPickerQuery("a")
        editor.closePicker()
        XCTAssertNil(editor.picker)
        XCTAssertEqual(editor.title, "edited")
        XCTAssertNil(editor.projectID)
    }

    func testAClickElsewhereClosesPopoversButKeepsTheModal() {
        let (_, editor) = make(draftTask())
        editor.openProjectPicker()
        editor.dismissPopovers()
        XCTAssertNil(editor.picker)
        editor.openCalendar(.due, toggle: false)
        editor.dismissPopovers()
        XCTAssertNil(editor.calendar)
        XCTAssertNil(editor.outcome)
    }

    func testPersonPickerHeaderShowsTheChaseDate() {
        let (backend, editor) = make(draftTask())
        editor.openPersonPicker()
        // Friday 4 December 2026: two working days on is Tuesday the 8th, named (T-12).
        _ = backend
        XCTAssertEqual(editor.pickerHeader.prefix, "Person: ")
        XCTAssertEqual(editor.pickerHeader.suffix, " · chase Tue")
        XCTAssertEqual(editor.pickerRows.map(\.label), ["Ana Souza", "Kenji Watanabe", "Léa Martin", "Sam Okafor"])
    }

    func testChoosingAPersonDelegatesAndSavesAChangedDraftFirst() {
        let (backend, editor) = make(draftTask())
        editor.setText(.title, "new")
        editor.openPersonPicker()
        editor.handle(.enter)
        XCTAssertEqual(editor.outcome, .delegated(personID: "ana"))
        XCTAssertEqual(backend.dispatched, ["EditTask t", "Delegate t ana"])
        XCTAssertEqual(backend.task(id: "t")?.title, "new")
        XCTAssertEqual(backend.task(id: "t")?.state, .waiting)
    }

    func testAnUnchangedDraftOnlyDelegates() {
        let (backend, editor) = make(draftTask())
        editor.openPersonPicker()
        editor.handle(.enter)
        XCTAssertEqual(backend.dispatched, ["Delegate t ana"])
    }

    func testAnInvalidDraftStopsBeforeDelegating() {
        let (backend, editor) = make(draftTask())
        editor.setText(.title, "  ")
        editor.openPersonPicker()
        editor.handle(.enter)
        XCTAssertNil(editor.outcome)
        XCTAssertEqual(editor.error, "Add a title, then try again.")
        XCTAssertEqual(backend.dispatched, [])
    }

    func testSaveRefusalsStayOnTheModalUntilTheNextEdit() {
        let (backend, editor) = make(draftTask())
        editor.setText(.title, "")
        editor.handle(.commandEnter)
        XCTAssertEqual(editor.error, "Add a title, then try again.")
        XCTAssertNil(editor.outcome)
        editor.setText(.title, "ok")
        XCTAssertNil(editor.error)
        backend.refuseNextDispatch = "the vault is read-only"
        editor.save()
        XCTAssertEqual(editor.error, "the vault is read-only")
        editor.focusField(.priority)
        editor.handle(.character("1"))
        XCTAssertNil(editor.error)
    }

    func testAnUnchangedSaveJustCloses() {
        let (backend, editor) = make(draftTask())
        editor.save()
        XCTAssertEqual(editor.outcome, .closed)
        XCTAssertEqual(backend.dispatched, [])
    }

    func test_dismiss_cleanDraft_writesNothing() {
        let (backend, editor) = make(draftTask())
        editor.dismiss()
        XCTAssertEqual(editor.outcome, .closed)
        XCTAssertEqual(backend.dispatched, [])
        XCTAssertNil(editor.notice)
    }

    func test_dismiss_dirtyValid_saves() {
        let (backend, editor) = make(draftTask())
        editor.setText(.title, "renamed")
        editor.dismiss()
        XCTAssertEqual(editor.outcome, .saved)
        XCTAssertEqual(backend.task(id: "t")?.title, "renamed")
        XCTAssertEqual(backend.dispatched, ["EditTask t"])
    }

    func test_dismiss_invalid_firstShowsError_secondDiscards() {
        let (backend, editor) = make(draftTask())
        editor.setText(.title, "")
        editor.dismiss()
        XCTAssertNil(editor.outcome, "the first dismiss stays open")
        XCTAssertEqual(editor.error, "Add a title, then try again.")
        XCTAssertNil(editor.notice)
        editor.dismiss()
        XCTAssertEqual(editor.outcome, .discarded)
        XCTAssertEqual(editor.notice, Notice("Changes discarded", style: .info))
        XCTAssertEqual(backend.dispatched, [])
        XCTAssertEqual(backend.task(id: "t")?.title, "draft")
    }

    func test_dismiss_invalid_editBetweenRearmsTheError() {
        let (_, editor) = make(draftTask())
        editor.setText(.title, "")
        editor.dismiss()
        editor.setText(.title, " ")
        XCTAssertNil(editor.error)
        editor.dismiss()
        XCTAssertNil(editor.outcome, "an edit clears the error, so the next dismiss asks again")
        XCTAssertNotNil(editor.error)
    }

    func test_dismiss_invalid_keyRepeat_doesNotDiscard() {
        let (backend, editor) = make(draftTask())
        editor.setText(.title, "")
        editor.handle(.escape)
        XCTAssertNotNil(editor.error)
        editor.handle(.escape, isRepeat: true)
        editor.dismiss(isRepeat: true)
        XCTAssertNil(editor.outcome, "a held esc never counts as the second press")
        XCTAssertNil(editor.notice)
        editor.handle(.escape)
        XCTAssertEqual(editor.outcome, .discarded)
        XCTAssertEqual(backend.dispatched, [])
    }

    func test_dismiss_afterPartialDelegateFailure_neverSaysDiscarded() {
        let (backend, editor) = make(draftTask())
        editor.setText(.title, "")
        editor.dismiss()                    // armed on the blank title
        editor.setText(.title, "kept")
        backend.refuseNextDelegate = "refused"
        editor.openPersonPicker()
        editor.handle(.enter)               // the edit commits, the delegation fails
        XCTAssertEqual(editor.error, "refused")
        XCTAssertEqual(backend.task(id: "t")?.title, "kept")
        editor.dismiss()
        XCTAssertNotEqual(editor.outcome, .discarded)
        XCTAssertNil(editor.notice)
    }

    func testEscapeAndCommandEnterBothDismiss() {
        let (backend, editor) = make(draftTask())
        editor.setText(.title, "via esc")
        editor.handle(.escape)
        XCTAssertEqual(editor.outcome, .saved)
        XCTAssertEqual(backend.task(id: "t")?.title, "via esc")
    }

    func testSaveIsRefusedWhileComposing() {
        let (backend, editor) = make(draftTask())
        editor.setText(.title, "日本")
        editor.isComposing = { true }
        editor.handle(.commandEnter)
        XCTAssertNil(editor.outcome)
        editor.isComposing = { false }
        editor.handle(.commandEnter)
        XCTAssertEqual(editor.outcome, .saved)
        XCTAssertEqual(backend.task(id: "t")?.title, "日本")
    }

    func testBreadcrumbFollowsTheDraft() {
        var task = draftTask()
        task.projectID = "work"
        task.sectionID = "planning"
        let (_, editor) = make(task)
        XCTAssertEqual(editor.breadcrumb, "Work / Planning")
        editor.openSectionPicker()
        editor.choosePicker(0)
        XCTAssertEqual(editor.breadcrumb, "Work")
        editor.openProjectPicker()
        editor.choosePicker(0)
        XCTAssertEqual(editor.breadcrumb, "Task details")
    }

    func testKeyMappingFromEvents() throws {
        func key(_ code: UInt16, _ chars: String = "", _ flags: NSEvent.ModifierFlags = []) throws -> DetailsKey? {
            let event = try XCTUnwrap(NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: 0,
                context: nil, characters: chars, charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code))
            return DetailsKey(event: event)
        }
        XCTAssertEqual(try key(48, "\t"), .tab)
        XCTAssertEqual(try key(48, "\t", .shift), .backtab)
        XCTAssertEqual(try key(36, "\r", .command), .commandEnter)
        XCTAssertEqual(try key(36, "\r", .shift), .enter)
        XCTAssertEqual(try key(53, "\u{1b}"), .escape)
        XCTAssertEqual(try key(123, "", .option), .other, "⌥← stays with the field")
        XCTAssertEqual(try key(123, ""), .left)
        XCTAssertNil(try key(124, "", .command), "⌘→ stays with the field")
        XCTAssertNil(try key(6, "z", .command), "⌘Z goes to the menus")
        XCTAssertEqual(try key(18, "1"), .character("1"))
    }

    /// The overlay wires the editor and its window reference to each other
    /// (focus checks one way, clicks in the focused field the other); once
    /// the modal is gone neither may keep the other alive.
    func testClosingTheModalReleasesItsEditor() {
        weak var released: DetailsEditor?
        autoreleasepool {
            let (_, editor) = make(draftTask())
            released = editor
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 760, height: 560), styleMask: [.borderless],
                                  backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = NSHostingView(rootView: DetailsOverlay(editor: editor) { _ in }.frame(width: 760, height: 560))
            window.orderBack(nil)
            for _ in 0..<4 {
                window.contentView?.layoutSubtreeIfNeeded()
                RunLoop.main.run(until: Date().addingTimeInterval(0.05))
            }
            window.orderOut(nil)
            window.contentView = nil
        }
        for _ in 0..<4 { RunLoop.main.run(until: Date().addingTimeInterval(0.05)) }
        XCTAssertNil(released, "the closed modal's editor was freed")
    }
}

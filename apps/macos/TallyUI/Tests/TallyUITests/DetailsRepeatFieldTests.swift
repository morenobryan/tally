// The Details modal's Repeat and Block fields: their place in the Tab cycle,
// the preview line under Repeat (danger tone when the text is not a rule),
// and the Block picker, which shows only once Repeat parses.

import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

@MainActor
final class DetailsRepeatFieldTests: XCTestCase {
    private let today = DetailsDate(year: 2026, month: 12, day: 8)

    private func make(_ task: DetailsTask = DetailsTask(id: "t", title: "Water the plants", state: .active))
        -> (MockDetailsBackend, DetailsEditor) {
        let backend = MockDetailsBackend(today: today, tasks: [task])
        return (backend, DetailsEditor(backend: backend, task: task))
    }

    private func repeating() -> DetailsTask {
        DetailsTask(id: "t", title: "Water the plants", dueOn: today.adding(days: 2), state: .active,
                    repeat: "every 3 days", repeatBlockStart: 900, repeatBlockKind: "admin")
    }

    // MARK: Tab order

    func testTabGoesFromDeadlineToRepeatAndOnToProjectWhileBlockIsHidden() {
        let (_, editor) = make()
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

    func testTabVisitsBlockAfterRepeatOnceRepeatParses() {
        let (_, editor) = make(repeating())
        editor.focusField(.deadline)
        editor.handle(.tab)
        XCTAssertEqual(editor.focus, .repeat)
        editor.handle(.tab)
        XCTAssertEqual(editor.focus, .block)
        editor.handle(.tab)
        XCTAssertEqual(editor.focus, .project)
        editor.handle(.backtab)
        XCTAssertEqual(editor.focus, .block)
        editor.handle(.backtab)
        XCTAssertEqual(editor.focus, .repeat)
    }

    func testRepeatIsATextFieldWithItsOwnFirstResponder() {
        let (_, editor) = make()
        XCTAssertTrue(DetailsField.repeat.isText)
        XCTAssertFalse(DetailsField.block.isText)
        editor.focusField(.repeat)
        XCTAssertEqual(editor.focusTarget, .repeat)
        XCTAssertFalse(editor.handle(.character("e")), "typing goes to the native field")
        XCTAssertFalse(editor.handle(.down), "↓ does not open a calendar on Repeat")
        XCTAssertNil(editor.calendar)
    }

    // MARK: Preview line

    func testAnEmptyRepeatShowsNoPreviewAndNoBlock() {
        let (_, editor) = make()
        XCTAssertEqual(editor.repeatText, "")
        XCTAssertTrue(editor.repeatPreview.ok)
        XCTAssertEqual(editor.repeatPreview.text, "")
        XCTAssertFalse(editor.blockVisible)
    }

    func testAValidRuleShowsItsPreviewInTheMutedTone() {
        let (_, editor) = make()
        editor.setText(.repeat, "every 3 days")
        XCTAssertTrue(editor.repeatPreview.ok)
        XCTAssertTrue(editor.repeatPreview.text.hasPrefix("Every 3 days · next "), editor.repeatPreview.text)
        XCTAssertEqual(DetailsRepeatLine.tone(editor.repeatPreview), PaperInk.muted)
    }

    func testAnInvalidRuleShowsTheRefusalInTheErrorTone() {
        let (_, editor) = make()
        editor.setText(.repeat, "every blue moon")
        XCTAssertFalse(editor.repeatPreview.ok)
        XCTAssertEqual(editor.repeatPreview.text,
                       "Not a repeat rule. Try “every 3 days”, “every mon thu”, “monthly on the 1st”.")
        XCTAssertEqual(DetailsRepeatLine.tone(editor.repeatPreview), PaperInk.danger)
    }

    func testThePreviewFollowsTheDueField() {
        let (backend, editor) = make()
        editor.setText(.repeat, "every 3 days")
        XCTAssertNil(backend.lastPreviewDue, "an undated task previews from today")
        editor.setText(.due, backend.formatDate(today.adding(days: 2)))
        XCTAssertEqual(backend.lastPreviewDue, today.adding(days: 2))
    }

    // MARK: Block picker

    func testTheBlockPickerIsHiddenUntilRepeatParses() {
        let (_, editor) = make()
        XCTAssertFalse(editor.blockVisible)
        editor.setText(.repeat, "every blue moon")
        XCTAssertFalse(editor.blockVisible)
        editor.setText(.repeat, "every 3 days")
        XCTAssertTrue(editor.blockVisible)
        editor.setText(.repeat, "")
        XCTAssertFalse(editor.blockVisible)
    }

    func testTheBlockPickerListsNoBlockFirstAndFiltersLikeProject() {
        let (backend, editor) = make(repeating())
        editor.focusField(.block)
        editor.handle(.enter)
        XCTAssertEqual(editor.picker?.kind, .block)
        XCTAssertEqual(editor.pickerRows.first?.label, backend.repeatLabels.noBlock)
        XCTAssertNil(editor.pickerRows.first?.id)
        XCTAssertEqual(editor.pickerRows.dropFirst().map(\.label), backend.blockChoices(taskID: "t").map(\.label))
        XCTAssertEqual(editor.pickerRows[editor.picker!.selected].label, "15:00 Admin", "opens on the current block")

        editor.setPickerQuery("reac")
        XCTAssertEqual(editor.pickerRows.map(\.label), [backend.repeatLabels.noBlock, "11:00 Reactive"])
        XCTAssertEqual(editor.picker?.selected, 1, "typing highlights the first match")
        editor.handle(.enter)
        XCTAssertNil(editor.picker)
        XCTAssertEqual(editor.draft.repeatBlockStart, 660)
        XCTAssertEqual(editor.draft.repeatBlockKind, "reactive")

        editor.handle(.enter)
        editor.handle(.up); editor.handle(.up); editor.handle(.up)
        editor.handle(.enter)
        XCTAssertNil(editor.draft.repeatBlockStart, "No block clears it")
        XCTAssertNil(editor.draft.repeatBlockKind)
    }

    func testTheBlockLabelShowsTheChosenPairOrNoBlock() {
        let (backend, editor) = make(repeating())
        XCTAssertEqual(editor.blockLabel, "15:00 Admin")
        let (_, plain) = make()
        XCTAssertNil(plain.blockLabel)
        XCTAssertEqual(backend.repeatLabels.noBlock, "No block")
        XCTAssertEqual(backend.repeatLabels.repeat, "Repeat")
        XCTAssertEqual(backend.repeatLabels.block, "Block")
    }

    func testAStoredPairOutsideTheChoicesIsNamedByTheBackend() {
        let task = DetailsTask(id: "t", title: "Water the plants", dueOn: today.adding(days: 2), state: .active,
                               repeat: "every 3 days", repeatBlockStart: 1020, repeatBlockKind: "deep")
        let (backend, editor) = make(task)
        XCTAssertEqual(editor.blockLabel, backend.blockLabel(startMin: 1020, kind: "deep"))
        XCTAssertEqual(backend.blockLabelRequests.last?.startMin, 1020)
        XCTAssertEqual(backend.blockLabelRequests.last?.kind, "deep")
    }

    func testTheBlockPickerHeaderComesFromTheCatalog() {
        let (_, editor) = make(repeating())
        editor.focusField(.block)
        editor.handle(.enter)
        XCTAssertEqual(editor.picker?.kind, .block)
        XCTAssertEqual(editor.pickerHeader.prefix, "Block: ")
        XCTAssertEqual(editor.pickerHeader.suffix, "")
    }

    // MARK: Draft and save

    func testTheDraftCarriesTheRepeatTextAndSavingKeepsIt() {
        let (backend, editor) = make()
        editor.setText(.repeat, "every 3 days")
        XCTAssertEqual(editor.draft.repeat, "every 3 days")
        editor.save()
        XCTAssertEqual(editor.outcome, .saved)
        XCTAssertEqual(backend.task(id: "t")?.repeat, "every 3 days")
    }

    func testAnUntouchedRuleIsUnchanged() {
        let (_, editor) = make(repeating())
        XCTAssertEqual(editor.repeatText, "every 3 days")
        editor.save()
        XCTAssertEqual(editor.outcome, .closed)
    }

    func testARefusedRuleMarksTheRepeatField() {
        let (_, editor) = make()
        editor.setText(.repeat, "every blue moon")
        editor.save()
        XCTAssertNil(editor.outcome)
        XCTAssertNotNil(editor.error)
        XCTAssertEqual(editor.errorField, .repeat)
    }

    // MARK: Rendering

    func testTheModalRendersWithRepeatSet() {
        let (_, editor) = make(repeating())
        let host = NSHostingView(rootView: DetailsOverlay(editor: editor) { _ in })
        host.frame = NSRect(x: 0, y: 0, width: 1000, height: 760)
        host.layoutSubtreeIfNeeded()
        XCTAssertGreaterThan(host.fittingSize.height, 0)
    }
}

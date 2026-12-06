import XCTest
@testable import TallyUI

/// Goal 7 (copy): hints that name their outcome, the Details vocabulary, the
/// folder vocabulary, named colours and sentence-case notices.
@MainActor
final class CopyTests: XCTestCase {
    // T4, T10
    func testTriageKeepsAndWaitingHintsArePlain() {
        let triage = FooterHints.triage(hasTask: true, pickerOpen: false).map(\.text)
        XCTAssertTrue(triage.contains("↵ keep"))
        XCTAssertFalse(triage.contains("↵ accept"))
        let waiting = FooterHints.waiting(hasRows: true).map(\.text)
        XCTAssertEqual(Array(waiting.prefix(4)), ["j / k move", "r take back", "p chase in 2 working days", "↵ details"])
        XCTAssertEqual(FooterHints.waiting(hasRows: true).last, FooterHints.keys)
    }

    func testEnterOnAWaitingRowOpensItsDetails() {
        let day = TriageWaitingDay(2026, 11, 25)
        let backend = MockWaitingBackend(tasks: [
            .init(id: "S0", title: "sam", person: "Sam", delegatedOn: day.adding(days: -3), chaseOn: day),
        ], today: day)
        let model = WaitingScreenModel(backend: backend)
        var opened: [String] = []
        model.onOpenDetails = { opened.append($0) }
        XCTAssertTrue(model.press(TriageWaitingKeystroke(key: "enter")))
        XCTAssertEqual(opened, ["S0"])
        XCTAssertFalse(model.press(TriageWaitingKeystroke(key: "enter", command: true)))
        XCTAssertEqual(opened, ["S0"])
    }

    // T17
    func testBreadcrumbIsProjectAndSectionOnlyAndStatusIsATag() {
        let task = DetailsTask(id: "t", title: "draft", projectID: "work", sectionID: "planning")
        let backend = MockDetailsBackend(today: DetailsDate(year: 2026, month: 12, day: 4), tasks: [task])
        let editor = DetailsEditor(backend: backend, task: task)
        XCTAssertEqual(editor.breadcrumb, "Work / Planning")
        XCTAssertEqual(editor.statusTag, "Inbox")
        editor.openSectionPicker(); editor.choosePicker(0)
        XCTAssertEqual(editor.breadcrumb, "Work")
        editor.openProjectPicker(); editor.choosePicker(0)
        XCTAssertEqual(editor.breadcrumb, "Task details")
    }

    func testDueAndHardDueTooltipsExplainTheDifference() {
        let task = DetailsTask(id: "t", title: "draft", dueRelative: "in 2 days")
        let backend = MockDetailsBackend(today: DetailsDate(year: 2026, month: 12, day: 4), tasks: [task])
        let editor = DetailsEditor(backend: backend, task: task)
        XCTAssertEqual(editor.dateHelp(.due), "Due is when you plan to work on it. · in 2 days")
        XCTAssertEqual(editor.dateHelp(.deadline), "Hard due is the date it must be finished by.")
    }

    // L12
    func testEveryPaletteColourHasAName() {
        let names = ManagementPalette.projectColours.map(ManagementPalette.name(forHex:))
        XCTAssertEqual(names, ["Sage", "Rust", "Ochre", "Slate blue", "Plum", "Graphite", "Brick"])
        XCTAssertEqual(Set(names).count, names.count)
        XCTAssertEqual(ManagementPalette.name(forHex: "#6f8f72"), "Sage")
        XCTAssertEqual(ManagementPalette.name(forHex: "#123456"), "#123456", "an unknown colour keeps its hex")
        XCTAssertEqual(TaskList.projectColours, ManagementPalette.projectColours)
    }

    // M16
    func testFolderAndSectionVocabulary() {
        XCTAssertEqual(ManagementModel.addSectionLabel, "Add section…")
        XCTAssertEqual(ManagementModel.moveToFolderLabel, "Move to folder")
        XCTAssertEqual(ManagementModel.folderControlLabel(for: ManagedProject(id: "p", name: "Garden")), "No folder ▾")
    }

    // Icon picker footer shares the picker vocabulary.
    func testIconPickerFooterUsesTheSharedPickerVocabulary() {
        XCTAssertEqual(ManagementIconPickerView.footerText, "type to filter · arrows move · ← no icon · ↵ assign · esc cancel")
    }

    // Notices are sentence case.
    func testNoticesAreSentenceCase() {
        XCTAssertEqual(LF("Undid: {}", "complete task"), "Undid: complete task")
        XCTAssertEqual(NoticeStyle.forAppNotice("Undid: complete task"), .info)
        XCTAssertEqual(NoticeStyle.forAppNotice("Redid: complete task"), .info)
        XCTAssertEqual(NoticeStyle.forAppNotice("Backed up to ~/x"), .info)
    }
}

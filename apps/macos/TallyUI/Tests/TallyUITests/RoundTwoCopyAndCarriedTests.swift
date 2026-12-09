import AppKit
import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

/// Round 2, task 6: copy (one verb, named dates, plain words), the remaining
/// findings, the carried review items and the parked round-1 items.
@MainActor
final class RoundTwoCopyAndCarriedTests: XCTestCase {
    private let day = TriageWaitingDay(2026, 12, 4) // a Friday
    private let detailsToday = DetailsDate(year: 2026, month: 12, day: 4)

    // MARK: T-03, T-10, T-17, T-18, T-19

    func test_waiting_emptyMetaIsBlank_andFullMetaStillCounts() {
        XCTAssertEqual(WaitingHeader.meta(total: 0, due: 0), "")
        XCTAssertEqual(WaitingHeader.meta(total: 3, due: 1), "3 delegated · 1 to chase")
    }

    func test_waiting_capRefusalNamesTheWayToTheStartedTasks() {
        let backend = MockWaitingBackend(tasks: [
            .init(id: "S0", title: "sam", person: "Sam", delegatedOn: day.adding(days: -3), chaseOn: day, started: true),
        ], today: day, startedElsewhere: 3, wipCap: 3)
        _ = backend.handle(.resume)
        let error = backend.snapshot().error ?? ""
        XCTAssertTrue(error.hasPrefix("Could not resume the task."), error)
        XCTAssertTrue(error.contains("Press esc for the List"), "T-10: \(error)")
    }

    func test_waiting_rowsAre44Tall_andSayWaiting() {
        XCTAssertEqual(WaitingRowView.rowHeight, PaperInk.rowHeight)
        XCTAssertEqual(PaperInk.rowHeight, 44)
        let row = MockWaitingBackend(tasks: [
            .init(id: "S0", title: "sam", person: "Sam", delegatedOn: day.adding(days: -10), chaseOn: day),
        ], today: day).snapshot().rows[0]
        XCTAssertEqual(row.waitedLabel, "waiting 10 days")
    }

    func test_emptyStates_shareOneComponent() {
        XCTAssertEqual(TriageEmptyState.content.title, "Inbox empty")
        XCTAssertEqual(WaitingEmptyState.content.title, "Nothing waiting")
        XCTAssertEqual(WaitingEmptyState.content.message, WaitingList.emptyText)
        XCTAssertEqual(ScreenEmptyState.titleSize, TallyType.titleSize)
        XCTAssertGreaterThanOrEqual(ScreenEmptyState.messageSize, 12)
    }

    func test_triageGalleryRefusalReadsAsOneSentence() {
        let reason = TriageGallery.refusalReason
        XCTAssertTrue(reason.first?.isUppercase ?? false, reason)
        XCTAssertTrue(reason.hasSuffix("."), reason)
        XCTAssertFalse(reason.lowercased().contains("vault"), "plain words, not jargon")
    }

    // MARK: T-06

    func test_triage_oneVerbForKeeping() {
        let mock = MockTriageBackend(tasks: [.init(id: "A", title: "a", createdAt: 1)])
        mock.refuseWritesWith = "The file is read-only."
        _ = mock.handle(.accept)
        XCTAssertEqual(mock.snapshot().error, "Could not keep the task. The file is read-only.")
        XCTAssertTrue(FooterHints.triage(hasTask: true, pickerOpen: false).map(\.text).contains("↵ keep"))
    }

    // MARK: T-12

    func test_triagePersonPicker_chaseDateIsNamed() {
        let mock = MockTriageBackend(tasks: [.init(id: "A", title: "a", createdAt: 1)], persons: [.init(id: "p", name: "Priya")], today: day)
        _ = mock.handle(.delegate)
        let chase = mock.snapshot().picker?.defaultChaseOn ?? ""
        XCTAssertEqual(chase, "Tue", "two working days after Friday")
        XCTAssertFalse(chase.contains(where: \.isNumber), chase)
        XCTAssertEqual(TriagePickerPanel.chaseLabel(TriagePickerModel(kind: .person, defaultChaseOn: "Tue")), "Chase Tue")
    }

    func test_detailsPersonPicker_headerNamesTheChaseDate() {
        let task = DetailsTask(id: "t", title: "draft")
        let editor = DetailsEditor(backend: MockDetailsBackend(today: detailsToday, tasks: [task]), task: task)
        editor.openPersonPicker()
        XCTAssertEqual(editor.pickerHeader.suffix, " · chase Tue")
        let backend = MockDetailsBackend(today: detailsToday, tasks: [task])
        XCTAssertEqual(backend.relativeDate(detailsToday.adding(days: 1), today: detailsToday), "tomorrow")
        // 12 September: the same text the Rust catalog gives ("12 Sep" / "12 set"), no ICU "Sept".
        let september = DetailsDate(year: 2026, month: 9, day: 12)
        XCTAssertEqual(backend.relativeDate(september, today: detailsToday), "12 Sep")
        XCTAssertEqual(backend.relativeDate(detailsToday.adding(days: 4), today: detailsToday), "Tue")
    }

    // MARK: T-20

    func test_details_stateVocabularyAndMutedDoneTitle() {
        let open = DetailsTask(id: "t", title: "draft", projectID: "work", state: .inbox)
        let editor = DetailsEditor(backend: MockDetailsBackend(today: detailsToday, tasks: [open]), task: open)
        XCTAssertEqual(editor.statusTag, "To triage", "an Inbox-state task in a project is not 'Inbox'")
        XCTAssertFalse(editor.titleIsMuted)
        let done = DetailsTask(id: "d", title: "shipped", state: .done)
        let doneEditor = DetailsEditor(backend: MockDetailsBackend(today: detailsToday, tasks: [done]), task: done)
        XCTAssertEqual(doneEditor.statusTag, "Done")
        XCTAssertTrue(doneEditor.titleIsMuted)
        XCTAssertTrue(DetailsEditor(backend: MockDetailsBackend(today: detailsToday, tasks: [done]),
                                    task: DetailsTask(id: "x", title: "x", state: .dropped)).titleIsMuted)
    }

    // MARK: Carried: Focus

    func test_focus_enterWithoutACursorSelectsTheFirstTask() {
        let backend = MockFocusBackend(
            projects: [.init(id: "A", name: "Alpha")],
            tasks: [.init(id: "a1", title: "one", projectId: "A"), .init(id: "a2", title: "two", projectId: "A")],
            blocks: [.init(id: "B1", startMin: 540, endMin: 660, kind: .deep, taskIds: ["a1", "a2"])],
            proposal: [.init("a1"), .init("a2")]
        )
        let model = FocusModel(backend: backend)
        model.show(project: "A")
        var intents: [FocusIntent] = []
        model.onIntent = { intents.append($0) }
        XCTAssertNil(model.selectedTaskId)
        XCTAssertTrue(model.press(.init(key: "enter")))
        XCTAssertEqual(model.selectedTaskId, model.snapshot.cursorOrder.first, "the cursor appears on the first task")
        XCTAssertNotNil(model.selectedTaskId)
        XCTAssertEqual(intents, [], "the first ↵ only shows the cursor")
        XCTAssertTrue(model.press(.init(key: "enter")))
        XCTAssertEqual(intents, [.openDetails(model.selectedTaskId!)])
    }

    // MARK: Carried: Triage footer (T-01 outranks the priority hint)

    func test_triageFooter_keepsProjectAndDelegate_priorityIsInTheSheet() {
        let hints = FooterHints.triage(hasTask: true, pickerOpen: false)
        XCTAssertEqual(hints.map(\.text), ["↵ keep", "s snooze", "x drop", "p project", "d delegate", "? keys"])
        XCTAssertFalse(hints.contains { $0.text == "1–4 priority" })
        XCTAssertTrue(ShortcutReference.groups.first { $0.scope == "Triage" }!.rows.contains { $0.keys == "1–4" })
    }

    // MARK: Carried: shortcut sheet at 1040 x 720

    func test_shortcutSheet_noModeScrollsAt1040x720() {
        let panel = ShortcutSheet.panelSize(window: CGSize(width: 1040, height: 720))
        let columnCount = ShortcutSheet.columnCount(forPanelWidth: panel.width)
        XCTAssertEqual(columnCount, 3)
        let available = ShortcutSheet.contentHeight(panelHeight: panel.height)
        for mode in AppMode.allCases {
            let columns = ShortcutSheet.columns(ShortcutReference.groups(for: mode), count: columnCount)
            XCTAssertEqual(columns.flatMap { $0 }.count, ShortcutReference.groups.count, "\(mode) keeps every group")
            let host = NSHostingView(rootView: ShortcutSheet.ColumnsView(columns: columns))
            let height = host.fittingSize.height
            XCTAssertLessThanOrEqual(height, available, "\(mode): \(height) fits \(available)")
        }
    }

    // MARK: Carried: Management name field

    func test_management_nameOutlineDimsWhileRowKeysAreActive() {
        XCTAssertEqual(ManagementModel.nameOutline(hasError: false, rowSelected: false), .accent)
        XCTAssertEqual(ManagementModel.nameOutline(hasError: false, rowSelected: true), .dim)
        XCTAssertEqual(ManagementModel.nameOutline(hasError: true, rowSelected: true), .danger, "an error always shows")
    }

    // MARK: Carried: Day

    func test_day_selectedBlockQuietsWhileTheLaneOwnsTheKeys() {
        XCTAssertEqual(DayBlockCard.outline(selected: true, quiet: false, past: false), .accent)
        XCTAssertEqual(DayBlockCard.outline(selected: true, quiet: true, past: false), .quiet)
        XCTAssertEqual(DayBlockCard.outline(selected: false, quiet: true, past: false), .plain)
        XCTAssertEqual(DayBlockCard.outline(selected: false, quiet: false, past: true), .plainPast)
    }

    // MARK: Parked: the drop notice keeps its kind

    func test_dropNotice_isInfoOnEveryScreenAfterASwitch() {
        let shell = MockShellBackend()
        shell.dropTask("t33", on: .inbox)
        let text = shell.snapshot.notice ?? ""
        XCTAssertEqual(text, "Removed from Taxes; still open under All")
        XCTAssertEqual(shell.snapshot.noticeStyle, .info, "carried explicitly, not guessed from the wording")
        let style = shell.snapshot.noticeStyle

        XCTAssertEqual(FocusScreen.banner(text, style: style)?.style, .info)
        let waiting = WaitingScreenModel(backend: MockWaitingBackend(tasks: [], today: day))
        XCTAssertEqual(waiting.displayedNotice(appNotice: text, appNoticeStyle: style)?.style, .info)
        let triage = TriageScreenModel(backend: MockTriageBackend(tasks: []))
        XCTAssertEqual(triage.displayedNotice(appNotice: text, appNoticeStyle: style)?.style, .info)
        let dayModel = DayScreenModel(backend: MockDayBackend(today: "2026-12-04"))
        dayModel.appNotice = text
        dayModel.appNoticeStyle = style
        XCTAssertEqual(dayModel.notice?.style, .info)

        shell.post("That project is archived.")
        XCTAssertEqual(shell.snapshot.noticeStyle, .error)
        shell.undo(isRepeat: false)
        XCTAssertEqual(shell.snapshot.noticeStyle, .info, "an undo confirmation is info")
    }
}

// What keeps redraws and Rust round trips down: stored picker rows, the
// Details memos, Day publishing only real changes, the translation cache,
// and the menus following undo availability apart from the shell snapshot.

import Combine
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

@MainActor
final class RerenderTests: XCTestCase {
    private let today = DetailsDate(year: 2026, month: 12, day: 4)

    // MARK: Details

    func testPickerRowsAreReadWhenThePickerOpensOrItsQueryChanges() {
        let task = DetailsTask(id: "t", title: "draft", state: .inbox)
        let backend = MockDetailsBackend(today: today, tasks: [task])
        let editor = DetailsEditor(backend: backend, task: task)
        editor.openProjectPicker()
        let opened = editor.pickerRows.map(\.label)
        XCTAssertEqual(opened.first, "No project")

        // Moving the highlight reuses the rows it already has.
        backend.projects.append(.init(id: "zoo", name: "Zoo"))
        editor.movePicker(1)
        XCTAssertEqual(editor.pickerRows.map(\.label), opened)

        // A new query asks again.
        editor.setPickerQuery("zo")
        XCTAssertEqual(editor.pickerRows.map(\.label), ["No project", "Zoo"])
        XCTAssertEqual(editor.picker?.selected, 1, "the first match is highlighted")

        // Closing empties them; reopening reads the current data.
        editor.closePicker()
        XCTAssertEqual(editor.pickerRows, [])
        editor.openProjectPicker()
        XCTAssertTrue(editor.pickerRows.map(\.label).contains("Zoo"))
    }

    func testIdleTitleAndNotesFollowTheirText() {
        let task = DetailsTask(id: "t", title: "a **b**", notes: "- one", state: .inbox)
        let backend = MockDetailsBackend(today: today, tasks: [task])
        let editor = DetailsEditor(backend: backend, task: task)
        XCTAssertEqual(editor.titleSpans, backend.parseTitle("a **b**"))
        XCTAssertEqual(editor.noteBlocks, backend.parseNotes("- one"))
        editor.setText(.title, "plain")
        editor.setText(.notes, "two")
        XCTAssertEqual(editor.titleSpans, backend.parseTitle("plain"))
        XCTAssertEqual(editor.noteBlocks, backend.parseNotes("two"))
    }

    // MARK: Day

    func testDayReloadWithAnUnchangedSnapshotPublishesNothing() {
        let model = DayScreenModel(backend: MockDayBackend(today: "2026-12-04"))
        var changes = 0
        let watch = model.objectWillChange.sink { changes += 1 }
        defer { watch.cancel() }
        model.reload()
        model.setAppNotice(nil, style: model.appNoticeStyle)
        XCTAssertEqual(changes, 0)
        model.setAppNotice("Undid: plan", style: .info)
        XCTAssertGreaterThan(changes, 0)
        XCTAssertEqual(model.notice, Notice("Undid: plan", style: .info))
    }

    func testDayDateFormattersFollowTheLanguage() {
        XCTAssertEqual(DayEmptyCopy.weekdayName("2026-12-05"), "Saturday")
        XCTAssertEqual(DayEmptyCopy.weekdayName("nope"), "nope")
        let saved = Localization.languageTag
        defer { Localization.languageTag = saved }
        Localization.languageTag = { "pt-BR" }
        XCTAssertEqual(DayEmptyCopy.weekdayName("2026-12-05"), "sábado")
    }

    // MARK: Localization

    func testTranslationsAreAskedOnceUntilANewTranslatorIsInstalled() {
        let saved = Localization.translator
        defer { Localization.translator = saved }
        var asked: [String] = []
        Localization.translator = { english in
            asked.append(english)
            return english == "Save {}" ? "Salvar {}" : english.uppercased()
        }
        XCTAssertEqual(L("Cancel"), "CANCEL")
        XCTAssertEqual(L("Cancel"), "CANCEL")
        XCTAssertEqual(LF("Save {}", "a"), "Salvar a")
        XCTAssertEqual(LF("Save {}", "b"), "Salvar b", "the template is remembered, not the filled text")
        XCTAssertEqual(asked, ["Cancel", "Save {}"])

        Localization.translator = { _ in "new" }
        XCTAssertEqual(L("Cancel"), "new", "installing a translator forgets the old answers")
    }

    // MARK: Shell

    func testMenusFollowUndoAvailabilityThroughTheRegistry() async {
        let backend = MockShellBackend()
        let shell = ShellModel(backend: backend)
        ShellRegistry.shared.register(shell)
        XCTAssertFalse(ShellRegistry.shared.canUndo)
        backend.dropTask("t33", on: .inbox)
        // The registry re-reads on the turn after the change.
        for _ in 0..<20 where !ShellRegistry.shared.canUndo { await Task.yield() }
        XCTAssertTrue(ShellRegistry.shared.canUndo)
        backend.undo(isRepeat: false)
        for _ in 0..<20 where !ShellRegistry.shared.canRedo { await Task.yield() }
        XCTAssertTrue(ShellRegistry.shared.canRedo)
        XCTAssertFalse(ShellRegistry.shared.canUndo)
    }

    func testSidebarTreeRowsKeepTheirIdentityWhenRowsAboveChange() {
        let items = MockShellBackend().snapshot.sidebar
        let fixed = items.prefix(while: { $0.kind.isFixed }).count
        let rows = SidebarView.treeRows(items, after: fixed)
        XCTAssertEqual(Set(rows.map(\.id)).count, rows.count, "ids are unique")
        XCTAssertEqual(rows.map(\.index), Array(items.indices.dropFirst(fixed)))

        // Drop the first project: every other project keeps its id.
        guard let firstProject = rows.first(where: { if case .item(.project) = $0.id { true } else { false } }) else {
            return XCTFail("the fixtures have projects")
        }
        var fewer = items
        fewer.remove(at: firstProject.index)
        let after = SidebarView.treeRows(fewer, after: fixed)
        let projects = { (rows: [(id: SidebarView.TreeRowID, index: Int, item: SidebarItem)]) in
            rows.compactMap { row -> SidebarView.TreeRowID? in
                if case .item(.project) = row.id { row.id } else { nil }
            }
        }
        XCTAssertEqual(projects(after), Array(projects(rows).dropFirst()))
    }
}

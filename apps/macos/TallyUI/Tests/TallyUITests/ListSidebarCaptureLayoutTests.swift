// Round 2, task 5: List, sidebar, capture and Management structure.
// One group per area, each test named for its finding.

import AppKit
import SwiftUI
import XCTest
@testable import TallyUI

// MARK: List and sidebar

final class Asked: @unchecked Sendable {
    private let lock = NSLock()
    private var items: [String] = []
    func add(_ text: String) { lock.lock(); items.append(text); lock.unlock() }
    var all: [String] { lock.lock(); defer { lock.unlock() }; return items }
}

@MainActor
final class ListSidebarLayoutTests: XCTestCase {
    // Calm wayfinding task 5: the board's columns and rows.
    func test_aTwoLineListRowIsFiftyPoints() {
        XCTAssertEqual(PaperInk.listRowHeight, 50)
        // The cell lays out two lines inside it: title above the midline, meta below.
        let cell = TaskRowCell(frame: NSRect(x: 0, y: 0, width: 800, height: PaperInk.listRowHeight))
        let row = TaskList.Row(id: "1", title: "t", titleSpans: [InlineSpanModel(text: "t")], meta: "Sync", priority: "P3")
        cell.configure(.init(row: row, selected: false, completingSince: nil))
        cell.layoutSubtreeIfNeeded()
        let fields = cell.subviews.compactMap { $0 as? NSTextField }.filter { !$0.stringValue.isEmpty && $0.stringValue != "✓" }
        XCTAssertEqual(fields.count, 2, "title and meta")
        XCTAssertLessThan(fields[0].frame.maxY, fields[1].frame.minY + 0.5, "meta is line two")
    }

    func test_theColumnsAreStateEightyFourAndDueOneFifty() {
        XCTAssertEqual(ListColumns.stateWidth, 84)
        XCTAssertEqual(ListColumns.dueWidth, 150)
        let layout = ListColumns.make(rowWidth: 800)
        XCTAssertEqual(layout.dueRight, 800 - PaperInk.gutter)
        XCTAssertEqual(layout.stateX + 84 + ListColumns.gap + 150, layout.dueRight, accuracy: 0.01)
        XCTAssertEqual(layout.taskRight, layout.stateX - ListColumns.gap, accuracy: 0.01)
        XCTAssertEqual(ListColumns.titles, ["Task", "State", "Due"])
    }

    func test_todayShowsTheRailAtThirteenHundredAndHidesItAtNineHundredKeepingColumns() {
        let wide = ListBoardLayout.make(filter: .today, listWidth: 1300)
        let narrow = ListBoardLayout.make(filter: .today, listWidth: 900)
        XCTAssertTrue(wide.showsRail)
        XCTAssertFalse(narrow.showsRail)
        XCTAssertEqual(wide.columns, ["Task", "State", "Due"])
        XCTAssertEqual(narrow.columns, ["Task", "State", "Due"], "all three columns stay when the rail steps aside")
        XCTAssertTrue(ListBoardLayout.make(filter: .today, listWidth: 1100).showsRail)
        XCTAssertFalse(ListBoardLayout.make(filter: .today, listWidth: 1099).showsRail)
        for filter: TaskList.ViewFilter in [.all, .inbox, .waiting, .project("p")] {
            XCTAssertFalse(ListBoardLayout.make(filter: filter, listWidth: 1600).showsRail, "\(filter): the rail is Today's")
        }
        XCTAssertEqual(DayPlanRail.width, 296)
    }

    func test_anOverdueRowReadsFromYesterdayInTheOverdueToneWithNoPriorityText() {
        let row = TaskList.Row(
            id: "1", title: "Reply", titleSpans: [InlineSpanModel(text: "Reply")],
            meta: "Launch", priority: "P2", started: true, dueLabel: "◷ From yesterday", dueTone: .overdue)
        let cell = TaskRowCell(frame: NSRect(x: 0, y: 0, width: 800, height: PaperInk.listRowHeight))
        cell.configure(.init(row: row, selected: false, completingSince: nil))
        let texts = cell.drawnTexts
        XCTAssertEqual(texts.due, "◷ From yesterday")
        XCTAssertTrue(TaskRowCell.dueIsEmphasised(row), "overdue draws danger at weight 500")
        XCTAssertEqual(texts.state, "Started")
        XCTAssertEqual(texts.meta, "Launch")
        for text in [texts.title, texts.meta, texts.state, texts.due] {
            XCTAssertFalse(["P1", "P2", "P3", "P4"].contains { text.contains($0) }, "no priority text in \(text)")
        }
        var calm = row
        calm.dueTone = .none
        calm.started = false
        XCTAssertFalse(TaskRowCell.dueIsEmphasised(calm))
        XCTAssertEqual(TaskRowCell.stateText(calm), "")
    }

    func test_theRailListsItsBlocksOrSaysNoneArePlanned() {
        let strip = NowStrip.canned(.current)
        XCTAssertEqual(strip.blocks.filter(\.isCurrent).count, 1)
        XCTAssertEqual(strip.railTitle, "Day plan · 5 Dec")
        XCTAssertEqual(strip.blocks.map(\.initial), ["D", "R", "D", "A"])
        XCTAssertTrue(NowStrip.canned(.none).blocks.isEmpty)
        // Both build and lay out without a host.
        for blocks in [strip.blocks, []] {
            let host = NSHostingView(rootView: DayPlanRail(blocks: blocks, title: strip.railTitle))
            host.frame = NSRect(x: 0, y: 0, width: DayPlanRail.width, height: 600)
            host.layoutSubtreeIfNeeded()
            XCTAssertEqual(host.fittingSize.width, DayPlanRail.width, accuracy: 0.5)
        }
    }

    func test_overdueDueAndStateDrawAtWeightFiveHundred() {
        XCTAssertEqual(TaskRowCell.weightAxis(of: TaskRowCell.overdueDueFont), 500)
        XCTAssertEqual(TaskRowCell.weightAxis(of: TaskRowCell.stateColumnFont), 500)
        XCTAssertNotEqual(TaskRowCell.weightAxis(of: TaskRowCell.regularDueFont), 500, "ordinary due stays regular")
        XCTAssertEqual(TaskRowCell.overdueDueFont.pointSize, 13)
        XCTAssertEqual(TaskRowCell.stateColumnFont.pointSize, 12)
    }

    // L9
    func test_theSortToggleNamesWhatItDoesNext() {
        XCTAssertEqual(SidebarSortText.help(for: .manual), "Sort by needs attention")
        XCTAssertEqual(SidebarSortText.help(for: .needsAttention), "Sort manually")
        XCTAssertNotEqual(SidebarSortText.help(for: .manual), SidebarSortText.help(for: .needsAttention))
    }

    // L18
    func test_everyGroupLabelUsesTheHeadingStyle() {
        XCTAssertEqual(SidebarHeadingStyle.text("Ungrouped"), "UNGROUPED")
        XCTAssertEqual(SidebarHeadingStyle.text("Projects"), "PROJECTS")
        XCTAssertEqual(SidebarHeadingStyle.size, TallyType.captionSize)
    }

    // L19
    func test_aDragVeilsTheContentOnceAndLightly() {
        XCTAssertEqual(DragVeil.layers, 1)
        XCTAssertLessThanOrEqual(DragVeil.effectiveOpacity, 0.35, "was about 72% with two layers")
        XCTAssertGreaterThan(DragVeil.effectiveOpacity, 0.15, "the targets must still stand out")
    }

    // L20
    func test_everyFilterHasItsOwnEmptyCopy() {
        let filters: [TaskList.ViewFilter] = [.all, .today, .inbox, .waiting, .project("p")]
        let copies = filters.map { EmptyListState.copy(filter: $0, searching: false) }
        XCTAssertEqual(Set(copies.map(\.title)).count, filters.count, "titles differ")
        XCTAssertEqual(Set(copies.map(\.hint)).count, filters.count, "hints differ")
        XCTAssertEqual(EmptyListState.copy(filter: .today, searching: false).title, "Nothing due today")
        XCTAssertEqual(EmptyListState.copy(filter: .waiting, searching: false).title, "Nothing waiting")
        for filter in filters {
            XCTAssertEqual(EmptyListState.copy(filter: filter, searching: true).title, "Nothing matches")
        }
    }

    // L21
    func test_theProjectHeaderActionIsLabelled() {
        XCTAssertEqual(ProjectHeaderActions.addSectionTitle, "Add section")
        XCTAssertEqual(ProjectHeaderActions.labels, ["Add section…"])
    }

    // L22
    func test_zeroCountsAreHiddenAndTheColumnIsAligned() {
        XCTAssertNil(SidebarRowText.countLabel(SidebarItem(kind: .waiting, label: "Waiting", count: 0)))
        XCTAssertEqual(SidebarRowText.countLabel(SidebarItem(kind: .inbox, label: "Inbox", count: 7)), "7")
        XCTAssertGreaterThanOrEqual(SidebarRowText.countSlot, 14, "room for two digits at 11 pt")
    }
}

// MARK: Capture

@MainActor
final class CaptureLayoutTests: XCTestCase {
    // L10
    func test_bothMessagesAreNotices() {
        XCTAssertEqual(CaptureBand.content(notice: "Too long", info: nil, preview: ""), .error("Too long"))
        XCTAssertEqual(CaptureBand.content(notice: nil, info: "Added to Inbox", preview: ""), .info("Added to Inbox"))
    }

    // L11
    func test_theBandShowsTheParsedPreview() {
        XCTAssertEqual(
            CaptureBand.content(notice: nil, info: nil, preview: "P2 · due Fri · Work"),
            .preview("P2 · due Fri · Work")
        )
    }

    // L12
    func test_withNothingParsedTheBandNamesTheDestination() {
        XCTAssertEqual(CaptureBand.content(notice: nil, info: nil, preview: ""), .destination("→ Inbox"))
    }

    func test_aRefusalOutranksTheConfirmationAndThePreview() {
        XCTAssertEqual(CaptureBand.content(notice: "no", info: "yes", preview: "P1 · Inbox"), .error("no"))
        XCTAssertEqual(CaptureBand.content(notice: nil, info: "yes", preview: "P1 · Inbox"), .info("yes"))
    }

    func test_rapidEditsAskForThePreviewOnceForTheFinalText() async {
        let model = CaptureModel()
        model.sleep = { _ in } // no real clock: only cancellation coalesces
        let asked = Asked()
        model.previewSource = { text in asked.add(text); return "P2 · Inbox" }
        for text in ["C", "Ca", "Cal", "Call", "Call Sam !p2"] { model.textChanged(text) }
        XCTAssertEqual(asked.all, [], "nothing is asked while the line is still changing")
        await model.settlePreview()
        XCTAssertEqual(asked.all, ["Call Sam !p2"])
        XCTAssertEqual(model.previewRequests, 1)
        XCTAssertEqual(model.preview, "P2 · Inbox")
    }

    func test_aSlowPreviewDoesNotBlockTheMainActor() async {
        let model = CaptureModel()
        model.sleep = { _ in }
        let gate = DispatchSemaphore(value: 0)
        model.previewSource = { _ in
            _ = gate.wait(timeout: .now() + 2) // a slow worker call
            return "P2 · Inbox"
        }
        let start = Date()
        model.textChanged("Call Sam !p2")
        for _ in 0..<20 { await Task.yield() }
        XCTAssertLessThan(Date().timeIntervalSince(start), 1, "the main actor stayed free while the worker was busy")
        XCTAssertEqual(model.preview, "", "nothing is applied before the worker answers")
        gate.signal()
        await model.settlePreview()
        XCTAssertEqual(model.preview, "P2 · Inbox")
    }

    func test_aStalePreviewIsDroppedWhenTheLineMovedOnOrWasFiled() async {
        let model = CaptureModel()
        model.sleep = { _ in }
        let gate = DispatchSemaphore(value: 0)
        model.previewSource = { _ in _ = gate.wait(timeout: .now() + 2); return "P1 · Inbox" }
        model.textChanged("Call Sam !p1")
        for _ in 0..<20 { await Task.yield() }
        model.resetPreview() // filing resets the preview
        gate.signal()
        await model.settlePreview()
        try? await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(model.preview, "", "a result that arrives after the reset is not shown")
    }

    func test_clearingTheLineEmptiesThePreviewWithoutParsing() async {
        let model = CaptureModel()
        model.sleep = { _ in }
        let asked = Asked()
        model.previewSource = { text in asked.add(text); return "P2 · Inbox" }
        model.textChanged("Call Sam !p2")
        await model.settlePreview()
        model.textChanged("")
        XCTAssertEqual(model.preview, "")
        model.textChanged("later")
        model.resetPreview()
        await model.settlePreview()
        XCTAssertEqual(asked.all.count, 1, "a reset drops the waiting request")
        XCTAssertEqual(model.preview, "")
    }

    func test_theMockPreviewReadsTheSameTokens() {
        let backend = MockCaptureBackend()
        XCTAssertEqual(backend.preview("Call Sam !p2 ~fri"), "P2 · due Fri · Inbox")
        XCTAssertEqual(backend.preview("Plain words"), "")
        XCTAssertEqual(backend.preview("Call Sam ~someday"), "", "unrecognised tokens stay in the title")
    }
}

// MARK: Management

@MainActor
final class ManagementLayoutTests: XCTestCase {
    private func makeModel() -> (ManagementModel, MockManagementBackend) {
        let backend = MockManagementBackend.sample()
        return (ManagementModel(backend: backend, catalog: MockManagementIconCatalog()), backend)
    }

    // M2
    func test_theRowBeingRenamedIsMarked() {
        let (model, _) = makeModel()
        model.perform { $0.openFolders() }
        model.perform { $0.startRename(folder: "f-life") }
        XCTAssertTrue(model.isMarked("f-life"))
        XCTAssertFalse(model.isMarked("f-office"))
        model.perform { $0.openProjects() }
        model.perform { $0.openProjectRename(project: "p-work") }
        XCTAssertTrue(model.isMarked("p-work"))
        XCTAssertFalse(model.isMarked("p-home"))
    }

    // M5
    func test_createStaysOffWhileTheErrorIsUnchanged() {
        let (model, _) = makeModel()
        model.perform { $0.openProjects() }
        model.setInput("work")
        XCTAssertTrue(model.canSubmit)
        model.submit()
        XCTAssertNotNil(model.snapshot.error)
        XCTAssertFalse(model.canSubmit, "the same name would only fail again")
        XCTAssertFalse(ManagementModel.footerHints(model.snapshot, selectedRow: nil).contains("↵ create"), "the footer does not offer it either")
        model.setInput("works")
        XCTAssertTrue(model.canSubmit, "edited: live again")
    }

    // M6
    func test_everyManagementCardIsOneWidth() {
        XCTAssertEqual(ManagementStyle.confirmWidth, ManagementStyle.panelWidth)
        XCTAssertEqual(ManagementStyle.pickerWidth, ManagementStyle.panelWidth)
    }

    func test_theSectionsTabKeepsTheSharedFooter() {
        let (model, _) = makeModel()
        model.showSections()
        XCTAssertTrue(ManagementModel.showsFooterActions(model.snapshot))
        let hints = ManagementModel.footerHints(model.snapshot, selectedRow: nil)
        XCTAssertTrue(hints.contains("⌃Tab next tab"))
        XCTAssertTrue(hints.contains("esc close"))
    }

    // M7
    func test_theChooserOpensOnTheProjectsCurrentFolder() {
        let (model, _) = makeModel()
        model.openFolderChooser(project: "p-home") // in Life, the second folder
        XCTAssertEqual(model.snapshot.folderPicker, "p-home")
        XCTAssertEqual(model.folderChoice, 2)
        XCTAssertEqual(model.chooserCurrent, 2)
        model.perform { $0.closeFolderPicker() }
        model.openFolderChooser(project: "p-garden") // no folder
        XCTAssertEqual(model.folderChoice, 0)
        XCTAssertEqual(model.chooserCurrent, 0)
    }

    func test_managementAnchorsToTheTopSoACardGrowsDownward() {
        XCTAssertTrue(ManagementStyle.anchorsTop)
    }

    // M8
    func test_theErrorSlotIsReservedOnlyAfterTheFirstError() {
        let (model, _) = makeModel()
        model.perform { $0.openProjects() }
        XCTAssertEqual(model.errorSlotHeight, 0, "no dead band before any error")
        model.setInput("work")
        model.submit()
        XCTAssertEqual(model.errorSlotHeight, ManagementErrorSlot.height)
        model.setInput("works")
        XCTAssertEqual(model.errorSlotHeight, ManagementErrorSlot.height, "kept, so the list does not jump")
        model.openTab(.folders)
        XCTAssertEqual(model.errorSlotHeight, 0, "a new tab starts clean")
    }

    // M9
    func test_theIconPickerTitleNamesItsTarget() {
        let (model, _) = makeModel()
        model.openIconPicker(target: .project("p-work"))
        XCTAssertEqual(model.iconPickerTitle, "Icon for Work")
        model.perform { $0.closeIconPicker() }
        model.openIconPicker(target: .folder("f-life"))
        XCTAssertEqual(model.iconPickerTitle, "Icon for Life")
    }

    func test_theIconCountShowsOnlyWhenFiltered() {
        let (model, _) = makeModel()
        model.openIconPicker(target: .project("p-garden"))
        XCTAssertFalse(model.showsIconCount)
        model.setIconQuery("ar")
        XCTAssertTrue(model.showsIconCount)
        model.setIconQuery("")
        model.perform { $0.setIconCategory("Animals") }
        XCTAssertTrue(model.showsIconCount)
    }

    func test_theIconChipsAreTrimmed() {
        let (model, _) = makeModel()
        XCTAssertLessThanOrEqual(model.iconChips.count, 8)
    }

    // M10
    func test_addSectionRevealsOnHoverInsteadOfShoutingOnEveryRow() {
        XCTAssertTrue(ManagementModel.addSectionRevealsOnHover)
    }

    // M11
    func test_aPlainTabHasNoBigTitleAndTheCountMovesToTheTab() {
        let (model, _) = makeModel()
        model.openTab(.projects)
        XCTAssertNil(ManagementModel.heading(for: model.snapshot))
        XCTAssertEqual(ManagementModel.tabTitle(.projects, snapshot: model.snapshot), "Projects 4")
        XCTAssertEqual(ManagementModel.tabTitle(.folders, snapshot: model.snapshot), "Folders 2")
        XCTAssertEqual(ManagementModel.tabTitle(.people, snapshot: model.snapshot), "People 2")
        model.openTab(.folders)
        model.perform { $0.startRename(folder: "f-life") }
        XCTAssertEqual(ManagementModel.heading(for: model.snapshot), "Rename folder")
    }

    // M16
    func test_theSectionsEmptyCopyBranchesOnHavingProjects() {
        let none = ManagementModel.emptyCopy(for: .sections, hasProjects: false)
        let some = ManagementModel.emptyCopy(for: .sections, hasProjects: true)
        XCTAssertNotEqual(none, some)
        XCTAssertTrue(none.contains("Create a project first"), none)
        XCTAssertTrue(some.contains("Add section"), some)
    }

    // M17
    func test_theArchiveConfirmSaysItIsUndoableAndShowsAHint() {
        XCTAssertEqual(ManagementArchiveConfirm.undoHint, "⌘Z restores it.")
        XCTAssertEqual(ManagementArchiveConfirm.hint, "↵ or esc cancels · click Archive to confirm")
    }

    // M18
    func test_newProjectInFolderPassesTheFolder() {
        let (model, backend) = makeModel()
        FolderMenuAction.newProject.apply(to: backend, folder: "f-life", model: model)
        XCTAssertEqual(model.newProjectFolder, "f-life")
        XCTAssertEqual(backend.snapshot.mode, .projects)
    }

    // M19
    func test_noIconShowsAFaintGlyphNotADashedBox() {
        XCTAssertNotNil(ManagementEntityIconButton.placeholderGlyph)
        XCTAssertTrue(TablerIcons.has("mood-smile"))
        XCTAssertLessThan(ManagementEntityIconButton.placeholderOpacity, 0.6)
    }

    // M20
    func test_theCardShadowBelongsToItsBackgroundShape() {
        XCTAssertTrue(ManagementStyle.shadowOnBackgroundOnly)
    }
}

@MainActor
final class ListRowGeometryTests: XCTestCase {
    private func cell(meta: String) -> TaskRowCell {
        let row = TaskList.Row(
            id: "1", title: "Reply", titleSpans: [InlineSpanModel(text: "Reply")],
            meta: meta, priority: "P2", started: false, dueLabel: "Today", dueTone: .none)
        let cell = TaskRowCell(frame: NSRect(x: 0, y: 0, width: 800, height: PaperInk.listRowHeight))
        cell.configure(.init(row: row, selected: false, completingSince: nil))
        cell.layoutSubtreeIfNeeded()
        return cell
    }

    private func titleMidY(_ cell: TaskRowCell) -> CGFloat {
        cell.subviews.compactMap { $0 as? NSTextField }.first { $0.stringValue == "Reply" }!.frame.midY
    }

    func test_aRowWithNoMetaCentresItsTitleOnTheRow() {
        let bare = cell(meta: "")
        XCTAssertEqual(titleMidY(bare), bare.bounds.midY, accuracy: 0.5, "level with the ring and the Due cell")
        let two = cell(meta: "Launch")
        XCTAssertLessThan(titleMidY(two), two.bounds.midY - 5, "with a meta line the title keeps the top half")
    }

    func test_rowsFitTheirLinesAndHeadingsHaveAirAbove() {
        let heading = TaskList.Slot.heading(TaskList.HeadingRow(at: 0, section: "s", name: "Next", icon: nil))
        let bare = TaskList.Row(id: "1", title: "t", titleSpans: [InlineSpanModel(text: "t")], meta: "", priority: "P3")
        var meta = bare
        meta.meta = "Sync"
        var snoozed = bare
        snoozed.snoozedLabel = "snoozed until Mon 09:00"
        let rows = [bare, meta, snoozed]
        XCTAssertEqual(TaskTable.Coordinator.height(of: heading, rows: rows), 52)
        XCTAssertEqual(TaskTable.Coordinator.height(of: .task(0), rows: rows), 40, "the title alone")
        XCTAssertEqual(TaskTable.Coordinator.height(of: .task(1), rows: rows), 50, "title and meta")
        XCTAssertEqual(TaskTable.Coordinator.height(of: .task(2), rows: rows), 50, "a snoozed row shows its wake time")
    }

    func test_sectionHeadingsAreTheSerifTitleAsTypedWithNoRules() {
        TallyFonts.register()
        let cell = HeadingRowCell(frame: NSRect(x: 0, y: 0, width: 800, height: PaperInk.listHeadingHeight))
        cell.configure(TaskList.HeadingRow(at: 0, section: "s", name: "Next week", icon: nil))
        cell.layoutSubtreeIfNeeded()
        let field = cell.subviews.compactMap { $0 as? NSTextField }.first
        XCTAssertEqual(field?.stringValue, "Next week", "no longer forced to capitals")
        XCTAssertEqual(field?.font?.pointSize, 17)
        XCTAssertEqual(field?.font?.familyName, PaperInk.serif)
        XCTAssertEqual((field?.frame.minX ?? 0) + 2, ListColumns.make(rowWidth: 800).taskX, accuracy: 0.5,
                       "in line with the task titles")
        let rules = (cell.layer?.sublayers ?? []).filter { $0.frame.height <= 1 && $0.backgroundColor != nil }
        XCTAssertEqual(rules.count, 0, "no divider under the heading")
    }
}

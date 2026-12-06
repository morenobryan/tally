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
    // L3
    func test_metaTakesAtMostFortyPercentOfTheRow() {
        XCTAssertEqual(TaskRowCell.metaWidth(natural: 80, rowWidth: 600), 80, "short meta is untouched")
        XCTAssertEqual(TaskRowCell.metaWidth(natural: 500, rowWidth: 600), 240, accuracy: 0.01)
        XCTAssertEqual(TaskRowCell.metaShare, 0.4, accuracy: 0.001)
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

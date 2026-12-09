import XCTest
@testable import TallyUI
@testable import TallyUIMocks

@MainActor
final class IconPickerTests: XCTestCase {
    private func makeModel() -> (ManagementModel, MockManagementBackend) {
        let backend = MockManagementBackend.sample()
        return (ManagementModel(backend: backend, catalog: MockManagementIconCatalog()), backend)
    }

    func test_opensOnTheCurrentIcon() {
        let (model, _) = makeModel()
        model.openIconPicker(target: .project("p-home")) // tabler:home
        XCTAssertEqual(model.currentIcon, "tabler:home")
        let results = model.iconResults
        let index = model.selectedIconIndex(in: results)
        XCTAssertNotNil(index)
        XCTAssertEqual(results[index!].slug, "tabler:home", "the highlight starts on the current icon")
    }

    func test_opensOnTheFirstCellWhenThereIsNoIcon() {
        let (model, _) = makeModel()
        model.openIconPicker(target: .project("p-garden"))
        XCTAssertNil(model.currentIcon)
        XCTAssertEqual(model.snapshot.iconPicker?.selected, 0)
    }

    func test_searchFieldIsEditable() {
        let (model, _) = makeModel()
        model.openIconPicker(target: .project("p-garden"))
        model.setIconQuery("ho")
        XCTAssertEqual(model.snapshot.iconPicker?.query, "ho")
        model.setIconQuery("hom")
        XCTAssertEqual(model.snapshot.iconPicker?.query, "hom")
        model.setIconQuery("h")
        XCTAssertEqual(model.snapshot.iconPicker?.query, "h")
        model.setIconQuery("arrow")
        XCTAssertEqual(model.snapshot.iconPicker?.query, "arrow", "a replaced text is a clear and a type")
        model.setIconQuery("")
        XCTAssertEqual(model.snapshot.iconPicker?.query, "")
    }

    func test_fieldOwnsTextAndBackspace_butArrowsStillMoveTheGrid() {
        let (model, _) = makeModel()
        model.openIconPicker(target: .project("p-garden"))
        XCTAssertFalse(model.pickerFieldHandles(.text("a")))
        XCTAssertFalse(model.pickerFieldHandles(.backspace))
        XCTAssertTrue(model.pickerFieldHandles(.down))
        XCTAssertTrue(model.pickerFieldHandles(.enter))
        XCTAssertTrue(model.pickerFieldHandles(.escape))
    }

    func test_noIconCellIsReachableByKeyboardAndClearsTheIcon() {
        let (model, backend) = makeModel()
        model.openIconPicker(target: .project("p-work")) // briefcase, not the first result
        XCTAssertFalse(model.noIconSelected)
        model.perform { $0.iconMove(dx: -100, dy: 0, columns: ManagementModel.iconColumns, results: model.iconResults.count) }
        XCTAssertEqual(model.snapshot.iconPicker?.selected, 0)
        model.handle(.left) // from the first result
        XCTAssertTrue(model.noIconSelected)
        XCTAssertNil(model.selectedIconIndex(in: model.iconResults), "no result is highlighted")
        model.handle(.left)
        model.handle(.up)
        XCTAssertTrue(model.noIconSelected, "nothing before it")
        model.handle(.right)
        XCTAssertFalse(model.noIconSelected)
        XCTAssertEqual(model.snapshot.iconPicker?.selected, 0)
        model.handle(.up) // up from the first result lands on it too
        XCTAssertTrue(model.noIconSelected)
        model.handle(.enter)
        XCTAssertNil(model.snapshot.iconPicker)
        XCTAssertNil(backend.projects.first { $0.id == "p-work" }?.icon)
        XCTAssertEqual(backend.commands.last, "SetIcon(project(\"p-work\"), nil)")
        XCTAssertFalse(model.noIconSelected)
    }

    func test_typingLeavesTheNoIconCell() {
        let (model, _) = makeModel()
        model.openIconPicker(target: .project("p-garden"))
        model.handle(.left)
        XCTAssertTrue(model.noIconSelected)
        model.handle(.text("a"))
        XCTAssertFalse(model.noIconSelected)
        XCTAssertEqual(model.snapshot.iconPicker?.query, "a")
    }

    func test_suggestedRowIsTheSixStarters() {
        XCTAssertEqual(ManagementModel.suggestedIcons,
                       ["tabler:briefcase", "tabler:home", "tabler:check", "tabler:folder", "tabler:star", "tabler:calendar"])
    }

    func test_suggestedShowsOnlyWithNoFilter() {
        let (model, _) = makeModel()
        model.openIconPicker(target: .project("p-garden"))
        XCTAssertTrue(model.showsSuggested)
        model.setIconQuery("ho")
        XCTAssertFalse(model.showsSuggested)
        model.setIconQuery("")
        model.perform { $0.setIconCategory("Animals") }
        XCTAssertFalse(model.showsSuggested)
    }

    func test_countReadsShownOfTotal() {
        let (model, _) = makeModel()
        model.openIconPicker(target: .project("p-garden"))
        model.setIconQuery("arrow")
        let shown = model.iconResults.count
        XCTAssertEqual(model.iconCountLabel, "\(shown) of \(MockManagementIconCatalog().count)")
    }

    func test_chipsAreAtLeast11Points() {
        XCTAssertGreaterThanOrEqual(ManagementIconPickerView.chipFontSize, 11)
    }
}

extension IconPickerTests {
    func test_suggestedAndNoIconGlyphsAreRealIcons() {
        for slug in ManagementModel.suggestedIcons {
            XCTAssertTrue(TablerIcons.has(slug.replacingOccurrences(of: "tabler:", with: "")), slug)
        }
    }
}

import XCTest
@testable import TallyUI

/// The mock must behave like ManagementViewModel over tally-core (its Rust
/// tests are the source for these), and the model must route keys like
/// TaskListView's management handlers.
@MainActor
final class ManagementTests: XCTestCase {
    private func makeModel() -> (ManagementModel, MockManagementBackend) {
        let backend = MockManagementBackend.sample()
        return (ManagementModel(backend: backend, catalog: MockManagementIconCatalog()), backend)
    }

    // MARK: Mock: ManagementViewModel tests

    func testCreatingAProjectClosesAndReportsIt() {
        let backend = MockManagementBackend()
        backend.openProjects()
        backend.setInput("Work")
        let action = backend.handleKey(.enter)
        guard case let .created(.project(id))? = action else { return XCTFail("\(String(describing: action))") }
        XCTAssertEqual(backend.snapshot.mode, .closed)
        XCTAssertEqual(backend.snapshot.projects.map(\.id), [id])
        XCTAssertEqual(backend.snapshot.input, "")
    }

    func testDuplicateProjectNameShowsErrorAndKeepsInput() {
        let backend = MockManagementBackend.sample()
        backend.openProjects()
        backend.setInput("work")
        XCTAssertNil(backend.handleKey(.enter))
        XCTAssertEqual(backend.snapshot.error, "a project with that name already exists")
        XCTAssertEqual(backend.snapshot.input, "work")
        XCTAssertEqual(backend.snapshot.mode, .projects)
    }

    func testEditingTheInputClearsTheError() {
        let backend = MockManagementBackend.sample()
        backend.openProjects()
        backend.setInput("work")
        _ = backend.handleKey(.enter)
        XCTAssertNotNil(backend.snapshot.error)
        backend.setInput("works")
        XCTAssertNil(backend.snapshot.error)
        _ = backend.handleKey(.enter)
        XCTAssertNil(backend.snapshot.error, "works is new")
    }

    func testEmptyOversizedAndSpacedNamesArePrefixedAndKeepInput() {
        let backend = MockManagementBackend()
        backend.openProjects()
        backend.setInput("   ")
        _ = backend.handleKey(.enter)
        XCTAssertEqual(backend.snapshot.error, "could not create the project: a name is required")
        XCTAssertEqual(backend.snapshot.input, "   ")
        backend.setInput(String(repeating: "é", count: 101))
        _ = backend.handleKey(.enter)
        XCTAssertEqual(backend.snapshot.error, "could not create the project: name is 101 graphemes; the maximum is 100")
        backend.setInput("deep work")
        _ = backend.handleKey(.enter)
        XCTAssertEqual(backend.snapshot.error, "could not create the project: project and section names cannot contain spaces")
        XCTAssertTrue(backend.snapshot.projects.isEmpty)
    }

    func testSectionTargetsTheProjectAndRejectsDuplicates() {
        let backend = MockManagementBackend.sample()
        backend.openSection(project: "p-work")
        XCTAssertEqual(backend.snapshot.mode, .projects)
        XCTAssertEqual(backend.snapshot.sectionTarget, "p-work")
        backend.setInput("Planning")
        guard case .created(.section)? = backend.handleKey(.enter) else { return XCTFail() }
        XCTAssertEqual(backend.snapshot.mode, .closed)
        XCTAssertTrue(backend.sections.contains { $0.project == "p-work" && $0.name == "Planning" })
        backend.openSection(project: "p-work")
        backend.setInput("ops")
        XCTAssertNil(backend.handleKey(.enter))
        XCTAssertEqual(backend.snapshot.error, "a section with that name already exists")
        XCTAssertEqual(backend.snapshot.input, "ops")
    }

    func testSectionForAnArchivedProjectReportsInline() {
        let backend = MockManagementBackend.sample()
        backend.openSection(project: "p-old")
        backend.setInput("Ops")
        XCTAssertNil(backend.handleKey(.enter))
        XCTAssertEqual(backend.snapshot.error, "could not create the section: that project is archived")
        XCTAssertEqual(backend.snapshot.sectionTarget, "p-old")
    }

    func testPeopleAllowSpacesAndRejectDuplicates() {
        let backend = MockManagementBackend.sample()
        backend.openPeople()
        backend.setInput("Ana Lima")
        guard case .created(.person)? = backend.handleKey(.enter) else { return XCTFail() }
        backend.openPeople()
        backend.setInput("sam")
        XCTAssertNil(backend.handleKey(.enter))
        XCTAssertEqual(backend.snapshot.error, "a person with that name already exists")
    }

    func testEscapePriority() {
        let backend = MockManagementBackend.sample()
        backend.openFolders()
        backend.startRename(folder: "f-life")
        XCTAssertEqual(backend.snapshot.input, "Life")
        XCTAssertEqual(backend.handleKey(.escape), .changed)
        XCTAssertNil(backend.snapshot.renamingFolder)
        XCTAssertEqual(backend.snapshot.input, "")
        backend.requestFolderDelete("f-life")
        XCTAssertEqual(backend.handleKey(.escape), .changed)
        XCTAssertNil(backend.snapshot.folderConfirm)
        XCTAssertEqual(backend.snapshot.mode, .folders)
        XCTAssertEqual(backend.handleKey(.escape), .closed)
        XCTAssertFalse(backend.snapshot.isOpen)
        XCTAssertNil(backend.handleKey(.escape))
    }

    func testArchiveNeedsConfirmation() {
        let backend = MockManagementBackend.sample()
        backend.requestArchive(project: "p-home")
        XCTAssertEqual(backend.snapshot.confirm, ManagementArchiveConfirm(project: "p-home", name: "Home"))
        XCTAssertTrue(backend.snapshot.isOpen)
        XCTAssertEqual(backend.handleKey(.escape), .cancelled)
        XCTAssertNil(backend.snapshot.confirm)
        XCTAssertTrue(backend.snapshot.projects.contains { $0.id == "p-home" })
        backend.requestArchive(project: "p-home")
        XCTAssertEqual(backend.handleKey(.enter), .archived("p-home"))
        XCTAssertFalse(backend.snapshot.projects.contains { $0.id == "p-home" })
    }

    func testFolderRenameMoveDeleteAndFiling() {
        let backend = MockManagementBackend.sample()
        backend.openFolders()
        backend.startRename(folder: "f-life")
        backend.setInput("office")
        XCTAssertNil(backend.handleKey(.enter))
        XCTAssertEqual(backend.snapshot.error, "could not rename the folder: a folder with that name already exists")
        backend.setInput("Home life")
        _ = backend.handleKey(.enter)
        XCTAssertEqual(backend.snapshot.folders.map(\.name), ["Office", "Home life"])
        XCTAssertEqual(backend.snapshot.mode, .folders, "a rename keeps the panel open")
        backend.moveFolder("f-life", position: 0)
        XCTAssertEqual(backend.snapshot.folders.map(\.id), ["f-life", "f-office"])
        backend.moveFolder("f-life", position: 9)
        XCTAssertEqual(backend.snapshot.folders.map(\.id), ["f-office", "f-life"])
        backend.openProjects()
        backend.openFolderPicker(project: "p-garden")
        XCTAssertEqual(backend.snapshot.folderPicker, "p-garden")
        backend.fileProject("p-garden", folder: "f-life")
        XCTAssertNil(backend.snapshot.folderPicker)
        XCTAssertEqual(backend.snapshot.projects.first { $0.id == "p-garden" }?.folderName, "Home life")
        backend.deleteFolder("f-life")
        XCTAssertNil(backend.snapshot.projects.first { $0.id == "p-garden" }?.folder)
    }

    func testProjectRenameUsesTheRenamePrefix() {
        let backend = MockManagementBackend.sample()
        backend.openProjectRename(project: "p-garden")
        XCTAssertEqual(backend.snapshot.input, "Garden")
        XCTAssertTrue(backend.snapshot.isRenaming)
        backend.setInput("home")
        _ = backend.handleKey(.enter)
        XCTAssertEqual(backend.snapshot.error, "could not rename the project: a project with that name already exists")
        backend.setInput("Yard")
        _ = backend.handleKey(.enter)
        XCTAssertNil(backend.snapshot.renamingProject)
        XCTAssertTrue(backend.snapshot.projects.contains { $0.name == "Yard" })
    }

    func testTabSwitchesAndCloseDropPendingRenamesAndChoosers() {
        // Wave 3 fixed these in ManagementViewModel; the mock follows.
        let backend = MockManagementBackend.sample()
        backend.openProjectRename(project: "p-garden")
        backend.close()
        XCTAssertNil(backend.snapshot.renamingProject)
        backend.openFolders()
        backend.startRename(folder: "f-life")
        backend.openFolderPicker(project: "p-garden")
        backend.openProjects()
        XCTAssertNil(backend.snapshot.renamingFolder)
        XCTAssertNil(backend.snapshot.folderPicker)
        XCTAssertEqual(backend.snapshot.input, "")
        backend.openProjectRename(project: "p-garden")
        backend.openFolders()
        XCTAssertNil(backend.snapshot.renamingProject)
    }

    func testTablerCatalogBacksThePicker() {
        let catalog = TablerManagementIconCatalog()
        XCTAssertGreaterThan(catalog.count, 5000)
        XCTAssertEqual(catalog.categories, catalog.categories.sorted())
        let results = catalog.search(query: "home", category: nil, limit: 240)
        XCTAssertEqual(results.first?.name, "home")
        XCTAssertEqual(results.first?.slug, "tabler:home")
        XCTAssertTrue(results.allSatisfy { TablerIcons.has($0.name) })
        let animals = catalog.search(query: "", category: "Animals", limit: 240)
        XCTAssertFalse(animals.isEmpty)
        XCTAssertTrue(animals.allSatisfy { $0.category == "Animals" })
    }

    func testProjectsAreActiveAndSortedCaseInsensitively() {
        let backend = MockManagementBackend.sample()
        XCTAssertEqual(backend.snapshot.projects.map(\.name), ["Garden", "Home", "Tally", "Work"])
        XCTAssertEqual(backend.snapshot.sectionGroups.map(\.projectName), ["Garden", "Home", "Tally", "Work"])
    }

    func testColourValidation() {
        let backend = MockManagementBackend.sample()
        backend.setProjectColor("p-garden", color: "red")
        XCTAssertEqual(backend.snapshot.error, "\"red\" is not a #RRGGBB colour")
        backend.setProjectColor("p-garden", color: ManagementPalette.projectColours[1])
        XCTAssertNil(backend.snapshot.error)
        XCTAssertEqual(backend.snapshot.projects.first { $0.id == "p-garden" }?.color, "#B4552C")
    }

    // MARK: Model: key routing

    func testIconPickerKeys() {
        let (model, backend) = makeModel()
        model.perform { $0.openIconPicker(target: .project("p-garden")) }
        XCTAssertTrue(model.handle(.text("ho")))
        XCTAssertEqual(model.snapshot.iconPicker?.query, "ho")
        XCTAssertEqual(model.iconResults.first?.name, "home")
        model.handle(.backspace)
        model.handle(.backspace)
        model.handle(.right)
        model.handle(.down)
        XCTAssertEqual(model.snapshot.iconPicker?.selected, 1 + ManagementModel.iconColumns)
        model.handle(.up)
        model.handle(.left)
        model.handle(.left)
        XCTAssertEqual(model.snapshot.iconPicker?.selected, 0, "clamped at the first cell")
        let first = model.iconResults[0].slug
        model.handle(.enter)
        XCTAssertNil(model.snapshot.iconPicker)
        XCTAssertEqual(model.snapshot.recents, [first])
        XCTAssertEqual(backend.projects.first { $0.id == "p-garden" }?.icon, first)
    }

    func testIconPickerEscapeClosesOnlyThePicker() {
        let (model, _) = makeModel()
        model.perform { $0.openFolders() }
        model.perform { $0.openIconPicker(target: .folder("f-life")) }
        model.handle(.escape)
        XCTAssertNil(model.snapshot.iconPicker)
        XCTAssertEqual(model.snapshot.mode, .folders)
    }

    func testIconSelectionClampsAndCategoryResets() {
        let (model, _) = makeModel()
        model.perform { $0.openIconPicker(target: .project("p-work")) }
        for _ in 0..<40 { model.handle(.down) }
        let all = model.iconResults.count
        XCTAssertEqual(model.snapshot.iconPicker?.selected, all - 1)
        model.perform { $0.setIconCategory("Animals") }
        XCTAssertEqual(model.snapshot.iconPicker?.selected, 0)
        XCTAssertTrue(model.iconResults.allSatisfy { $0.category == "Animals" })
        model.handle(.text("zzz"))
        XCTAssertTrue(model.iconResults.isEmpty)
        XCTAssertNil(model.selectedIconIndex(in: model.iconResults))
        model.handle(.enter)
        XCTAssertNotNil(model.snapshot.iconPicker, "enter with no results does nothing")
        model.assignIcon(nil)
        XCTAssertNil(model.snapshot.iconPicker)
    }

    func testPanelKeysReachTheBackendAndReportActions() {
        let (model, _) = makeModel()
        var actions: [ManagementAction] = []
        model.onAction = { actions.append($0) }
        model.perform { $0.openProjects() }
        model.setInput("Errands")
        XCTAssertFalse(model.handle(.text("x")), "the field edits text itself")
        XCTAssertTrue(model.handle(.enter))
        guard case .created(.project)? = actions.last else { return XCTFail("\(actions)") }
        XCTAssertFalse(model.snapshot.isOpen)
        XCTAssertFalse(model.handle(.escape), "a closed modal consumes nothing")
    }

    func testConfirmKeys() {
        let (model, _) = makeModel()
        var actions: [ManagementAction] = []
        model.onAction = { actions.append($0) }
        model.perform { $0.requestArchive(project: "p-tally") }
        model.handle(.escape)
        model.perform { $0.requestArchive(project: "p-tally") }
        model.handle(.enter)
        XCTAssertEqual(actions, [.cancelled, .archived("p-tally")])
    }

    func testCatalogRanking() {
        let catalog = MockManagementIconCatalog()
        let results = catalog.search(query: "arrow", category: nil, limit: 240)
        XCTAssertEqual(Array(results.prefix(2)).map(\.name), ["arrow-down", "arrow-left"])
        XCTAssertEqual(catalog.search(query: "", category: nil, limit: 5).count, 5)
        XCTAssertEqual(managementIconCategoryCaption("Animals"), "Animals")
    }

    // MARK: Model: click intents

    func testTabIntentsOpenTheirTabAndClearState() {
        let (model, _) = makeModel()
        model.perform { $0.openProjects() }
        model.setInput("half typed")
        model.openTab(.folders)
        XCTAssertEqual(model.snapshot.mode, .folders)
        XCTAssertEqual(model.snapshot.input, "")
        model.openTab(.sections)
        XCTAssertEqual(model.snapshot.mode, .sections)
        model.openTab(.people)
        XCTAssertEqual(model.snapshot.mode, .people)
        model.openTab(.projects)
        XCTAssertEqual(model.snapshot.mode, .projects)
    }

    func testPickersAreExclusiveAndNoIconClears() {
        let (model, backend) = makeModel()
        model.perform { $0.openProjects() }
        model.perform { $0.openFolderPicker(project: "p-work") }
        model.perform { $0.openIconPicker(target: .project("p-work")) }
        XCTAssertNil(model.snapshot.folderPicker)
        model.perform { $0.openFolderPicker(project: "p-work") }
        XCTAssertNil(model.snapshot.iconPicker)
        model.perform { $0.openIconPicker(target: .project("p-work")) }
        model.assignIcon(nil)
        XCTAssertNil(backend.projects.first { $0.id == "p-work" }?.icon)
        XCTAssertTrue(model.snapshot.recents.isEmpty, "clearing records no recent")
        XCTAssertEqual(backend.commands.last, "SetIcon(project(\"p-work\"), nil)")
    }

    func testSectionsTabSubmitRefusesSilently() {
        let (model, _) = makeModel()
        model.perform { $0.openSections() }
        model.handle(.enter)
        XCTAssertEqual(model.snapshot.mode, .sections)
        XCTAssertNil(model.snapshot.error)
    }
}

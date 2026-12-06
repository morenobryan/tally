import AppKit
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
        XCTAssertEqual(backend.snapshot.error, "A project with that name already exists. Pick another name.")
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
        XCTAssertEqual(backend.snapshot.error, "Add a name, then try again.")
        XCTAssertEqual(backend.snapshot.input, "   ")
        backend.setInput(String(repeating: "é", count: 101))
        _ = backend.handleKey(.enter)
        XCTAssertEqual(backend.snapshot.error, "That name is too long: 101 characters, limit 100. Shorten it and try again.")
        backend.setInput("deep work")
        _ = backend.handleKey(.enter)
        XCTAssertEqual(backend.snapshot.error, "Project and section names cannot contain spaces. Use a dash instead.")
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
        XCTAssertEqual(backend.snapshot.error, "A section with that name already exists. Pick another name.")
        XCTAssertEqual(backend.snapshot.input, "ops")
    }

    func testSectionForAnArchivedProjectReportsInline() {
        let backend = MockManagementBackend.sample()
        backend.openSection(project: "p-old")
        backend.setInput("Ops")
        XCTAssertNil(backend.handleKey(.enter))
        XCTAssertEqual(backend.snapshot.error, "Could not create the section. That project is archived. Restore it first.")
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
        XCTAssertEqual(backend.snapshot.error, "A person with that name already exists. Pick another name.")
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
        XCTAssertEqual(backend.handleKey(.enter), .cancelled, "a bare return cancels")
        XCTAssertTrue(backend.snapshot.projects.contains { $0.id == "p-home" })
        backend.requestArchive(project: "p-home")
        XCTAssertEqual(backend.handleKey(.confirm), .archived("p-home"))
        XCTAssertFalse(backend.snapshot.projects.contains { $0.id == "p-home" })
    }

    func test_archiveConfirm_enterCancels() {
        let (model, backend) = makeModel()
        backend.requestArchive(project: "p-home")
        model.refresh()
        XCTAssertNotNil(model.snapshot.confirm)
        XCTAssertTrue(model.handle(.enter))
        XCTAssertNil(model.snapshot.confirm)
        XCTAssertTrue(model.snapshot.projects.contains { $0.id == "p-home" }, "a bare return must not archive")
        // The confirm button is the only way through.
        backend.requestArchive(project: "p-home")
        model.refresh()
        model.confirmArchive()
        XCTAssertFalse(model.snapshot.projects.contains { $0.id == "p-home" })
    }

    func test_folderDeleteConfirm_enterCancels() {
        let (model, backend) = makeModel()
        backend.openFolders()
        backend.requestFolderDelete("f-life")
        model.refresh()
        XCTAssertTrue(model.handle(.enter))
        XCTAssertNil(model.snapshot.folderConfirm)
        XCTAssertTrue(model.snapshot.folders.contains { $0.id == "f-life" })
    }

    func test_folderDelete_confirmsThroughTheConfirmKeyOnly() {
        let (model, backend) = makeModel()
        backend.openFolders()
        backend.requestFolderDelete("f-life")
        model.refresh()
        XCTAssertNotNil(model.snapshot.folderConfirm)
        _ = backend.handleKey(.enter)
        XCTAssertTrue(backend.folders.contains { $0.id == "f-life" }, "enter cancels")
        backend.requestFolderDelete("f-life")
        model.refresh()
        model.confirmDelete()
        XCTAssertFalse(model.snapshot.folders.contains { $0.id == "f-life" })
        XCTAssertNil(model.snapshot.folderConfirm)
        XCTAssertEqual(model.notice, Notice("Deleted Life", style: .info))
        XCTAssertEqual(backend.commands.last, "DeleteFolder(f-life)")
    }

    // MARK: Segmented control, Sections sub-state, folder control (M3, M4)

    func test_segmentsAreFoldersProjectsPeople() {
        XCTAssertEqual(ManagementModel.segments, [.folders, .projects, .people])
        XCTAssertEqual(ManagementModel.tabOrder, [.folders, .projects, .people])
    }

    func test_sectionsIsASubStateOfProjects() {
        XCTAssertEqual(ManagementModel.segment(for: .sections), .projects)
        XCTAssertEqual(ManagementModel.segment(for: .projects), .projects)
        XCTAssertEqual(ManagementModel.segment(for: .people), .people)
        let (model, _) = makeModel()
        model.openTab(.projects)
        model.showSections()
        XCTAssertEqual(model.snapshot.mode, .sections)
        model.showProjects()
        XCTAssertEqual(model.snapshot.mode, .projects)
    }

    func test_ctrlTab_cyclesFoldersProjectsPeople_andSectionsCountsAsProjects() {
        let (model, _) = makeModel()
        model.openTab(.folders)
        model.handle(.nextTab); XCTAssertEqual(model.snapshot.mode, .projects)
        model.handle(.nextTab); XCTAssertEqual(model.snapshot.mode, .people)
        model.handle(.nextTab); XCTAssertEqual(model.snapshot.mode, .folders)
        model.handle(.previousTab); XCTAssertEqual(model.snapshot.mode, .people)
        model.openTab(.sections)
        model.handle(.nextTab); XCTAssertEqual(model.snapshot.mode, .people)
        model.openTab(.sections)
        model.handle(.previousTab); XCTAssertEqual(model.snapshot.mode, .folders)
    }

    func test_nameField_handsTabChordsToTheModalButKeepsTypingNative() {
        let (model, _) = makeModel()
        XCTAssertTrue(model.nameFieldHandles(.nextTab))
        XCTAssertTrue(model.nameFieldHandles(.previousTab))
        XCTAssertFalse(model.nameFieldHandles(.text("a")))
        XCTAssertFalse(model.nameFieldHandles(.backspace))
        XCTAssertFalse(model.nameFieldHandles(.left))
        XCTAssertFalse(model.nameFieldHandles(.enter), "return and esc still reach the surface handler")
        XCTAssertFalse(model.nameFieldHandles(.escape))
    }

    func test_folderControl_isLabelledWithTheFolderAndAChevron() {
        XCTAssertEqual(ManagementModel.folderControlLabel(for: ManagedProject(id: "p", name: "Home", folderName: "Life")), "Life ▾")
        XCTAssertEqual(ManagementModel.folderControlLabel(for: ManagedProject(id: "p", name: "Garden")), "No folder ▾")
    }

    func test_heading_addsTheCountInsteadOfRepeatingTheSegment() {
        let (model, _) = makeModel()
        model.openTab(.projects)
        XCTAssertEqual(ManagementModel.heading(for: model.snapshot), "Projects · 4")
        model.openTab(.folders)
        XCTAssertEqual(ManagementModel.heading(for: model.snapshot), "Folders · 2")
        model.openTab(.people)
        XCTAssertEqual(ManagementModel.heading(for: model.snapshot), "People · 2")
        model.openTab(.folders)
        model.perform { $0.startRename(folder: "f-life") }
        XCTAssertEqual(ManagementModel.heading(for: model.snapshot), "Rename folder")
    }

    func test_addSectionIsSpelledOut() {
        XCTAssertEqual(ManagementModel.addSectionLabel, "Add section…")
    }

    func test_archiveConfirm_showsOpenCount() throws {
        let backend = MockManagementBackend.sample()
        backend.openTaskCounts = ["p-home": 3]
        backend.requestArchive(project: "p-home")
        let confirm = try XCTUnwrap(backend.snapshot.confirm)
        XCTAssertEqual(confirm.openTasks, 3)
        XCTAssertEqual(confirm.consequence, "Home has 3 open tasks. They stay in All.")
        XCTAssertEqual(ManagementArchiveConfirm(project: "p", name: "Home", openTasks: 1).consequence,
                       "Home has 1 open task. It stays in All.")
        XCTAssertEqual(ManagementArchiveConfirm(project: "p", name: "Home", openTasks: 0).consequence,
                       "Home has no open tasks.")
        XCTAssertFalse(confirm.consequence.contains("unarchive"))
    }

    func testFolderRenameMoveDeleteAndFiling() {
        let backend = MockManagementBackend.sample()
        backend.openFolders()
        backend.startRename(folder: "f-life")
        backend.setInput("office")
        XCTAssertNil(backend.handleKey(.enter))
        XCTAssertEqual(backend.snapshot.error, "Could not rename the folder. A folder with that name already exists. Pick another name.")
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
        XCTAssertEqual(backend.snapshot.error, "Could not rename the project. A project with that name already exists. Pick another name.")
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
        XCTAssertEqual(backend.snapshot.error, "\"red\" is not a valid colour. Use a #RRGGBB value such as #3366CC.")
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
        XCTAssertEqual(model.snapshot.iconPicker?.selected, 0)
        model.handle(.right)
        model.handle(.left)
        XCTAssertEqual(model.snapshot.iconPicker?.selected, 0, "the first result")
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
        XCTAssertTrue(model.snapshot.isOpen, "a create keeps the panel open for the next name")
        XCTAssertEqual(model.snapshot.mode, .projects)
        XCTAssertEqual(model.snapshot.input, "")
        XCTAssertTrue(model.handle(.escape))
        XCTAssertFalse(model.snapshot.isOpen)
        XCTAssertFalse(model.handle(.escape), "a closed modal consumes nothing")
    }

    func test_managementCreate_flashesRowAndPostsNotice() async {
        let (model, backend) = makeModel()
        var slept: [Duration] = []
        model.sleep = { slept.append($0) }
        model.perform { $0.openFolders() }
        model.setInput("Errands")
        model.submit()
        let created = backend.snapshot.folders.first { $0.name == "Errands" }
        XCTAssertNotNil(created)
        XCTAssertEqual(model.flashedRow, created?.id)
        XCTAssertEqual(model.notice, Notice("Created Errands", style: .info))
        XCTAssertEqual(model.snapshot.mode, .folders, "the field stays open and focused")
        await model.settleFlash()
        XCTAssertNil(model.flashedRow)
        XCTAssertEqual(slept, [.milliseconds(600)])
        model.setInput("Next")
        XCTAssertNil(model.notice, "typing again clears the confirmation")
    }

    func testSectionCreateLandsOnSectionsTabAndFlashesTheNewRow() async {
        let (model, backend) = makeModel()
        model.sleep = { _ in }
        model.perform { $0.openSection(project: "p-work") }
        model.setInput("Planning")
        model.submit()
        XCTAssertEqual(model.snapshot.mode, .sections)
        let row = backend.sections.first { $0.project == "p-work" && $0.name == "Planning" }
        XCTAssertNotNil(row)
        XCTAssertEqual(model.flashedRow, row?.id)
        XCTAssertTrue(model.snapshot.sectionGroups.flatMap(\.sections).contains { $0.id == row?.id })
        XCTAssertEqual(model.notice, Notice("Created Planning", style: .info))
        await model.settleFlash()
        XCTAssertNil(model.flashedRow)
    }

    func testCreateIsDisabledUntilANameIsTyped() {
        let (model, _) = makeModel()
        model.perform { $0.openFolders() }
        XCTAssertFalse(model.canSubmit)
        model.setInput("   ")
        XCTAssertFalse(model.canSubmit)
        model.setInput("Errands")
        XCTAssertTrue(model.canSubmit)
    }

    func testConfirmKeys() {
        let (model, _) = makeModel()
        var actions: [ManagementAction] = []
        model.onAction = { actions.append($0) }
        model.perform { $0.requestArchive(project: "p-tally") }
        model.handle(.escape)
        model.perform { $0.requestArchive(project: "p-tally") }
        model.handle(.enter) // default focus is Cancel: a bare return backs out
        model.perform { $0.requestArchive(project: "p-tally") }
        model.confirmArchive() // only the confirm button archives
        XCTAssertEqual(actions, [.cancelled, .cancelled, .archived("p-tally")])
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

    // MARK: People and sections: rename, move, safe delete

    func test_peopleRow_showsWaitingCount() throws {
        let backend = MockManagementBackend.sample()
        backend.openPeople()
        let people = backend.snapshot.people
        let priya = try XCTUnwrap(people.first { $0.id == "u-priya" })
        let sam = try XCTUnwrap(people.first { $0.id == "u-sam" })
        XCTAssertEqual(priya.waiting, 2)
        XCTAssertEqual(priya.waitingLabel, "2 waiting")
        XCTAssertNil(sam.waitingLabel, "a person nobody waits on shows no count")
    }

    func test_personDelete_refusedWhileTasksWait_opensNoConfirm() {
        let backend = MockManagementBackend.sample()
        backend.openPeople()
        backend.requestPersonDelete("u-priya")
        XCTAssertNil(backend.snapshot.personConfirm)
        XCTAssertEqual(backend.snapshot.error, "Priya Raman has 2 waiting tasks. Reassign them first.")
        XCTAssertTrue(backend.snapshot.people.contains { $0.id == "u-priya" })
    }

    func test_personDelete_enterCancels_confirmDeletes_andPostsANotice() {
        let (model, backend) = makeModel()
        model.perform { $0.openPeople() }
        model.perform { $0.requestPersonDelete("u-sam") }
        XCTAssertEqual(model.snapshot.personConfirm, "u-sam")
        XCTAssertTrue(model.handle(.enter), "a bare return is consumed by the confirmation")
        XCTAssertNil(model.snapshot.personConfirm)
        XCTAssertTrue(model.snapshot.people.contains { $0.id == "u-sam" }, "a bare return must not delete")

        model.perform { $0.requestPersonDelete("u-sam") }
        model.confirmDelete() // only the confirm button deletes
        XCTAssertFalse(model.snapshot.people.contains { $0.id == "u-sam" })
        XCTAssertEqual(model.notice, Notice("Deleted Sam", style: .info))
        XCTAssertEqual(backend.commands.last, "DeletePerson(u-sam)")
    }

    func test_personDelete_cancelButtonAndEscapeKeepThePerson() {
        let (model, _) = makeModel()
        model.perform { $0.openPeople() }
        model.perform { $0.requestPersonDelete("u-sam") }
        model.cancelDelete()
        XCTAssertNil(model.snapshot.personConfirm)
        model.perform { $0.requestPersonDelete("u-sam") }
        model.handle(.escape)
        XCTAssertNil(model.snapshot.personConfirm)
        XCTAssertTrue(model.snapshot.people.contains { $0.id == "u-sam" })
    }

    func test_personRename_loadsTheNameAndEnterRenames() {
        let backend = MockManagementBackend.sample()
        backend.openPeople()
        backend.startRename(person: "u-sam")
        XCTAssertEqual(backend.snapshot.renamingPerson, "u-sam")
        XCTAssertEqual(backend.snapshot.input, "Sam")
        XCTAssertTrue(backend.snapshot.isRenaming)
        backend.setInput("priya raman")
        XCTAssertNil(backend.handleKey(.enter))
        XCTAssertEqual(backend.snapshot.error, "Could not rename the person. A person with that name already exists. Pick another name.")
        XCTAssertEqual(backend.snapshot.renamingPerson, "u-sam", "a refusal keeps the rename open")
        backend.setInput("Samir")
        _ = backend.handleKey(.enter)
        XCTAssertEqual(backend.snapshot.people.map(\.name), ["Priya Raman", "Samir"])
        XCTAssertNil(backend.snapshot.renamingPerson)
    }

    func test_sectionRename_moveAndDelete() {
        let backend = MockManagementBackend.sample()
        backend.openSections()
        func names() -> [String] {
            backend.snapshot.sectionGroups.first { $0.project == "p-work" }?.sections.map(\.name) ?? []
        }
        XCTAssertEqual(names(), ["Ops", "Hiring"])
        backend.moveSection("s-hiring", up: true)
        XCTAssertEqual(names(), ["Hiring", "Ops"])
        backend.moveSection("s-hiring", up: true)
        XCTAssertEqual(names(), ["Hiring", "Ops"], "at the top nothing changes")
        backend.moveSection("s-ops", up: false)
        XCTAssertEqual(names(), ["Hiring", "Ops"], "at the bottom nothing changes")

        backend.startRename(section: "s-ops")
        XCTAssertEqual(backend.snapshot.renamingSection, "s-ops")
        XCTAssertEqual(backend.snapshot.input, "Ops")
        backend.setInput("two words")
        XCTAssertNil(backend.handleKey(.enter))
        XCTAssertEqual(backend.snapshot.error, "Could not rename the section. Project and section names cannot contain spaces. Use a dash instead.")
        backend.setInput("Operations")
        _ = backend.handleKey(.enter)
        XCTAssertEqual(names(), ["Hiring", "Operations"])

        backend.requestSectionDelete("s-hiring")
        XCTAssertEqual(backend.snapshot.sectionConfirm, "s-hiring")
        XCTAssertEqual(backend.handleKey(.enter), .changed, "a bare return cancels")
        XCTAssertEqual(names(), ["Hiring", "Operations"])
        backend.requestSectionDelete("s-hiring")
        XCTAssertEqual(backend.handleKey(.confirm), .changed)
        XCTAssertEqual(names(), ["Operations"])
    }

    func test_sectionDelete_consequenceNamesTheTasksThatMove() {
        XCTAssertEqual(ManagedSection(id: "s", name: "Ops", tasks: 0).deleteConsequence,
                       "It has no tasks. Close this panel and press ⌘Z to undo.")
        XCTAssertEqual(ManagedSection(id: "s", name: "Ops", tasks: 1).deleteConsequence,
                       "Its 1 task moves to no section. Close this panel and press ⌘Z to undo.")
        XCTAssertEqual(ManagedSection(id: "s", name: "Ops", tasks: 3).deleteConsequence,
                       "Its 3 tasks move to no section. Close this panel and press ⌘Z to undo.")
        XCTAssertEqual(ManagedPerson(id: "u", name: "Sam").deleteConsequence,
                       "Sam leaves your people list. Close this panel and press ⌘Z to undo.")
    }

    func test_rowActionIcons_exist_andTargetsAre24Points() {
        for slug in ["arrow-up", "arrow-down", "x", "plus", "folder"] {
            XCTAssertNotNil(TablerIcons.image(slug), slug)
        }
        XCTAssertEqual(ManagementIconRowAction.size, 24)
    }

    func testScrimDarkensThePageInBothAppearances() throws {
        for (name, alpha) in [(NSAppearance.Name.aqua, 0.4), (.darkAqua, 0.5)] {
            let appearance = try XCTUnwrap(NSAppearance(named: name))
            var rgba: (CGFloat, CGFloat, CGFloat, CGFloat) = (1, 1, 1, 1)
            var page: (CGFloat, CGFloat, CGFloat) = (0, 0, 0)
            appearance.performAsCurrentDrawingAppearance {
                let scrim = NSColor(PaperInk.scrim).usingColorSpace(.sRGB)!
                scrim.getRed(&rgba.0, green: &rgba.1, blue: &rgba.2, alpha: &rgba.3)
                let bg = NSColor(PaperInk.background).usingColorSpace(.sRGB)!
                bg.getRed(&page.0, green: &page.1, blue: &page.2, alpha: nil)
            }
            XCTAssertEqual(Double(rgba.3), alpha, accuracy: 0.001)
            XCTAssertLessThan(rgba.0, page.0, "the scrim is darker than the page (\(name.rawValue))")
        }
    }
}

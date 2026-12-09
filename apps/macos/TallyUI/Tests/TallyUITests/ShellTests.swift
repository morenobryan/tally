import XCTest
@testable import TallyUI
@testable import TallyUIMocks

@MainActor
final class ShellTests: XCTestCase {
    // MARK: Sidebar snapshot (view_model.rs `refresh`)

    func testSidebarOrderMatchesTheViewModel() {
        let backend = MockShellBackend()
        let kinds = backend.snapshot.sidebar.map(\.kind)
        XCTAssertEqual(Array(kinds.prefix(4)), [.today, .inbox, .all, .waiting])
        // One heading above the tree, then the folders.
        XCTAssertEqual(kinds[4], .heading)
        XCTAssertEqual(backend.snapshot.sidebar[4].label, "Projects")
        XCTAssertEqual(kinds[5], .folder("f-work"))
        // Projects inside a folder are sorted by name, at depth 1.
        XCTAssertEqual(kinds[6], .project("p-hiring"))
        XCTAssertEqual(kinds[7], .project("p-launch"))
        XCTAssertEqual(backend.snapshot.sidebar[6].depth, 1)
        // Projects in no folder follow under "Ungrouped".
        let headings = kinds.indices.filter { kinds[$0] == .heading }
        XCTAssertEqual(headings.count, 2)
        XCTAssertEqual(backend.snapshot.sidebar[headings[1]].label, "Ungrouped")
        XCTAssertEqual(kinds[(headings[1] + 1)...].first, .project("p-misc"))
    }

    // MARK: Project row double-click

    func testADoubleClickOnTheIconChangesItAndElsewhereRenames() {
        let glyph = CGRect(x: 30, y: 8, width: 14, height: 14)
        XCTAssertEqual(SidebarProjectEdits.target(at: CGPoint(x: 37, y: 15), glyph: glyph), .icon)
        XCTAssertEqual(SidebarProjectEdits.target(at: CGPoint(x: 27, y: 4), glyph: glyph), .icon, "a little slack around the glyph")
        XCTAssertEqual(SidebarProjectEdits.target(at: CGPoint(x: 70, y: 15), glyph: glyph), .rename)
        XCTAssertEqual(SidebarProjectEdits.target(at: CGPoint(x: 12, y: 15), glyph: glyph), .rename)
    }

    func testOnlyAChangedNonBlankNameRenames() {
        XCTAssertFalse(SidebarProjectEdits.shouldRename("Launch", current: "Launch"))
        XCTAssertFalse(SidebarProjectEdits.shouldRename("  Launch ", current: "Launch"))
        XCTAssertFalse(SidebarProjectEdits.shouldRename("   ", current: "Launch"))
        XCTAssertTrue(SidebarProjectEdits.shouldRename("Liftoff", current: "Launch"))
    }

    func testOnlyProjectRowsGetDoubleClickEdits() {
        let backend = MockShellBackend()
        XCTAssertNil(SidebarView.projectEdits(.folder("f-work"), backend: backend))
        XCTAssertNil(SidebarView.projectEdits(.today, backend: backend))
        let edits = SidebarView.projectEdits(.project("p-launch"), backend: backend)
        XCTAssertNil(edits?.rename("Liftoff"))
        XCTAssertTrue(backend.snapshot.sidebar.contains { $0.kind == .project("p-launch") && $0.label == "Liftoff" })
        XCTAssertNil(edits?.rename("Lift off"), "spaces are fine")
        XCTAssertTrue(backend.snapshot.sidebar.contains { $0.kind == .project("p-launch") && $0.label == "Lift off" })
        XCTAssertNotNil(edits?.rename("   "))
        XCTAssertEqual(backend.snapshot.notice, "Add a name, then try again.")
        edits?.changeIcon()
        XCTAssertEqual(backend.log.last, "changeProjectIcon(p-launch)")
    }

    // MARK: Project drag and drop

    func testADroppedProjectLandsBesideItsTargetInThatFolder() {
        let items = MockShellBackend().snapshot.sidebar
        // Work: Hiring, Launch; Home: Garden; Ungrouped: Reading list, Taxes.
        func place(_ dragged: String, _ kind: SidebarKind, _ edge: ProjectDropEdge) -> [String?]? {
            SidebarView.projectPlacement(dragged: dragged, onto: kind, edge: edge, items: items).map { [$0.folder, $0.before] }
        }
        XCTAssertEqual(place("p-taxes", .project("p-launch"), .above), ["f-work", "p-launch"])
        XCTAssertEqual(place("p-taxes", .project("p-hiring"), .below), ["f-work", "p-launch"])
        XCTAssertEqual(place("p-taxes", .project("p-launch"), .below), ["f-work", nil], "after the folder's last")
        XCTAssertEqual(place("p-launch", .project("p-reading"), .above), [nil, "p-reading"], "Ungrouped has no folder")
        XCTAssertEqual(place("p-taxes", .folder("f-home"), .into), ["f-home", nil])
        XCTAssertNil(place("p-taxes", .project("p-taxes"), .above), "not onto itself")
        XCTAssertNil(place("p-launch", .project("p-hiring"), .below), "already right there")
        XCTAssertNil(place("p-taxes", .today, .above))
        XCTAssertEqual(ProjectDropEdge.at(y: 4, height: 30, folder: false), .above)
        XCTAssertEqual(ProjectDropEdge.at(y: 20, height: 30, folder: false), .below)
        XCTAssertEqual(ProjectDropEdge.at(y: 4, height: 30, folder: true), .into)
    }

    func testMovingAProjectReordersTheSidebar() {
        let backend = MockShellBackend()
        backend.moveProject("p-taxes", folder: "f-work", before: "p-hiring")
        let kinds = backend.snapshot.sidebar.map(\.kind)
        let work = kinds.firstIndex(of: .folder("f-work"))!
        XCTAssertEqual(Array(kinds[(work + 1)...(work + 3)]), [.project("p-taxes"), .project("p-hiring"), .project("p-launch")])
    }

    func test_sidebar_fixedRows_order_and_digits() {
        let rows = SidebarView.fixedRows(MockShellBackend().snapshot.sidebar)
        XCTAssertEqual(rows.map(\.title), ["Today", "Inbox", "All tasks", "Day", "Focus", "Waiting"])
        XCTAssertEqual(rows.map(\.digit), ["⌘1", "⌘2", "⌘3", "⌘4", "⌘5", "⌘6"])
        XCTAssertEqual(rows.map(\.entry), [
            .item(.today), .item(.inbox), .item(.all), .mode(.day), .mode(.focus), .item(.waiting),
        ])
    }

    func test_shortcuts_follow_the_sidebar() {
        XCTAssertEqual(ShellShortcuts.target(forDigit: 1), .filter(.today))
        XCTAssertEqual(ShellShortcuts.target(forDigit: 2), .filter(.inbox))
        XCTAssertEqual(ShellShortcuts.target(forDigit: 3), .filter(.all))
        XCTAssertEqual(ShellShortcuts.target(forDigit: 4), .mode(.day))
        XCTAssertEqual(ShellShortcuts.target(forDigit: 5), .mode(.focus))
        XCTAssertEqual(ShellShortcuts.target(forDigit: 6), .mode(.waiting))
        XCTAssertNil(ShellShortcuts.target(forDigit: 7), "⌘7 is unbound")
        XCTAssertNil(ShellShortcuts.target(forDigit: 0))
        XCTAssertFalse(ShellShortcuts.targets.contains { $0.target == .mode(.triage) }, "Triage has no key")
        // The sidebar labels each fixed row with its digit, top to bottom.
        let items = [SidebarItem(kind: .today, label: "Today"), SidebarItem(kind: .inbox, label: "Inbox"),
                     SidebarItem(kind: .all, label: "All tasks"), SidebarItem(kind: .waiting, label: "Waiting")]
        XCTAssertEqual(SidebarView.fixedRows(items).map(\.digit), ["⌘1", "⌘2", "⌘3", "⌘4", "⌘5", "⌘6"])
    }

    func test_holding_command_alone_shows_the_digits_and_anything_else_hides_them() {
        let hints = CommandHoldHints(delay: 0.05)
        hints.commandChanged(down: true)
        XCTAssertFalse(hints.visible, "not before the delay")
        hints.commandChanged(down: false)
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        XCTAssertFalse(hints.visible, "a quick ⌘ never shows them")
        hints.commandChanged(down: true)
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        XCTAssertTrue(hints.visible)
        hints.cancel()
        XCTAssertFalse(hints.visible, "a key or letting go hides them")
    }

    func testTheCalendarAndOverviewScreensAreGone() {
        XCTAssertEqual(AppMode.allCases, [.list, .day, .focus, .waiting, .triage])
        XCTAssertNil(AppMode(rawValue: "calendar"))
        XCTAssertNil(AppMode(rawValue: "overview"))
    }

    func testTheWaitingRowOpensTheWaitingScreenAndFilterRowsOpenTheList() {
        let backend = MockShellBackend()
        SidebarView.activate(.waiting, on: backend)
        XCTAssertEqual(backend.snapshot.mode, .waiting)
        SidebarView.activate(.mode(.focus), on: backend)
        XCTAssertEqual(backend.snapshot.mode, .focus)
        SidebarView.activate(.item(.today), on: backend)
        XCTAssertEqual(backend.snapshot.mode, .list)
        XCTAssertEqual(backend.snapshot.viewFilter, .today)
    }

    // MARK: Project health

    func testProjectRowsCarryOverdueAndWaiting() {
        let rows = MockShellBackend().snapshot.sidebar
        let launch = rows.first { $0.kind == .project("p-launch") }!
        let hiring = rows.first { $0.kind == .project("p-hiring") }!
        let garden = rows.first { $0.kind == .project("p-garden") }!
        XCTAssertEqual([launch.overdue, launch.waiting], [3, 0])
        XCTAssertEqual([hiring.overdue, hiring.waiting], [2, 3])
        XCTAssertEqual([garden.overdue, garden.waiting], [0, 0])
        XCTAssertTrue(rows.filter { !$0.kind.isProject }.allSatisfy { $0.overdue == 0 && $0.waiting == 0 })
    }

    func testProjectRowTextNamesOverdueAndWaiting() {
        let rows = MockShellBackend().snapshot.sidebar
        let hiring = rows.first { $0.kind == .project("p-hiring") }!
        let garden = rows.first { $0.kind == .project("p-garden") }!
        XCTAssertEqual(SidebarRowText.overdue(hiring), "2 late")
        XCTAssertNil(SidebarRowText.overdue(garden), "no overdue text at zero")
        XCTAssertEqual(SidebarRowText.accessibilityLabel(hiring), "Hiring, 5 open tasks, 2 late, 3 waiting")
        XCTAssertEqual(SidebarRowText.accessibilityLabel(garden), "Garden, 6 open tasks")
        XCTAssertEqual(SidebarRowText.tooltip(hiring), SidebarRowText.accessibilityLabel(hiring))
    }


    func testFixedRowsCarryTheirIconsAndWaitingDue() {
        let rows = MockShellBackend().snapshot.sidebar
        XCTAssertEqual(rows[0].icon, "tabler:sun")
        XCTAssertEqual(rows[1].icon, "tabler:inbox")
        XCTAssertEqual(rows[2].icon, "tabler:list-check")
        XCTAssertEqual(rows[3].icon, "tabler:hourglass")
        XCTAssertEqual(rows[3].due, 2)
        XCTAssertEqual(rows[0].due, 0)
    }

    func testChoosingAFolderTogglesItsProjects() {
        let backend = MockShellBackend()
        backend.chooseSidebar(.folder("f-work"))
        let folder = backend.snapshot.sidebar.first { $0.kind == .folder("f-work") }!
        XCTAssertTrue(folder.collapsed)
        XCTAssertFalse(backend.snapshot.sidebar.contains { $0.kind == .project("p-launch") })
        XCTAssertEqual(folder.count, 14, "a collapsed folder still counts its projects")
        backend.toggleFolder("f-work")
        XCTAssertTrue(backend.snapshot.sidebar.contains { $0.kind == .project("p-launch") })
    }

    func testChoosingAFilterSwitchesToTheList() {
        let backend = MockShellBackend(mode: .day)
        backend.chooseSidebar(.project("p-garden"))
        XCTAssertEqual(backend.snapshot.mode, .list)
        XCTAssertEqual(backend.snapshot.viewFilter, .project("p-garden"))
        backend.chooseSidebar(.heading)
        XCTAssertEqual(backend.snapshot.viewFilter, .project("p-garden"), "a heading chooses nothing")
    }

    // MARK: Active row (sidebar.rs)

    func testActiveRowFollowsModeAndFilter() {
        var snapshot = ShellSnapshot(viewFilter: .today, mode: .list)
        XCTAssertTrue(SidebarView.isActive(.today, snapshot: snapshot))
        XCTAssertFalse(SidebarView.isActive(.all, snapshot: snapshot))
        snapshot.mode = .waiting
        XCTAssertFalse(SidebarView.isActive(.today, snapshot: snapshot))
        XCTAssertTrue(SidebarView.isActive(.waiting, snapshot: snapshot))
        snapshot.mode = .day
        XCTAssertFalse(SidebarView.isActive(.today, snapshot: snapshot))
    }

    // MARK: Notices

    func testShowListKeepsTheNoticeAndOtherScreensClearIt() {
        let backend = MockShellBackend()
        backend.post("Undid: assign project")
        backend.showMode(.list)
        XCTAssertEqual(backend.snapshot.notice, "Undid: assign project")
        backend.showMode(.focus)
        XCTAssertNil(backend.snapshot.notice)
    }

    func testEveryScreenDrawsTheAppNoticeAboveItsOwnFooter() {
        // The shell no longer floats a banner over the whole content, where it
        // could sit on Focus's footer: Focus draws its own, above the footer.
        XCTAssertEqual(FocusScreen.banner("Undid: assign project", style: .info), Notice("Undid: assign project", style: .info))
        XCTAssertEqual(FocusScreen.banner("store is read-only")?.style, .error)
        XCTAssertNil(FocusScreen.banner(nil))
    }

    // MARK: Drops (drag.rs)

    func testOnlyProjectsAndInboxAcceptDrops() {
        XCTAssertEqual(SidebarKind.project("p").dropTarget, .project("p"))
        XCTAssertEqual(SidebarKind.inbox.dropTarget, .inbox)
        for kind: SidebarKind in [.today, .waiting, .all, .folder("f"), .heading] {
            XCTAssertNil(kind.dropTarget)
        }
    }

    func testDropOnInboxPostsTheNoticeAndUndoes() {
        let backend = MockShellBackend()
        let before = backend.snapshot.sidebar.first { $0.kind == .project("p-taxes") }!.count
        backend.dropTask("t-missing", on: .inbox)
        XCTAssertFalse(backend.snapshot.canUndo)
        // t33 is the Taxes task in the fixtures.
        backend.dropTask("t33", on: .inbox)
        XCTAssertEqual(backend.snapshot.notice, "Removed from Taxes; still open under All")
        XCTAssertEqual(backend.snapshot.sidebar.first { $0.kind == .project("p-taxes") }!.count, before - 1)
        XCTAssertTrue(backend.snapshot.canUndo)
        backend.undo(isRepeat: true)
        XCTAssertTrue(backend.snapshot.canUndo, "a repeated press is ignored")
        backend.undo(isRepeat: false)
        XCTAssertEqual(backend.snapshot.notice, "Undid: assign project")
        XCTAssertEqual(backend.snapshot.sidebar.first { $0.kind == .project("p-taxes") }!.count, before)
        XCTAssertTrue(backend.snapshot.canRedo)
        backend.redo(isRepeat: false)
        XCTAssertEqual(backend.snapshot.notice, "Redid: assign project")
    }

    func testDropWhereTheTaskAlreadyIsDoesNothing() {
        let backend = MockShellBackend()
        backend.dropTask("t33", on: .project("p-taxes"))
        XCTAssertFalse(backend.snapshot.canUndo)
    }

    // MARK: Backup and appearance

    func testBackupIgnoresRepeatsAndReportsFailures() {
        let backend = MockShellBackend()
        backend.backUp(isRepeat: true)
        XCTAssertNil(backend.snapshot.notice)
        backend.backUp(isRepeat: false)
        XCTAssertTrue(backend.snapshot.notice?.hasPrefix("Backed up to ") ?? false)
        backend.backupFailure = "disk full"
        backend.backUp(isRepeat: false)
        XCTAssertEqual(backend.snapshot.notice, "Could not back up: disk full. Check the folder and try again.")
    }

    func testThemeModeParsesTheStoredSpelling() {
        for mode in ThemeMode.allCases { XCTAssertEqual(ThemeMode.parse(mode.rawValue), mode) }
        XCTAssertEqual(ThemeMode.parse("sepia"), .system)
        XCTAssertEqual(ThemeMode.parse(" dark\n"), .dark)
        XCTAssertEqual(ThemeMode.allCases.map(\.label), ["Follow System", "Light", "Dark"])
        let backend = MockShellBackend()
        backend.setAppearance(.dark)
        XCTAssertEqual(backend.snapshot.themeMode, .dark)
    }

    // MARK: Sidebar width (task_list.rs)

    func testSidebarWidthIsBoundedAndInvalidPreferencesFallBack() {
        XCTAssertEqual(SidebarWidth.parse("NaN"), 208)
        XCTAssertEqual(SidebarWidth.parse("bad"), 208)
        XCTAssertEqual(SidebarWidth.parse("999"), 440)
        XCTAssertEqual(SidebarWidth.parse("10"), 150)
        XCTAssertEqual(SidebarWidth.parse("260.5"), 260.5)
        XCTAssertEqual(SidebarWidth.forDrag(start: 208, delta: -500, windowWidth: 1000), 150)
        XCTAssertEqual(SidebarWidth.forDrag(start: 208, delta: 500, windowWidth: 1000), 440)
        XCTAssertEqual(SidebarWidth.forDrag(start: 208, delta: 500, windowWidth: 600), 330)
        XCTAssertEqual(SidebarWidth.displayed(400, windowWidth: 600), 330)
    }

    func testSidebarWidthPersistsThroughTheBackend() {
        let backend = MockShellBackend()
        XCTAssertEqual(backend.loadSidebarWidth(), 208)
        let model = ShellModel(backend: backend)
        model.resizeSidebar(start: 208, delta: 40, windowWidth: 1040)
        model.finishSidebarResize()
        XCTAssertEqual(ShellModel(backend: backend).sidebarWidth, 248)
        backend.storeRawSidebarWidth("garbage")
        XCTAssertEqual(backend.loadSidebarWidth(), 208)
    }

    // MARK: Intents

    func testActionsAndTriageRaiseIntents() {
        let backend = MockShellBackend()
        backend.openManagement(.people)
        backend.capture()
        backend.toggleTriage()
        XCTAssertEqual(backend.snapshot.mode, .triage)
        backend.toggleTriage()
        XCTAssertEqual(backend.snapshot.mode, .list)
        XCTAssertEqual(Array(backend.log.prefix(2)), ["openManagement(people)", "capture"])
    }

    // MARK: Keyboard reference (shortcuts.rs)

    func testShortcutReferenceMatchesTheRustTable() {
        let groups = ShortcutReference.groups
        XCTAssertEqual(groups.map(\.scope), ["Global", "List", "Day", "Triage", "Focus", "Waiting", "Management"])
        XCTAssertEqual(groups.map(\.rows.count), [10, 15, 19, 13, 5, 6, 7])
        XCTAssertEqual(groups[0].rows.map(\.keys),
                       ["⌘1 ⌘2 ⌘3", "⌘4", "⌘5", "⌘6", "⌥Space", "⇧⌘N", "⌘Z", "⇧⌘Z", "⇧⌘B", "? / ⌘/"])
        XCTAssertEqual(groups[0].rows.prefix(4).map(\.action), ["today / inbox / all tasks", "day plan", "project focus", "waiting"])
        XCTAssertEqual(groups[1].rows[7], ShortcutRow(keys: "t / ⇧T", action: "due / hard due date"))
        XCTAssertEqual(groups[1].rows[8], ShortcutRow(keys: "b", action: "plan into a block"))
        XCTAssertEqual(groups[1].rows[9], ShortcutRow(keys: "1–4", action: "priority"))
        XCTAssertEqual(groups[3].rows[3], ShortcutRow(keys: "t / ⇧T", action: "due / hard due date"))
        XCTAssertEqual(groups[3].rows[4], ShortcutRow(keys: "b", action: "plan into a block"))
        XCTAssertEqual(groups[3].rows[5], ShortcutRow(keys: "1–4", action: "priority"))
        XCTAssertEqual(groups[3].rows[0], ShortcutRow(keys: "↵", action: "keep"))
        XCTAssertEqual(groups[4].rows[0], ShortcutRow(keys: "j / k", action: "move"))
        XCTAssertEqual(groups[5].rows[2], ShortcutRow(keys: "p", action: "chase +2 working days"))
    }
}

// MARK: Folder right-click menu

@MainActor
final class FolderMenuTests: XCTestCase {
    func testEachFolderMenuActionReachesTheManagementBackend() {
        let backend = MockManagementBackend.sample()
        FolderMenuAction.rename.apply(to: backend, folder: "f1")
        XCTAssertEqual(backend.snapshot.renamingFolder, "f1")
        FolderMenuAction.changeIcon.apply(to: backend, folder: "f1")
        XCTAssertEqual(backend.snapshot.iconPicker?.target, .folder("f1"))
        FolderMenuAction.delete.apply(to: backend, folder: "f1")
        XCTAssertEqual(backend.snapshot.folderConfirm, "f1")
    }
}

// MARK: Now strip plumbing

@MainActor
final class NowStripPlumbingTests: XCTestCase {
    func testTheMockCarriesOneCannedStripPerState() {
        let states: [(NowStrip.Canned, NowStripState)] = [
            (.current, .current), (.between, .between), (.done, .dayDone), (.none, .noPlan),
        ]
        for (canned, state) in states {
            let backend = MockShellBackend(strip: canned)
            XCTAssertEqual(backend.snapshot.nowStrip.state, state, "\(canned)")
            XCTAssertEqual(ShellModel(backend: backend).nowStrip, backend.snapshot.nowStrip)
        }
    }

    func testTheCurrentStripMarksOneBlockAndTheDoneAndNoneStripsHaveNoPill() {
        let current = NowStrip.canned(.current)
        XCTAssertEqual(current.pill, "NOW")
        XCTAssertEqual(current.blocks.filter(\.isCurrent).count, 1)
        XCTAssertEqual(current.blocks.map(\.initial), ["D", "R", "D", "A"])
        XCTAssertEqual(NowStrip.canned(.between).pill, "NEXT")
        XCTAssertTrue(NowStrip.canned(.done).pill.isEmpty)
        XCTAssertTrue(NowStrip.canned(.none).pill.isEmpty)
        XCTAssertTrue(NowStrip.canned(.none).blocks.isEmpty)
    }

    func testReplacingTheStripReachesTheSnapshot() {
        let backend = MockShellBackend(strip: .current)
        backend.nowStrip = .canned(.none)
        XCTAssertEqual(backend.snapshot.nowStrip.state, .noPlan)
    }

    func testTheGalleryStripEnvironmentVariableSelectsAStripAndDefaultsToCurrent() {
        let key = "TALLY_GALLERY_STRIP"
        let saved = ProcessInfo.processInfo.environment[key]
        defer { if let saved { setenv(key, saved, 1) } else { unsetenv(key) } }
        unsetenv(key)
        XCTAssertEqual(NowStrip.Canned.fromEnvironment, .current)
        setenv(key, "done", 1)
        XCTAssertEqual(NowStrip.Canned.fromEnvironment, .done)
        setenv(key, "none", 1)
        XCTAssertEqual(NowStrip.Canned.fromEnvironment, .none)
        setenv(key, "bogus", 1)
        XCTAssertEqual(NowStrip.Canned.fromEnvironment, .current)
    }
}

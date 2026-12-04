import XCTest
@testable import TallyUI

@MainActor
final class ShellTests: XCTestCase {
    // MARK: Sidebar snapshot (view_model.rs `refresh`)

    func testSidebarOrderMatchesTheViewModel() {
        let backend = MockShellBackend()
        let kinds = backend.snapshot.sidebar.map(\.kind)
        XCTAssertEqual(Array(kinds.prefix(4)), [.inbox, .today, .waiting, .all])
        XCTAssertEqual(kinds[4], .folder("f-work"))
        // Projects inside a folder are sorted by name, at depth 1.
        XCTAssertEqual(kinds[5], .project("p-hiring"))
        XCTAssertEqual(kinds[6], .project("p-launch"))
        XCTAssertEqual(backend.snapshot.sidebar[5].depth, 1)
        XCTAssertTrue(kinds.contains(.heading))
        let heading = kinds.firstIndex(of: .heading)!
        XCTAssertEqual(backend.snapshot.sidebar[heading].label, "Projects")
        XCTAssertEqual(kinds[(heading + 1)...].first, .project("p-misc"))
    }

    func testFixedRowsCarryTheirIconsAndWaitingDue() {
        let rows = MockShellBackend().snapshot.sidebar
        XCTAssertEqual(rows[0].icon, "tabler:inbox")
        XCTAssertEqual(rows[1].icon, "tabler:sun")
        XCTAssertEqual(rows[2].icon, "tabler:hourglass")
        XCTAssertEqual(rows[3].icon, "tabler:list-check")
        XCTAssertEqual(rows[2].due, 2)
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
        let backend = MockShellBackend(mode: .calendar)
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
        backend.post("undid: assign project")
        backend.showMode(.list)
        XCTAssertEqual(backend.snapshot.notice, "undid: assign project")
        backend.showMode(.calendar)
        XCTAssertNil(backend.snapshot.notice)
    }

    func testOnlyNamedScreensShowTheBanner() {
        XCTAssertEqual(AppMode.allCases.filter(ShellView.showsBanner), [.calendar, .focus, .overview, .waiting])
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
        XCTAssertEqual(backend.snapshot.notice, "undid: assign project")
        XCTAssertEqual(backend.snapshot.sidebar.first { $0.kind == .project("p-taxes") }!.count, before)
        XCTAssertTrue(backend.snapshot.canRedo)
        backend.redo(isRepeat: false)
        XCTAssertEqual(backend.snapshot.notice, "redid: assign project")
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
        XCTAssertTrue(backend.snapshot.notice?.hasPrefix("backed up to ") ?? false)
        backend.backupFailure = "disk full"
        backend.backUp(isRepeat: false)
        XCTAssertEqual(backend.snapshot.notice, "could not back up: disk full")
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
        XCTAssertEqual(groups.map(\.scope), ["Global", "List", "Day", "Triage", "Calendar", "Focus, Overview, Waiting"])
        XCTAssertEqual(groups.map(\.rows.count), [12, 11, 11, 11, 5, 5])
        XCTAssertEqual(groups[0].rows.map(\.keys),
                       ["⌘1", "⌘2", "⌘3", "⌘4", "⌘5", "⌘6", "⌥Space", "⇧⌘N", "⌘Z", "⇧⌘Z", "⇧⌘B", "?"])
        XCTAssertEqual(groups[3].rows[4], ShortcutRow(keys: "1–4", action: "priority"))
        XCTAssertEqual(groups[5].rows[3], ShortcutRow(keys: "p", action: "chase +2 working days"))
    }

    /// Parses `shortcuts()` out of the Rust source and compares every row, so
    /// the two tables cannot drift while both exist.
    func testShortcutReferenceIsIdenticalToShortcutsRs() throws {
        let source = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("crates/tally-app/src/ui/shortcuts.rs")
        guard let text = try? String(contentsOf: source, encoding: .utf8) else {
            throw XCTSkip("shortcuts.rs is gone (GPUI removed)")
        }
        let scopes = try NSRegularExpression(pattern: #"scope: t\("([^"]+)"\)"#)
            .matches(in: text, range: NSRange(text.startIndex..., in: text))
            .map { String(text[Range($0.range(at: 1), in: text)!]) }
        let rows = try NSRegularExpression(pattern: #"\("([^"]+)", t\("([^"]+)"\)\)"#)
            .matches(in: text, range: NSRange(text.startIndex..., in: text))
            .map { ShortcutRow(keys: String(text[Range($0.range(at: 1), in: text)!]),
                               action: String(text[Range($0.range(at: 2), in: text)!])) }
        XCTAssertEqual(ShortcutReference.groups.map(\.scope), scopes)
        XCTAssertEqual(ShortcutReference.groups.flatMap(\.rows), rows)
    }
}

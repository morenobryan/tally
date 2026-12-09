// Goals 9 and 10 (empty states and remaining polish), plus the gallery
// coverage the follow-up critique reads: one test per finding, named for it.

import AppKit
import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

@MainActor
final class EmptyStateTests: XCTestCase {
    // T8
    func testTriageEmptyFooterIsGoToTodayAndEscList() {
        let hints = FooterHints.triage(hasTask: false, pickerOpen: false).map(\.text)
        XCTAssertEqual(hints, ["↵ go to Today", "esc list", "? keys"])
        XCTAssertLessThanOrEqual(hints.count, FooterHints.limit)
    }

    func testTriageEmptySaysInboxEmptyOnce() {
        XCTAssertEqual(TriageHeader.summary(remaining: 0), "", "the empty state says it, not the header")
        XCTAssertEqual(TriageHeader.summary(remaining: 3), "3 remaining")
        XCTAssertEqual(TriageEmptyState.title, "Inbox empty")
    }

    func testReturnOnAnEmptyTriageGoesToToday() {
        let backend = MockTriageBackend(tasks: [])
        let model = TriageScreenModel(backend: backend)
        var wentToday = 0
        var exited = 0
        model.onGoToToday = { wentToday += 1 }
        model.onExit = { exited += 1 }
        model.enter()
        XCTAssertTrue(model.press(TriageWaitingKeystroke(key: "enter")))
        XCTAssertEqual(wentToday, 1)
        XCTAssertEqual(exited, 0, "it opens the Today filter, it does not just leave")
        XCTAssertTrue(model.press(TriageWaitingKeystroke(key: "escape")))
        XCTAssertEqual(exited, 1)
        XCTAssertEqual(wentToday, 1)
    }

    func testReturnWithATaskStillKeepsIt() {
        let backend = MockTriageBackend(tasks: [.init(id: "A", title: "first", createdAt: 1)])
        let model = TriageScreenModel(backend: backend)
        var wentToday = 0
        model.onGoToToday = { wentToday += 1 }
        model.enter()
        XCTAssertTrue(model.press(TriageWaitingKeystroke(key: "enter")))
        XCTAssertEqual(wentToday, 0)
        XCTAssertEqual(backend.task("A")?.state, .active)
    }

    // T26
    func testWaitingEmptyTeaches() {
        XCTAssertEqual(WaitingList.emptyText, "Delegate from Triage (press d on a task), or set a task's Person in Details.")
        let hints = FooterHints.waiting(hasRows: false).map(\.text)
        XCTAssertEqual(hints, ["esc list", "? keys"], "no row hints over an empty list")
    }

    // PL19
    func testFocusNoProjectShowsPicker() {
        let backend = MockFocusBackend(projects: [.init(id: "A", name: "Alpha"), .init(id: "B", name: "Beta")])
        let model = FocusModel(backend: backend)
        model.show(project: nil)
        XCTAssertNil(model.snapshot.picker, "show points Focus; entering the screen opens the picker")
        model.enter()
        XCTAssertNil(model.snapshot.project)
        XCTAssertNotNil(model.snapshot.picker, "the picker is the empty state")
        XCTAssertEqual(model.snapshot.pickerRows.map(\.name), ["Alpha", "Beta"])
        // Esc closes the picker and shows the prompt; it does not reopen on its own.
        model.send(.escape)
        XCTAssertNil(model.snapshot.picker)
        model.reload()
        XCTAssertNil(model.snapshot.picker)
    }

    func testFocusWithAProjectDoesNotOpenThePicker() {
        let backend = MockFocusBackend(projects: [.init(id: "A", name: "Alpha")])
        let model = FocusModel(backend: backend)
        model.show(project: "A")
        model.enter()
        XCTAssertNil(model.snapshot.picker)
    }

    func testEnteringFocusWithNoProjectOpensThePicker() {
        let model = FocusModel(backend: MockFocusBackend(projects: [.init(id: "A", name: "Alpha")]))
        model.enter()
        XCTAssertNotNil(model.snapshot.picker)
    }

    // M12, M17
    func testManagementEmptyStatesTeach() {
        for mode in [ManagementMode.folders, .projects, .people, .sections] {
            let copy = ManagementModel.emptyCopy(for: mode)
            XCTAssertGreaterThan(copy.count, 30, "\(mode): a sentence that teaches, not a stub")
            XCTAssertTrue(copy.hasSuffix("."), "\(mode)")
        }
        XCTAssertNotEqual(ManagementModel.emptyCopy(for: .folders), ManagementModel.emptyCopy(for: .people))
    }

    func testNoIconIsAFaintGlyphNotADashedSquare() {
        XCTAssertNotNil(ManagementEntityIconButton.placeholderGlyph)
    }
}

@MainActor
final class ListPolishTests: XCTestCase {
    // L17
    func testSpaceAtTheCapPostsAnInfoNotice() {
        let backend = MockListBackend(taskCount: 0)
        backend.cap = 1
        backend.addTask("started", started: true)
        backend.addTask("next")
        backend.reload()
        let model = TaskListScreenModel(backend: backend)
        model.handleListKey(ListKeyEvent(.down))
        model.handleListKey(ListKeyEvent(.space, characters: " "))
        XCTAssertEqual(model.displayedNotice, Notice("At the limit: finish or drop one first.", style: .info))
        XCTAssertEqual(backend.log, [], "nothing was sent to the store")
        model.handleListKey(ListKeyEvent(.up))
        XCTAssertNil(model.displayedNotice, "the next key clears it")
    }

    func testSpaceBelowTheCapStillStarts() {
        let backend = MockListBackend(taskCount: 0)
        backend.addTask("a")
        backend.reload()
        let model = TaskListScreenModel(backend: backend)
        model.handleListKey(ListKeyEvent(.space, characters: " "))
        XCTAssertNil(model.displayedNotice)
        XCTAssertEqual(model.wip.started, 1)
    }

    // L16
    func testHeaderSeparatesTheCountFromTheWipStatus() {
        let both = ScreenHeader(title: "List", meta: "12 open", wip: TaskList.Wip(started: 1, cap: 3))
        XCTAssertTrue(both.hasMetaWipSeparator)
        XCTAssertFalse(ScreenHeader(title: "List", meta: "12 open").hasMetaWipSeparator)
        XCTAssertFalse(ScreenHeader(title: "List", wip: TaskList.Wip(started: 1, cap: 3)).hasMetaWipSeparator)
    }

    // L11
    func testArchiveLeavesTheProjectHeader() {
        XCTAssertEqual(ProjectHeaderActions.labels, ["Add section…"])
    }

    // L18
    func testScrollerCueFlashesOnlyWhenFirstScrollableAndNotWithReducedMotion() {
        XCTAssertFalse(ScrollerCue.shouldFlash(contentHeight: 2000, viewportHeight: 600, wasScrollable: true),
                       "a complete, snooze or priority edit must not flash again")
        XCTAssertFalse(ScrollerCue.shouldFlash(contentHeight: 2000, viewportHeight: 600, reduceMotion: true))
        XCTAssertTrue(ScrollerCue.shouldFlash(contentHeight: 2000, viewportHeight: 600))
        XCTAssertFalse(ScrollerCue.shouldFlash(contentHeight: 500, viewportHeight: 600))
        XCTAssertFalse(ScrollerCue.shouldFlash(contentHeight: 600, viewportHeight: 600))
    }

    // L2 evidence: the gallery shows "· N snoozed" with Show Snoozed off
    func testGallerySnoozedMetaFrameShowsTheLinkWithShowSnoozedOff() {
        let model = TaskListScreenModel(backend: ListGallery.snoozedBackend("meta"))
        XCTAssertFalse(model.showSnoozed)
        XCTAssertEqual(model.snoozedSummary, "· 3 snoozed")
        XCTAssertEqual(model.metaLink?.active, false)
        let shown = TaskListScreenModel(backend: ListGallery.snoozedBackend("1"))
        XCTAssertTrue(shown.showSnoozed)
    }
}

@MainActor
final class CapturePolishTests: XCTestCase {
    // L21
    func testCaptureHasASyntaxPlaceholderAndATokenRadius() {
        XCTAssertEqual(CaptureField.placeholderText, "What needs doing? Try !p1 ~fri @project")
        XCTAssertEqual(CaptureMetrics.cornerRadius, TallyRadius.panel)
        XCTAssertEqual(TallyRadius.panel, 12)
    }

    // T12, L19: frames that render the real view
    func testCaptureGalleryFramesCoverIdleTextAndNotice() {
        XCTAssertEqual(CaptureGalleryFrame.state(for: "idle"), CaptureGalleryFrame(text: "", notice: nil, info: nil))
        XCTAssertEqual(CaptureGalleryFrame.state(for: "text")?.text, "Call the dentist about Friday !p2 ~fri @work")
        XCTAssertNil(CaptureGalleryFrame.state(for: "text")?.notice)
        XCTAssertNotNil(CaptureGalleryFrame.state(for: "notice")?.notice)
        XCTAssertNotNil(CaptureGalleryFrame.state(for: "info")?.info)
        XCTAssertNil(CaptureGalleryFrame.state(for: "nonsense"), "an unknown name is the stand-in window")
        let model = CaptureModel()
        CaptureGalleryFrame.state(for: "notice")?.apply(to: model)
        XCTAssertNotNil(model.notice)
    }
}

@MainActor
final class DetailsPolishTests: XCTestCase {
    // T19
    func testTitleSelectionUsesTheAccentAtTwentyFiveToThirtyPercent() {
        XCTAssertGreaterThanOrEqual(DetailsSelection.alpha, 0.25)
        XCTAssertLessThanOrEqual(DetailsSelection.alpha, 0.30)
        let editor = NSTextView()
        DetailsSelection.apply(to: editor)
        XCTAssertNotNil(editor.selectedTextAttributes[.backgroundColor])
    }

    // T24
    func testIdleTitleWrapsToThreeLines() {
        XCTAssertEqual(DetailsMetrics.titleLineLimit, 3)
        let long = MockDetailsBackend.sampleTasks(today: DetailsDate(year: 2026, month: 12, day: 4))
            .first { $0.id == "long" }!.title
        func height(_ lines: Int?) -> CGFloat {
            let view = NSHostingView(rootView: Text(long).font(TallyType.serif(26)).lineLimit(lines)
                .frame(width: 480, alignment: .leading).fixedSize(horizontal: false, vertical: true))
            return view.fittingSize.height
        }
        let one = height(1), limited = height(DetailsMetrics.titleLineLimit), unlimited = height(nil)
        XCTAssertGreaterThan(limited, one * 2.5, "the idle title takes a second and a third line")
        XCTAssertLessThan(limited, one * 3.3, "and no more than three")
        XCTAssertGreaterThan(unlimited, limited, "the long title really needs more than three at this width")
        XCTAssertNotNil(DetailsGallery.makeEditor(state: "longtitle", task: "long"))
    }

    // T20
    func testNoteCheckboxesAreTheTaskRing() {
        XCTAssertEqual(DetailsNoteMarker.kind(checked: true), .ring(filled: true))
        XCTAssertEqual(DetailsNoteMarker.kind(checked: false), .ring(filled: false))
    }

    // T12: the error state is reachable in the gallery
    func testDetailsGalleryErrorFrameShowsTheInlineError() {
        let editor = DetailsGallery.makeEditor(state: "error")
        XCTAssertNotNil(editor?.error)
        XCTAssertNotNil(editor)
        XCTAssertNil(DetailsGallery.makeEditor(state: "")?.error)
    }

    // PL23 evidence: no raw markdown in the gallery title
    func testGalleryTitlesCarryNoRawMarkup() {
        for task in MockDetailsBackend.sampleTasks(today: DetailsDate(year: 2026, month: 12, day: 4)) {
            XCTAssertFalse(task.title.contains("*"), task.title)
            XCTAssertFalse(task.title.contains("`"), task.title)
        }
    }
}

@MainActor
final class DayPolishTests: XCTestCase {
    typealias T = MockDayBackend.Task

    private func backend(nowMin: Int) -> MockDayBackend {
        let backend = MockDayBackend(today: "2026-12-04", nowMin: nowMin, tasks: [
            T(id: "t1", title: "one", kind: .deep, estimate: 60),
        ])
        XCTAssertEqual(backend.open(date: "2026-12-04"), .success(true))
        return backend
    }

    // PL14
    func testBlockTimingMarksCurrentAndPast() {
        let block = DayBlockRow(id: "b", startMin: 540, endMin: 660, label: "", usedMin: 0, capacityMin: 120, items: [])
        XCTAssertEqual(DayBlockTiming.status(of: block, nowMinute: 600), .current)
        XCTAssertEqual(DayBlockTiming.status(of: block, nowMinute: 660), .past, "the end minute is already over")
        XCTAssertEqual(DayBlockTiming.status(of: block, nowMinute: 700), .past)
        XCTAssertEqual(DayBlockTiming.status(of: block, nowMinute: 500), .upcoming)
        XCTAssertEqual(DayBlockTiming.status(of: block, nowMinute: nil), .upcoming, "other days have no now")
    }

    func testMockOpensTodayWithNowAndOtherDaysWithout() {
        let mock = backend(nowMin: 600)
        XCTAssertEqual(mock.snapshot.nowMinute, 600)
        XCTAssertEqual(mock.open(date: "2026-12-05"), .success(true))
        XCTAssertNil(mock.snapshot.nowMinute)
    }

    func day_current_block_selected_on_open() {
        // 14:30 sits in the 13:00–15:00 block, not the first one.
        let mock = backend(nowMin: 870)
        let blocks = mock.snapshot.timeline.blocks
        let current = blocks.first { $0.startMin <= 870 && 870 < $0.endMin }
        XCTAssertNotNil(current)
        XCTAssertEqual(mock.snapshot.selectedBlock, current?.id)
        XCTAssertNotEqual(mock.snapshot.selectedBlock, blocks.first?.id)
    }

    func testCurrentBlockSelectedOnOpen() { day_current_block_selected_on_open() }

    func testBetweenBlocksSelectsTheNextOne() {
        // 12:30 is in the gap before the 13:00 block.
        let mock = backend(nowMin: 750)
        let next = mock.snapshot.timeline.blocks.first { $0.startMin > 750 }
        XCTAssertEqual(mock.snapshot.selectedBlock, next?.id)
    }

    // PL28
    func testSideTabsAreAVisiblePairThatSwitchTheLane() {
        let mock = backend(nowMin: 600)
        let model = DayScreenModel(backend: mock)
        XCTAssertEqual(DaySideTab.active(in: model.snapshot), .notPlanned)
        model.showSideTab(.held)
        XCTAssertEqual(DaySideTab.active(in: model.snapshot), .held)
        model.showSideTab(.held)
        XCTAssertEqual(DaySideTab.active(in: model.snapshot), .held, "choosing the shown tab changes nothing")
        model.showSideTab(.notPlanned)
        XCTAssertEqual(DaySideTab.active(in: model.snapshot), .notPlanned)
    }
}

@MainActor
final class FolderMenuPolishTests: XCTestCase {
    // M15
    func testFolderMenuHasNewProject() {
        XCTAssertTrue(FolderMenuAction.allCases.contains(.newProject))
        let backend = MockManagementBackend.sample()
        FolderMenuAction.newProject.apply(to: backend, folder: "f-life")
        XCTAssertEqual(backend.snapshot.mode, .projects)
    }

    func testAProjectCreatedFromAFolderMenuIsFiledInThatFolder() {
        let backend = MockManagementBackend.sample()
        let model = ManagementModel(backend: backend, catalog: MockManagementIconCatalog())
        FolderMenuAction.newProject.apply(to: backend, folder: "f-life")
        model.newProjectFolder = "f-life"
        model.refresh()
        model.setInput("Allotment")
        model.submit()
        let created = model.snapshot.projects.first { $0.name == "Allotment" }
        XCTAssertEqual(created?.folder, "f-life")
        XCTAssertEqual(model.snapshot.mode, .projects, "the panel stays open for the next one")
    }

    func testNewProjectInFolderNamesTheFolderInThePlaceholder() {
        let backend = MockManagementBackend.sample()
        let model = ManagementModel(backend: backend, catalog: MockManagementIconCatalog())
        XCTAssertEqual(model.newProjectPlaceholder, "New project name")
        model.newProjectFolder = "f-life"
        XCTAssertEqual(model.newProjectPlaceholder, "New project in Life")
    }
}

@MainActor
final class GalleryDataTests: XCTestCase {
    private func plain(_ spans: [InlineSpanModel]) -> String { spans.map(\.text).joined() }

    func testDayGalleryTitlesAreParsedNotRaw() {
        let day = DayGallery.fixture()
        let rows = day.snapshot.timeline.blocks.flatMap(\.items) + day.snapshot.timeline.unplanned
        XCTAssertFalse(rows.isEmpty)
        for row in rows {
            XCTAssertFalse(plain(row.titleSpans).contains("*"), row.title)
        }
        let ana = rows.first { $0.title.contains("Ana") }
        XCTAssertEqual(ana.map { plain($0.titleSpans) }, "Review Ana's architecture doc")
        XCTAssertEqual(ana?.titleSpans.first { $0.bold }?.text, "Ana's")
    }

    func testFocusGalleryTitlesAreParsedNotRaw() {
        let backend = MockFocusBackend.sample()
        backend.show(project: "P1")
        let rows = backend.snapshot.next + backend.snapshot.sections.flatMap(\.tasks)
        XCTAssertFalse(rows.isEmpty)
        for row in rows { XCTAssertFalse(plain(row.titleSpans).contains("*"), row.title) }
        XCTAssertEqual(rows.first { $0.title.contains("timber") }.map { plain($0.titleSpans) }, "Order treated timber")
    }
}

@MainActor
final class SelectionContrastTests: XCTestCase {
    func testTitleSelectionWashKeepsTextReadable() {
        // Text over the accent wash at the selection alpha, in both appearances.
        for dark in [false, true] {
            let appearance = NSAppearance(named: dark ? .darkAqua : .aqua)!
            appearance.performAsCurrentDrawingAppearance {
                func rgb(_ color: Color) -> (Double, Double, Double) {
                    let c = NSColor(color).usingColorSpace(.sRGB)!
                    return (Double(c.redComponent), Double(c.greenComponent), Double(c.blueComponent))
                }
                func lum(_ c: (Double, Double, Double)) -> Double {
                    func lin(_ v: Double) -> Double { v <= 0.03928 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4) }
                    return 0.2126 * lin(c.0) + 0.7152 * lin(c.1) + 0.0722 * lin(c.2)
                }
                let a = DetailsSelection.alpha
                let accent = rgb(PaperInk.accent), surface = rgb(PaperInk.surface), text = rgb(PaperInk.text)
                let wash = (accent.0 * a + surface.0 * (1 - a), accent.1 * a + surface.1 * (1 - a), accent.2 * a + surface.2 * (1 - a))
                let (x, y) = (lum(text), lum(wash))
                let ratio = (max(x, y) + 0.05) / (min(x, y) + 0.05)
                XCTAssertGreaterThanOrEqual(ratio, 4.5, "text on the title selection wash, \(dark ? "dark" : "light"): \(ratio)")
            }
        }
    }
}

/// Task 8: the old-language treatments the calm redesign retired must not come back.
final class RetiredTreatmentTests: XCTestCase {
    private func sourceFiles() -> [(name: String, lines: [String])] {
        let root = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("Sources/TallyUI")
        var out: [(String, [String])] = []
        guard let walker = FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil) else { return out }
        for case let url as URL in walker where url.pathExtension == "swift" {
            let text = (try? String(contentsOf: url, encoding: .utf8)) ?? ""
            out.append((url.lastPathComponent, text.components(separatedBy: "\n")))
        }
        XCTAssertFalse(out.isEmpty, "found no sources under \(root.path)")
        return out
    }

    private func offenders(_ matches: (String, String) -> Bool) -> [String] {
        var hits: [String] = []
        for file in sourceFiles() {
            for (i, line) in file.lines.enumerated() {
                let code = line.components(separatedBy: "//").first ?? line
                if matches(file.name, code) { hits.append("\(file.name):\(i + 1): \(line.trimmingCharacters(in: .whitespaces))") }
            }
        }
        return hits
    }

    func testNoRetiredBarOrAccentBar() {
        XCTAssertEqual(offenders { _, l in l.contains("TaskRingLook.bar(") }, [])
        XCTAssertEqual(offenders { _, l in l.contains("TaskAccentBar") }, [])
    }

    func testSidebarHasNoAlertCircleGlyph() {
        XCTAssertEqual(offenders { f, l in f == "SidebarView.swift" && l.contains("tabler:alert-circle") }, [])
    }

    func testDangerTextIsNeverBold() {
        let heavy = [".bold", ".semibold", ".heavy", ".black"]
        XCTAssertEqual(offenders { _, l in l.contains("PaperInk.danger") && heavy.contains { l.contains($0) } }, [])
    }

    func testNoSageLiteralsRemain() {
        for literal in ["0x567859", "0x9CBB9C", "567859", "9CBB9C"] {
            XCTAssertEqual(offenders { _, l in l.uppercased().contains(literal.uppercased()) }, [], literal)
        }
    }
}

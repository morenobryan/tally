import AppKit
import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

/// Round 2, task 1: the key moments (startup error, shortcut sheet, Details,
/// folder delete) hold up when something goes wrong or the window is small.
@MainActor
final class KeyMomentsTests: XCTestCase {
    private let today = DetailsDate(year: 2026, month: 12, day: 4)

    private func makeEditor(_ task: DetailsTask = DetailsTask(id: "t", title: "draft")) -> DetailsEditor {
        DetailsEditor(backend: MockDetailsBackend(today: today, tasks: [task]), task: task)
    }

    // L1
    func test_startupError_defaultActionIsTryAgain() {
        XCTAssertEqual(StartupErrorView.defaultAction, .retry)
        XCTAssertTrue(StartupErrorView.Action.retry.isPrimary)
        XCTAssertFalse(StartupErrorView.Action.quit.isPrimary)
    }

    // L2
    func test_shortcutSheet_fitsTheWindowMinimum() {
        let size = ShortcutSheet.panelSize(window: CGSize(width: 760, height: 560))
        XCTAssertLessThanOrEqual(size.width, 760 - 2 * ShortcutSheet.margin)
        XCTAssertLessThanOrEqual(size.height, 560 - PaperInk.titleStrip - ShortcutSheet.margin, "below the traffic lights")
        let big = ShortcutSheet.panelSize(window: CGSize(width: 1600, height: 1200))
        XCTAssertEqual(big.width, 980, "a big window keeps the design size")
        XCTAssertEqual(big.height, 680)
    }

    // T-04: the layout is measured, not assumed.
    func test_notesLayout_followsTheMeasuredChrome() {
        // Plenty of room: nine lines, headings shown.
        var layout = DetailsMetrics.notesLayout(cardMax: 900, chrome: 418, headings: 54, tight: false)
        XCTAssertEqual(layout.notes, DetailsMetrics.maxNotesHeight)
        XCTAssertFalse(layout.tight)
        // Short: fewer lines.
        layout = DetailsMetrics.notesLayout(cardMax: 532, chrome: 418, headings: 54, tight: false)
        XCTAssertEqual(layout.notes, 114)
        XCTAssertFalse(layout.tight)
        // Taller chrome (a 3-line title, a 2-line error): the headings hide.
        layout = DetailsMetrics.notesLayout(cardMax: 532, chrome: 520, headings: 54, tight: false)
        XCTAssertTrue(layout.tight)
        XCTAssertEqual(layout.notes, 532 - (520 - 54))
        // Once tight, the same measured chrome (now without headings) stays tight: no flip-flop.
        let again = DetailsMetrics.notesLayout(cardMax: 532, chrome: 520 - 54, headings: 54, tight: true)
        XCTAssertEqual(again.tight, true)
        XCTAssertEqual(again.notes, layout.notes)
    }

    /// Renders the real card at the 760x560 minimum with a 3-line title, a
    /// long breadcrumb and a 2-line error, and checks that nothing scrolls,
    /// so Priority and Person (the last row) are inside the visible card.
    func test_details_at560_withTallChrome_fitsWithoutScrolling() {
        let long = String(repeating: "A long title that keeps going and going ", count: 4)
        let task = DetailsTask(id: "t", title: long, notes: (1...30).map { "line \($0)" }.joined(separator: "\n"),
                               projectID: "work", sectionID: "planning")
        let backend = MockDetailsBackend(today: today, tasks: [task])
        let editor = DetailsEditor(backend: backend, task: task)
        editor.focusField(.notes, clearError: true)
        editor.setText(.due, "next blursday afternoon at the very end of the month or maybe the one after that one")
        editor.dismiss()
        XCTAssertNotNil(editor.error)

        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 760, height: 560), styleMask: [.borderless],
                              backing: .buffered, defer: false)
        window.contentView = NSHostingView(rootView: DetailsOverlay(editor: editor) { _ in }.frame(width: 760, height: 560))
        window.orderBack(nil)
        for _ in 0..<12 {
            window.contentView?.layoutSubtreeIfNeeded()
            RunLoop.main.run(until: Date().addingTimeInterval(0.08))
        }
        let probe = DetailsLayoutProbe.shared
        XCTAssertGreaterThan(probe.viewport, 100, "the card measured itself")
        XCTAssertLessThanOrEqual(probe.content, probe.viewport + 1,
                                 "content \(probe.content) fits the viewport \(probe.viewport): no scrolling")
        window.orderOut(nil)
    }

    // T-08
    func test_details_footerSwapsAfterAnError_andTheErrorNamesDateForms() {
        let editor = makeEditor()
        XCTAssertEqual(editor.footerHints.map(\.text).first, "esc done")
        XCTAssertEqual(editor.footerHints.last, FooterHints.detailsKeys)
        editor.setText(.due, "next blursday")
        editor.dismiss()
        XCTAssertNil(editor.outcome)
        let error = editor.error ?? ""
        XCTAssertTrue(error.hasPrefix("“next blursday” is not a date. Try a date like"), error)
        XCTAssertFalse(error.contains(".."), "no double period")
        XCTAssertTrue(error.contains("tomorrow"), error)
        XCTAssertTrue(error.contains("in 3 days"), error)
        XCTAssertEqual(editor.errorField, .due)
        let hints = editor.footerHints
        XCTAssertEqual(hints.first?.text, "esc again discards your changes")
        XCTAssertTrue(hints.first?.destructive ?? false)
        XCTAssertLessThanOrEqual(hints.count, FooterHints.limit)
        XCTAssertEqual(hints.last, FooterHints.detailsKeys)
        // The second esc still discards.
        editor.dismiss()
        XCTAssertEqual(editor.outcome, .discarded)
    }

    func test_details_footerGoesBackAfterAnEdit() {
        let editor = makeEditor()
        editor.setText(.title, "")
        editor.dismiss()
        XCTAssertEqual(editor.errorField, .title)
        XCTAssertEqual(editor.footerHints.first?.text, "esc again discards your changes")
        editor.setText(.title, "ok")
        XCTAssertNil(editor.errorField)
        XCTAssertEqual(editor.footerHints.first?.text, "esc done")
    }

    func test_details_footerHintsStayWithinTheLimit() {
        let editor = makeEditor()
        XCTAssertLessThanOrEqual(editor.footerHints.count, FooterHints.limit)
        editor.focusField(.project)
        XCTAssertLessThanOrEqual(editor.footerHints.count, FooterHints.limit)
        editor.openProjectPicker()
        XCTAssertEqual(editor.footerHints, FooterHints.pickerHints(), "an open picker shows the picker's keys")
    }

    // T-11
    func test_details_datePlaceholderIsMutedInk() {
        XCTAssertEqual(DetailsMetrics.placeholderInk, PaperInk.muted)
    }

    // T-15
    func test_details_titleGetsThreeLines() {
        XCTAssertEqual(DetailsMetrics.titleLineLimit, 3)
    }

    // M1
    func test_folderDelete_namesTheFolderAndHidesTheModalButtons() {
        let backend = MockManagementBackend.sample()
        backend.openFolders()
        XCTAssertTrue(ManagementModel.showsFooterActions(backend.snapshot))
        backend.requestFolderDelete("f-life")
        let snap = backend.snapshot
        XCTAssertEqual(ManagementModel.folderDeleteTitle(snap), "Delete Life?")
        XCTAssertFalse(ManagementModel.showsFooterActions(snap), "the confirm owns the Cancel button")
        XCTAssertEqual(ManagementModel.confirmingRow(snap), "f-life")
    }

    // T-08: the hint follows the field, not the refusal's wording.
    func test_dateHint_keysOnTheFieldNotTheText() {
        let backend = MockDetailsBackend(today: today, tasks: [DetailsTask(id: "t", title: "ok")])
        var draft = DetailsDraft(taskID: "t", title: "ok", notes: "", due: "blursday", deadline: "",
                                 originalDue: nil, originalDeadline: nil, projectID: nil, sectionID: nil, priority: 2)
        XCTAssertEqual(DetailsRefusal.field(of: draft, backend: backend), .due)
        draft.title = " "
        XCTAssertEqual(DetailsRefusal.field(of: draft, backend: backend), .title, "the title is refused first")
        draft.title = "ok"; draft.due = "tomorrow"; draft.deadline = "never"
        XCTAssertEqual(DetailsRefusal.field(of: draft, backend: backend), .deadline)
        draft.deadline = ""
        XCTAssertNil(DetailsRefusal.field(of: draft, backend: backend))
        // A title refusal carries no date hint even with an unreadable date present.
        let editor = DetailsEditor(backend: backend, task: DetailsTask(id: "t", title: "ok"))
        editor.setText(.due, "blursday")
        editor.setText(.title, "")
        editor.dismiss()
        XCTAssertEqual(editor.error, "Add a title, then try again.")
    }

    // Item 1: the keyboard reference draws above Details and esc closes only it.
    func test_shortcutSheet_overDetails_escClosesOnlyTheSheet() {
        let shell = ShellModel(backend: MockShellBackend())
        let editor = makeEditor()
        XCTAssertEqual(SheetIntercept.decide(shell: shell, keyCode: 53, characters: nil, command: false), .pass,
                       "closed: Details gets esc")
        shell.toggleShortcuts() // ⌘/ from Details
        XCTAssertTrue(shell.shortcutsOpen)
        XCTAssertEqual(SheetIntercept.decide(shell: shell, keyCode: 0, characters: "a", command: false), .swallow)
        XCTAssertEqual(SheetIntercept.decide(shell: shell, keyCode: 44, characters: "/", command: true), .pass,
                       "⌘/ still reaches the menu to toggle it")
        XCTAssertEqual(SheetIntercept.decide(shell: shell, keyCode: 53, characters: nil, command: false), .closed)
        XCTAssertFalse(shell.shortcutsOpen)
        XCTAssertNil(editor.outcome, "Details stays open")
        XCTAssertEqual(SheetIntercept.decide(shell: shell, keyCode: 53, characters: nil, command: false), .pass)
    }

    func test_shortcutSheetLayer_showsFromTheRegistry() {
        let shell = ShellModel(backend: MockShellBackend())
        ShellRegistry.shared.register(shell)
        shell.shortcutsOpen = true
        let view = NSHostingView(rootView: ShortcutSheetLayer().frame(width: 760, height: 560))
        XCTAssertGreaterThan(view.fittingSize.height, 0)
        XCTAssertTrue(ShellRegistry.shared.active?.shortcutsOpen ?? false)
    }
}

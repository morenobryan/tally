// Goal 4, keyboard grammar and footers: `?` on every screen with the current
// screen's group first, `+` / `−` for the WIP cap, ⌃Tab in Management, the
// shared footer's hint rules, and the snoozed count in the List header.

import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

@MainActor
final class KeyboardGrammarTests: XCTestCase {
    // MARK: ? on every screen

    func test_questionMark_opensSheet_onEveryScreen() {
        let backend = MockShellBackend()
        let model = ShellModel(backend: backend)
        for mode in AppMode.allCases {
            backend.showMode(mode)
            model.shortcutsOpen = false
            XCTAssertTrue(model.keyDown(ListKeyEvent.char("?")), "\(mode)")
            XCTAssertTrue(model.shortcutsOpen, "? opens the sheet on \(mode)")
            // ? closes it again, and nothing else leaks through while it is open.
            XCTAssertTrue(model.keyDown(ListKeyEvent.char("?")))
            XCTAssertFalse(model.shortcutsOpen)
        }
        // Other keys stay with the screen, and ⌘?/⌃? are not the reference.
        model.shortcutsOpen = false
        XCTAssertFalse(model.keyDown(.char("j")))
        XCTAssertFalse(model.keyDown(ListKeyEvent(.other, characters: "?", command: true)))
        XCTAssertFalse(model.shortcutsOpen)
    }

    func test_sheet_putsTheCurrentScreensGroupFirst() {
        let first: [AppMode: String] = [
            .list: "List", .day: "Day", .triage: "Triage", .focus: "Focus", .waiting: "Waiting",
        ]
        for mode in AppMode.allCases {
            let groups = ShortcutReference.groups(for: mode)
            XCTAssertEqual(groups.first?.scope, first[mode], "\(mode)")
            XCTAssertEqual(Set(groups.map(\.scope)), Set(ShortcutReference.groups.map(\.scope)), "nothing is dropped")
            XCTAssertEqual(groups.count, ShortcutReference.groups.count)
        }
    }

    func test_sheet_listsTheNewKeys() {
        let all = ShortcutReference.groups
        func rows(_ scope: String) -> [ShortcutRow] { all.first { $0.scope == scope }?.rows ?? [] }
        XCTAssertTrue(rows("List").contains { $0.keys == "+ / −" })
        XCTAssertTrue(rows("Day").contains { $0.keys == "+ / −" })
        XCTAssertTrue(rows("Management").contains { $0.keys == "⌃Tab / ⌃⇧Tab" })
        let triage = rows("Triage")
        XCTAssertEqual(triage.first { $0.action == "snooze" }?.keys, "s")
        XCTAssertEqual(triage.first { $0.action == "section" }?.keys, "g")
    }

    // MARK: WIP cap

    func test_plusMinus_changeWipCap() {
        // List.
        let backend = MockListBackend(taskCount: 0)
        let list = TaskListScreenModel(backend: backend)
        XCTAssertEqual(list.wip.cap, 3)
        XCTAssertEqual(ListKeyRouting.routeList(.char("+"), pickerOpen: false), .adjustWip(1))
        XCTAssertEqual(ListKeyRouting.routeList(.char("="), pickerOpen: false), .adjustWip(1))
        XCTAssertEqual(ListKeyRouting.routeList(.char("-"), pickerOpen: false), .adjustWip(-1))
        XCTAssertEqual(ListKeyRouting.routeList(.char("−"), pickerOpen: false), .adjustWip(-1))
        XCTAssertEqual(ListKeyRouting.routeList(.char("+", isRepeat: true), pickerOpen: false), .swallow)
        XCTAssertEqual(ListKeyRouting.routeList(.char("+"), pickerOpen: true), .picker(.char("+")),
                       "the delegate picker still owns typing")
        XCTAssertTrue(list.handleListKey(.char("+")))
        XCTAssertEqual(list.wip.cap, 4)
        XCTAssertTrue(list.handleListKey(.char("-")))
        XCTAssertTrue(list.handleListKey(.char("-")))
        XCTAssertEqual(list.wip.cap, 2)

        // Day.
        let mock = MockDayBackend(today: "2026-12-04", nowMin: 600)
        _ = mock.open(date: "2026-12-04")
        let day = DayScreenModel(backend: mock)
        var changed = 0
        day.onChanged = { changed += 1 }
        XCTAssertEqual(day.snapshot.wipCap, 3)
        XCTAssertTrue(day.press(key: KeyEquivalent("+"), characters: "+", modifiers: [.shift], isRepeat: false))
        XCTAssertEqual(day.snapshot.wipCap, 4)
        XCTAssertTrue(day.press(key: KeyEquivalent("-"), characters: "-", modifiers: [], isRepeat: false))
        XCTAssertTrue(day.press(key: KeyEquivalent("-"), characters: "-", modifiers: [], isRepeat: false))
        XCTAssertEqual(day.snapshot.wipCap, 2)
        XCTAssertEqual(changed, 3)
        XCTAssertFalse(day.press(key: KeyEquivalent("+"), characters: "+", modifiers: .command, isRepeat: false),
                       "⌘+ is not the cap")
        // Held mode keeps the keys too.
        XCTAssertEqual(DayKeyRouting.route(key: KeyEquivalent("+"), characters: "+", modifiers: [.shift],
                                           isRepeat: false, heldFocused: true), .adjustWip(1))
    }

    // MARK: Management tabs

    func test_ctrlTab_cyclesManagementTabs() {
        let backend = MockManagementBackend.sample()
        let model = ManagementModel(backend: backend, catalog: MockManagementIconCatalog())
        model.openTab(.folders)
        var seen: [ManagementMode] = [model.snapshot.mode]
        for _ in 0..<3 {
            XCTAssertTrue(model.handle(.nextTab))
            seen.append(model.snapshot.mode)
        }
        XCTAssertEqual(seen, [.folders, .projects, .people, .folders], "Folders, Projects, People; wrapping")
        XCTAssertTrue(model.handle(.previousTab))
        XCTAssertEqual(model.snapshot.mode, .people, "⌃⇧Tab wraps backwards")
        XCTAssertTrue(model.handle(.previousTab))
        XCTAssertEqual(model.snapshot.mode, .projects, "Sections is not a stop")
    }

    // MARK: Footers

    private func row(snoozed: Bool = false, started: Bool = false) -> TaskList.Row {
        TaskList.Row(id: "r", title: "t", titleSpans: [], meta: "", priority: "P2", started: started,
                     snoozedLabel: snoozed ? "snoozed until Mon 09:00" : "")
    }

    private var footerStates: [(String, [FooterHint])] {
        [
            ("list none", FooterHints.list(selected: nil)),
            ("list row", FooterHints.list(selected: row())),
            ("list started", FooterHints.list(selected: row(started: true))),
            ("list snoozed", FooterHints.list(selected: row(snoozed: true))),
            ("day empty", FooterHints.day(DaySnapshot())),
            ("day block", FooterHints.day(DaySnapshot(selectedBlock: "b"))),
            ("day task", FooterHints.day(DaySnapshot(selectedBlock: "b", selectedTask: "t"))),
            ("day held", FooterHints.day(DaySnapshot(heldFocused: true))),
            ("triage card", FooterHints.triage(hasTask: true, pickerOpen: false)),
            ("triage empty", FooterHints.triage(hasTask: false, pickerOpen: false)),
            ("waiting rows", FooterHints.waiting(hasRows: true)),
            ("waiting none", FooterHints.waiting(hasRows: false)),
            ("focus project", FooterHints.focus(hasProject: true, pickerOpen: false)),
            ("focus none", FooterHints.focus(hasProject: false, pickerOpen: false)),
        ]
    }

    func test_footer_atMostSixHints_endsWithKeys() {
        for (name, hints) in footerStates {
            XCTAssertLessThanOrEqual(hints.count, 6, name)
            XCTAssertEqual(hints.last?.text, L("? keys"), "\(name) ends with the keys hint")
            XCTAssertEqual(Set(hints.map(\.text)).count, hints.count, "\(name) repeats nothing")
        }
        // While a picker filters, ? is typed text, so its footer lists picker keys only.
        for (name, hints) in [
            ("triage picker", FooterHints.triage(hasTask: true, pickerOpen: true)),
            ("focus picker", FooterHints.focus(hasProject: true, pickerOpen: true)),
        ] {
            XCTAssertLessThanOrEqual(hints.count, 6, name)
            XCTAssertFalse(hints.contains { $0.text == L("? keys") }, name)
        }
    }

    func test_footer_pickersShareOneVocabulary() {
        let triage = FooterHints.triage(hasTask: true, pickerOpen: true).map(\.text)
        let focus = FooterHints.focus(hasProject: true, pickerOpen: true).map(\.text)
        XCTAssertEqual(triage, ["↑↓", "↵ select", "esc cancel"])
        XCTAssertEqual(focus, ["type filter"] + triage, "Focus has no visible field, so it also says type filter")
        XCTAssertFalse((triage + focus).contains("esc close"))
    }

    func test_footer_noDuplicateExits() {
        let day = FooterHints.day(DaySnapshot(followsToday: true)).map(\.text)
        XCTAssertEqual(day.filter { $0.hasPrefix("esc") }, ["esc list"])
        XCTAssertFalse(day.contains { $0.hasPrefix("⌘1") })
        let triage = FooterHints.triage(hasTask: true, pickerOpen: false).map(\.text)
        XCTAssertLessThanOrEqual(triage.filter { $0.hasPrefix("esc") || $0.hasPrefix("tab") }.count, 1)
    }

    func test_footer_dayKeepsTheDayHopKeysWhenTheyFit() {
        XCTAssertTrue(FooterHints.day(DaySnapshot(selectedBlock: "b")).contains { $0.text == "← → day" })
        XCTAssertTrue(FooterHints.day(DaySnapshot()).contains { $0.text == "← → day" })
    }

    func test_footer_snoozedRow_saysWake() {
        let snoozed = FooterHints.list(selected: row(snoozed: true)).map(\.text)
        XCTAssertTrue(snoozed.contains("s wake"))
        XCTAssertFalse(snoozed.contains("s snooze"))
        let awake = FooterHints.list(selected: row()).map(\.text)
        XCTAssertTrue(awake.contains("s snooze"))
        XCTAssertFalse(awake.contains("s wake"))
    }

    func test_footer_destructiveHintsKeepTheirVerbAndAreMarked() {
        for (name, hints) in footerStates {
            for hint in hints where hint.destructive {
                XCTAssertTrue(hint.text == "x drop" || hint.text == "d delete", "\(name): \(hint.text)")
            }
        }
        XCTAssertEqual(FooterHints.list(selected: row()).first { $0.text == "x drop" }?.destructive, true)
        XCTAssertEqual(FooterHints.day(DaySnapshot(selectedBlock: "b")).first { $0.text == "d delete" }?.destructive, true)
        XCTAssertEqual(FooterHints.triage(hasTask: true, pickerOpen: false).first { $0.text == "x drop" }?.destructive, true)
        XCTAssertFalse(FooterHints.list(selected: row()).first { $0.text == "s snooze" }?.destructive ?? true)
    }

    func test_footer_chosenBySelection() {
        XCTAssertFalse(FooterHints.list(selected: nil).contains { $0.text == "x drop" },
                       "no row, nothing to drop")
        XCTAssertFalse(FooterHints.day(DaySnapshot()).contains { $0.text == "d delete" },
                       "no block, nothing to delete")
        XCTAssertTrue(FooterHints.day(DaySnapshot(selectedBlock: "b", selectedTask: "t")).contains { $0.text == "u unplan" })
        XCTAssertEqual(FooterHints.day(DaySnapshot(heldFocused: true)).first?.text, "j k move")
    }

    // MARK: Snoozed count (L2)

    func test_snoozedCount_showsInMetaWithTheToggleOff_andClickToggles() {
        let backend = MockListBackend(taskCount: 0)
        _ = backend.addTask("a", priority: 2)
        _ = backend.addTask("napping", priority: 1, snoozedUntilDay: 5)
        backend.reload()
        let model = TaskListScreenModel(backend: backend)
        XCTAssertFalse(model.showSnoozed)
        XCTAssertEqual(model.snoozedCount, 1, "counted while hidden")
        XCTAssertEqual(model.openSummary, "1 open task")
        XCTAssertEqual(model.snoozedSummary, "· 1 snoozed")
        XCTAssertEqual(model.summary, "1 open task · 1 snoozed")
        XCTAssertEqual(model.metaLink?.text, "· 1 snoozed")
        XCTAssertEqual(model.metaLink?.active, false)

        model.metaLink?.action()
        XCTAssertTrue(model.showSnoozed, "the click is Show Snoozed, like ⇧⌘S")
        XCTAssertEqual(model.openSummary, "1 open task", "snoozed rows are not open work")
        XCTAssertEqual(model.metaLink?.active, true)

        model.metaLink?.action()
        XCTAssertFalse(model.showSnoozed)

        let none = TaskListScreenModel(backend: MockListBackend(taskCount: 0))
        XCTAssertNil(none.snoozedSummary)
        XCTAssertNil(none.metaLink, "nothing to say at zero")
    }

    // MARK: Typing in fields

    func test_typingInFields_neverReachesShellOrScreenHandlers() {
        // Shell: with a text field focused, ?, + and - are text.
        let shell = ShellModel(backend: MockShellBackend())
        for ch in ["?", "+", "-"] {
            XCTAssertFalse(shell.keyDown(.char(ch), textEditing: true), ch)
        }
        XCTAssertFalse(shell.shortcutsOpen)
        XCTAssertFalse(shell.keyDown(.char("\t"), textEditing: true), "tab too")

        // List search and composer.
        let backend = MockListBackend(taskCount: 0)
        let list = TaskListScreenModel(backend: backend)
        let cap = list.wip.cap
        for focus in [ListFocus.search, .composer] {
            list.focus = focus
            for ch in ["?", "+", "-", "n"] {
                XCTAssertFalse(list.handleListKey(.char(ch)), "\(focus) \(ch)")
            }
        }
        XCTAssertEqual(list.wip.cap, cap)
        for ch in ["?", "+", "-"] {
            XCTAssertEqual(ListKeyRouting.routeSearch(.char(ch)), .pass, ch)
            XCTAssertFalse(list.handleSearchKey(.char(ch)))
        }

        // Management name field: text is the field's, and the cap keys do not exist there.
        let management = ManagementModel(backend: MockManagementBackend.sample(), catalog: MockManagementIconCatalog())
        management.openTab(.projects)
        for ch in ["?", "+", "-"] { XCTAssertFalse(management.handle(.text(ch)), ch) }
    }

    // MARK: Footer width

    func test_footer_narrowWindowsDropLeastImportantHintsFirst_neverKeys() {
        for (name, hints) in footerStates {
            let variants = FooterHints.variants(hints)
            XCTAssertEqual(variants.first, hints, name)
            XCTAssertTrue(variants.dropFirst().allSatisfy { $0.last == FooterHints.keys }, "\(name) keeps ? keys in every variant")
            XCTAssertEqual(variants.last, [FooterHints.keys], name)
            for (wide, narrow) in zip(variants, variants.dropFirst()) {
                XCTAssertLessThan(narrow.count, wide.count, name)
            }
        }
        let row = FooterHints.variants(FooterHints.list(selected: self.row())).map { $0.map(\.text) }
        XCTAssertEqual(row[1], ["↵ done", "space start", "s snooze", "x drop", "? keys"],
                       "the first drop is the least important hint")
    }
}

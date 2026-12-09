import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

/// Round 2, task 2: every screen's footer names its core keys within six
/// hints, the new keys route, and the past day is read-only.
@MainActor
final class KeysAndFootersTests: XCTestCase {
    private func texts(_ hints: [FooterHint]) -> [String] { hints.map(\.text) }

    private func row(started: Bool = false) -> TaskList.Row {
        TaskList.Row(id: "r", title: "t", titleSpans: [], meta: "", priority: "P2", started: started, snoozedLabel: "")
    }

    // MARK: Footers (T-01, L15, PL-05, PL-06, PL-07, PL-18, T-07)

    func test_list_selectedRow_keepsTriageAndDelegateReachable() {
        // L15: delegate is a core key; triage and priority live in the sheet.
        let hints = texts(FooterHints.list(selected: row()))
        XCTAssertLessThanOrEqual(hints.count, FooterHints.limit)
        for core in ["↵ done", "s snooze", "x drop", "d delegate"] { XCTAssertTrue(hints.contains(core), core) }
        XCTAssertTrue(hints.contains("space start"))
        let started = texts(FooterHints.list(selected: row(started: true)))
        XCTAssertTrue(started.contains("d delegate"))
        XCTAssertLessThanOrEqual(started.count, FooterHints.limit)
        XCTAssertTrue(texts(FooterHints.list(selected: nil)).contains("tab triage"))
    }

    func test_triage_footer_namesProjectAndDelegate() {
        // T-01 (P1): p and d stay in the footer; priority lives in the `?` sheet.
        let hints = texts(FooterHints.triage(hasTask: true, pickerOpen: false))
        XCTAssertLessThanOrEqual(hints.count, FooterHints.limit)
        for core in ["↵ keep", "s snooze", "x drop", "p project", "d delegate"] { XCTAssertTrue(hints.contains(core), core) }
        XCTAssertEqual(hints.last, "? keys")
    }

    func test_waiting_footer_oneVerbAndAShortChaseHint() {
        let hints = FooterHints.waiting(hasRows: true)
        XCTAssertEqual(Array(texts(hints).prefix(4)), ["j / k move", "r resume", "p chase later", "↵ details"])
        XCTAssertFalse(texts(hints).contains { $0.contains("take back") })
        let chase = hints.first { $0.text == "p chase later" }
        XCTAssertTrue(chase?.help?.contains("2 working days") ?? false, "the exact rule is in the tooltip")
        XCTAssertTrue(chase?.help?.contains("1 week") ?? false)
    }

    func test_waiting_emptyCopy_namesTheKey() {
        XCTAssertTrue(WaitingList.emptyText.contains("press d"))
        XCTAssertTrue(WaitingList.emptyText.contains("Triage"))
    }

    func test_focus_footer_statesWhatEnterDoes() {
        let hints = FooterHints.focus(hasProject: true, pickerOpen: false)
        XCTAssertEqual(texts(hints), ["j k move", "↵ details", "d day", "p project", "esc list", "? keys"])
        XCTAssertFalse(texts(hints).contains("↵ day"))
    }

    func test_day_footer_defaultShowsHopKeysAndTodayOnlyOffToday() {
        let onToday = FooterHints.day(DaySnapshot(date: "2026-12-04", followsToday: true))
        XCTAssertTrue(texts(onToday).contains("n new block"))
        XCTAssertTrue(texts(onToday).contains("← → day"))
        XCTAssertTrue(texts(onToday).contains("⌥← ⌥→ week"))
        XCTAssertFalse(texts(onToday).contains("g today"), "already on today")
        let away = FooterHints.day(DaySnapshot(date: "2026-12-09", followsToday: false))
        XCTAssertTrue(texts(away).contains("g today"))
        XCTAssertLessThanOrEqual(away.count, FooterHints.limit)
        let block = texts(FooterHints.day(DaySnapshot(followsToday: true, selectedBlock: "b")))
        XCTAssertTrue(block.contains("h held"))
        XCTAssertTrue(block.contains("↵ accept block"))
        XCTAssertLessThanOrEqual(block.count, FooterHints.limit)
    }

    func test_day_pastDay_footerIsReadOnly() {
        let past = DaySnapshot(date: "2026-12-02", followsToday: false, selectedBlock: "b", selectedTask: "t", isPast: true)
        let hints = texts(FooterHints.day(past))
        for blocked in ["n new block", "d delete", "↵ accept block", "u unplan", "a accept all", "h held"] {
            XCTAssertFalse(hints.contains(blocked), blocked)
        }
        for open in ["← → day", "⌥← ⌥→ week", "g today", "? keys"] { XCTAssertTrue(hints.contains(open), open) }
        XCTAssertLessThanOrEqual(hints.count, FooterHints.limit)
    }

    func test_day_sideLaneHints_areAnExtensionPoint() {
        // The held lane owns its keys; Not planned has none yet (task 4 adds "↵ place").
        XCTAssertEqual(texts(FooterHints.daySideHints(DaySnapshot(heldFocused: true))).first, "j k move")
        XCTAssertEqual(FooterHints.daySideHints(DaySnapshot()), [])
    }

    func test_everyFooter_dropsInRankOrder_andKeepsSixOrFewer() {
        let states: [(String, [FooterHint])] = [
            ("list", FooterHints.list(selected: row())),
            ("day", FooterHints.day(DaySnapshot(date: "d", followsToday: false, selectedBlock: "b"))),
            ("day empty", FooterHints.day(DaySnapshot())),
            ("day past", FooterHints.day(DaySnapshot(isPast: true))),
            ("triage", FooterHints.triage(hasTask: true, pickerOpen: false)),
            ("waiting", FooterHints.waiting(hasRows: true)),
            ("focus", FooterHints.focus(hasProject: true, pickerOpen: false)),
        ]
        for (name, hints) in states {
            XCTAssertLessThanOrEqual(hints.count, FooterHints.limit, name)
            XCTAssertEqual(hints.last, FooterHints.keys, name)
            let variants = FooterHints.variants(hints)
            for (wide, narrow) in zip(variants, variants.dropFirst()) {
                let removed = wide.filter { !narrow.contains($0) }
                let keptRank = narrow.filter { !FooterHints.isKeys($0) }.map(\.drop).max() ?? 0
                XCTAssertTrue(removed.allSatisfy { $0.drop >= keptRank }, "\(name): lower-ranked hints go last")
            }
        }
    }

    func test_hint_keyIsSplitFromTheVerb() {
        XCTAssertEqual(FooterHint("p chase later").keyPart, "p")
        XCTAssertEqual(FooterHint("p chase later").verbPart, "chase later")
        XCTAssertEqual(FooterHint("j k move").keyPart, "j k")
        XCTAssertEqual(FooterHint("⌥← ⌥→ week").keyPart, "⌥← ⌥→")
        XCTAssertEqual(FooterHint("n new block").keyPart, "n")
        XCTAssertEqual(FooterHint("1–4 priority").keyPart, "1–4")
        XCTAssertEqual(FooterHint("esc list").keyPart, "esc")
        XCTAssertEqual(FooterHint("⌘/ keys").keyPart, "⌘/")
        XCTAssertEqual(FooterHint("type filter").keyPart, "", "no key, all verb")
        XCTAssertEqual(FooterHint("type filter").verbPart, "type filter")
    }

    // MARK: Day keys (PL-06)

    func test_day_gJumpsToToday_inBothModes_andModifiersPass() {
        for held in [false, true] {
            XCTAssertEqual(DayKeyRouting.route(key: KeyEquivalent("g"), characters: "g", modifiers: [], isRepeat: false, heldFocused: held),
                           .today, "held \(held)")
        }
        XCTAssertEqual(DayKeyRouting.route(key: KeyEquivalent("g"), characters: "g", modifiers: [], isRepeat: true, heldFocused: false), .swallow)
        XCTAssertEqual(DayKeyRouting.route(key: KeyEquivalent("g"), characters: "g", modifiers: .command, isRepeat: false, heldFocused: false), .pass)
        XCTAssertEqual(DayKeyRouting.dayKey(heldFocused: false, key: "t"), .cycleKind, "t stays the block kind")
    }

    func test_day_gOpensToday_andOnToday_isANoOp() {
        let backend = MockDayBackend(today: "2026-12-04", nowMin: 600)
        backend.open(date: "2026-12-14")
        let model = DayScreenModel(backend: backend)
        XCTAssertEqual(model.snapshot.date, "2026-12-14")
        XCTAssertTrue(model.press(key: KeyEquivalent("g"), characters: "g", modifiers: [], isRepeat: false))
        XCTAssertEqual(model.snapshot.date, "2026-12-04")
        XCTAssertTrue(model.snapshot.followsToday)
    }

    func test_day_weekLabel_namesTheRangeShown() {
        let week = WeekStrip(days: [
            StripDay(date: "2026-11-30", weekdayLabel: "Mon", dayLabel: "30", committedMin: 0, capacityMin: 0, openCount: 0, isToday: false, isShown: false),
            StripDay(date: "2026-12-06", weekdayLabel: "Sun", dayLabel: "6", committedMin: 0, capacityMin: 0, openCount: 0, isToday: false, isShown: true),
        ])
        XCTAssertEqual(week.rangeLabel, "Nov 30 – Dec 6")
        XCTAssertNil(WeekStrip().rangeLabel)
    }

    // MARK: Past day (PL-05)

    func test_pastDay_refusalIsInfoNotError_andSnapshotKnowsItIsPast() {
        let backend = MockDayBackend(today: "2026-12-04", nowMin: 600)
        backend.open(date: "2026-12-02")
        XCTAssertTrue(backend.snapshot.isPast)
        let model = DayScreenModel(backend: backend)
        XCTAssertTrue(model.press(key: KeyEquivalent("n"), characters: "n", modifiers: [], isRepeat: false))
        XCTAssertEqual(model.notice?.style, .info, "a past day is not an error")
        XCTAssertEqual(model.notice?.text, "Past days are read-only. Nothing was changed.")
        backend.open(date: "2026-12-04")
        XCTAssertFalse(backend.snapshot.isPast)
    }

    // MARK: Triage (T-21)

    func test_triage_eOpensDetails_notWhileThePickerFilters() {
        let backend = MockTriageBackend(tasks: [.init(id: "A", title: "first", createdAt: 1, notes: "Call Sam first\nthen more")],
                                        projects: [.init(id: "p", name: "Pe")], today: TriageWaitingDay(2026, 11, 25))
        let model = TriageScreenModel(backend: backend)
        model.enter()
        var opened: [String] = []
        model.onOpenDetails = { opened.append($0) }
        XCTAssertEqual(model.snapshot.current?.notesLine, "Call Sam first")
        XCTAssertTrue(model.press(TriageWaitingKeystroke(key: "e", keyChar: "e")))
        XCTAssertEqual(opened, ["A"])
        XCTAssertTrue(model.press(TriageWaitingKeystroke(key: "e", keyChar: "e", isRepeat: true)))
        XCTAssertEqual(opened, ["A"], "a held key opens once")
        model.apply(.project)
        XCTAssertTrue(model.press(TriageWaitingKeystroke(key: "e", keyChar: "e")))
        XCTAssertEqual(opened, ["A"], "while a picker filters, e is typed text")
        XCTAssertEqual(model.snapshot.picker?.query, "e")
    }

    func test_triage_eWithNoTaskIsNotConsumed() {
        let model = TriageScreenModel(backend: MockTriageBackend(tasks: []))
        model.enter()
        var opened = 0
        model.onOpenDetails = { _ in opened += 1 }
        XCTAssertFalse(model.press(TriageWaitingKeystroke(key: "e", keyChar: "e")))
        XCTAssertEqual(opened, 0)
    }

    // MARK: Waiting (T-13)

    func test_waiting_shiftP_chasesInOneWeek_pStaysTwoWorkingDays() {
        let day = TriageWaitingDay(2026, 11, 25) // Wednesday
        let backend = MockWaitingBackend(tasks: [
            .init(id: "S0", title: "sam", person: "Sam", delegatedOn: day.adding(days: -3), chaseOn: day),
            .init(id: "S1", title: "sam two", person: "Sam", delegatedOn: day.adding(days: -3), chaseOn: day),
        ], today: day)
        let model = WaitingScreenModel(backend: backend)
        XCTAssertEqual(waitingKey(for: "p", control: false, alt: false, shift: true), .pushWeek)
        XCTAssertEqual(waitingKey(for: "p", control: false, alt: false), .push)
        XCTAssertFalse(WaitingKey.pushWeek.acceptsRepeat)
        XCTAssertTrue(model.press(TriageWaitingKeystroke(key: "p", keyChar: "P", shift: true)))
        XCTAssertEqual(backend.tasks.first { $0.id == "S0" }?.chaseOn, day.adding(days: 7))
        // The pushed row moved down a group; select the other row and push by default.
        XCTAssertTrue(model.press(TriageWaitingKeystroke(key: "k", keyChar: "k")))
        XCTAssertEqual(model.snapshot.selected, "S1")
        XCTAssertTrue(model.press(TriageWaitingKeystroke(key: "p", keyChar: "p")))
        XCTAssertEqual(backend.tasks.first { $0.id == "S1" }?.chaseOn, day.defaultChaseDate)
    }

    // MARK: Focus (PL-18)

    private func focusModel() -> (FocusModel, [FocusIntent]) {
        let backend = MockFocusBackend(
            projects: [.init(id: "A", name: "Alpha")],
            tasks: [.init(id: "a1", title: "one", projectId: "A"), .init(id: "a2", title: "two", projectId: "A"),
                    .init(id: "a3", title: "three", projectId: "A")],
            blocks: [.init(id: "B1", startMin: 540, endMin: 660, kind: .deep, taskIds: ["a1", "a2", "a3"])],
            proposal: [.init("a1"), .init("a2"), .init("a3")]
        )
        let model = FocusModel(backend: backend)
        model.show(project: "A")
        return (model, [])
    }

    func test_focus_jkMoveACursor_enterOpensDetails_dOpensDay() {
        let (model, _) = focusModel()
        var intents: [FocusIntent] = []
        model.onIntent = { intents.append($0) }
        XCTAssertNil(model.selectedTaskId, "no cursor until a key asks for one")
        XCTAssertTrue(model.press(.init(key: "j")))
        XCTAssertEqual(model.selectedTaskId, "a1")
        XCTAssertTrue(model.press(.init(key: "j")))
        XCTAssertEqual(model.selectedTaskId, "a2")
        XCTAssertTrue(model.press(.init(key: "down")))
        XCTAssertEqual(model.selectedTaskId, "a3")
        XCTAssertTrue(model.press(.init(key: "j")))
        XCTAssertEqual(model.selectedTaskId, "a3", "stops at the end")
        XCTAssertTrue(model.press(.init(key: "k")))
        XCTAssertEqual(model.selectedTaskId, "a2")
        XCTAssertTrue(model.press(.init(key: "enter")))
        XCTAssertEqual(intents, [.openDetails("a2")])
        XCTAssertTrue(model.press(.init(key: "d")))
        XCTAssertEqual(intents.last, .openDay)
    }

    func test_focus_enterWithoutACursorOpensNothing_andPickerOwnsTheLetters() {
        let (model, _) = focusModel()
        var intents: [FocusIntent] = []
        model.onIntent = { intents.append($0) }
        XCTAssertTrue(model.press(.init(key: "enter")))
        XCTAssertEqual(intents, [], "↵ opens nothing without a cursor (it selects the first task)")
        model.send(.openPicker)
        XCTAssertTrue(model.press(.init(key: "j")))
        XCTAssertTrue(model.press(.init(key: "d")))
        XCTAssertEqual(model.selectedTaskId, "a1", "j and d are filter text while the picker is open: the cursor stays")
        XCTAssertEqual(intents, [])
    }

    // MARK: Management (M3, M4, M12, M13, M14, M15)

    private func management() -> ManagementModel {
        ManagementModel(backend: MockManagementBackend.sample(), catalog: MockManagementIconCatalog())
    }

    func test_projects_arrowsSelect_andRowKeysAct() {
        let model = management()
        model.openTab(.projects)
        let ids = model.snapshot.projects.map(\.id)
        XCTAssertNil(model.selectedRow)
        XCTAssertTrue(model.handle(.down))
        XCTAssertEqual(model.selectedRow, ids[0])
        XCTAssertTrue(model.handle(.down))
        XCTAssertEqual(model.selectedRow, ids[1])
        XCTAssertTrue(model.handle(.up))
        XCTAssertTrue(model.handle(.up))
        XCTAssertEqual(model.selectedRow, ids[0], "stops at the top")
        // f: the folder chooser; ↑ ↓ choose, ↵ files the project there.
        let garden = "p-garden"
        while model.selectedRow != garden { XCTAssertTrue(model.handle(.down)) }
        XCTAssertNil(model.snapshot.projects.first { $0.id == garden }?.folder)
        XCTAssertTrue(model.handle(.text("f")))
        XCTAssertEqual(model.snapshot.folderPicker, garden)
        XCTAssertTrue(model.handle(.down))
        XCTAssertTrue(model.handle(.enter))
        XCTAssertNil(model.snapshot.folderPicker)
        XCTAssertEqual(model.snapshot.projects.first { $0.id == garden }?.folder, model.snapshot.folders.first?.id)
        // s: add a section to the selected project.
        XCTAssertTrue(model.handle(.text("s")))
        XCTAssertEqual(model.snapshot.sectionTarget, garden)
    }

    func test_projects_rKeyRenamesTheSelectedRow() {
        let model = management()
        model.openTab(.projects)
        model.handle(.down)
        let first = model.snapshot.projects[0]
        XCTAssertTrue(model.handle(.text("r")))
        XCTAssertEqual(model.snapshot.renamingProject, first.id)
        XCTAssertEqual(model.snapshot.input, first.name)
        XCTAssertNil(model.selectedRow, "the field takes over")
    }

    func test_rowKeysAreTextWhenNoRowIsSelected() {
        let model = management()
        model.openTab(.projects)
        for ch in ["r", "f", "s"] { XCTAssertFalse(model.handle(.text(ch)), ch) }
        XCTAssertNil(model.snapshot.renamingProject)
        XCTAssertNil(model.snapshot.folderPicker)
    }

    func test_folders_optionArrowsReorder_rRenames() {
        let model = management()
        model.openTab(.folders)
        model.handle(.down)
        XCTAssertEqual(model.selectedRow, "f-office")
        XCTAssertTrue(model.handle(.moveDown))
        XCTAssertEqual(model.snapshot.folders.map(\.id), ["f-life", "f-office"])
        XCTAssertEqual(model.selectedRow, "f-office", "the selection follows the row")
        XCTAssertTrue(model.handle(.moveUp))
        XCTAssertEqual(model.snapshot.folders.map(\.id), ["f-office", "f-life"])
        XCTAssertTrue(model.handle(.text("r")))
        XCTAssertEqual(model.snapshot.renamingFolder, "f-office")
    }

    func test_sections_optionArrowsReorderWithinAProject() {
        let model = management()
        model.openTab(.sections)
        while model.selectedRow != "s-ops" { XCTAssertTrue(model.handle(.down)) }
        XCTAssertTrue(model.handle(.moveDown))
        XCTAssertEqual(model.snapshot.sectionGroups.first { $0.project == "p-work" }?.sections.map(\.id), ["s-hiring", "s-ops"])
        XCTAssertEqual(model.selectedRow, "s-ops", "the selection follows the row")
    }

    func test_escapeClearsTheSelectionBeforeClosing() {
        let model = management()
        model.openTab(.projects)
        model.handle(.down)
        XCTAssertTrue(model.handle(.escape))
        XCTAssertNil(model.selectedRow)
        XCTAssertEqual(model.snapshot.mode, .projects, "the first esc only deselects")
        XCTAssertTrue(model.handle(.escape))
        XCTAssertEqual(model.snapshot.mode, .closed)
    }

    func test_tabs_areDisabledWhileRenaming() {
        let model = management()
        model.openTab(.folders)
        XCTAssertTrue(model.tabsEnabled)
        model.perform { $0.startRename(folder: "f-office") }
        XCTAssertFalse(model.tabsEnabled)
        XCTAssertTrue(model.handle(.nextTab), "the chord is swallowed")
        XCTAssertEqual(model.snapshot.mode, .folders)
        model.openTab(.people)
        XCTAssertEqual(model.snapshot.mode, .folders, "a click on a tab does nothing either")
        model.cancel()
        XCTAssertTrue(model.tabsEnabled)
        model.openTab(.people)
        XCTAssertEqual(model.snapshot.mode, .people)
    }

    func test_modalFooter_namesTabsAndHidesCreateWhenEmpty() {
        let model = management()
        model.openTab(.projects)
        var hints = ManagementModel.footerHints(model.snapshot, selectedRow: nil)
        XCTAssertTrue(hints.contains("⌃Tab next tab"))
        XCTAssertTrue(hints.contains("esc close"))
        XCTAssertFalse(hints.contains("↵ create"), "nothing typed, nothing to create")
        XCTAssertTrue(hints.contains("↑ ↓ rows"))
        model.setInput("Plans")
        hints = ManagementModel.footerHints(model.snapshot, selectedRow: nil)
        XCTAssertTrue(hints.contains("↵ create"))
        hints = ManagementModel.footerHints(model.snapshot, selectedRow: "p-work")
        for key in ["r rename", "f folder", "s add section", "esc back"] { XCTAssertTrue(hints.contains(key), key) }
        model.openTab(.folders)
        hints = ManagementModel.footerHints(model.snapshot, selectedRow: "f-office")
        XCTAssertTrue(hints.contains("⌥↑ ⌥↓ reorder"))
        XCTAssertFalse(hints.contains("f folder"))
        model.perform { $0.startRename(folder: "f-office") }
        hints = ManagementModel.footerHints(model.snapshot, selectedRow: nil)
        XCTAssertTrue(hints.contains("↵ rename"))
        XCTAssertTrue(hints.contains("esc cancel"))
        XCTAssertFalse(hints.contains("⌃Tab next tab"), "tabs are off while renaming")
    }

    func test_modalDismissButton_isCloseUnlessRenaming() {
        let model = management()
        model.openTab(.folders)
        XCTAssertEqual(ManagementModel.dismissLabel(model.snapshot), "Close")
        model.perform { $0.startRename(folder: "f-office") }
        XCTAssertEqual(ManagementModel.dismissLabel(model.snapshot), "Cancel")
    }

    func test_optionArrowsMapToMoveKeys() {
        XCTAssertEqual(ManagementKeyInput(key: .upArrow, characters: "", modifiers: .option), .moveUp)
        XCTAssertEqual(ManagementKeyInput(key: .downArrow, characters: "", modifiers: .option), .moveDown)
        XCTAssertEqual(ManagementKeyInput(key: .upArrow, characters: "", modifiers: []), .up)
        XCTAssertNil(ManagementKeyInput(key: .upArrow, characters: "", modifiers: .command))
    }

    // MARK: Shortcut sheet (L17)

    func test_sheet_focusAndWaitingAreSeparateGroups() {
        let scopes = ShortcutReference.groups.map(\.scope)
        XCTAssertTrue(scopes.contains("Focus"))
        XCTAssertTrue(scopes.contains("Waiting"))
        XCTAssertFalse(scopes.contains("Focus, Waiting"))
        XCTAssertEqual(ShortcutReference.groups(for: .focus).first?.scope, "Focus")
        XCTAssertEqual(ShortcutReference.groups(for: .waiting).first?.scope, "Waiting")
    }

    func test_sheet_listsEveryNewKey() {
        func rows(_ scope: String) -> [ShortcutRow] { ShortcutReference.groups.first { $0.scope == scope }?.rows ?? [] }
        XCTAssertTrue(rows("Triage").contains(ShortcutRow(keys: "e", action: "open details")))
        XCTAssertTrue(rows("Day").contains { $0.keys == "g" && $0.action == "jump to today" })
        XCTAssertTrue(rows("Waiting").contains { $0.keys == "⇧p" && $0.action == "chase in 1 week" })
        XCTAssertTrue(rows("Waiting").contains { $0.keys == "p" && $0.action == "chase +2 working days" })
        XCTAssertTrue(rows("Waiting").contains { $0.keys == "r" && $0.action == "resume" })
        XCTAssertTrue(rows("Focus").contains { $0.keys == "j / k" })
        XCTAssertTrue(rows("Focus").contains { $0.keys == "↵" && $0.action == "open details" })
        XCTAssertTrue(rows("Focus").contains { $0.keys == "d" && $0.action == "open day" })
        for keys in ["↑ / ↓", "r", "f", "s", "⌥↑ / ⌥↓"] {
            XCTAssertTrue(rows("Management").contains { $0.keys == keys }, keys)
        }
        XCTAssertTrue(rows("List").contains { $0.keys == "d" && $0.action == "delegate" })
    }

    func test_sheet_threeColumnsFitAt1040() {
        let panel = ShortcutSheet.panelSize(window: CGSize(width: 1040, height: 720))
        XCTAssertGreaterThanOrEqual(ShortcutSheet.columnCount(forPanelWidth: panel.width), 3)
        // At the window minimum it reflows to fewer columns, never below one.
        let small = ShortcutSheet.panelSize(window: CGSize(width: 760, height: 560))
        XCTAssertGreaterThanOrEqual(ShortcutSheet.columnCount(forPanelWidth: small.width), 1)
        XCTAssertLessThan(ShortcutSheet.columnCount(forPanelWidth: small.width), 4)
    }

    func test_sheet_columnsAreBalancedAndKeepEveryGroup() {
        let groups = ShortcutReference.groups(for: .day)
        let columns = ShortcutSheet.columns(groups, count: 3)
        XCTAssertEqual(columns.count, 3)
        XCTAssertEqual(columns.flatMap { $0 }.map(\.scope).sorted(), groups.map(\.scope).sorted())
        XCTAssertEqual(columns[0].first?.scope, "Day", "the current screen leads the first column")
        let heights = columns.map { $0.reduce(0) { $0 + $1.rows.count + 2 } }
        XCTAssertLessThanOrEqual((heights.max() ?? 0) - (heights.min() ?? 0), 14, "no big gaps: \(heights)")
    }
}

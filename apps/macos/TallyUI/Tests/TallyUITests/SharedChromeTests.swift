import SwiftUI
import XCTest
@testable import TallyUI

/// Task 4: the tally gauge, the Now strip in the header, keycaps, ribbon selection and the sidebar.
@MainActor
final class SharedChromeTests: XCTestCase {
    // MARK: Gauge

    func testTheGaugeCountIsCentredOnItsDigitsNotItsTextBox() {
        TallyFonts.register()
        let font = NSFont(name: PaperInk.serif, size: 40)!
        let shift = TallyGauge.digitCentring(size: 40)
        XCTAssertGreaterThan(shift, 2, "Newsreader's deep descender leaves the digits high")
        // After the shift the digits' middle sits where the box's middle was.
        let boxCentre = (font.ascender + font.descender) / 2
        XCTAssertEqual(font.capHeight / 2 - shift, boxCentre, accuracy: 0.01)
        XCTAssertLessThan(TallyGauge.digitCentring(size: 15), shift, "it scales with the size")
    }

    func testGaugeStrokesFollowTheCap() {
        func s(_ started: UInt32, _ cap: UInt8) -> [Int]? {
            TallyGauge.strokes(started: started, cap: cap).map { [$0.filled, $0.empty, $0.over] }
        }
        XCTAssertEqual(s(2, 3), [2, 1, 0])
        XCTAssertEqual(s(4, 3), [3, 0, 1])
        XCTAssertEqual(s(3, 3), [3, 0, 0])
        XCTAssertEqual(s(0, 1), [0, 1, 0])
        XCTAssertNil(s(5, 12), "above a cap of 8 only the count shows")
        XCTAssertEqual(s(8, 8), [8, 0, 0], "a cap of 8 still draws strokes")
        XCTAssertNil(s(1, 9))
    }

    func testGaugeAccessibilityText() {
        XCTAssertEqual(TallyGauge.accessibilityText(started: 4, cap: 3), "4 started, limit 3, 1 over")
        XCTAssertEqual(TallyGauge.accessibilityText(started: 2, cap: 3), "2 started, limit 3")
        XCTAssertEqual(TallyGauge.accessibilityText(started: 3, cap: 3), "3 started, limit 3")
        XCTAssertEqual(TallyGauge.accessibilityText(started: 5, cap: 12), "5 started, limit 12")
    }

    func testGaugeKeepsTheCapControlsOnlyWhenAdjustable() {
        XCTAssertTrue(TallyGauge(started: 1, cap: 3, style: .compact, adjust: { _ in }).isAdjustable)
        XCTAssertFalse(TallyGauge(started: 1, cap: 3, style: .strip, adjust: nil).isAdjustable)
    }

    func testGaugeRendersInBothStyles() {
        for style in [TallyGauge.Style.strip, .compact] {
            for (started, cap) in [(2, 3), (4, 3), (5, 12)] as [(UInt32, UInt8)] {
                let host = NSHostingView(rootView: TallyGauge(started: started, cap: cap, style: style, adjust: nil))
                host.frame = NSRect(x: 0, y: 0, width: 300, height: 80)
                host.layoutSubtreeIfNeeded()
                XCTAssertGreaterThan(host.fittingSize.width, 20)
                XCTAssertGreaterThanOrEqual(host.fittingSize.height, 15)
            }
        }
    }

    // MARK: Header with a strip

    func testHeaderWithAStripDropsTheWipText() {
        let wip = TaskList.Wip(started: 2, cap: 3)
        let plain = ScreenHeader(title: "Today", wip: wip)
        XCTAssertTrue(plain.texts.contains("2 started · limit 3"))
        let header = ScreenHeader(title: "Today", wip: wip).nowStrip(NowStrip.canned(.current))
        XCTAssertFalse(header.texts.contains("2 started · limit 3"), "the gauge in the strip carries the count")
        XCTAssertTrue(header.texts.contains("Deep work · until 11:00 · 47 min left"))
        XCTAssertEqual(header.texts.first, "Today")
        XCTAssertFalse(header.hasMetaWipSeparator)
    }

    func testHeaderWithAStripRendersTallerThanWithout() {
        func height(_ strip: NowStrip?) -> CGFloat {
            let host = NSHostingView(rootView: ScreenHeader(title: "Today", meta: "5 open",
                                                            wip: TaskList.Wip(started: 2, cap: 3)).nowStrip(strip))
            host.frame = NSRect(x: 0, y: 0, width: 900, height: 200)
            host.layoutSubtreeIfNeeded()
            return host.fittingSize.height
        }
        XCTAssertGreaterThanOrEqual(height(NowStrip.canned(.current)) - height(nil), NowStripView.minHeight)
    }

    func testStripViewDrawsEveryState() {
        for kind in NowStrip.Canned.allCases {
            let host = NSHostingView(rootView: NowStripView(strip: NowStrip.canned(kind), adjust: nil))
            host.frame = NSRect(x: 0, y: 0, width: 900, height: 120)
            host.layoutSubtreeIfNeeded()
            XCTAssertGreaterThanOrEqual(host.fittingSize.height, NowStripView.minHeight, "\(kind)")
        }
    }

    func testPillStylePerState() {
        XCTAssertEqual(NowStripView.pillStyle(for: NowStrip.canned(.current)), .filled)
        XCTAssertEqual(NowStripView.pillStyle(for: NowStrip.canned(.between)), .outlined)
        XCTAssertNil(NowStripView.pillStyle(for: NowStrip.canned(.done)))
        XCTAssertNil(NowStripView.pillStyle(for: NowStrip.canned(.none)))
    }

    func testCannedStripsAreBuiltFromTheCatalogue() {
        // In English the localised build reproduces Rust's copy exactly.
        let current = NowStrip.canned(.current)
        XCTAssertEqual(current.lineOne, "Deep work · until 11:00 · 47 min left")
        XCTAssertEqual(current.lineTwo, "Then Reactive at 11:00 · Deep at 13:00 · Admin at 15:00")
        XCTAssertEqual(current.railTitle, "Day plan · 5 Dec")
        XCTAssertEqual(current.blocks[0].timeLabel, "09:00–11:00 Deep")
        XCTAssertEqual(current.blocks[0].detailLabel, "Committed · now")
        XCTAssertEqual(current.blocks.map(\.initial), ["D", "R", "D", "A"])
        XCTAssertEqual(NowStrip.canned(.between).lineOne, "Deep work · at 13:00 · in 25 min")
    }

    func testCannedStripsFollowTheInterfaceLanguage() {
        let saved = Localization.translator
        let savedTag = Localization.languageTag
        defer { Localization.translator = saved; Localization.languageTag = savedTag }
        Localization.languageTag = { "pt-BR" }
        Localization.translator = { ["NOW": "AGORA", "Deep work": "Trabalho profundo", "Deep": "Foco profundo"][$0] ?? $0 }
        let current = NowStrip.canned(.current)
        XCTAssertEqual(current.pill, "AGORA")
        XCTAssertTrue(current.lineOne.hasPrefix("Trabalho profundo"))
        XCTAssertEqual(current.blocks[0].timeLabel, "09:00–11:00 Foco profundo")
        XCTAssertEqual(current.blocks[0].initial, "F")
    }

    // MARK: Keycaps

    func testEveryFooterKeyRendersInsideAKeycap() {
        XCTAssertEqual(FooterKeycap.radius, 5)
        XCTAssertEqual(FooterKeycap.horizontalPadding, 6)
        XCTAssertEqual(FooterKeycap.lineWidth, 1)
        let hints = FooterHints.list(selected: TaskList.Row(id: "r", title: "t", titleSpans: [], meta: "", priority: "P2",
                                                            started: false, snoozedLabel: ""))
            + FooterHints.focus(hasProject: true, pickerOpen: false)
        for hint in hints where !hint.keyPart.isEmpty {
            XCTAssertEqual(FooterHintLabel(hint: hint).keycapText, hint.keyPart, hint.text)
        }
        XCTAssertNil(FooterHintLabel(hint: FooterHint("type filter")).keycapText, "all words: no keycap")
    }

    func testTranslatedNamedKeysStillGetAKeycap() {
        let saved = Localization.translator
        defer { Localization.translator = saved }
        Localization.translator = { ["space": "espaço", "space start": "espaço iniciar"][$0] ?? $0 }
        let hint = FooterHint(L("space start"))
        XCTAssertEqual(hint.text, "espaço iniciar")
        XCTAssertEqual(hint.keyPart, "espaço")
        XCTAssertEqual(hint.verbPart, "iniciar")
        XCTAssertEqual(FooterHintLabel(hint: hint).keycapText, "espaço")
    }

    func testAKeycapIsWiderThanItsBareGlyph() {
        func width<V: View>(_ view: V) -> CGFloat {
            let host = NSHostingView(rootView: view)
            host.frame = NSRect(x: 0, y: 0, width: 300, height: 40)
            host.layoutSubtreeIfNeeded()
            return host.fittingSize.width
        }
        let bare = width(Text(verbatim: "x").font(TallyType.sans(11, weight: .semibold)).fixedSize())
        XCTAssertGreaterThanOrEqual(width(FooterKeycap(text: "x", color: PaperInk.text)) - bare, 12 - 0.5)
    }

    // MARK: Sidebar

    func testSidebarLateLabelReadsNLate() {
        let item = SidebarItem(kind: .project("p"), label: "Launch", count: 9, overdue: 3)
        XCTAssertEqual(SidebarRowText.overdue(item), "3 late")
        XCTAssertEqual(SidebarRowText.lateLabel(item), "3 late")
        let none = SidebarItem(kind: .project("q"), label: "Quiet", count: 1)
        XCTAssertNil(SidebarRowText.lateLabel(none))
    }

    func testSidebarLateLabelFollowsThePluralRuleAndHasACompactForm() {
        let saved = Localization.pluralizer
        defer { Localization.pluralizer = saved }
        // Portuguese: one is singular, "1 atrasada", and the catalogue's plural is "atrasadas".
        Localization.pluralizer = { count, one, other in
            count <= 1 ? "\(count) atrasada" : "\(count) atrasadas"
        }
        let one = SidebarItem(kind: .project("p"), label: "Launch", count: 9, overdue: 1)
        let three = SidebarItem(kind: .project("p"), label: "Launch", count: 9, overdue: 3)
        XCTAssertEqual(SidebarRowText.lateLabel(one), "1 atrasada")
        XCTAssertEqual(SidebarRowText.lateLabel(three), "3 atrasadas")
        // The tight-row form leads with a clock icon so overdue is not colour alone; the words stay in the label and tooltip.
        XCTAssertEqual(SidebarRowText.lateCompact(three), "3")
        XCTAssertNotNil(TablerIcons.slug(SidebarRowText.lateIcon).flatMap(TablerIcons.image), "the clock icon exists")
        XCTAssertNil(SidebarRowText.lateCompact(SidebarItem(kind: .project("q"), label: "Quiet", count: 1)))
        XCTAssertTrue(SidebarRowText.tooltip(three).contains("3 atrasadas"))
    }

    func testAFixedRowKeepsItsChaseWordsInTheLabelAndTooltip() {
        let waiting = SidebarItem(kind: .waiting, label: "Waiting", count: 0, due: 2)
        XCTAssertEqual(SidebarRowText.fixedLabel(waiting), "Waiting, 2 to chase")
        XCTAssertEqual(SidebarRowText.tooltip(waiting, digit: "⌘4"), "Waiting, 2 to chase  ⌘4")
        XCTAssertEqual(SidebarRowText.chaseCompact(waiting), "↻2")
        XCTAssertNil(SidebarRowText.chaseCompact(SidebarItem(kind: .inbox, label: "Inbox", count: 3)))
        XCTAssertEqual(SidebarRowText.fixedLabel(SidebarItem(kind: .inbox, label: "Inbox", count: 3)), "Inbox")
    }

    // MARK: Ribbon

    func testRibbonMetrics() {
        XCTAssertEqual(RibbonSelection.radius, 10)
        XCTAssertEqual(RibbonSelection.ribbonWidth, 3)
    }
}

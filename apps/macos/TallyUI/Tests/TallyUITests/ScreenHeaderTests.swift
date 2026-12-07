import SwiftUI
import XCTest
@testable import TallyUI

@MainActor
final class ScreenHeaderTests: XCTestCase {
    func test_screenHeader_hasNoEyebrow_andShowsWip() {
        let header = ScreenHeader(title: "Day", side: "Saturday 5 December", wip: TaskList.Wip(started: 2, cap: 3))
        let fields = Set(Mirror(reflecting: header).children.compactMap(\.label))
        XCTAssertEqual(fields, ["titleText", "side", "meta", "metaLink", "wip", "nowStrip", "onAdjustWip", "titleView", "accessory"],
                       "the header's whole content is title, side, meta (with an optional link), wip, an optional Now strip and an accessory: no eyebrow")
        XCTAssertEqual(header.texts, ["Day", "Saturday 5 December", "2 started · limit 3"],
                       "the title comes first and nothing is drawn above it")
        XCTAssertEqual(header.side, "Saturday 5 December")
        XCTAssertEqual(header.wip, TaskList.Wip(started: 2, cap: 3))
        XCTAssertEqual(WipStatus.text(TaskList.Wip(started: 2, cap: 3)), "2 started · limit 3")
    }

    func testWipIsDrawnDangerOnlyAboveTheLimit() {
        XCTAssertEqual(WipStatus.emphasis(TaskList.Wip(started: 2, cap: 3)), .muted)
        XCTAssertEqual(WipStatus.emphasis(TaskList.Wip(started: 3, cap: 3)), .neutral)
        XCTAssertEqual(WipStatus.emphasis(TaskList.Wip(started: 4, cap: 3)), .danger)
    }

    func testTheHeaderRendersWithEveryPart() {
        let host = NSHostingView(rootView: ScreenHeader(title: "Triage", side: "side", meta: "3 remaining",
                                                        wip: TaskList.Wip(started: 1, cap: 3)))
        host.frame = NSRect(x: 0, y: 0, width: 800, height: 80)
        host.layoutSubtreeIfNeeded()
        XCTAssertGreaterThan(host.fittingSize.height, 38, "the serif title sets the height")
    }

    // MARK: Ring

    /// A colour's sRGB components in both appearances (dynamic colours are not Equatable by value).
    private func resolved(_ color: Color?) -> [CGFloat] {
        guard let color else { return [] }
        return [NSAppearance.Name.aqua, .darkAqua].flatMap { name -> [CGFloat] in
            var parts: [CGFloat] = []
            NSAppearance(named: name)?.performAsCurrentDrawingAppearance {
                let ns = NSColor(color).usingColorSpace(.sRGB) ?? .clear
                parts = [ns.redComponent, ns.greenComponent, ns.blueComponent, ns.alphaComponent]
            }
            return parts
        }
    }

    private func assertSame(_ a: Color?, _ b: Color?, _ message: String = "", line: UInt = #line) {
        XCTAssertEqual(resolved(a), resolved(b), message, line: line)
    }

    func testRingKeepsTheListMeaningsForPriorityStartedAndSnoozed() {
        let p1 = TaskRingLook(priority: 1, started: false, snoozed: false, selected: false)
        assertSame(p1.tint, PaperInk.priority(1))
        assertSame(p1.stroke, PaperInk.priority(1))
        XCTAssertNil(p1.halfFill)
        XCTAssertEqual(p1.lineWidth, 1.5, "P1 is the double ring: 1.5 pt outer")
        XCTAssertTrue(p1.innerRing)

        let p4 = TaskRingLook(priority: 4, started: false, snoozed: false, selected: false)
        assertSame(p4.tint, PaperInk.priority(4))
        let p4Selected = TaskRingLook(priority: 4, started: false, snoozed: false, selected: true)
        assertSame(p4Selected.tint, PaperInk.accent, "a selected P4 ring takes the accent")

        let started = TaskRingLook(priority: 2, started: true, snoozed: false, selected: false)
        assertSame(started.halfFill, PaperInk.priority(2))
        XCTAssertEqual(started.lineWidth, 2, "started keeps its level's shape")
        let startedP4 = TaskRingLook(priority: 4, started: true, snoozed: false, selected: false)
        assertSame(startedP4.stroke, PaperInk.accent)
        assertSame(startedP4.halfFill, PaperInk.accent)

        let snoozed = TaskRingLook(priority: 3, started: false, snoozed: true, selected: false)
        XCTAssertEqual(snoozed.opacity, 0.45)
        XCTAssertEqual(snoozed.dash, [2.5, 2.5])
    }

    func testHoverAndCompletingRestoreTheAccentLook() {
        let look = TaskRingLook(priority: 1, started: true, snoozed: true, selected: false, highlighted: true)
        assertSame(look.fill, PaperInk.accent)
        assertSame(look.stroke, PaperInk.accent)
        XCTAssertEqual(look.opacity, 1)
        XCTAssertNil(look.dash)
        XCTAssertNil(look.halfFill)
        XCTAssertEqual(look.lineWidth, 1.5, "P1 keeps its outer stroke while highlighted")
    }

    func testRibbonOnlyOnASelectedRow() {
        assertSame(TaskRingLook.ribbon(selected: true), PaperInk.accent)
        XCTAssertNil(TaskRingLook.ribbon(selected: false))
    }
}

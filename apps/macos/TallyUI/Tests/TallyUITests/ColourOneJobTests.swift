import AppKit
import SwiftUI
import XCTest
@testable import TallyUI

/// Round 2, task 3: colour has one job. Priority, kind, proposed and the WIP
/// limit each carry a cue that is not colour alone, and red means danger only.
@MainActor
final class ColourOneJobTests: XCTestCase {
    private func rgb(_ color: Color, dark: Bool) -> [Double] {
        var out: [Double] = []
        NSAppearance(named: dark ? .darkAqua : .aqua)!.performAsCurrentDrawingAppearance {
            let c = NSColor(color).usingColorSpace(.sRGB)!
            out = [c.redComponent, c.greenComponent, c.blueComponent].map { Double($0) * 255 }
        }
        return out
    }

    private func hue(_ hex: String) -> (hue: Double, saturation: Double) {
        let v = UInt32(hex.dropFirst(), radix: 16)!
        let c = NSColor(hex: v).usingColorSpace(.sRGB)!
        var h: CGFloat = 0, s: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        c.getHue(&h, saturation: &s, brightness: &b, alpha: &a)
        return (Double(h) * 360, Double(s))
    }

    // L8: shape, not 0.5 pt of weight. P1 is a double ring; P2 heavy, P3 normal, P4 thin.
    func testPriorityLevelsDifferByRingShape() {
        let looks = (1...4).map { TaskRingLook(priority: $0, started: false, snoozed: false, selected: false) }
        XCTAssertEqual(looks.map(\.innerRing), [true, false, false, false], "only P1 has the inner ring")
        let single = looks.dropFirst().map(\.lineWidth)
        XCTAssertEqual(single, [2, 1.25, 0.75], "P2 heavy, P3 normal, P4 thin")
        XCTAssertGreaterThanOrEqual(zip(single, single.dropFirst()).map { $0 - $1 }.min()!, 0.5)
        XCTAssertEqual(Set(looks.map { "\($0.lineWidth)-\($0.innerRing)" }).count, 4, "four distinct shapes")
        for level in 1...4 {
            let plain = TaskRingLook(priority: level, started: false, snoozed: false, selected: false)
            let started = TaskRingLook(priority: level, started: true, snoozed: false, selected: false)
            let snoozed = TaskRingLook(priority: level, started: false, snoozed: true, selected: false)
            XCTAssertEqual(started.lineWidth, plain.lineWidth, "started is the half fill, not a shape change")
            XCTAssertEqual(started.innerRing, plain.innerRing)
            XCTAssertNotNil(started.halfFill)
            XCTAssertNil(started.dash)
            XCTAssertNotNil(snoozed.dash)
            XCTAssertNil(snoozed.halfFill)
        }
        XCTAssertFalse(TaskRingLook(priority: 1, started: false, snoozed: false, selected: false, highlighted: true).innerRing)
        XCTAssertEqual(TaskRingLook.accessibilityName(priority: 2), "P2")
        XCTAssertEqual(TaskRingLook.accessibilityName(priority: 9), "P4")
    }

    // Review: the pickers compare against the displayed colour, not the stored one.
    func testRetiredColoursShowTheirDisplayedSwatchAsCurrent() {
        let shown = ManagementPalette.displayHex("#A9483A")
        XCTAssertTrue(ManagementPalette.isCurrent(stored: "#A9483A", swatch: shown))
        XCTAssertTrue(ManagementPalette.isCurrent(stored: "#a9483a", swatch: shown))
        XCTAssertFalse(ManagementPalette.isCurrent(stored: "#A9483A", swatch: "#6F8F72"))
        XCTAssertTrue(ManagementPalette.isCurrent(stored: "#6F8F72", swatch: "#6F8F72"))
        XCTAssertFalse(ManagementPalette.isCurrent(stored: nil, swatch: "#6F8F72"))
    }

    // Review: the Now cue has its own strip, so it never covers a row.
    func testNowCueHasItsOwnStrip() {
        XCTAssertGreaterThanOrEqual(DayNowCue.stripHeight, 26)
    }

    // PL-03: the word is once per block (a header chip), rows use an italic title.
    func testProposedCueIsOncePerBlockPlusAnItalicRow() {
        let proposed = DayItemRow(taskId: "a", title: "Draft", minutes: 30, proposed: true)
        let planned = DayItemRow(taskId: "b", title: "Draft", minutes: 30, proposed: false)
        let withProposals = DayBlockRow(id: "x", startMin: 540, endMin: 600, label: "09:00", kind: .deep,
                                        usedMin: 60, capacityMin: 60, items: [planned, proposed])
        let without = DayBlockRow(id: "y", startMin: 540, endMin: 600, label: "09:00", kind: .deep,
                                  usedMin: 30, capacityMin: 60, items: [planned])
        XCTAssertEqual(DayBlockCard.proposedChip(withProposals, selected: true), "proposed · ↵ accept")
        XCTAssertEqual(DayBlockCard.proposedChip(withProposals, selected: false), "proposed")
        XCTAssertNil(DayBlockCard.proposedChip(without, selected: true))
        XCTAssertTrue(DayItemRowView.titleIsItalic(proposed))
        XCTAssertFalse(DayItemRowView.titleIsItalic(planned))
    }

    // PL-17
    func testNowCueSaysWhichWayTheRunningBlockIs() {
        let viewport: CGFloat = 400
        XCTAssertNil(DayNowCue.direction(frame: CGRect(x: 0, y: 100, width: 100, height: 120), viewport: viewport))
        XCTAssertNil(DayNowCue.direction(frame: CGRect(x: 0, y: 350, width: 100, height: 120), viewport: viewport), "partly visible")
        XCTAssertEqual(DayNowCue.direction(frame: CGRect(x: 0, y: -300, width: 100, height: 120), viewport: viewport), .up)
        XCTAssertEqual(DayNowCue.direction(frame: CGRect(x: 0, y: 500, width: 100, height: 120), viewport: viewport), .down)
        XCTAssertNil(DayNowCue.direction(frame: nil, viewport: viewport))
        XCTAssertEqual(DayNowCue.label(.up), "↑ Now")
        XCTAssertEqual(DayNowCue.label(.down), "↓ Now")
    }

    // PL-22
    func testOverdueHardDeadlinesRaiseInTheLane() {
        let late = DayItemRow(taskId: "a", title: "x", minutes: 10, proposed: true, hardDeadline: true, overdue: true)
        let soon = DayItemRow(taskId: "b", title: "x", minutes: 10, proposed: true, hardDeadline: true)
        XCTAssertEqual(DayExplanation.ink(late), PaperInk.danger)
        XCTAssertEqual(DayExplanation.ink(soon), PaperInk.muted)
    }

    // PL-04. Controller ruling: the user approved earth-tone kind colours on 2026-12-07,
    // and the spec's binding reactive and P2 values sit close together, so the RGB
    // distance floor is 25, not 45 (closest pair: reactive vs P2 light, 28.9). Ring shape
    // (priority) and the D/R/A initial (kind) are the non-colour cues.
    func testKindStripesAreNotPriorityColours() {
        let kinds: [CalendarBlockKind] = [.deep, .reactive, .admin]
        for dark in [false, true] {
            for kind in kinds {
                let k = rgb(CalendarChrome.kindColor(kind), dark: dark)
                for level in 1...4 {
                    let p = rgb(PaperInk.priority(level), dark: dark)
                    let dist = (0..<3).map { (k[$0] - p[$0]) * (k[$0] - p[$0]) }.reduce(0, +).squareRoot()
                    XCTAssertGreaterThanOrEqual(dist, 25, "\(kind) vs P\(level) \(dark ? "dark" : "light")")
                }
            }
            XCTAssertEqual(Set(kinds.map { rgb(CalendarChrome.kindColor($0), dark: dark) }).count, 3)
        }
    }

    // L6
    func testProjectPaletteHasNoDangerAdjacentHue() {
        // Derived from the live token, so a palette change cannot leave this stale.
        let dangerHues = [false, true].map { dark -> Double in
            let c = rgb(PaperInk.danger, dark: dark).map { CGFloat($0 / 255) }
            var h: CGFloat = 0, s: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
            NSColor(srgbRed: c[0], green: c[1], blue: c[2], alpha: 1).getHue(&h, saturation: &s, brightness: &b, alpha: &a)
            return Double(h) * 360
        }
        for hex in ManagementPalette.projectColours {
            let (h, s) = hue(hex)
            guard s > 0.15 else { continue }
            for d in dangerHues {
                let delta = min(abs(h - d), 360 - abs(h - d))
                XCTAssertGreaterThanOrEqual(delta, 25, "\(hex) hue \(h) is next to danger \(d)")
            }
        }
        XCTAssertEqual(Set(ManagementPalette.projectColours).count, ManagementPalette.projectColours.count)
    }

    func testStoredRedProjectColoursAreRemappedAtDisplayTime() {
        for old in ["#A9483A", "#a9483a", "#B4552C", "#B4832F"] {
            let shown = ManagementPalette.displayHex(old)
            XCTAssertTrue(ManagementPalette.projectColours.contains(shown), "\(old) -> \(shown)")
        }
        XCTAssertEqual(ManagementPalette.displayHex("#6F8F72"), "#6F8F72")
        XCTAssertEqual(ManagementPalette.displayHex("#123456"), "#123456", "unknown colours pass through")
    }

    // L13, PL-11, T-05
    func testWipWordsTheLimitAndOnlyGoesDangerAboveIt() {
        XCTAssertEqual(WipStatus.text(TaskList.Wip(started: 2, cap: 3)), "2 started · limit 3")
        XCTAssertEqual(WipStatus.emphasis(TaskList.Wip(started: 2, cap: 3)), .muted)
        XCTAssertEqual(WipStatus.emphasis(TaskList.Wip(started: 3, cap: 3)), .neutral, "at the limit is not an error")
        XCTAssertEqual(WipStatus.emphasis(TaskList.Wip(started: 4, cap: 3)), .danger)
        XCTAssertTrue(WipStatus.help(adjustable: false).contains("limit"))
        XCTAssertTrue(WipStatus.help(adjustable: true).contains("Right-click"))
    }

    // L5
    func testDueChaseIsNotDrawnInTheDangerColour() {
        XCTAssertNotEqual(NSColor(SidebarRowText.dueInk), NSColor(PaperInk.danger))
    }

    // L16
    func testSelectedMetaUsesTheStrongerAlpha() {
        XCTAssertEqual(TaskRowCell.selectedMetaAlpha, 0.8)
    }

    // PL-22
    func testLaneTitlesWrapToTwoLines() {
        XCTAssertEqual(DayUnplannedRow.titleLines, 2)
    }
}

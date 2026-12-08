import AppKit
import SwiftUI
import XCTest
@testable import TallyUI

/// The contrast table (spec goal 5): text pairs at 4.5:1 or more, indicator
/// pairs at 3:1 or more, in light and dark. `ratios()` prints the table.
final class PaperInkContrastTests: XCTestCase {
    private struct RGB { var r, g, b: Double }

    private func resolve(_ color: Color, dark: Bool) -> RGB {
        var out = RGB(r: 0, g: 0, b: 0)
        let appearance = NSAppearance(named: dark ? .darkAqua : .aqua)!
        appearance.performAsCurrentDrawingAppearance {
            let c = NSColor(color).usingColorSpace(.sRGB)!
            out = RGB(r: Double(c.redComponent), g: Double(c.greenComponent), b: Double(c.blueComponent))
        }
        return out
    }

    private func luminance(_ c: RGB) -> Double {
        func lin(_ v: Double) -> Double { v <= 0.03928 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4) }
        return 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
    }

    private func ratio(_ a: RGB, _ b: RGB) -> Double {
        let (x, y) = (luminance(a), luminance(b))
        return (max(x, y) + 0.05) / (min(x, y) + 0.05)
    }

    private func blend(_ fg: RGB, _ bg: RGB, _ alpha: Double) -> RGB {
        RGB(r: fg.r * alpha + bg.r * (1 - alpha), g: fg.g * alpha + bg.g * (1 - alpha), b: fg.b * alpha + bg.b * (1 - alpha))
    }

    private typealias P = PaperInk
    private var text: [(String, Color, Color)] {
        [
            ("muted/selected", P.muted, P.selected), ("muted/hover", P.muted, P.hover),
            ("muted/panel", P.muted, P.panel), ("muted/background", P.muted, P.background),
            ("muted/surface", P.muted, P.surface),
            ("date placeholder/surface", DetailsMetrics.placeholderInk, P.surface),
            ("date placeholder/selected", DetailsMetrics.placeholderInk, P.selected),
            ("danger/selected", P.danger, P.selected), ("danger/panel", P.danger, P.panel),
            ("danger/background (footer)", P.danger, P.background), ("danger/surface", P.danger, P.surface),
            ("danger/dangerBackground", P.danger, P.dangerBackground),
            ("link/surface", P.link, P.surface), ("link/selected", P.link, P.selected),
            ("link/background (Focus numeral)", P.link, P.background), ("link/hover", P.link, P.hover),
            ("danger/hover", P.danger, P.hover),
            ("muted/selectedBlock (dark selected block)", P.muted, P.selectedBlock),
            ("text/selectedBlock", P.text, P.selectedBlock),
            ("disabled Create/fill", ManagementPrimaryButtonStyle.disabledInk, ManagementPrimaryButtonStyle.disabledFill),
            ("WIP at limit (text)/background", P.text, P.background),
            ("due chase/surface", SidebarRowText.dueInk, P.surface), ("due chase/panel", SidebarRowText.dueInk, P.panel),
        ]
    }
    private var indicators: [(String, Color, Color)] {
        var rows: [(String, Color, Color)] = [
            ("accent/selected", P.accent, P.selected), ("accent/background", P.accent, P.background),
            ("accent/panel", P.accent, P.panel), ("accent/surface", P.accent, P.surface),
            ("P4 ring/background", P.priority(4), P.background), ("P4 ring/surface", P.priority(4), P.surface),
            ("P4 ring/selected", P.priority(4), P.selected), ("P4 ring/panel", P.priority(4), P.panel),
            ("accent/hover", P.accent, P.hover),
            ("confirming row outline (danger)/surface", P.danger, P.surface),
            ("confirming row outline (danger)/selected", P.danger, P.selected),
            ("P4 ring/hover", P.priority(4), P.hover),
            ("faint/background", P.faint, P.background), ("faint/surface", P.faint, P.surface),
        ]
        for kind in [CalendarBlockKind.deep, .reactive, .admin] {
            for (name, bg) in [("background", P.background), ("panel", P.panel), ("selected", P.selected),
                               ("surface", P.surface), ("hover", P.hover), ("selectedBlock", P.selectedBlock)] {
                rows.append(("\(kind) stripe/\(name)", CalendarChrome.kindColor(kind), bg))
            }
        }
        rows.append(("accent/selectedBlock", P.accent, P.selectedBlock))
        for hex in ManagementPalette.projectColours {
            rows.append(("project colour \(hex)/surface", ManagementPalette.color(forHex: hex)!, P.surface))
        }
        for level in 1...3 {
            for (name, bg) in [("background", P.background), ("panel", P.panel), ("selected", P.selected), ("surface", P.surface)] {
                rows.append(("P\(level) ring/\(name)", P.priority(level), bg))
            }
        }
        return rows
    }

    func testTextPairsReachFourPointFive() {
        for dark in [false, true] {
            for (name, fg, bg) in text {
                let r = ratio(resolve(fg, dark: dark), resolve(bg, dark: dark))
                print(String(format: "CONTRAST %@ %@ %.2f", dark ? "dark " : "light", name, r))
                XCTAssertGreaterThanOrEqual(r, 4.5, "\(name) \(dark ? "dark" : "light") \(r)")
            }
            let sel = resolve(P.selected, dark: dark)
            let st = blend(resolve(P.selectedText, dark: dark), sel, Double(TaskRowCell.selectedMetaAlpha))
            let r = ratio(st, sel)
            print(String(format: "CONTRAST %@ selectedText@selectedMetaAlpha/selected %.2f", dark ? "dark " : "light", r))
            XCTAssertGreaterThanOrEqual(r, 4.5, "selected meta \(dark ? "dark" : "light")")
        }
    }

    func testIndicatorPairsReachThree() {
        for dark in [false, true] {
            for (name, fg, bg) in indicators {
                let r = ratio(resolve(fg, dark: dark), resolve(bg, dark: dark))
                print(String(format: "CONTRAST %@ %@ %.2f", dark ? "dark " : "light", name, r))
                XCTAssertGreaterThanOrEqual(r, 3, "\(name) \(dark ? "dark" : "light") \(r)")
            }
        }
    }

    /// Calendar event rows sit on cards (plain, selected, running) and, between
    /// cards and in the all-day line, on the page. Every ink they use is text.
    /// The calendar's dot is decoration (its name carries the meaning), so it is exempt.
    func testEventRowTextMeetsContrast() {
        let grounds: [(String, Color)] = [("surface", P.surface), ("selected", P.selected),
                                          ("selectedBlock", P.selectedBlock), ("background", P.background),
                                          ("hover", P.hover)]
        for dark in [false, true] {
            for (ink, fg) in DayEventLook.textInks {
                for (ground, bg) in grounds {
                    let r = ratio(resolve(fg, dark: dark), resolve(bg, dark: dark))
                    print(String(format: "CONTRAST %@ event %@/%@ %.2f", dark ? "dark " : "light", ink, ground, r))
                    XCTAssertGreaterThanOrEqual(r, 4.5, "event \(ink)/\(ground) \(dark ? "dark" : "light") \(r)")
                }
            }
        }
    }

    /// The Calendar settings pane: the account header and New tag sit on the cards
    /// (`surface`), the footnote and the request/denied explanations on the page
    /// (`background`). Every one is text, so each ink clears 4.5:1 on both.
    func testCalendarSettingsTextMeetsContrast() {
        for dark in [false, true] {
            for (ink, fg) in CalendarSettingsLook.textInks {
                for (ground, bg) in [("surface", P.surface), ("background", P.background)] {
                    let r = ratio(resolve(fg, dark: dark), resolve(bg, dark: dark))
                    print(String(format: "CONTRAST %@ settings %@/%@ %.2f", dark ? "dark " : "light", ink, ground, r))
                    XCTAssertGreaterThanOrEqual(r, 4.5, "settings \(ink)/\(ground) \(dark ? "dark" : "light") \(r)")
                }
            }
        }
    }

    /// PL-17: the selected Day block reads against a card, in dark as well as light.
    func testSelectedBlockSeparatesFromTheCardInBothAppearances() {
        for dark in [false, true] {
            let r = ratio(resolve(P.selectedBlock, dark: dark), resolve(P.surface, dark: dark))
            print(String(format: "CONTRAST %@ selectedBlock/surface %.2f", dark ? "dark " : "light", r))
            XCTAssertGreaterThanOrEqual(r, dark ? 1.15 : 1.1, "selectedBlock vs surface \(dark ? "dark" : "light")")
        }
    }

    func testAlreadyMeasuredPairsStayPassing() {
        let measured: [(String, Color, Color, Double, Double)] = [
            ("muted/panel (sort toggle)", P.muted, P.panel, 5.20, 6.06),
            ("accent/surface (week-strip bar)", P.accent, P.surface, 4.06, 5.81),
        ]
        for (name, fg, bg, light, dark) in measured {
            XCTAssertGreaterThanOrEqual(ratio(resolve(fg, dark: false), resolve(bg, dark: false)), light - 0.01, name)
            XCTAssertGreaterThanOrEqual(ratio(resolve(fg, dark: true), resolve(bg, dark: true)), dark - 0.01, name)
        }
    }

    private func channels(_ color: @autoclosure () -> NSColor, dark: Bool) -> [Double] {
        var out: [Double] = []
        NSAppearance(named: dark ? .darkAqua : .aqua)!.performAsCurrentDrawingAppearance {
            let c = color().usingColorSpace(.sRGB)!
            out = [c.redComponent, c.greenComponent, c.blueComponent, c.alphaComponent].map(Double.init)
        }
        return out
    }

    /// Every markdown link in the app draws in `PaperInk.link`: the SwiftUI looks
    /// (Details, Focus, Triage) and the AppKit sites (List rows, TaskTable menu).
    func testMarkdownLinksUsePaperInkLink() {
        for dark in [false, true] {
            let expected = channels(NSColor(P.link), dark: dark)
            XCTAssertEqual(channels(NSColor(InlineTextLook().link), dark: dark), expected)
            XCTAssertEqual(channels(NSColor(InlineTextLook.title(size: 13).link), dark: dark), expected)
            XCTAssertEqual(channels(P.linkNS, dark: dark), expected)
        }
    }

    /// The cursor/accent reads in the same direction from the selected block as
    /// the block does from the page: darker in light, lighter in dark.
    func testAccentOnSelectedGoesTheSameWayAsSelectedOnBackground() {
        for dark in [false, true] {
            let bg = luminance(resolve(P.background, dark: dark))
            let sel = luminance(resolve(P.selected, dark: dark))
            let acc = luminance(resolve(P.accent, dark: dark))
            XCTAssertEqual((acc - sel).sign, (sel - bg).sign, "\(dark ? "dark" : "light")")
        }
    }

    func testP1RingIsTwoPoints() {
        for selected in [false, true] {
            for started in [false, true] {
                let look = TaskRingLook(priority: 1, started: started, snoozed: false, selected: selected)
                XCTAssertTrue(look.innerRing)
            }
        }
        XCTAssertEqual(TaskRingLook(priority: 2, started: false, snoozed: false, selected: false).lineWidth, 2)
    }

    // MARK: Task 12 (structure)

    /// The "no colour" project dot (Garden) is the P4 ring colour, which holds 3:1 on
    /// every row background, the dark card included.
    func testNoColourProjectDotIsAnIndicator() {
        for dark in [false, true] {
            for (name, bg) in [("surface", P.surface), ("selected", P.selected), ("hover", P.hover)] {
                let r = ratio(resolve(P.priority(4), dark: dark), resolve(bg, dark: dark))
                print(String(format: "CONTRAST %@ no-colour dot/%@ %.2f", dark ? "dark " : "light", name, r))
                XCTAssertGreaterThanOrEqual(r, 3, "no-colour dot on \(name) \(dark ? "dark" : "light") \(r)")
            }
        }
    }

    /// The icon picker's ∅ glyph is drawn in `muted`, a text pair, so it clears 4.5:1
    /// (and so 3:1) on the card, a hovered cell and a selected cell.
    func testNoIconGlyphClearsThree() {
        for dark in [false, true] {
            for (name, bg) in [("surface", P.surface), ("hover", P.hover), ("selected", P.selected)] {
                let r = ratio(resolve(P.muted, dark: dark), resolve(bg, dark: dark))
                XCTAssertGreaterThanOrEqual(r, 3, "no-icon glyph on \(name) \(dark ? "dark" : "light") \(r)")
            }
        }
    }

    /// The Triage picker's selected row: the `selected` fill is nearly invisible on the
    /// dark panel, so the cue is an accent outline that must hold 3:1 against both the
    /// panel it sits on and the fill inside it.
    func testTriagePickerSelectedRowHasA3To1Cue() {
        for dark in [false, true] {
            let outline = resolve(P.accent, dark: dark)
            for (name, bg) in [("surface (the panel)", P.surface), ("selected (the fill)", P.selected)] {
                let r = ratio(outline, resolve(bg, dark: dark))
                print(String(format: "CONTRAST %@ picker outline/%@ %.2f", dark ? "dark " : "light", name, r))
                XCTAssertGreaterThanOrEqual(r, 3, "outline on \(name) \(dark ? "dark" : "light") \(r)")
            }
        }
    }

    /// The Day block's selection hairline (the timeline owns the keys) is the accent
    /// rule; with the `selected` fill inside it, it holds 3:1 against the page
    /// and the card surface it is drawn between.
    func testDaySelectedBlockOutlineHolds3To1() {
        for dark in [false, true] {
            for (name, bg) in [("background", P.background), ("surface", P.surface)] {
                let back = resolve(bg, dark: dark)
                let r = ratio(resolve(P.accent, dark: dark), back)
                print(String(format: "CONTRAST %@ day selected outline/%@ %.2f", dark ? "dark " : "light", name, r))
                XCTAssertGreaterThanOrEqual(r, 3, "selected outline on \(name) \(dark ? "dark" : "light") \(r)")
            }
        }
    }

    /// The Day block's quiet selection (the Not planned lane owns the keys) is a
    /// dimmed accent hairline; it is the only cue for the block cursor, so it holds
    /// 3:1 against the page and the card surface it is drawn against.
    func testDayQuietBlockOutlineHolds3To1() {
        for dark in [false, true] {
            for (name, bg) in [("background", P.background), ("surface", P.surface)] {
                let back = resolve(bg, dark: dark)
                let outline = blend(resolve(P.accent, dark: dark), back, DayBlockCard.quietAccentOpacity)
                let r = ratio(outline, back)
                print(String(format: "CONTRAST %@ day quiet outline/%@ %.2f", dark ? "dark " : "light", name, r))
                XCTAssertGreaterThanOrEqual(r, 3, "quiet outline on \(name) \(dark ? "dark" : "light") \(r)")
            }
        }
    }

    // MARK: Pencil & Cream (calm wayfinding, task 1)

    private func hex(_ color: Color, dark: Bool) -> UInt32 {
        let c = resolve(color, dark: dark)
        func b(_ v: Double) -> UInt32 { UInt32((v * 255).rounded()) }
        return b(c.r) << 16 | b(c.g) << 8 | b(c.b)
    }

    private var fourSurfaces: [(String, Color)] {
        [("background", P.background), ("panel", P.panel), ("surface", P.surface), ("selected", P.selected)]
    }

    /// The spec's palette and block-kind tables, verbatim (a value is nudged only to
    /// meet a floor, and then this table changes with a comment in PaperInk.swift).
    func testPencilAndCreamValuesArePinned() {
        let pinned: [(String, Color, UInt32, UInt32)] = [
            ("background", P.background, 0xF6F1E7, 0x211F1B), ("panel", P.panel, 0xECE5D6, 0x191815),
            ("surface", P.surface, 0xFBF8F1, 0x2A2722), ("border", P.border, 0xE0D8C8, 0x34312B),
            ("text", P.text, 0x2F2C28, 0xECE6DA), ("muted", P.muted, 0x625C52, 0xABA397),
            ("selected", P.selected, 0xF0E3BC, 0x3A3322), ("accent", P.accent, 0x9C7238, 0xC79A5B),
            ("ribbon", P.ribbon, 0x9C7238, 0xC79A5B),
            ("mark", P.mark, 0x6E5F3E, 0xD9C48F), ("markText", P.markText, 0xF6F1E7, 0x211F1B), ("danger", P.danger, 0x97492F, 0xE39A82),
            ("P1", P.priority(1), 0x9A4535, 0xDE7A63), ("P2", P.priority(2), 0x9C6E26, 0xDDB878),
            ("P3", P.priority(3), 0x45657D, 0x86ABC9), ("P4", P.priority(4), 0x857D6E, 0x8F8679),
            ("deep", CalendarChrome.kindColor(.deep), 0x5F7A5E, 0x9DB89A),
            ("reactive", CalendarChrome.kindColor(.reactive), 0xA0603F, 0xD9977A),
            ("admin", CalendarChrome.kindColor(.admin), 0x7D5A78, 0xC29BBC),
        ]
        for (name, color, light, dark) in pinned {
            XCTAssertEqual(hex(color, dark: false), light, "\(name) light")
            XCTAssertEqual(hex(color, dark: true), dark, "\(name) dark")
        }
    }

    func testTextRolesReachFourPointFiveOnTheFourSurfaces() {
        for dark in [false, true] {
            for (role, fg) in [("text", P.text), ("muted", P.muted), ("danger", P.danger), ("selectedText", P.selectedText)] {
                for (name, bg) in fourSurfaces {
                    let r = ratio(resolve(fg, dark: dark), resolve(bg, dark: dark))
                    XCTAssertGreaterThanOrEqual(r, 4.5, "\(role)/\(name) \(dark ? "dark" : "light") \(r)")
                }
            }
        }
    }

    func testIndicatorRolesReachThreeOnTheFourSurfaces() {
        var roles: [(String, Color)] = [("accent", P.accent), ("ribbon", P.ribbon), ("mark", P.mark)]
        for level in 1...4 { roles.append(("P\(level)", P.priority(level))) }
        for kind in [CalendarBlockKind.deep, .reactive, .admin] { roles.append(("\(kind)", CalendarChrome.kindColor(kind))) }
        for dark in [false, true] {
            for (role, fg) in roles {
                for (name, bg) in fourSurfaces {
                    let r = ratio(resolve(fg, dark: dark), resolve(bg, dark: dark))
                    XCTAssertGreaterThanOrEqual(r, 3, "\(role)/\(name) \(dark ? "dark" : "light") \(r)")
                }
            }
        }
    }

    func testMarkTextOnMarkReachesFourPointFive() {
        for dark in [false, true] {
            let r = ratio(resolve(P.markText, dark: dark), resolve(P.mark, dark: dark))
            print(String(format: "CONTRAST %@ markText/mark %.2f", dark ? "dark " : "light", r))
            XCTAssertGreaterThanOrEqual(r, 4.5, "markText/mark \(dark ? "dark" : "light") \(r)")
        }
    }

    /// Task 4 pairs: the gauge strokes (text filled, muted outline, danger over the cap) and
    /// the strip's keycap and pill outline sit on the strip card (`selected`) and on the page
    /// (`background`); the strokes are indicators (3:1), their counts text (4.5:1).
    func testGaugeAndStripPairsClearTheirFloors() {
        for dark in [false, true] {
            for (name, bg) in [("selected", P.selected), ("background", P.background)] {
                for (role, fg) in [("stroke text", P.text), ("outline muted", P.muted), ("over danger", P.danger)] {
                    let r = ratio(resolve(fg, dark: dark), resolve(bg, dark: dark))
                    XCTAssertGreaterThanOrEqual(r, 4.5, "gauge \(role)/\(name) \(dark ? "dark" : "light") \(r)")
                }
            }
        }
    }

    func testRibbonIsTheAccent() {
        for dark in [false, true] { XCTAssertEqual(hex(P.ribbon, dark: dark), hex(P.accent, dark: dark)) }
    }
}

// MARK: Day-plan rail (calm wayfinding, task 5)

extension PaperInkContrastTests {
    private func contrast(_ a: Color, _ b: Color, dark: Bool) -> Double {
        ratio(resolve(a, dark: dark), resolve(b, dark: dark))
    }

    /// The rail's glyph: an ink ring in `muted` on the page, and on the current block
    /// the `mark` fill (an indicator, 3:1) under `markText`, inside the `selected` card.
    /// The row's due and state text reuse text roles already measured on the four surfaces.
    func testRailGlyphPairsClearTheirFloors() {
        for dark in [false, true] {
            XCTAssertGreaterThanOrEqual(contrast(P.muted, P.background, dark: dark), 3, "ring/background")
            XCTAssertGreaterThanOrEqual(contrast(P.text, P.background, dark: dark), 4.5, "initial/background")
            XCTAssertGreaterThanOrEqual(contrast(P.mark, P.selected, dark: dark), 3, "mark fill/selected")
            XCTAssertGreaterThanOrEqual(contrast(P.markText, P.mark, dark: dark), 4.5, "initial/mark")
            XCTAssertGreaterThanOrEqual(contrast(P.danger, P.selected, dark: dark), 4.5, "overdue due/selected")
        }
    }
}

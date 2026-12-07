// Paper & Ink, ported from the original GPUI theme. Owned by the lead:
// change it only by agreement. SwiftUI is now the only UI; crates/tally-shell
// theme.rs keeps just the light/dark preference, no palette, so nothing else
// needs to stay in sync. 2026-12-05: faint, hover and selected retuned
// (contrast review); `faint` is for strokes only, text uses `muted`.

import AppKit
import SwiftUI

public extension Color {
    /// A colour that follows the window's light or dark appearance.
    init(light: UInt32, dark: UInt32) {
        self.init(nsColor: NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            return NSColor(hex: isDark ? dark : light)
        })
    }
}

public extension NSColor {
    convenience init(hex: UInt32) {
        self.init(
            srgbRed: CGFloat((hex >> 16) & 0xFF) / 255,
            green: CGFloat((hex >> 8) & 0xFF) / 255,
            blue: CGFloat(hex & 0xFF) / 255,
            alpha: 1
        )
    }
}

/// The palette. Light is warm paper with ink text; dark is lamp-lit charcoal,
/// designed on its own rather than inverted.
public enum PaperInk {
    // "Pencil & Cream" (2026-12-07, calm wayfinding): cream paper, graphite ink and a
    // ribbon tan, from the approved sketch. Spec values are verbatim; the derived roles
    // below (hover, pressed, selectedBlock, link, dangerBackground, scrim) follow the
    // rules in their comments. No spec value was nudged.
    public static let background = Color(light: 0xF6F1E7, dark: 0x211F1B)
    public static let panel = Color(light: 0xECE5D6, dark: 0x191815)
    public static let surface = Color(light: 0xFBF8F1, dark: 0x2A2722)
    public static let border = Color(light: 0xE0D8C8, dark: 0x34312B)
    public static let text = Color(light: 0x2F2C28, dark: 0xECE6DA)
    /// A modal's backdrop. It always darkens the page: ink at 40% in light, a
    /// near-black at 50% in dark (where `text` is the light ink).
    public static let scrim = Color.dynamic(light: (0x2F2C28, 0.4), dark: (0x0B0A09, 0.5))
    /// Text, 4.5:1 or more on every surface: light 5.18 on `selected`, 5.28 on `panel`,
    /// 5.88 on `background`, 6.08 on `hover`; dark 5.02 on `selected`, 7.12 on `panel`.
    public static let muted = Color(light: 0x625C52, dark: 0xABA397)
    /// For indicators on non-selected surfaces only (hairlines, dividers): never text,
    /// and never on a selected row (light 2.6:1 there); the P4 ring uses `priority(4)`.
    public static let faint = Color(light: 0x8A8271, dark: 0x7A7264)
    /// The highlight: rows, the Now strip, the current block.
    public static let selected = Color(light: 0xF0E3BC, dark: 0x3A3322)
    /// Ink on `selected`: 11.67:1 light, 10.94:1 dark.
    public static let selectedText = Color(light: 0x2E2619, dark: 0xF4EFE6)
    /// The selected Day block: `selected` in light; in dark a step lighter, so the card
    /// separates from `surface` (1.28:1) while `muted` still reads 4.66:1 on it.
    public static let selectedBlock = Color(light: 0xF0E3BC, dark: 0x3F3827)
    /// Between `background` and `surface`, a hair lighter than the page.
    public static let hover = Color(light: 0xF9F5EC, dark: 0x25231F)
    /// A step past `panel` in light, a step past `surface` in dark.
    public static let pressed = Color(light: 0xE9E1CF, dark: 0x302D26)
    /// The ribbon: indicators (rings, bars, borders), 3:1 or more: light 3.37 on `selected`,
    /// 3.43 on `panel`, 3.82 on `background`, 4.06 on `surface`; dark 4.89 on `selected`.
    public static let accent = Color(light: 0x9C7238, dark: 0xC79A5B)
    /// `accent` under its new name; existing call sites keep saying `accent`.
    public static var ribbon: Color { accent }
    /// Pills and the current block's glyph: light 4.87 on `selected`, 5.88 on `surface`;
    /// dark 7.30 on `selected`. `markText` sits on it (light 5.54, dark 9.59).
    public static let mark = Color(light: 0x6E5F3E, dark: 0xD9C48F)
    public static let markText = Color(light: 0xF6F1E7, dark: 0x211F1B)
    /// Link text in notes and titles: a deeper tan-brown in light so it reads 4.5:1 on
    /// `surface` (6.35) and on `selected` (5.27); dark reuses the accent (5.81 on
    /// surface, 4.89 on selected).
    public static let link = Color(light: 0x7A5421, dark: 0xC79A5B)
    /// `link` for the AppKit renderers (List rows, the row menu), resolved in sRGB.
    public static var linkNS: NSColor { NSColor(link).usingColorSpace(.sRGB) ?? .linkColor }
    /// Text: light 4.96 on `selected`, 5.06 on `panel`, 5.08 on `dangerBackground`;
    /// dark 5.49 on `selected`, 7.79 on `panel`.
    public static let danger = Color(light: 0x97492F, dark: 0xE39A82)
    public static let dangerBackground = Color(light: 0xF3E3DB, dark: 0x3A2420)

    /// Priority colours differ in lightness as well as hue and keep 3:1 or more
    /// against `background`, `panel`, `surface` and `selected` in both appearances.
    /// P4 is the neutral ring, `priority(4)`, not `PaperInk.faint` (the ring is the
    /// P4 cue, with its thin line).
    public static func priority(_ level: Int) -> Color {
        switch level {
        case 1: Color(light: 0x9A4535, dark: 0xDE7A63)
        case 2: Color(light: 0x9C6E26, dark: 0xDDB878)
        case 3: Color(light: 0x45657D, dark: 0x86ABC9)
        default: Color(light: 0x857D6E, dark: 0x8F8679)
        }
    }

    // Type families; the bundled faces are registered at launch.
    public static let serif = "Newsreader"
    public static let sans = "Instrument Sans"

    // Metrics, in points, (formerly theme.rs).
    public static let rowHeight: CGFloat = 44
    /// A List task row with a second line (project, section, snooze) under the title.
    public static let listRowHeight: CGFloat = 50
    /// A List task row with the title alone (most rows in a project view).
    public static let listSingleRowHeight: CGFloat = 40
    /// A List section heading: room for the 17 pt serif title and air above it,
    /// since the rows no longer have rules between them.
    public static let listHeadingHeight: CGFloat = 52
    public static let titleStrip: CGFloat = 36
    public static let sidebarWidth: CGFloat = 208
    public static let gutter: CGFloat = 24
    /// Task rows and sidebar rows sit this far in from their column's edges.
    public static let rowInset: CGFloat = 8
}

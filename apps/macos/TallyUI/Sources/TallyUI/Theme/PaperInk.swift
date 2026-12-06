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
    public static let background = Color(light: 0xF1ECE2, dark: 0x171614)
    public static let panel = Color(light: 0xE9E1D4, dark: 0x201E1A)
    public static let surface = Color(light: 0xFCFAF5, dark: 0x292621)
    public static let border = Color(light: 0xD8CEBC, dark: 0x3A352D)
    public static let text = Color(light: 0x1D1B18, dark: 0xEFEAE2)
    /// A modal's backdrop. It always darkens the page: ink at 40% in light, a
    /// near-black at 50% in dark (where `text` is the light ink).
    public static let scrim = Color.dynamic(light: (0x1D1B18, 0.4), dark: (0x0B0A09, 0.5))
    /// Text, 4.5:1 or more on every surface: light 4.72 on `selected`, 5.20 on `panel`,
    /// 6.10 on `hover`; dark 5.14 on `selected`.
    public static let muted = Color(light: 0x5F5B54, dark: 0xA39B8F)
    /// For indicators on non-selected surfaces only (hairlines, dividers): never text,
    /// and never on a selected row (2.8:1 there); the P4 ring uses `priority(4)`.
    public static let faint = Color(light: 0x877F72, dark: 0x786F63)
    public static let selected = Color(light: 0xE0D7C2, dark: 0x2E2B24)
    public static let selectedText = Color(light: 0x26311F, dark: 0xF4EFE6)
    /// The selected Day block: `selected` in light; in dark a step lighter, so the card
    /// separates from `surface` (1.20:1) while `muted` still reads 4.57:1 on it.
    public static let selectedBlock = Color(light: 0xE0D7C2, dark: 0x37332C)
    public static let hover = Color(light: 0xF7F3EA, dark: 0x221F1B)
    public static let pressed = Color(light: 0xE7DFCF, dark: 0x2A2620)
    /// Indicators (rings, bars, borders), 3:1 or more: light 3.47 on `selected`, 3.83 on
    /// `panel`, 4.22 on `background`; dark 6.73 on `selected`.
    public static let accent = Color(light: 0x567859, dark: 0x9CBB9C)
    /// Link text in notes and titles: a deeper sage in light so it reads 4.5:1 on `surface`
    /// (6.27) and on `selected` (4.57); dark reuses the accent (7.18 on surface).
    public static let link = Color(light: 0x456549, dark: 0x9CBB9C)
    /// `link` for the AppKit renderers (List rows, the row menu), resolved in sRGB.
    public static var linkNS: NSColor { NSColor(link).usingColorSpace(.sRGB) ?? .linkColor }
    /// Text: light 4.76 on `selected`, 5.25 on `panel`, 5.52 on `dangerBackground`;
    /// dark 5.73 on `selected`, 6.75 on `panel`.
    public static let danger = Color(light: 0x9A3D30, dark: 0xE2907E)
    public static let dangerBackground = Color(light: 0xF4E4DF, dark: 0x382320)

    /// Priority colours differ in lightness as well as hue (P1 darkest, P2
    /// lightest; adjacent levels at least 1.3:1) and keep 3:1 or more against
    /// `background`, `panel` and `selected` in both appearances. P4 is the neutral
    /// ring, `priority(4)`, not `PaperInk.faint` (light 3.94 / 4.45 / 3.24 on
    /// `background` / `surface` / `selected`, dark 4.11 / 3.42 / 3.21).
    public static func priority(_ level: Int) -> Color {
        switch level {
        case 1: Color(light: 0x903E32, dark: 0xDB735D)
        case 2: Color(light: 0x9A6A22, dark: 0xDEB97D)
        case 3: Color(light: 0x3F6079, dark: 0x81A8C8)
        default: Color(light: 0x7A7468, dark: 0x80776B)
        }
    }

    // Type families; the bundled faces are registered at launch.
    public static let serif = "Newsreader"
    public static let sans = "Instrument Sans"

    // Metrics, in points, (formerly theme.rs).
    public static let rowHeight: CGFloat = 44
    public static let titleStrip: CGFloat = 36
    public static let sidebarWidth: CGFloat = 208
    public static let gutter: CGFloat = 24
    /// Task rows and sidebar rows sit this far in from their column's edges.
    public static let rowInset: CGFloat = 8
}

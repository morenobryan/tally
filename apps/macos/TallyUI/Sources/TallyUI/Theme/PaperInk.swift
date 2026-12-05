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
    public static let muted = Color(light: 0x67635C, dark: 0xA39B8F)
    public static let faint = Color(light: 0x877F72, dark: 0x786F63)
    public static let selected = Color(light: 0xE0D7C2, dark: 0x2E2B24)
    public static let selectedText = Color(light: 0x26311F, dark: 0xF4EFE6)
    public static let hover = Color(light: 0xF7F3EA, dark: 0x221F1B)
    public static let pressed = Color(light: 0xE7DFCF, dark: 0x2A2620)
    public static let accent = Color(light: 0x6F8F72, dark: 0x9CBB9C)
    public static let danger = Color(light: 0xA9483A, dark: 0xE2907E)
    public static let dangerBackground = Color(light: 0xF4E4DF, dark: 0x382320)

    /// Priority colours differ in lightness as well as hue (P1 darkest, P2
    /// lightest; adjacent levels at least 1.3:1) and keep 3:1 or more against
    /// `background`, `panel` and `selected` in both appearances.
    public static func priority(_ level: Int) -> Color {
        switch level {
        case 1: Color(light: 0x903E32, dark: 0xDB735D)
        case 2: Color(light: 0x9A6A22, dark: 0xDEB97D)
        case 3: Color(light: 0x3F6079, dark: 0x81A8C8)
        default: Color(light: 0x9A948B, dark: 0x6E675C)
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

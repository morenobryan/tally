// Shared styling helpers (owned by the lead) on top of PaperInk: the type scale from
// theme.rs and the shadows that need alpha (PaperInk's colours are opaque).

import AppKit
import SwiftUI

public enum TallyType {
    public static func sans(_ size: CGFloat, weight: Font.Weight = .regular) -> Font {
        .custom(PaperInk.sans, size: size).weight(weight)
    }

    public static func serif(_ size: CGFloat, weight: Font.Weight = .regular) -> Font {
        .custom(PaperInk.serif, size: size).weight(weight)
    }

    /// The serif titles' weight. Medium, lighter than the former Rust UI's
    /// bold, at the user's request (2026-12-05).
    public static let titleWeight: Font.Weight = .medium
    /// `screen_title`: the 38pt serif screen title.
    public static let screenTitle = serif(38, weight: titleWeight)
    /// The four UI steps. Nothing actionable or meaningful goes below
    /// `floor`; the serif display sizes (screen title, wordmark, Details
    /// title) are separate and unchanged. `TypeScaleTests` scans the sources
    /// for any other size under the floor.
    public static let titleSize: CGFloat = 25
    public static let bodySize: CGFloat = 13
    public static let metaSize: CGFloat = 12
    public static let captionSize: CGFloat = 11
    public static let floor: CGFloat = 11
    public static let scale: [CGFloat] = [titleSize, bodySize, metaSize, captionSize]

    /// The 25pt serif title of cards and panels (Day, Focus, Triage, Waiting,
    /// Management).
    public static let cardTitle = serif(titleSize, weight: titleWeight)
    /// `body`: 13pt.
    public static let body = sans(bodySize)
    /// `label`: uppercase 11pt semibold (the caption step).
    public static let label = sans(captionSize, weight: .semibold)
    /// `meta`: 12pt body-scale secondary text.
    public static let meta = sans(metaSize)
    /// `caption`: 11pt, the floor.
    public static let caption = sans(captionSize)
}

/// Corner radii, so a panel's rounding is a decision made once.
public enum TallyRadius {
    /// Floating panels and cards: Capture, Details.
    public static let panel: CGFloat = 12
}

public extension Color {
    /// A dynamic colour with alpha, for shadows and highlights.
    static func dynamic(light: (UInt32, Double), dark: (UInt32, Double)) -> Color {
        Color(nsColor: NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            let (hex, alpha) = isDark ? dark : light
            return NSColor(hex: hex).withAlphaComponent(alpha)
        })
    }
}

public enum TallyShadow {
    // hsla(0.08, 0.24, 0.08) ≈ #19140F; hsla(0.1, 0.35, 0.96) ≈ #F8F5EF.
    public static let raised = Color.dynamic(light: (0x19140F, 0.065), dark: (0x19140F, 0.24))
    public static let raisedHighlight = Color.dynamic(light: (0xF8F5EF, 0.30), dark: (0xF8F5EF, 0.035))
    // hsla(0.08, 0.2, 0.06) ≈ #120F0C.
    public static let sidebar = Color.dynamic(light: (0x120F0C, 0.065), dark: (0x120F0C, 0.22))
    public static let sidebarHighlight = Color.dynamic(light: (0xF8F5EF, 0.25), dark: (0xF8F5EF, 0.025))
}

public extension View {
    /// `raised_shadow`: a small ambient shadow and a fine upper highlight.
    func raisedShadow<S: Shape>(_ shape: S) -> some View {
        self
            .shadow(color: TallyShadow.raised, radius: 2, x: 0, y: 1.5)
            .overlay(alignment: .top) {
                shape.stroke(TallyShadow.raisedHighlight, lineWidth: 1)
                    .mask(alignment: .top) { Rectangle().frame(height: 1) }
                    .allowsHitTesting(false)
            }
    }
}

public extension Color {
    /// Parses a stored `#RRGGBB` project colour.
    init?(hexString: String?) {
        guard let hexString, hexString.hasPrefix("#"), hexString.count == 7,
              let value = UInt32(hexString.dropFirst(), radix: 16) else { return nil }
        self.init(nsColor: NSColor(hex: value))
    }
}

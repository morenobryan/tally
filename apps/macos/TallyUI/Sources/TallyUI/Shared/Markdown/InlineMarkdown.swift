// Inline markdown for task titles (and any other run of parsed spans), shared
// by every screen. Owned by the List agent. Ported from
// the original Rust markdown view (`TextLook`, `inline_runs`).
//
// Parsing stays in Rust (`tally-viewmodel::markdown::parse_title`); this file
// only draws the `InlineSpanModel` runs the backend sends:
//   bold → bold weight, italic → italic, code → Menlo with a hover-tinted
//   background, strike → strikethrough, link → accent colour + underline.
//
// Two renderers produce the same look:
//   - `InlineMarkdownText` / `InlineMarkdown.attributedString` for SwiftUI.
//   - `InlineMarkdown.nsAttributedString` for AppKit cells (the list table).

import AppKit
import SwiftUI

/// How a run of title text looks before markdown styles apply (`TextLook`).
public struct InlineTextLook: Equatable, Sendable {
    /// Point size of the runs.
    public var size: CGFloat
    /// Font family of non-code runs.
    public var family: String
    /// Weight of non-bold runs.
    public var weight: Font.Weight
    /// Ordinary text colour.
    public var color: Color
    /// Background behind inline code.
    public var codeBackground: Color
    /// Colour of links.
    public var link: Color

    public init(
        size: CGFloat = 13,
        family: String = PaperInk.sans,
        weight: Font.Weight = .regular,
        color: Color = PaperInk.text,
        codeBackground: Color = PaperInk.hover,
        link: Color = PaperInk.accent
    ) {
        self.size = size
        self.family = family
        self.weight = weight
        self.color = color
        self.codeBackground = codeBackground
        self.link = link
    }

    /// `TextLook::title`: a title in `color` with the theme's code and link tints.
    public static func title(size: CGFloat = 13, color: Color = PaperInk.text) -> InlineTextLook {
        InlineTextLook(size: size, color: color)
    }
}

public enum InlineMarkdown {
    /// Monospace family for inline code (`MONO` in theme.rs).
    public static let mono = "Menlo"

    /// The plain text of the spans, concatenated.
    public static func plainText(_ spans: [InlineSpanModel]) -> String {
        spans.map(\.text).joined()
    }

    /// Whether the spans are one unstyled run, so callers can take a fast path.
    public static func isPlain(_ spans: [InlineSpanModel]) -> Bool {
        spans.allSatisfy { !$0.bold && !$0.italic && !$0.code && !$0.strike && $0.link == nil }
    }

    // MARK: SwiftUI

    /// One `AttributedString` run per span. With `clickableLinks`, link runs
    /// carry their URL (the backend only sends http, https and mailto links,
    /// already checked by `safe_link`); otherwise links are only styled, as
    /// titles were in the original Rust app.
    public static func attributedString(
        _ spans: [InlineSpanModel],
        look: InlineTextLook,
        clickableLinks: Bool = false
    ) -> AttributedString {
        var result = AttributedString()
        for span in spans {
            var run = AttributedString(span.text)
            var font = Font.custom(span.code ? mono : look.family, size: span.code ? look.size * 0.92 : look.size)
            font = font.weight(span.bold ? .bold : look.weight)
            if span.italic { font = font.italic() }
            run.font = font
            let color = span.link != nil ? look.link : look.color
            run.foregroundColor = color
            if span.code { run.backgroundColor = look.codeBackground }
            if span.strike { run.strikethroughStyle = .single }
            if let link = span.link {
                run.underlineStyle = .single
                if clickableLinks, let url = URL(string: link) { run.link = url }
            }
            result.append(run)
        }
        return result
    }

    // MARK: AppKit

    /// The same runs as an `NSAttributedString`, for AppKit text fields.
    /// Colours are resolved by the caller's current drawing appearance, so
    /// call this inside `performAsCurrentDrawingAppearance` (or re-call it on
    /// an appearance change).
    public static func nsAttributedString(
        _ spans: [InlineSpanModel],
        size: CGFloat,
        family: String = PaperInk.sans,
        color: NSColor,
        codeBackground: NSColor,
        link: NSColor,
        lineBreak: NSLineBreakMode = .byTruncatingTail
    ) -> NSAttributedString {
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineBreakMode = lineBreak
        let result = NSMutableAttributedString()
        for span in spans {
            var attributes: [NSAttributedString.Key: Any] = [
                .font: font(family: span.code ? mono : family, size: span.code ? size * 0.92 : size, bold: span.bold, italic: span.italic),
                .foregroundColor: span.link != nil ? link : color,
                .paragraphStyle: paragraph,
            ]
            if span.code { attributes[.backgroundColor] = codeBackground }
            if span.strike {
                attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
                attributes[.strikethroughColor] = span.link != nil ? link : color
            }
            if span.link != nil { attributes[.underlineStyle] = NSUnderlineStyle.single.rawValue }
            result.append(NSAttributedString(string: span.text, attributes: attributes))
        }
        return result
    }

    private static var fontCache: [String: NSFont] = [:]

    /// A cached font for one family, size and style.
    static func font(family: String, size: CGFloat, bold: Bool, italic: Bool) -> NSFont {
        let key = "\(family)|\(size)|\(bold)|\(italic)"
        if let cached = fontCache[key] { return cached }
        let base = NSFont(name: family, size: size) ?? .systemFont(ofSize: size)
        var traits: NSFontDescriptor.SymbolicTraits = []
        if bold { traits.insert(.bold) }
        if italic { traits.insert(.italic) }
        var resolved = base
        if !traits.isEmpty {
            let descriptor = base.fontDescriptor.withSymbolicTraits(traits)
            resolved = NSFont(descriptor: descriptor, size: size) ?? base
        }
        fontCache[key] = resolved
        return resolved
    }
}

/// A one-line run of inline markdown, truncated at the tail by default.
///
///     InlineMarkdownText(row.titleSpans, look: .title(color: PaperInk.text))
public struct InlineMarkdownText: View {
    let spans: [InlineSpanModel]
    let look: InlineTextLook
    let clickableLinks: Bool
    let lineLimit: Int?

    public init(
        _ spans: [InlineSpanModel],
        look: InlineTextLook = .title(),
        clickableLinks: Bool = false,
        lineLimit: Int? = 1
    ) {
        self.spans = spans
        self.look = look
        self.clickableLinks = clickableLinks
        self.lineLimit = lineLimit
    }

    public var body: some View {
        Text(InlineMarkdown.attributedString(spans, look: look, clickableLinks: clickableLinks))
            .lineLimit(lineLimit)
            .truncationMode(.tail)
    }
}

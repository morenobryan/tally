import AppKit
import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

final class ListInlineMarkdownTests: XCTestCase {
    func testMockParserCoversTheTitleStyles() {
        let spans = MockInlineParser.parse("a **b** *c* `d` ~~e~~ [f](https://x.test)")
        XCTAssertEqual(InlineMarkdown.plainText(spans), "a b c d e f")
        XCTAssertTrue(spans.contains { $0.text == "b" && $0.bold })
        XCTAssertTrue(spans.contains { $0.text == "c" && $0.italic })
        XCTAssertTrue(spans.contains { $0.text == "d" && $0.code })
        XCTAssertTrue(spans.contains { $0.text == "e" && $0.strike })
        XCTAssertNil(spans.first { $0.text.contains("f") }?.link, "titles flatten links")
        XCTAssertEqual(MockInlineParser.parse("[f](https://x.test)", keepLinks: true).first?.link, "https://x.test")
        XCTAssertEqual(MockInlineParser.parse("2 * 3 = 6"), [InlineSpanModel(text: "2 * 3 = 6")], "an unpaired marker stays literal")
    }

    func testNSAttributedRunsCoverTheTextAndCarryStyles() {
        let spans = [
            InlineSpanModel(text: "café "),
            InlineSpanModel(text: "🎉 done", bold: true),
            InlineSpanModel(text: " x", code: true),
            InlineSpanModel(text: " gone", strike: true),
            InlineSpanModel(text: " link", link: "https://x.test"),
        ]
        let text = InlineMarkdown.nsAttributedString(spans, size: 13, color: .black, codeBackground: .gray, link: .blue)
        XCTAssertEqual(text.string, "café 🎉 done x gone link")
        func attributes(at needle: String) -> [NSAttributedString.Key: Any] {
            let range = (text.string as NSString).range(of: needle)
            return text.attributes(at: range.location, effectiveRange: nil)
        }
        let bold = attributes(at: "done")[.font] as? NSFont
        XCTAssertTrue(bold?.fontDescriptor.symbolicTraits.contains(.bold) ?? false)
        XCTAssertEqual((attributes(at: "x")[.font] as? NSFont)?.familyName, "Menlo")
        XCTAssertEqual(attributes(at: "x")[.backgroundColor] as? NSColor, .gray)
        XCTAssertNotNil(attributes(at: "gone")[.strikethroughStyle])
        XCTAssertNil(attributes(at: "café")[.strikethroughStyle])
        XCTAssertEqual(attributes(at: "link")[.foregroundColor] as? NSColor, .blue)
        XCTAssertNotNil(attributes(at: "link")[.underlineStyle])
    }

    func testSwiftUIAttributedStringOnlyLinksWhenAsked() {
        let spans = [InlineSpanModel(text: "go", link: "https://x.test")]
        let styled = InlineMarkdown.attributedString(spans, look: .title())
        XCTAssertNil(styled.runs.first?.link)
        XCTAssertEqual(styled.runs.first?.underlineStyle, .single)
        let clickable = InlineMarkdown.attributedString(spans, look: .title(), clickableLinks: true)
        XCTAssertEqual(clickable.runs.first?.link, URL(string: "https://x.test"))
        XCTAssertTrue(InlineMarkdown.isPlain([InlineSpanModel(text: "x")]))
        XCTAssertFalse(InlineMarkdown.isPlain(spans))
    }
}

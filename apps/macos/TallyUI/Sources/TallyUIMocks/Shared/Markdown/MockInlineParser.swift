// A tiny inline-markdown parser for MOCKS AND PREVIEWS ONLY. Owned by the List
// agent; any screen's mock may use it to fake `title_spans`.
//
// The real app never parses in Swift: titles arrive as spans from Rust
// (`tally-viewmodel::markdown::parse_title`, pulldown-cmark). This handles the
// common cases well enough for fixtures: **bold**, *italic* / _italic_,
// `code`, ~~strike~~ and [text](url) (titles flatten links to their text,
// as Rust does; pass `keepLinks: true` to fake notes).

@testable import TallyUI
import Foundation

public enum MockInlineParser {
    public static func parse(_ raw: String, keepLinks: Bool = false) -> [InlineSpanModel] {
        var spans: [InlineSpanModel] = []
        var bold = false, italic = false, strike = false
        var buffer = ""
        let chars = Array(raw)
        var i = 0

        func flush(code: Bool = false, link: String? = nil) {
            guard !buffer.isEmpty else { return }
            let span = InlineSpanModel(text: buffer, bold: bold, italic: italic, code: code, strike: strike, link: link)
            if let last = spans.last, last.bold == span.bold, last.italic == span.italic,
               last.code == span.code, last.strike == span.strike, last.link == span.link {
                spans[spans.count - 1].text += buffer
            } else {
                spans.append(span)
            }
            buffer = ""
        }

        func closes(_ marker: [Character], from start: Int) -> Bool {
            var j = start
            while j + marker.count <= chars.count {
                if Array(chars[j..<(j + marker.count)]) == marker { return true }
                j += 1
            }
            return false
        }

        while i < chars.count {
            let c = chars[i]
            let next: Character? = i + 1 < chars.count ? chars[i + 1] : nil
            if c == "`", let end = chars[(i + 1)...].firstIndex(of: "`") {
                flush()
                buffer = String(chars[(i + 1)..<end])
                flush(code: true)
                i = end + 1
                continue
            }
            if c == "*", next == "*", bold || closes(["*", "*"], from: i + 2) {
                flush(); bold.toggle(); i += 2; continue
            }
            if c == "~", next == "~", strike || closes(["~", "~"], from: i + 2) {
                flush(); strike.toggle(); i += 2; continue
            }
            if c == "*" || c == "_", italic || closes([c], from: i + 1) {
                flush(); italic.toggle(); i += 1; continue
            }
            if c == "[", let close = chars[(i + 1)...].firstIndex(of: "]"),
               close + 1 < chars.count, chars[close + 1] == "(",
               let paren = chars[(close + 2)...].firstIndex(of: ")") {
                flush()
                buffer = String(chars[(i + 1)..<close])
                let url = String(chars[(close + 2)..<paren])
                flush(link: keepLinks ? url : nil)
                i = paren + 1
                continue
            }
            buffer.append(c)
            i += 1
        }
        flush()
        return spans
    }
}

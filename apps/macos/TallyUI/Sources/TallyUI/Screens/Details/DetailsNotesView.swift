// Rendered markdown for the details modal: the title's inline runs and the
// notes' blocks, ported from crates/tally-app/src/ui/markdown.rs
// (`inline_runs`, `notes_view`). The parsing is the backend's (Rust's
// `parse_title`/`parse_notes`); this only draws the result.
//
// The List agent owns Shared/Markdown/ for list titles; this keeps its own
// small inline builder so the screens can land independently. Fold the two
// together once both are merged.

import SwiftUI

/// How a run of text looks before markdown styles apply (`TextLook`).
struct DetailsTextLook {
    var family: String = PaperInk.sans
    var size: CGFloat
    var color: Color = PaperInk.text
}

enum DetailsInline {
    static let mono = "Menlo"

    /// One attributed run per span: bold, italic, strike, code on the hover
    /// tint in Menlo, links in the accent colour, underlined. Only http,
    /// https and mailto links become clickable (`safe_link`).
    static func attributed(_ spans: [InlineSpanModel], look: DetailsTextLook) -> AttributedString {
        var result = AttributedString()
        for span in spans {
            var run = AttributedString(span.text)
            var font = Font.custom(span.code ? mono : look.family, size: span.code ? look.size - 1 : look.size)
            if span.bold { font = font.weight(.bold) }
            if span.italic { font = font.italic() }
            run.font = font
            run.foregroundColor = span.link != nil ? PaperInk.accent : look.color
            if span.code { run.backgroundColor = PaperInk.hover }
            if span.strike { run.strikethroughStyle = .single }
            if let link = span.link {
                run.underlineStyle = .single
                if let safe = safeLink(link), let url = URL(string: safe) { run.link = url }
            }
            result += run
        }
        return result
    }

    /// `markdown::safe_link`: only http, https and mailto targets open.
    static func safeLink(_ url: String) -> String? {
        let lower = url.lowercased()
        return ["http://", "https://", "mailto:"].contains { lower.hasPrefix($0) } ? url : nil
    }
}

/// Parsed notes as blocks (`notes_view`).
struct DetailsNotesView: View {
    let blocks: [DetailsNoteBlock]
    var color: Color = PaperInk.text

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                DetailsNoteBlockView(block: block, color: color)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct DetailsNoteBlockView: View {
    let block: DetailsNoteBlock
    let color: Color

    /// Heading sizes for levels 1 to 3; deeper levels keep the body size.
    private static let headingSizes: [CGFloat] = [20, 18, 16.5]
    private static let body: CGFloat = 13.5

    var body: some View {
        switch block {
        case .paragraph(let spans):
            inline(spans)
        case .heading(let level, let spans):
            let size = level <= 3 ? Self.headingSizes[level - 1] : Self.body
            Text(DetailsInline.attributed(spans.map { var span = $0; span.bold = true; return span },
                                          look: DetailsTextLook(size: size, color: color)))
                .fixedSize(horizontal: false, vertical: true)
        case .codeBlock(let code):
            ScrollView(.horizontal, showsIndicators: false) {
                Text(code)
                    .font(.custom(DetailsInline.mono, size: 12.5))
                    .foregroundStyle(color)
                    .fixedSize()
                    .padding(.horizontal, 8)
                    .padding(.vertical, 6)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(PaperInk.hover, in: RoundedRectangle(cornerRadius: 4))
        case .quote(let inner):
            DetailsNotesView(blocks: inner, color: PaperInk.muted)
                .padding(.leading, 10)
                .overlay(alignment: .leading) {
                    Rectangle().fill(PaperInk.border).frame(width: 2)
                }
        case .list(let start, let items):
            VStack(alignment: .leading, spacing: 3) {
                ForEach(Array(items.enumerated()), id: \.offset) { index, item in
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(marker(start: start, index: index, checked: item.checked))
                            .font(.custom(PaperInk.sans, size: Self.body))
                            .foregroundStyle(PaperInk.muted)
                            .frame(minWidth: 16, alignment: .leading)
                        DetailsNotesView(blocks: item.blocks, color: color)
                    }
                    .padding(.leading, 6)
                }
            }
        case .table(let header, let rows):
            VStack(spacing: 0) {
                tableRow(header, header: true)
                ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                    tableRow(row, header: false)
                }
            }
            .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(PaperInk.border, lineWidth: 1))
            .clipShape(RoundedRectangle(cornerRadius: 4))
        case .rule:
            Rectangle().fill(PaperInk.border).frame(height: 1).padding(.vertical, 4)
        }
    }

    private func inline(_ spans: [InlineSpanModel]) -> some View {
        Text(DetailsInline.attributed(spans, look: DetailsTextLook(size: Self.body, color: color)))
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func marker(start: Int?, index: Int, checked: Bool?) -> String {
        switch (checked, start) {
        case (true?, _): "\u{2611}"
        case (false?, _): "\u{2610}"
        case (nil, let start?): "\(start + index)."
        case (nil, nil): "\u{2022}"
        }
    }

    private func tableRow(_ cells: [[InlineSpanModel]], header: Bool) -> some View {
        HStack(spacing: 0) {
            ForEach(Array(cells.enumerated()), id: \.offset) { index, cell in
                Text(DetailsInline.attributed(cell.map { var span = $0; span.bold = span.bold || header; return span },
                                              look: DetailsTextLook(size: Self.body, color: color)))
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .overlay(alignment: .leading) {
                        if index > 0 { Rectangle().fill(PaperInk.border).frame(width: 1) }
                    }
            }
        }
        .background(header ? PaperInk.hover : Color.clear)
        .overlay(alignment: .bottom) {
            if header { Rectangle().fill(PaperInk.border).frame(height: 1) }
        }
    }
}

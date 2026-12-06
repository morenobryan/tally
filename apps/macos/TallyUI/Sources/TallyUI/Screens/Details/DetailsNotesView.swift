// Rendered markdown for the details modal: the title's inline runs and the
// notes' blocks, ported from the original Rust markdown view
// (`inline_runs`, `notes_view`). The parsing is the backend's (Rust's
// `parse_title`/`parse_notes`); this only draws the result.
//
// Inline runs are drawn by the shared `InlineMarkdown` (Shared/Markdown/,
// owned by the List agent); `DetailsInline` only adds the link check.

import SwiftUI

/// How a run of text looks before markdown styles apply (`TextLook`).
struct DetailsTextLook {
    var family: String = PaperInk.sans
    var size: CGFloat
    var color: Color = PaperInk.text
}

enum DetailsInline {
    static let mono = InlineMarkdown.mono

    /// The shared inline renderer, with links clickable. Only http, https
    /// and mailto links stay links (`safe_link`); Rust already strips the
    /// rest, and this guards a backend that does not.
    static func attributed(_ spans: [InlineSpanModel], look: DetailsTextLook) -> AttributedString {
        let safe = spans.map { span -> InlineSpanModel in
            var span = span
            if let link = span.link, safeLink(link) == nil { span.link = nil }
            return span
        }
        return InlineMarkdown.attributedString(
            safe, look: InlineTextLook(size: look.size, family: look.family, color: look.color),
            clickableLinks: true)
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

/// The notes' type: headings are capped at 16 pt so a note heading never
/// rivals the 26 pt title; deeper levels keep the body size.
enum DetailsNoteType {
    static let headingSizes: [CGFloat] = [16, 15, 14]
    static let body: CGFloat = TallyType.bodySize
}

private struct DetailsNoteBlockView: View {
    let block: DetailsNoteBlock
    let color: Color

    var body: some View {
        switch block {
        case .paragraph(let spans):
            inline(spans)
        case .heading(let level, let spans):
            let size = level <= 3 ? DetailsNoteType.headingSizes[level - 1] : DetailsNoteType.body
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
                        markerView(start: start, index: index, checked: item.checked)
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
        Text(DetailsInline.attributed(spans, look: DetailsTextLook(size: DetailsNoteType.body, color: color)))
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// A task-list item draws the same ring the rows do (filled once checked);
    /// other items keep their number or bullet.
    @ViewBuilder
    private func markerView(start: Int?, index: Int, checked: Bool?) -> some View {
        if let checked {
            TaskRing(priority: 4, started: false, filled: checked)
                .scaleEffect(DetailsNoteMarker.ringScale)
                .frame(width: DetailsNoteMarker.ringBox, height: DetailsNoteMarker.ringBox)
                .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 5 }
                .accessibilityHidden(false)
                .accessibilityLabel(checked ? L("checked") : L("unchecked"))
        } else {
            Text(start.map { "\($0 + index)." } ?? "\u{2022}")
                .font(.custom(PaperInk.sans, size: DetailsNoteType.body))
                .foregroundStyle(PaperInk.muted)
                .frame(minWidth: 16, alignment: .leading)
        }
    }

    private func tableRow(_ cells: [[InlineSpanModel]], header: Bool) -> some View {
        HStack(spacing: 0) {
            ForEach(Array(cells.enumerated()), id: \.offset) { index, cell in
                Text(DetailsInline.attributed(cell.map { var span = $0; span.bold = span.bold || header; return span },
                                              look: DetailsTextLook(size: DetailsNoteType.body, color: color)))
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

/// What a note's list marker is: a task-list item is the task ring, open or
/// filled, the same shape the rows use; other items are a number or a bullet.
enum DetailsNoteMarker {
    enum Kind: Equatable { case ring(filled: Bool) }

    static func kind(checked: Bool) -> Kind { .ring(filled: checked) }
    /// The 24 pt ring drawn at this scale inside `ringBox`, to sit in a line of 13 pt text.
    static let ringScale: CGFloat = 0.7
    static let ringBox: CGFloat = 18
}

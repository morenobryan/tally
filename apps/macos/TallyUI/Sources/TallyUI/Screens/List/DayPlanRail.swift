// The List board's two new pieces beside the rows: the column-header row ("Task",
// "State", "Due") and, on the Today filter, the day-plan rail: a 296 pt bordered
// card listing today's blocks. `ListBoardLayout` decides what shows at a width, so
// the rule is one tested function: the rail hides when the list area (not the
// window) is narrower than 1100 pt, and the three columns never go.
//
// The blocks come from the Now strip (`NowStrip.blocks`), already finished by Rust,
// so nothing here queries or computes per frame.

import SwiftUI

/// What the List shows at a given list-area width.
struct ListBoardLayout: Equatable {
    /// The list area's width below which the rail steps aside.
    static let railThreshold: CGFloat = 1100

    var showsRail: Bool
    /// The column headers, always all three.
    var columns: [String]

    static func make(filter: TaskList.ViewFilter, listWidth: CGFloat) -> ListBoardLayout {
        ListBoardLayout(showsRail: filter == .today && listWidth >= railThreshold, columns: ListColumns.titles)
    }
}

/// The small uppercase header over the rows: 11 pt, `muted`, 0.06 em tracking.
struct ListColumnHeader: View {
    static let tracking: CGFloat = 0.06 * TallyType.captionSize

    var body: some View {
        let titles = ListColumns.titles
        HStack(spacing: ListColumns.gap) {
            label(titles[0]).frame(maxWidth: .infinity, alignment: .leading)
            label(titles[1]).frame(width: ListColumns.stateWidth, alignment: .leading)
            label(titles[2]).frame(width: ListColumns.dueWidth, alignment: .trailing)
        }
        .padding(.leading, ListColumns.make(rowWidth: 0).taskX)
        .padding(.trailing, PaperInk.gutter)
        .frame(height: 28)
        .overlay(alignment: .bottom) { Rectangle().fill(PaperInk.border).frame(height: 1) }
        .accessibilityHidden(true)
    }

    private func label(_ text: String) -> some View {
        Text(verbatim: text.uppercased())
            .font(TallyType.sans(TallyType.captionSize, weight: .medium))
            .tracking(Self.tracking)
            .foregroundStyle(PaperInk.muted)
            .lineLimit(1)
    }
}

/// The day plan: one glyph per block (its kind's initial, so the kind never rides on
/// colour alone), the time and kind, and "Committed" or "Flexible" with now or next.
/// The current block gets the shared ribbon selection and a filled glyph.
struct DayPlanRail: View {
    static let width: CGFloat = 296
    static let radius: CGFloat = 12
    static let glyphSize: CGFloat = 26

    let blocks: [RailBlock]
    let title: String

    init(blocks: [RailBlock], title: String = "") {
        self.blocks = blocks
        self.title = title
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Self.radius, style: .continuous)
        VStack(alignment: .leading, spacing: 0) {
            Text(verbatim: title.uppercased())
                .font(TallyType.sans(TallyType.captionSize, weight: .medium))
                .tracking(ListColumnHeader.tracking)
                .foregroundStyle(PaperInk.muted)
                .padding(.horizontal, 16)
                .padding(.top, 12)
                .padding(.bottom, 8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .overlay(alignment: .bottom) { Rectangle().fill(PaperInk.border).frame(height: 1) }
                .accessibilityAddTraits(.isHeader)
            if blocks.isEmpty {
                empty
            } else {
                VStack(spacing: 2) {
                    ForEach(blocks) { block in
                        BlockRow(block: block)
                    }
                }
                .padding(6)
            }
            Spacer(minLength: 0)
        }
        .frame(width: Self.width)
        .frame(maxHeight: .infinity, alignment: .top)
        .clipShape(shape)
        .overlay(shape.strokeBorder(PaperInk.border, lineWidth: 1))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(title)
    }

    /// No blocks today: say so, and point at the Day screen's key.
    private var empty: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(verbatim: L("No blocks planned"))
                .font(TallyType.sans(TallyType.bodySize))
                .foregroundStyle(PaperInk.muted)
            HStack(spacing: 6) {
                FooterKeycap(text: "⌘2", color: PaperInk.text)
                Text(verbatim: L("Day"))
                    .font(TallyType.sans(TallyType.bodySize))
                    .foregroundStyle(PaperInk.muted)
            }
        }
        .padding(16)
        .accessibilityElement(children: .combine)
    }
}

private struct BlockRow: View {
    let block: RailBlock

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            glyph
            VStack(alignment: .leading, spacing: 1) {
                Text(verbatim: block.timeLabel)
                    .font(TallyType.sans(TallyType.bodySize, weight: .medium))
                    .foregroundStyle(block.isCurrent ? PaperInk.selectedText : PaperInk.text)
                Text(verbatim: block.detailLabel)
                    .font(TallyType.sans(TallyType.metaSize))
                    .foregroundStyle(block.isCurrent ? PaperInk.selectedText.opacity(0.8) : PaperInk.muted)
            }
            .lineLimit(1)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .ribbonSelection(block.isCurrent)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(block.timeLabel), \(block.detailLabel)")
    }

    /// An ink ring with the kind's initial; the current block fills it in `mark`.
    private var glyph: some View {
        Text(verbatim: block.initial)
            .font(TallyType.sans(TallyType.metaSize, weight: .semibold))
            .foregroundStyle(block.isCurrent ? PaperInk.markText : PaperInk.text)
            .frame(width: DayPlanRail.glyphSize, height: DayPlanRail.glyphSize)
            .background(Circle().fill(block.isCurrent ? PaperInk.mark : .clear))
            .overlay(Circle().strokeBorder(block.isCurrent ? PaperInk.mark : PaperInk.muted, lineWidth: 1.5))
    }
}

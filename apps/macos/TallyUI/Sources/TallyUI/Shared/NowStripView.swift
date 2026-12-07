// The Now strip: a 12 pt `selected` card, 76 pt at least. Left, line one starts
// with the pill (NOW filled in `mark`, NEXT outlined in `muted`, none when the day
// is done or empty) and the block's text; line two lists what is still to come.
// Right, after a hairline divider, the tally gauge. Rust finishes every string,
// so this view only lays them out. Line one is set in the serif face (a display
// size, so it stays off the UI type steps); line two is the 13 pt body step.

import SwiftUI

struct NowStripView: View {
    enum PillStyle: Equatable { case filled, outlined }

    static let minHeight: CGFloat = 76
    static let radius: CGFloat = 12

    let strip: NowStrip
    let adjust: ((Int8) -> Void)?
    @State private var width: CGFloat = .infinity

    /// Below this strip width (the 760 pt window minimum gives about 544) the gauge drops its
    /// "in progress" caption so line one keeps room for its countdown.
    static let captionMinWidth: CGFloat = 600

    static func showsCaption(stripWidth: CGFloat) -> Bool { stripWidth >= captionMinWidth }

    /// How the pill is drawn: filled for NOW, outlined for NEXT, none without a pill.
    static func pillStyle(for strip: NowStrip) -> PillStyle? {
        guard !strip.pill.isEmpty else { return nil }
        return strip.state == .current ? .filled : .outlined
    }

    /// Line one split at its first " · ": the block phrase ("Deep work") may shorten, but
    /// "until 11:00 · 47 min left" is the countdown and always stays whole.
    static func lineOneParts(_ line: String) -> (head: String, tail: String) {
        guard let range = line.range(of: " · ") else { return (line, "") }
        return (String(line[..<range.lowerBound]), String(line[range.lowerBound...]))
    }

    private var lineOne: some View {
        let parts = Self.lineOneParts(strip.lineOne)
        let weight: Font.Weight = lineOneMuted ? .regular : .medium
        let ink = lineOneMuted ? PaperInk.muted : PaperInk.selectedText
        return HStack(spacing: 0) {
            Text(verbatim: parts.head)
                .font(TallyType.serif(19, weight: weight))
                .lineLimit(1)
                // Serif display text is exempt from the 11 pt floor; shrink a little before cutting.
                .minimumScaleFactor(0.8)
                .truncationMode(.tail)
            if !parts.tail.isEmpty {
                Text(verbatim: parts.tail)
                    .lineLimit(1)
                    .fixedSize()
                    .layoutPriority(1)
            }
        }
        .font(TallyType.serif(19, weight: weight))
        .foregroundStyle(ink)
        // Read as one sentence, not as two pieces.
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(strip.lineOne)
    }

    private var lineOneMuted: Bool { strip.state == .dayDone || strip.state == .noPlan }

    var body: some View {
        HStack(alignment: .center, spacing: 0) {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 10) {
                    if let style = Self.pillStyle(for: strip) { pill(style) }
                    lineOne
                }
                if !strip.lineTwo.isEmpty { lineTwo }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Rectangle()
                .fill(PaperInk.muted.opacity(0.35))
                .frame(width: 1)
                .padding(.vertical, 16)
                .padding(.leading, 16)
                .accessibilityHidden(true)
            TallyGauge(started: strip.started, cap: strip.cap, style: .strip, adjust: adjust,
                       showsCaption: Self.showsCaption(stripWidth: width))
                .padding(.leading, 22)
        }
        .padding(.horizontal, 22)
        .frame(minHeight: Self.minHeight)
        // The divider is a flexible Rectangle: keep it from stretching the strip to fill its parent.
        .fixedSize(horizontal: false, vertical: true)
        .background(RoundedRectangle(cornerRadius: Self.radius, style: .continuous).fill(PaperInk.selected))
        .onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { width = $0 }
    }

    private func pill(_ style: PillStyle) -> some View {
        let text = Text(verbatim: strip.pill)
            .font(TallyType.sans(12, weight: .semibold))
            .tracking(0.6)
            .padding(.horizontal, 9)
            .padding(.vertical, 1)
        return Group {
            switch style {
            case .filled:
                text.foregroundStyle(PaperInk.markText).background(Capsule().fill(PaperInk.mark))
            case .outlined:
                text.foregroundStyle(PaperInk.muted).background(Capsule().strokeBorder(PaperInk.muted, lineWidth: 1))
            }
        }
        .fixedSize()
    }

    /// Line two: its first word ("Then") in the text colour, the rest muted.
    private var lineTwo: some View {
        let parts = strip.lineTwo.split(separator: " ", maxSplits: 1).map(String.init)
        return (parts.count == 2
            ? Text(verbatim: parts[0]).fontWeight(.semibold).foregroundStyle(PaperInk.selectedText)
                + Text(verbatim: " " + parts[1]).foregroundStyle(PaperInk.muted)
            : Text(verbatim: strip.lineTwo).foregroundStyle(PaperInk.muted))
            .font(TallyType.sans(TallyType.bodySize))
            .lineLimit(1)
            .truncationMode(.tail)
    }
}

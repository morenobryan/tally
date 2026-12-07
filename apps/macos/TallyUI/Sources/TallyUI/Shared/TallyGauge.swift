// The tally gauge: how many tasks are started against the limit. The count in
// the serif face ("2 / 3", the "/ 3" muted), then one stroke per unit of the cap,
// like tally marks. Started tasks past the cap draw as extra strokes after a
// gap, in `danger`, and the "/ 3" turns `danger` too: no badge, fill or bold.
// Above a cap of 8 the strokes are left out and only the count shows.
//
// The gauge carries the cap controls wherever it appears (the Now strip, or
// compact in a header with no strip): a right-click menu to raise and lower the
// limit, the same two VoiceOver actions, and the tooltip that explains it.

import SwiftUI

struct TallyGauge: View {
    enum Style { case strip, compact }

    let started: UInt32
    let cap: UInt8
    let style: Style
    let adjust: ((Int8) -> Void)?
    /// The strip style's "in progress" caption; a narrow strip drops it (the spoken label keeps it).
    let showsCaption: Bool

    init(started: UInt32, cap: UInt8, style: Style, adjust: ((Int8) -> Void)? = nil, showsCaption: Bool = true) {
        self.showsCaption = showsCaption
        self.started = started
        self.cap = cap
        self.style = style
        self.adjust = adjust
    }

    var isAdjustable: Bool { adjust != nil }

    // MARK: Pure helpers

    /// How many strokes are filled, empty and over the cap; nil when the cap is
    /// above 8 and only the count shows.
    static func strokes(started: UInt32, cap: UInt8) -> (filled: Int, empty: Int, over: Int)? {
        guard cap <= 8 else { return nil }
        let cap = Int(cap)
        let started = Int(started)
        return (min(started, cap), max(cap - started, 0), min(max(started - cap, 0), 8))
    }

    /// "4 started, limit 3, 1 over" / "2 started, limit 3".
    static func accessibilityText(started: UInt32, cap: UInt8) -> String {
        if started > UInt32(cap) {
            return LF("{} started, limit {}, {} over", String(started), String(cap), String(started - UInt32(cap)))
        }
        return LF("{} started, limit {}", String(started), String(cap))
    }

    static let strokeWidth: CGFloat = 3
    static let strokeHeight: CGFloat = 16
    static let strokeGap: CGFloat = 4
    static let overGap: CGFloat = 8

    private var isOver: Bool { started > UInt32(cap) }

    private var countSize: CGFloat { style == .strip ? 40 : 15 }

    /// How far to move the count down so its digits, not its text box, sit
    /// on the centre line. The box reaches from the ascender to the deep
    /// descender, so its centre falls below the middle of the lining digits
    /// (baseline to cap height); centring the box leaves the large serif
    /// numerals riding high next to the strokes and the strip's other text.
    static func digitCentring(size: CGFloat) -> CGFloat {
        guard let font = NSFont(name: PaperInk.serif, size: size) else { return 0 }
        let boxCentre = (font.ascender + font.descender) / 2
        return max(0, font.capHeight / 2 - boxCentre)
    }

    // MARK: Drawing

    private var count: some View {
        HStack(alignment: .lastTextBaseline, spacing: 0) {
            Text(verbatim: String(started))
                .font(TallyType.serif(countSize))
                .foregroundStyle(PaperInk.text)
            Text(verbatim: " / \(cap)")
                .font(TallyType.serif(countSize))
                .foregroundStyle(isOver ? PaperInk.danger : PaperInk.muted)
        }
        .monospacedDigit()
        .lineLimit(1)
        .fixedSize()
        .offset(y: Self.digitCentring(size: countSize))
    }

    @ViewBuilder
    private var strokes: some View {
        if let counts = Self.strokes(started: started, cap: cap) {
            HStack(spacing: Self.strokeGap) {
                ForEach(0 ..< counts.filled, id: \.self) { _ in
                    Capsule().fill(PaperInk.text).frame(width: Self.strokeWidth, height: Self.strokeHeight)
                }
                ForEach(0 ..< counts.empty, id: \.self) { _ in
                    Capsule().strokeBorder(PaperInk.muted, lineWidth: 1)
                        .frame(width: Self.strokeWidth, height: Self.strokeHeight)
                }
                if counts.over > 0 {
                    Color.clear.frame(width: Self.overGap - Self.strokeGap, height: 1)
                    ForEach(0 ..< counts.over, id: \.self) { _ in
                        Capsule().fill(PaperInk.danger).frame(width: Self.strokeWidth, height: Self.strokeHeight)
                    }
                }
            }
            .fixedSize()
        }
    }

    private var drawn: some View {
        Group {
            switch style {
            case .strip:
                HStack(alignment: .center, spacing: 12) {
                    count
                    VStack(alignment: .leading, spacing: 4) {
                        if showsCaption {
                            Text(L("in progress"))
                                .font(TallyType.sans(13))
                                .foregroundStyle(PaperInk.muted)
                                .lineLimit(1)
                        }
                        strokes
                    }
                    .fixedSize()
                }
            case .compact:
                HStack(alignment: .center, spacing: 8) {
                    count
                    strokes
                }
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Self.accessibilityText(started: started, cap: cap))
    }

    var body: some View {
        if let adjust {
            drawn
                .help(WipStatus.help(adjustable: true))
                .accessibilityAction(named: L("Raise the WIP cap")) { adjust(1) }
                .accessibilityAction(named: L("Lower the WIP cap")) { adjust(-1) }
                .contextMenu {
                    Button(L("Raise the WIP cap")) { adjust(1) }
                    Button(L("Lower the WIP cap")) { adjust(-1) }
                }
        } else {
            drawn.help(WipStatus.help(adjustable: false))
        }
    }
}

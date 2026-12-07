// The one selection treatment: a `selected` fill with a 10 pt corner radius and a
// 3 pt `accent` ribbon inset on the leading edge (clipped to the corner, like the
// sketch). The sidebar's current row hangs its ribbon off the sidebar's own edge
// instead (`hangingOffset`).

import SwiftUI

struct RibbonSelection: ViewModifier {
    static let radius: CGFloat = 10
    static let ribbonWidth: CGFloat = 3

    let selected: Bool
    /// Corner radius; Day's cards use 12 pt.
    var radius: CGFloat = RibbonSelection.radius
    /// Fill the card in `fill` instead of `selected` (Day's current block).
    var fill: Color = PaperInk.selected
    /// When set, the ribbon is drawn this far left of the card (the sidebar's edge)
    /// rather than inset in it.
    var hangingOffset: CGFloat?

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        content
            .background {
                if selected {
                    ZStack(alignment: .leading) {
                        shape.fill(fill)
                        if hangingOffset == nil {
                            Rectangle().fill(PaperInk.accent).frame(width: Self.ribbonWidth)
                        }
                    }
                    .clipShape(shape)
                }
            }
            .overlay(alignment: .leading) {
                if selected, let hangingOffset {
                    UnevenRoundedRectangle(topLeadingRadius: 0, bottomLeadingRadius: 0,
                                           bottomTrailingRadius: 2, topTrailingRadius: 2)
                        .fill(PaperInk.accent)
                        .frame(width: Self.ribbonWidth, height: 20)
                        .offset(x: -hangingOffset)
                        .accessibilityHidden(true)
                }
            }
    }
}

extension View {
    /// Draws the selected look (fill, radius, ribbon) behind this row when `selected`.
    func ribbonSelection(_ selected: Bool, fill: Color = PaperInk.selected, radius: CGFloat = RibbonSelection.radius,
                         hangingOffset: CGFloat? = nil) -> some View {
        modifier(RibbonSelection(selected: selected, radius: radius, fill: fill, hangingOffset: hangingOffset))
    }
}

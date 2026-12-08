// The repeat element on rows drawn in SwiftUI (Focus, Waiting): the Tabler
// repeat icon at 12 pt and the rule's label ("every 3 days") in muted ink,
// read by VoiceOver as the rule. The list draws the same pair in AppKit
// (TaskRowCell). Nothing at all for a task without a rule, so those rows
// lay out exactly as before.

import SwiftUI

struct RepeatTag: View {
    static let iconSize: CGFloat = 12

    let label: String
    var color: Color = PaperInk.muted

    /// Whether a row with this label draws the tag.
    static func isShown(_ label: String) -> Bool { !label.isEmpty }

    var body: some View {
        if Self.isShown(label) {
            HStack(spacing: 3) {
                TallyIcon("tabler:" + TaskRowCell.repeatIcon, size: Self.iconSize, color: color)
                Text(verbatim: label)
                    .font(TallyType.sans(11))
                    .foregroundStyle(color)
                    .lineLimit(1)
            }
            .fixedSize()
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(label)
        }
    }
}

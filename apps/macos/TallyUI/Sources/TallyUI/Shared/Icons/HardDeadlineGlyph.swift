// The small mark beside a hard deadline. The wording says "due" everywhere;
// this flag is what tells a hard deadline from a plain due date.

import SwiftUI

public struct HardDeadlineGlyph: View {
    let color: Color

    public init(color: Color = PaperInk.muted) {
        self.color = color
    }

    public var body: some View {
        TallyIcon("tabler:flag", size: 11, color: color)
            .help(L("hard due date"))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(L("hard due date"))
    }
}

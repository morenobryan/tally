// A project, section or UI icon by its stored slug ("tabler:folder"). Owned by
// the Shell agent, who replaces this placeholder with the bundled Tabler set
// (assets/icons/tabler) so stored icon choices render exactly as before.

import SwiftUI

public struct TallyIcon: View {
    let name: String
    let size: CGFloat
    let color: Color

    public init(_ name: String, size: CGFloat = 14, color: Color = PaperInk.muted) {
        self.name = name
        self.size = size
        self.color = color
    }

    public var body: some View {
        Image(systemName: "circle.dotted")
            .resizable()
            .frame(width: size, height: size)
            .foregroundStyle(color)
    }
}

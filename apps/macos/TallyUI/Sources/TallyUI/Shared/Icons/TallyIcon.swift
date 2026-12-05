// A project, section or UI icon by its stored value ("tabler:folder"), drawn
// from the bundled Tabler set (TablerIcons.swift) so stored icon choices render
// exactly as they did in the original Rust app. Owned by the Shell agent.

import SwiftUI

public struct TallyIcon: View {
    let name: String
    let size: CGFloat
    let color: Color

    /// - Parameters:
    ///   - name: the stored value, `tabler:<slug>`.
    ///   - size: the square edge, in points.
    ///   - color: the tint (Tabler outlines use `currentColor`).
    public init(_ name: String, size: CGFloat = 14, color: Color = PaperInk.muted) {
        self.name = name
        self.size = size
        self.color = color
    }

    public var body: some View {
        // Unknown or non-Tabler values keep their box so rows stay aligned
        // (icons.rs `icon`: an empty div of the same size).
        if let slug = TablerIcons.slug(name), let image = TablerIcons.image(slug) {
            Image(nsImage: image)
                .renderingMode(.template)
                .resizable()
                .interpolation(.high)
                .frame(width: size, height: size)
                .foregroundStyle(color)
                .accessibilityHidden(true)
        } else {
            Color.clear.frame(width: size, height: size)
        }
    }
}

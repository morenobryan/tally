// The one empty state every screen uses: a short title, then one line of
// muted guidance, centred in the screen's free space. Triage and Waiting
// share it so an empty screen never has its own style.

import SwiftUI

/// What an empty state says.
struct EmptyStateContent: Equatable {
    let title: String
    let message: String
}

struct ScreenEmptyState: View {
    /// The title is the serif card-title size; the guidance is 12 pt.
    static let titleSize = TallyType.titleSize
    static let messageSize: CGFloat = 12

    let content: EmptyStateContent

    var body: some View {
        VStack(spacing: 8) {
            Text(content.title)
                .font(TallyType.cardTitle)
                .foregroundStyle(PaperInk.text)
            Text(content.message)
                .font(TallyType.sans(Self.messageSize))
                .foregroundStyle(PaperInk.muted)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 440)
        }
        .padding(.bottom, 48)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

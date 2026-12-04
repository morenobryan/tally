// Gallery entry for the Waiting screen. Owned by the Waiting screen agent: replace the
// placeholder with the real screen running on its mock backend.

import SwiftUI

enum WaitingGallery {
    @MainActor
    static func make() -> AnyView {
        AnyView(Text("Waiting (not built yet)").foregroundStyle(PaperInk.muted))
    }
}

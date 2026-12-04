// Gallery entry for the Overview screen. Owned by the Overview screen agent: replace the
// placeholder with the real screen running on its mock backend.

import SwiftUI

enum OverviewGallery {
    @MainActor
    static func make() -> AnyView {
        AnyView(Text("Overview (not built yet)").foregroundStyle(PaperInk.muted))
    }
}

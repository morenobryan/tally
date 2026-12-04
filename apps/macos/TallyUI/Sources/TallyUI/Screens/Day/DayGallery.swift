// Gallery entry for the Day screen. Owned by the Day screen agent: replace the
// placeholder with the real screen running on its mock backend.

import SwiftUI

enum DayGallery {
    @MainActor
    static func make() -> AnyView {
        AnyView(Text("Day (not built yet)").foregroundStyle(PaperInk.muted))
    }
}

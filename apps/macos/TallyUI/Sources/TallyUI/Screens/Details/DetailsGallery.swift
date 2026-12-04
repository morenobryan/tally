// Gallery entry for the Details screen. Owned by the Details screen agent: replace the
// placeholder with the real screen running on its mock backend.

import SwiftUI

enum DetailsGallery {
    @MainActor
    static func make() -> AnyView {
        AnyView(Text("Details (not built yet)").foregroundStyle(PaperInk.muted))
    }
}

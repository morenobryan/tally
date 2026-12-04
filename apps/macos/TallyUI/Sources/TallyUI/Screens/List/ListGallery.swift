// Gallery entry for the List screen. Owned by the List screen agent: replace the
// placeholder with the real screen running on its mock backend.

import SwiftUI

enum ListGallery {
    @MainActor
    static func make() -> AnyView {
        AnyView(Text("List (not built yet)").foregroundStyle(PaperInk.muted))
    }
}

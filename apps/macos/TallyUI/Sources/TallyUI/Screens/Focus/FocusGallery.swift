// Gallery entry for the Focus screen. Owned by the Focus screen agent: replace the
// placeholder with the real screen running on its mock backend.

import SwiftUI

enum FocusGallery {
    @MainActor
    static func make() -> AnyView {
        AnyView(Text("Focus (not built yet)").foregroundStyle(PaperInk.muted))
    }
}

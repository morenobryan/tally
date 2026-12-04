// Gallery entry for the Capture screen. Owned by the Capture screen agent: replace the
// placeholder with the real screen running on its mock backend.

import SwiftUI

enum CaptureGallery {
    @MainActor
    static func make() -> AnyView {
        AnyView(Text("Capture (not built yet)").foregroundStyle(PaperInk.muted))
    }
}

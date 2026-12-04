// Gallery entry for the Management screen. Owned by the Management screen agent: replace the
// placeholder with the real screen running on its mock backend.

import SwiftUI

enum ManagementGallery {
    @MainActor
    static func make() -> AnyView {
        AnyView(Text("Management (not built yet)").foregroundStyle(PaperInk.muted))
    }
}

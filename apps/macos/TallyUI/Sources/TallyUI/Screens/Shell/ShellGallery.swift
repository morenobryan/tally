// Gallery entry for the Shell screen. Owned by the Shell screen agent: replace the
// placeholder with the real screen running on its mock backend.

import SwiftUI

enum ShellGallery {
    @MainActor
    static func make() -> AnyView {
        AnyView(Text("Shell (not built yet)").foregroundStyle(PaperInk.muted))
    }
}

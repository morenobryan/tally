// Gallery entry for the Triage screen. Owned by the Triage screen agent: replace the
// placeholder with the real screen running on its mock backend.

import SwiftUI

enum TriageGallery {
    @MainActor
    static func make() -> AnyView {
        AnyView(Text("Triage (not built yet)").foregroundStyle(PaperInk.muted))
    }
}

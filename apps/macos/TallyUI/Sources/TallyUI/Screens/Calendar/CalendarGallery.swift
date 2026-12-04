// Gallery entry for the Calendar screen. Owned by the Calendar screen agent: replace the
// placeholder with the real screen running on its mock backend.

import SwiftUI

enum CalendarGallery {
    @MainActor
    static func make() -> AnyView {
        AnyView(Text("Calendar (not built yet)").foregroundStyle(PaperInk.muted))
    }
}

// Gallery entry for the Overview screen: the real screen on its mock backend.
//
//   TALLY_GALLERY_OVERVIEW=empty   start with no active projects

import SwiftUI

enum OverviewGallery {
    @MainActor
    static func make() -> AnyView {
        AnyView(OverviewGalleryHost())
    }
}

private struct OverviewGalleryHost: View {
    @State private var model: OverviewModel = {
        let empty = ProcessInfo.processInfo.environment["TALLY_GALLERY_OVERVIEW"] == "empty"
        let backend = empty ? MockOverviewBackend(today: .today(), projects: []) : MockOverviewBackend.sample()
        return OverviewModel(backend: backend)
    }()
    @State private var lastIntent = ""

    var body: some View {
        OverviewScreen(model: model)
            .overlay(alignment: .bottomTrailing) { CalendarChromeIntentBadge(text: lastIntent).padding(.bottom, 44) }
            .onAppear {
                model.onIntent = { intent in
                    switch intent {
                    case .openFocus(let project): lastIntent = "intent: open Focus \(project)"
                    case .leave: lastIntent = "intent: leave to list"
                    }
                }
                model.show()
            }
    }
}

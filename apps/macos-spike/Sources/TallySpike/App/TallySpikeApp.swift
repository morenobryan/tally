// Entry point. Wave 1, agent C owns this file (window chrome, fonts, launch
// timing, choosing the backend).

import SwiftUI

@main
struct TallySpikeApp: App {
    @State private var backend: any TallyBackend = MockBackend()

    var body: some Scene {
        WindowGroup("Tally Spike") {
            RootView(backend: backend)
        }
    }
}

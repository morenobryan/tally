// Wires the Triage screen (TallyUI) to the Rust bridge. Owned by the Triage
// integration agent (wave 3): build the adapter conforming to the screen's
// backend protocol and return the real screen.

import SwiftUI
import TallyUI

@MainActor
enum TriageIntegration {
    static func makeScreen(core: TallyCore) -> AnyView {
        AnyView(Text(LF("{} is not wired yet", "Triage")).foregroundStyle(PaperInk.muted))
    }
}

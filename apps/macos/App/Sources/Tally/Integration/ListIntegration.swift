// Wires the List screen (TallyUI) to the Rust bridge. Owned by the List
// integration agent (wave 3): build the adapter conforming to the screen's
// backend protocol and return the real screen.

import SwiftUI
import TallyUI

@MainActor
enum ListIntegration {
    static func makeScreen(core: TallyCore) -> AnyView {
        AnyView(Text(LF("{} is not wired yet", "List")).foregroundStyle(PaperInk.muted))
    }
}

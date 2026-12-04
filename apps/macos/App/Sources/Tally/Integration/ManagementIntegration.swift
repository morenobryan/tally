// Wires the management modal (TallyUI) to the Rust bridge. Owned by the
// Management integration agent (wave 3). The window root shows the returned
// overlay and drops it on close.

import SwiftUI
import TallyUI

@MainActor
enum ManagementIntegration {
    static func makeOverlay(core: TallyCore, tab: ManagementTab, onClose: @escaping @MainActor () -> Void) -> AnyView {
        AnyView(EmptyView())
    }
}

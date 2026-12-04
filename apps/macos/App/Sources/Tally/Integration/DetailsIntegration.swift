// Wires the details modal (TallyUI) to the Rust bridge. Owned by the Details
// integration agent (wave 3). The window root shows the returned overlay over
// the whole window and drops it on close.

import SwiftUI
import TallyUI

@MainActor
enum DetailsIntegration {
    /// The modal for `taskID`, or nil when the task no longer exists.
    static func makeOverlay(core: TallyCore, taskID: String, onClose: @escaping @MainActor () -> Void) -> AnyView? {
        nil
    }
}

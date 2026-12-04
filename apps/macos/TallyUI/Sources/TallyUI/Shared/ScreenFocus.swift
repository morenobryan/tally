// Giving the keyboard back to the visible screen after a modal closes.
//
// Each screen takes the keyboard in `onAppear`, which runs once per mode
// switch. A modal shown over the shell (details, management) takes the first
// responder; when it closes, nothing hands it back, so the screen's keys are
// dead until a click (the former Rust UI refocused the screen's own handle). The window
// root posts `ScreenFocus.reclaim()` when its overlay closes; screens that
// focus on appear also listen with `.reclaimsFocus($focused)`. Only views in
// the hierarchy receive it, so only the visible screen answers.

import Foundation
import SwiftUI

public enum ScreenFocus {
    static let reclaimNotification = Notification.Name("TallyScreenFocusReclaim")

    /// Asks the visible screen to take the keyboard again.
    @MainActor
    public static func reclaim() {
        NotificationCenter.default.post(name: reclaimNotification, object: nil)
    }
}

extension View {
    /// Sets `focused` to true whenever `ScreenFocus.reclaim()` is posted.
    func reclaimsFocus(_ focused: FocusState<Bool>.Binding) -> some View {
        onReceive(NotificationCenter.default.publisher(for: ScreenFocus.reclaimNotification)) { _ in
            focused.wrappedValue = true
        }
    }
}

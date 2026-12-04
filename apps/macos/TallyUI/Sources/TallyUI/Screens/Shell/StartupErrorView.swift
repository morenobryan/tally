// The window shown instead of the list when the vault cannot open
// (app.rs `run_startup_error` / `StartupErrorView`). The app opens it in a
// `Window(L("Tally — startup problem"), id:)` scene sized
// `ShellWindowMetrics.startupErrorSize`, without ShellCommands, so the menu
// holds only the standard app items (About, Quit).

import SwiftUI

public struct StartupErrorView: View {
    let error: StartupErrorModel

    public init(error: StartupErrorModel) { self.error = error }

    /// The window title (`run_startup_error`).
    public static var windowTitle: String { L("Tally — startup problem") }

    public var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(L("Tally could not start"))
                .font(TallyType.serif(28, weight: .semibold))
            Text(error.message)
                .font(TallyType.sans(18))
                .fixedSize(horizontal: false, vertical: true)
            Text(error.recovery)
                .font(TallyType.sans(14))
                .foregroundStyle(PaperInk.muted)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .foregroundStyle(PaperInk.text)
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(PaperInk.background)
        .textSelection(.enabled)
    }
}

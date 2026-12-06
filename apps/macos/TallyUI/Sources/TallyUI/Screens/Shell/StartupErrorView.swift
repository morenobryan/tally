// The window shown instead of the list when the vault cannot open
// (app.rs `run_startup_error` / `StartupErrorView`). The app opens it in a
// `Window(L("Tally — startup problem"), id:)` scene sized
// `ShellWindowMetrics.startupErrorSize`, without ShellCommands, so the menu
// holds only the standard app items (About, Quit).

import SwiftUI

public struct StartupErrorView: View {
    /// What the buttons do. The app adapter performs them: it quits, or runs
    /// the startup open again.
    public enum Action: CaseIterable, Sendable {
        case quit, retry

        @MainActor
        public var title: String {
            switch self {
            case .quit: L("Quit Tally")
            case .retry: L("Try Again")
            }
        }

        /// Try Again is the filled button and the default action: the copy
        /// tells the person to fix the cause and try again, so return does
        /// that. Quit stays one click (or ⌘Q) away.
        public var isPrimary: Bool { self == .retry }
    }

    /// What return does.
    public static let defaultAction: Action = .retry

    let error: StartupErrorModel
    /// Why the last Try Again did not start a new copy, shown in the danger style.
    let retryFailure: String?
    let perform: (Action) -> Void

    public init(error: StartupErrorModel, retryFailure: String? = nil, perform: @escaping (Action) -> Void = { _ in }) {
        self.error = error
        self.retryFailure = retryFailure
        self.perform = perform
    }

    /// The window title (`run_startup_error`).
    public static var windowTitle: String { L("Tally — startup problem") }

    public var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(L("Tally could not start"))
                .font(TallyType.cardTitle)
            Text(error.message)
                .font(TallyType.sans(13, weight: .semibold))
                .fixedSize(horizontal: false, vertical: true)
            if !error.recovery.isEmpty {
                Text(error.recovery)
                    .font(TallyType.sans(13))
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let retryFailure {
                Text(verbatim: retryFailure)
                    .font(TallyType.sans(13))
                    .foregroundStyle(PaperInk.danger)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
            HStack(spacing: 8) {
                Spacer(minLength: 0)
                button(.quit).buttonStyle(ManagementQuietButtonStyle())
                button(.retry).buttonStyle(ManagementPrimaryButtonStyle())
                    .keyboardShortcut(.defaultAction)
            }
        }
        .foregroundStyle(PaperInk.text)
        .padding(PaperInk.gutter)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(PaperInk.background)
        .textSelection(.enabled)
    }

    private func button(_ action: Action) -> some View {
        Button(action.title) { perform(action) }
    }
}

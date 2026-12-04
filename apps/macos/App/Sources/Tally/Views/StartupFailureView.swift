// Placeholder startup error screen.
//
// Seam: the Shell agent is building the real `StartupErrorView` in TallyUI
// (Screens/Shell/). When it lands, replace this body with that view, fed
// from `StartupFailure` (message, recovery; diagnostic already went to
// stderr in AppLaunch.start). Nothing else in the app refers to this type.

import AppKit
import SwiftUI
import TallyUI

struct StartupFailureView: View {
    let failure: StartupFailure

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(L("Tally could not open"))
                .font(.title2.weight(.semibold))
            Text(failure.message)
                .font(.body)
                .textSelection(.enabled)
            if !failure.recovery.isEmpty {
                Text(failure.recovery)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
            }
            HStack {
                Spacer()
                Button(L("Quit")) { NSApp.terminate(nil) }
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(28)
        .frame(maxWidth: 560, maxHeight: .infinity, alignment: .topLeading)
    }
}

// Temporary root for wave 2: proves the bridge end to end by showing the
// current mode, the list's row count and the notice. Wave 3 replaces it with
// the Shell screen from TallyUI driving each screen through its adapter.

import SwiftUI
import TallyUI

struct TemporaryRootView: View {
    let core: TallyCore

    var body: some View {
        VStack(spacing: 12) {
            Text(core.mode.title)
                .font(.custom(PaperInk.serif, size: 34))
            Text(LN(core.listRowCount, "{} task", "{} tasks"))
                .font(.custom(PaperInk.sans, size: 15))
                .foregroundStyle(.secondary)
            if let notice = core.shell.notice {
                Text(notice).font(.callout)
            }
            if let path = core.devVaultPath {
                Text(path)
                    .font(.caption.monospaced())
                    .foregroundStyle(.tertiary)
                    .textSelection(.enabled)
            }
            HStack {
                ForEach(AppMode.allCases, id: \.self) { mode in
                    Button(mode.title) { core.show(mode) }
                }
            }
            .padding(.top, 8)
        }
        .padding(40)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

extension AppMode {
    /// The screen name, translated.
    var title: String {
        switch self {
        case .list: L("List")
        case .day: L("Day")
        case .calendar: L("Calendar")
        case .focus: L("Focus")
        case .overview: L("Overview")
        case .waiting: L("Waiting")
        case .triage: L("Triage")
        }
    }
}

// Temporary root for wave 2: proves the bridge end to end by showing the
// current mode, the list's row count and the notice. Wave 3 replaces it with
// the Shell screen from TallyUI driving each screen through its adapter.

import SwiftUI
import TallyUI

struct TemporaryRootView: View {
    let core: TallyCore

    var body: some View {
        root
            // Dev hook (Management agent): TALLY_DEV_MANAGEMENT=<tab> shows
            // the management overlay; nothing without it.
            .overlay { ManagementIntegration.devOverlay(core: core) }
    }

    @ViewBuilder private var root: some View {
        // Dev hook: TALLY_DEV_SCREEN=<mode> shows one integrated screen alone,
        // so screen agents can check their wiring before the full root exists.
        if let name = ProcessInfo.processInfo.environment["TALLY_DEV_SCREEN"],
           let mode = AppMode(rawValue: name) {
            Self.screen(for: mode, core: core)
        } else {
            overview
        }
    }

    static func screen(for mode: AppMode, core: TallyCore) -> AnyView {
        switch mode {
        case .list: ListIntegration.makeScreen(core: core)
        case .day: DayIntegration.makeScreen(core: core)
        case .calendar: CalendarIntegration.makeScreen(core: core)
        case .focus: FocusIntegration.makeScreen(core: core)
        case .overview: OverviewIntegration.makeScreen(core: core)
        case .waiting: WaitingIntegration.makeScreen(core: core)
        case .triage: TriageIntegration.makeScreen(core: core)
        }
    }

    private var overview: some View {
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

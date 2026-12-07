// Wires the Waiting screen (TallyUI) to the Rust bridge through
// `WaitingAdapter`. Escape is `Shell::handle_waiting` → `show_list`. The
// screen paints its own refusal; the shell must not paint
// `named_screen_notice` above it again (it is the same text).

import SwiftUI
import TallyFFI
import TallyUI

@MainActor
enum WaitingIntegration {
    static func makeScreen(core: TallyCore) -> AnyView {
        AnyView(WaitingHost(core: core))
    }
}

/// Hosts the Waiting screen until it is left, then whatever the list shows.
private struct WaitingHost: View {
    let core: TallyCore
    @State private var adapter: WaitingAdapter
    /// Bumped whenever the shell snapshot changes (undo, capture, wake), so
    /// the screen re-reads its own snapshot.
    @State private var revision = 0
    @State private var left = false

    init(core: TallyCore) {
        self.core = core
        _adapter = State(initialValue: WaitingAdapter(core: core))
    }

    var body: some View {
        Group {
            if left {
                ListIntegration.makeScreen(core: core)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                WaitingScreen(
                    backend: adapter,
                    appNotice: core.shell.notice,
                    appNoticeStyle: NoticeStyle(core.shell.noticeKind),
                    revision: revision,
                    nowStrip: NowStrip(core.shell.nowStrip),
                    onAdjustWip: { [weak core] delta in core?.adjustWipCap(delta) },
                    onLeave: { left = true },
                    onOpenDetails: { core.openDetails(taskID: $0) },
                    onDismissAppNotice: { core.clearNotice() }
                )
            }
        }
        .onChange(of: core.shell) { revision &+= 1 }
    }
}

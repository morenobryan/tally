// Wires the Triage screen (TallyUI) to the Rust bridge through
// `TriageAdapter`. Leaving goes through the shell: Escape inside the screen is
// `Shell::apply_triage` → `leave_triage`; Tab is `shell_toggle_triage`.

import SwiftUI
import TallyFFI
import TallyUI

@MainActor
enum TriageIntegration {
    static func makeScreen(core: TallyCore) -> AnyView {
        AnyView(TriageHost(core: core))
    }
}

/// Hosts the triage screen until it is left, then whatever the list shows.
private struct TriageHost: View {
    let core: TallyCore
    @State private var adapter: TriageAdapter
    /// Bumped whenever `core.revision` moves (undo, capture, wake, an MCP
    /// write), so the screen re-reads its own snapshot. A data change can
    /// leave the shell snapshot equal, so the shell is not the signal.
    @State private var revision = 0
    /// Recreates the screen on each entry, so it starts from a fresh queue.
    @State private var entry = 0
    @State private var left = false
    @FocusState private var hostFocused: Bool

    init(core: TallyCore) {
        self.core = core
        _adapter = State(initialValue: TriageAdapter(core: core))
    }

    var body: some View {
        Group {
            if left {
                ListIntegration.makeScreen(core: core)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .focusable()
                    .focused($hostFocused)
                    .focusEffectDisabled()
                    .onAppear { hostFocused = true }
            } else {
                TriageScreen(
                    backend: adapter,
                    appNotice: core.shell.notice,
                    appNoticeStyle: NoticeStyle(core.shell.noticeKind),
                    revision: revision,
                    // `apply_triage` and `snooze_from_triage` drop the app
                    // notice in Rust; the next core refresh shows that.
                    onClearAppNotice: {},
                    // A timed-out info notice drops the shell's, so the same
                    // text can show again.
                    onDismissAppNotice: { core.clearNotice() },
                    // ↵ on an empty queue: the List, on its Today filter.
                    onGoToToday: {
                        core.chooseSidebar(.today)
                        left = true
                    },
                    // `e`: the card's task in the Details modal.
                    onOpenDetails: { core.openDetails(taskID: $0) },
                    dateService: QuickDateAdapter(core: core),
                    blockService: BlockPlanAdapter(core: core),
                    onExit: { left = true }
                )
                .id(entry)
            }
        }
        // The screen leaves Tab unhandled so it reaches the window: the
        // global triage toggle (repeats ignored, like `tab_should_toggle`).
        .onKeyPress(keys: [.tab], phases: .down) { _ in
            toggleTriage()
            return .handled
        }
        .onChange(of: core.revision) { revision &+= 1 }
    }

    private func toggleTriage() {
        _ = core.session.shellToggleTriage()
        core.refresh()
        let inTriage = core.mode == .triage
        if inTriage { entry &+= 1 }
        left = !inTriage
    }
}

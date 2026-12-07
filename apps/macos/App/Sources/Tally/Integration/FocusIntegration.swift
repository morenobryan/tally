// Wires the Focus screen (TallyUI) to the Rust bridge through FocusAdapter.
// Intents go to the root through TallyCore's navigation: ↵ →
// `openTodayFromFocus()` (list filter unchanged), esc → `show(.list)`.
//
// Undo gating: the screen publishes `focusPickerFiltering` as a focused scene
// value, and the shell snapshot's `appTextEditorOpen` is true while the
// picker is open; Rust's `shell_undo` refuses then too.

import SwiftUI
import TallyFFI
import TallyUI

@MainActor
enum FocusIntegration {
    static func makeScreen(core: TallyCore) -> AnyView {
        AnyView(FocusIntegrationView(core: core))
    }
}

private struct FocusIntegrationView: View {
    let core: TallyCore
    @State private var model: FocusModel

    init(core: TallyCore) {
        self.core = core
        let adapter = FocusAdapter(session: core.session)
        let model = FocusModel(backend: adapter) { [weak core] intent in
            guard let core else { return }
            switch intent {
            case .openDay: core.openTodayFromFocus()
            case let .openDetails(id): core.openDetails(taskID: id)
            case .leave: core.show(.list)
            }
        }
        // The first frame already shows the real strip, and the cap menu is the List's.
        model.nowStrip = NowStrip(core.shell.nowStrip)
        model.onAdjustWip = { [weak core] delta in core?.adjustWipCap(delta) }
        _model = State(initialValue: model)
    }

    var body: some View {
        FocusScreen(model: model)
            .onAppear {
                // ⌘3 and the sidebar row already entered Focus; the dev hook did not.
                if core.mode != .focus { core.show(.focus) }
                // With no project the picker opens: it is the empty state.
                model.enter()
            }
            // Block boundaries (the 1 s wake), undo, capture.
            .onChange(of: core.revision) {
                model.reload()
                let strip = NowStrip(core.shell.nowStrip)
                if model.nowStrip != strip { model.nowStrip = strip }
            }
    }
}

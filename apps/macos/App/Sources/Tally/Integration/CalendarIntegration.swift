// Wires the Calendar screen (TallyUI) to the Rust bridge through
// CalendarAdapter. Intents go to the root through TallyCore's navigation:
// ↵ → `openDay(at:)` (pinned when not today), esc → `show(.list)`. Both
// re-read the shell snapshot, so the root sees the new `mode`.

import SwiftUI
import TallyUI

@MainActor
enum CalendarIntegration {
    static func makeScreen(core: TallyCore) -> AnyView {
        AnyView(CalendarIntegrationView(core: core))
    }
}

private struct CalendarIntegrationView: View {
    let core: TallyCore
    @State private var model: CalendarModel

    init(core: TallyCore) {
        self.core = core
        let adapter = CalendarAdapter(session: core.session)
        _model = State(initialValue: CalendarModel(backend: adapter) { [weak core] intent in
            guard let core else { return }
            switch intent {
            case .openDay(let date): core.openDay(at: date)
            case .leave: core.show(.list)
            }
        })
    }

    var body: some View {
        CalendarScreen(model: model)
            .onAppear {
                // The root shows Calendar with `core.show(.calendar)` before
                // drawing it; the dev hook (TALLY_DEV_SCREEN) does not.
                if core.mode != .calendar { core.show(.calendar) }
                model.reload()
            }
            // Wakes (midnight), undo, capture: the shell rebuilt the week.
            .onChange(of: core.revision) { model.reload() }
    }
}

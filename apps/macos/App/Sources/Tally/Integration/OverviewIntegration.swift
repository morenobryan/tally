// Wires the Overview screen (TallyUI) to the Rust bridge through
// OverviewAdapter. Intents go to the root through TallyCore's navigation:
// ↵ → `openFocus(project:)`, esc → `show(.list)`.

import SwiftUI
import TallyUI

@MainActor
enum OverviewIntegration {
    static func makeScreen(core: TallyCore) -> AnyView {
        AnyView(OverviewIntegrationView(core: core))
    }
}

private struct OverviewIntegrationView: View {
    let core: TallyCore
    @State private var model: OverviewModel

    init(core: TallyCore) {
        self.core = core
        let adapter = OverviewAdapter(session: core.session)
        _model = State(initialValue: OverviewModel(backend: adapter) { [weak core] intent in
            guard let core else { return }
            switch intent {
            case .openFocus(let project): core.openFocus(project: project)
            case .leave: core.show(.list)
            }
        })
    }

    var body: some View {
        OverviewScreen(model: model)
            .onAppear {
                if core.mode != .overview { core.show(.overview) }
                model.reload()
            }
            .onChange(of: core.revision) { model.reload() }
    }
}

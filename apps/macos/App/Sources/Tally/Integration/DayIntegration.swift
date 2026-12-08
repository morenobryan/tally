// Wires the Day screen (TallyUI) to the Rust bridge through `DayAdapter`.
//
// - Showing the screen enters Day mode through the shell (`show_day`: today's
//   template, the startup template notice, following today).
// - `DayAction.leave`: the shell already shows the list; refresh the core so
//   the window follows.
// - `DayAction.changed`: the vault changed; `core.dataChanged()` refreshes the
//   sidebar counts and the list.
// - Calendar events: the adapter asks `core.calendarFeed` for each new date;
//   the feed's `core.calendarChanged()` reloads the screen through `revision`.
// - Every core refresh (wakes such as the midnight reopen and held expiry,
//   undo/redo, mode switches) re-reads the Day snapshot via `core.revision`.

import SwiftUI
import TallyUI

@MainActor
enum DayIntegration {
    static func makeScreen(core: TallyCore) -> AnyView {
        AnyView(DayIntegrationView(core: core))
    }

    static func makeModel(core: TallyCore) -> DayScreenModel {
        let model = DayScreenModel(backend: DayAdapter(session: core.session, calendarFeed: core.calendarFeed), onLeave: { core.refresh() })
        model.onChanged = { core.dataChanged() }
        model.onDismissAppNotice = { core.clearNotice() }
        return model
    }
}

private struct DayIntegrationView: View {
    let core: TallyCore
    @StateObject private var model: DayScreenModel

    init(core: TallyCore) {
        self.core = core
        _model = StateObject(wrappedValue: DayIntegration.makeModel(core: core))
    }

    var body: some View {
        DayScreen(model: model)
            .onAppear {
                #if DEBUG
                Self.devCapture(core: core)
                #endif
                if core.mode != .day { core.show(.day) }
                reload()
            }
            .onChange(of: core.revision) { _, _ in reload() }
    }

    private func reload() {
        guard let adapter = model.backend as? DayAdapter else { return }
        adapter.reload()
        model.reload()
        model.appNotice = adapter.appNotice
        model.appNoticeStyle = adapter.appNoticeStyle
    }

    #if DEBUG
    /// Dev hook: TALLY_DEV_DAY_CAPTURE="Fix the outage !p1|Call the bank !p1"
    /// captures each line before the screen opens, so urgent arrivals land in
    /// the held lane of a dev vault.
    private static func devCapture(core: TallyCore) {
        guard core.devVaultPath != nil,
              let lines = ProcessInfo.processInfo.environment["TALLY_DEV_DAY_CAPTURE"] else { return }
        for line in lines.split(separator: "|") {
            try? core.capture(String(line))
        }
    }
    #endif
}

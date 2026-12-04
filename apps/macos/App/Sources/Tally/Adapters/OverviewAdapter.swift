// The overview's side of the bridge (crates/tally-ffi/src/screens/overview.rs):
// conforms TallyUI's OverviewBackend to the `overview_*` session calls.
//
// `overview_send` moves the selection and answers ↵ with the project to
// focus; it never navigates. OverviewIntegration opens Focus through
// `TallyCore.openFocus(project:)`.

import Foundation
import TallyFFI
import TallyUI

@MainActor
final class OverviewAdapter: OverviewBackend {
    let session: TallySession
    private(set) var snapshot: OverviewSnapshot

    init(session: TallySession) {
        self.session = session
        snapshot = Self.convert(session.overviewSnapshot())
    }

    func refresh() {
        snapshot = Self.convert(session.overviewRefresh())
    }

    func reload() {
        snapshot = Self.convert(session.overviewSnapshot())
    }

    func moveSelection(_ delta: Int) {
        let command: OverviewCommand = delta < 0 ? .prev : .next
        for _ in 0..<max(abs(delta), 1) {
            _ = session.overviewSend(command: command, repeat: false)
        }
        reload()
    }

    func open() -> OverviewIntent? {
        let outcome = session.overviewSend(command: .open, repeat: false)
        reload()
        if case .openFocus(let project) = outcome { return .openFocus(project: project) }
        return nil
    }

    func leave() -> OverviewIntent? {
        // Through Rust, so the key clears the list's notice like every other
        // overview key (as the former Rust UI's `on_overview_key` did).
        let outcome = session.overviewSend(command: .escape, repeat: false)
        return outcome == .leave ? .leave : nil
    }

    static func convert(_ table: OverviewTableSnapshot) -> OverviewSnapshot {
        OverviewSnapshot(
            rows: table.rows.map {
                OverviewProjectRow(project: $0.project, name: $0.name, open: Int($0.open), overdue: Int($0.overdue), waiting: Int($0.waiting))
            },
            wipStarted: Int(table.wipStarted),
            wipCap: Int(table.wipCap),
            week: OverviewWeekSummary(
                committedMin: Int(table.committedMin),
                flexibleMin: Int(table.flexibleMin),
                blockCount: Int(table.blockCount)
            ),
            unscheduled: Int(table.unscheduled),
            selected: table.selected,
            weekSummary: table.weekSummary.isEmpty ? nil : table.weekSummary
        )
    }
}

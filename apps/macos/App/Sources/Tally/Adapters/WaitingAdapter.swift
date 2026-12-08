// The Waiting screen's side of the bridge: TallyUI's `WaitingBackend` over
// the `waiting_*` exports in crates/tally-ffi/src/screens/waiting.rs.
//
// Keys go to `Shell::handle_waiting` (Escape returns to the list; a resume or
// push rebuilds the list and sidebar in Rust); this adapter maps records and
// tells TallyCore that data changed so the sidebar badge and list re-read.

import Foundation
import TallyFFI
import TallyUI

@MainActor
final class WaitingAdapter: WaitingBackend {
    private let core: TallyCore

    init(core: TallyCore) {
        self.core = core
    }

    private var session: TallySession { core.session }

    func snapshot() -> WaitingSnapshot { Self.map(session.waitingSnapshot()) }

    /// Rebuilds the rows. A screen shown on its own (TALLY_DEV_SCREEN) enters
    /// Waiting through the shell first, as ⌘4 does (`show_waiting`).
    func refresh() -> WaitingSnapshot {
        if core.mode != .waiting { core.show(.waiting) }
        return Self.map(session.waitingRefresh())
    }

    func handle(_ key: WaitingKey) -> (action: WaitingAction, snapshot: WaitingSnapshot) {
        let step = session.waitingHandle(key: Self.bridgeKey(key))
        let snapshot = Self.map(step.snapshot)
        if step.left || key == .resume || key == .push || key == .pushWeek {
            core.refresh()
        }
        return (step.left ? .leave : .changed, snapshot)
    }

    func clearError() -> WaitingSnapshot { Self.map(session.waitingClearError()) }

    // MARK: - Mapping

    static func bridgeKey(_ key: WaitingKey) -> WaitingBridgeKey {
        switch key {
        case .next: .next
        case .prev: .prev
        case .resume: .resume
        case .push: .push
        case .pushWeek: .pushWeek
        case .escape: .escape
        }
    }

    static func chase(_ chase: WaitingBridgeChase) -> WaitingChase {
        switch chase {
        case .none: .none
        case .overdue: .overdue
        case .today: .today
        case .upcoming: .upcoming
        }
    }

    static func map(_ snapshot: WaitingBridgeSnapshot) -> WaitingSnapshot {
        WaitingSnapshot(
            rows: snapshot.rows.map { row in
                WaitingRowModel(
                    id: row.id,
                    title: row.title,
                    titleSpans: triageWaitingSpans(row.titleSpans),
                    person: row.person,
                    daysWaiting: row.daysWaiting,
                    waitedLabel: row.waitedLabel,
                    chase: chase(row.chase),
                    chaseLabel: row.chaseLabel,
                    due: row.due,
                    priority: Int(row.priority),
                    started: row.started,
                    projectName: row.projectName,
                    repeatLabel: row.repeatLabel
                )
            },
            selected: snapshot.selected,
            error: snapshot.error,
            wip: TaskList.Wip(started: snapshot.wipStarted, cap: snapshot.wipCap)
        )
    }
}

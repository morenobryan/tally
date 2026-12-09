// The list's side of the bridge: keeps the row revision and the row table
// that crates/tally-ffi/src/screens/list.rs keeps, and resolves every
// snapshot to its full rows.
//
// Row revisions: every snapshot passes the revision this adapter holds and
// gets rows back only when they changed since, so selection moves cross the
// boundary without a single row. When rows did change, only rows new to the
// table or changed since carry text (converted once to TallyUI's row model
// here); the rest is slot numbers. A changed row replaces its task's slot, so
// the table holds one row per task the list has shown, however often rows
// change.
//
// There must be exactly one of these per session (TallyCore.list): the bridge
// assumes one table mirror that applies every snapshot it receives.
// ListBackendAdapter (the TallyUI `ListBackend`) reads through it.

import Foundation
import TallyFFI
import TallyUI

@MainActor
final class ListAdapter {
    let session: TallySession
    private(set) var revision: UInt64 = 0
    /// Every row the bridge has sent, by slot, already converted.
    private var table: [TaskList.Row] = []
    /// The visible rows, top to bottom. Rebuilt only when the revision moves,
    /// so handing it to the screen model is a copy-on-write share.
    private(set) var rows: [TaskList.Row] = []
    /// The latest snapshot (its `rows` field is the raw change set).
    private(set) var latest: ListSnapshot?

    init(session: TallySession) {
        self.session = session
    }

    /// Reads the list as it stands and applies its row changes.
    @discardableResult
    func refresh() -> ListSnapshot { apply(session.listSnapshot(knownRevision: revision)) }

    /// Applies a snapshot's row changes to the table.
    private func apply(_ snapshot: ListSnapshot) -> ListSnapshot {
        if let changes = snapshot.rows {
            if changes.reset { table.removeAll(keepingCapacity: true) }
            table.reserveCapacity(table.count + changes.added.count)
            for entry in changes.added {
                // A task keeps its slot: a changed row replaces the one
                // there, and only a task new to the table appends.
                let slot = Int(entry.slot)
                if slot < table.count {
                    table[slot] = Self.row(entry.row)
                } else {
                    assert(slot == table.count, "new slots arrive in order")
                    table.append(Self.row(entry.row))
                }
            }
            var visible: [TaskList.Row] = []
            visible.reserveCapacity(changes.order.count)
            for slot in changes.order { visible.append(table[Int(slot)]) }
            rows = visible
            revision = snapshot.rowsRevision
        }
        latest = snapshot
        return snapshot
    }

    static func row(_ row: ListRow) -> TaskList.Row {
        TaskList.Row(
            id: row.id,
            title: row.title,
            titleSpans: row.titleSpans.map(InlineSpanModel.init),
            meta: row.meta,
            priority: "P\(row.priority)",
            started: row.started,
            dueLabel: row.dueLabel,
            dueTone: TaskList.Row.DueTone(row.dueTone),
            snoozedLabel: row.snoozedLabel,
            blockLabel: row.blockLabel,
            blockKind: row.blockKind.map(CalendarBlockKind.init),
            repeatLabel: row.repeatLabel
        )
    }
}

extension TaskList.Row.DueTone {
    init(_ tone: ListDueTone) {
        switch tone {
        case .none: self = .none
        case .today: self = .today
        case .overdue: self = .overdue
        }
    }
}

extension InlineSpanModel {
    init(_ span: BridgeSpan) {
        self.init(
            text: span.text, bold: span.bold, italic: span.italic,
            code: span.code, strike: span.strike, link: span.link
        )
    }
}

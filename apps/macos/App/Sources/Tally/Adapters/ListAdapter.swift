// The list's side of the bridge: keeps the row revision and the row table
// that crates/tally-ffi/src/screens/list.rs keeps, and resolves every
// snapshot to its full rows.
//
// Row revisions: every call passes the revision this adapter holds and gets
// rows back only when they changed since, so selection moves cross the
// boundary without a single row. When rows did change, only rows new to the
// table carry text; the rest is slot numbers.
//
// Wave 3: the List integration agent conforms this to TallyUI's list backend
// protocol (Screens/List/) and maps ListRow to the screen's row model. One
// adapter per screen lives in this folder (DayAdapter.swift, ...), each
// wrapping the `TallySession` methods prefixed with its screen name.

import Foundation
import TallyFFI

@MainActor
final class ListAdapter {
    let session: TallySession
    private(set) var revision: UInt64 = 0
    /// Every row the bridge has sent, by slot.
    private var table: [ListRow] = []
    /// The visible rows, top to bottom.
    private(set) var rows: [ListRow] = []
    /// The latest snapshot, rows resolved into `rows`.
    private(set) var latest: ListSnapshot?

    init(session: TallySession) {
        self.session = session
    }

    @discardableResult
    func refresh() -> ListSnapshot { apply(session.listSnapshot(knownRevision: revision)) }

    @discardableResult
    func send(_ key: ListKey, searchFocused: Bool = false) -> ListSnapshot {
        apply(session.listSend(key: key, searchFocused: searchFocused, knownRevision: revision))
    }

    @discardableResult
    func select(id: String) -> ListSnapshot { apply(session.listSelect(id: id, knownRevision: revision)) }

    @discardableResult
    func chooseSidebar(id: String) -> ListSnapshot {
        apply(session.listChooseSidebar(id: id, knownRevision: revision))
    }

    @discardableResult
    func setQuery(_ query: String) -> ListSnapshot {
        apply(session.listSetQuery(query: query, knownRevision: revision))
    }

    @discardableResult
    func capture(_ text: String) -> ListSnapshot { apply(session.listCapture(text: text, knownRevision: revision)) }

    /// Starts the 460 ms completion animation; false means play none.
    func beginCompletion(id: String) -> Bool { session.listBeginCompletion(id: id) }

    @discardableResult
    func finishCompletion(id: String) -> ListSnapshot {
        apply(session.listFinishCompletion(id: id, knownRevision: revision))
    }

    @discardableResult
    func completeNow(id: String) -> ListSnapshot {
        apply(session.listCompleteNow(id: id, knownRevision: revision))
    }

    /// Applies a snapshot's row changes to the table.
    private func apply(_ snapshot: ListSnapshot) -> ListSnapshot {
        if let changes = snapshot.rows {
            if changes.reset { table.removeAll(keepingCapacity: true) }
            for entry in changes.added {
                assert(Int(entry.slot) == table.count, "slots arrive in order")
                table.append(entry.row)
            }
            rows = changes.order.map { table[Int($0)] }
            revision = snapshot.rowsRevision
        }
        latest = snapshot
        return snapshot
    }
}

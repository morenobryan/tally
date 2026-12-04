// The Waiting screen's contract: snapshot types, keys, and the backend protocol.
//
// Mirrors tally-viewmodel's `WaitingViewModel` (view_model.rs): `rows`,
// `selected`, `person_count`, `error`, `clear_error`, `refresh`, and
// `handle(WaitingKey)`. The real app adapts this over the bridge (wave 2);
// `MockWaitingBackend` implements it for the gallery and tests.

import Foundation

// MARK: - Snapshot

/// How a row's chase date compares with today (the `cmp` in waiting.rs's
/// `waiting_row`), resolved by Rust so the view does no date logic.
public enum WaitingChase: Hashable, Sendable {
    /// A legacy row without a chase date.
    case none
    /// Chase date before today: "chase {} · overdue" in danger.
    case overdue(String)
    /// Chase date is today: "chase today".
    case today
    /// Chase date after today: "chase {}" muted.
    case upcoming(String)
}

/// One waiting task (Rust `WaitingRow`).
public struct WaitingRowModel: Identifiable, Hashable, Sendable {
    /// The task's ULID (`task_id`).
    public var id: String
    public var title: String
    /// The title parsed by `markdown::parse_title`.
    public var titleSpans: [InlineSpanModel]
    /// Name of the person the task waits on.
    public var person: String
    /// Whole local days since delegation, never negative.
    public var daysWaiting: UInt32
    /// The chase date and how it compares with today.
    public var chase: WaitingChase
    /// Whether the chase is today or earlier.
    public var due: Bool

    public init(id: String, title: String, titleSpans: [InlineSpanModel]? = nil, person: String, daysWaiting: UInt32, chase: WaitingChase, due: Bool) {
        self.id = id
        self.title = title
        self.titleSpans = titleSpans ?? [InlineSpanModel(text: title)]
        self.person = person
        self.daysWaiting = daysWaiting
        self.chase = chase
        self.due = due
    }
}

/// Cached per-person totals for the headers (Rust `WaitingPersonCount`).
public struct WaitingPersonCount: Hashable, Sendable {
    public var total: UInt32
    public var due: UInt32
    public init(total: UInt32 = 0, due: UInt32 = 0) {
        self.total = total
        self.due = due
    }
}

/// Everything the Waiting screen draws.
public struct WaitingSnapshot: Hashable, Sendable {
    /// Waiting tasks in person-group display order.
    public var rows: [WaitingRowModel]
    /// The row the keyboard cursor is on.
    public var selected: String?
    /// Per-person totals, keyed by person name.
    public var counts: [String: WaitingPersonCount]
    /// The most recent refusal (`WaitingViewModel::error`).
    public var error: String?

    public init(rows: [WaitingRowModel] = [], selected: String? = nil, counts: [String: WaitingPersonCount] = [:], error: String? = nil) {
        self.rows = rows
        self.selected = selected
        self.counts = counts
        self.error = error
    }

    /// `person_count`.
    public func personCount(_ person: String) -> WaitingPersonCount {
        counts[person] ?? WaitingPersonCount()
    }

    /// Rows due for a chase, for the header meta.
    public var dueCount: Int { rows.filter(\.due).count }

    /// Rows split into consecutive person groups, as the screen draws them.
    public var groups: [(person: String, rows: [WaitingRowModel])] {
        var groups: [(person: String, rows: [WaitingRowModel])] = []
        for row in rows {
            if groups.last?.person == row.person {
                groups[groups.count - 1].rows.append(row)
            } else {
                groups.append((row.person, [row]))
            }
        }
        return groups
    }
}

// MARK: - Keys

/// One keystroke the Waiting screen understands (Rust `WaitingKey`).
public enum WaitingKey: Hashable, Sendable {
    case next, prev, resume, push, escape

    /// Only selection moves auto-repeat.
    public var acceptsRepeat: Bool { self == .next || self == .prev }
}

/// What the app must do after a key (Rust `WaitingAction`).
public enum WaitingAction: Hashable, Sendable {
    case changed
    /// Return to the task list.
    case leave
}

/// Maps a keystroke exactly like Rust `waiting_key_for`.
public func waitingKey(for key: String, control: Bool, alt: Bool) -> WaitingKey? {
    if control || alt { return nil }
    switch key {
    case "j", "down": return .next
    case "k", "up": return .prev
    case "r": return .resume
    case "p": return .push
    case "escape": return .escape
    default: return nil
    }
}

// MARK: - Backend

/// The Waiting screen's backend, mirroring `WaitingViewModel`. Every call
/// returns the snapshot to draw next.
@MainActor
public protocol WaitingBackend: AnyObject {
    /// The current snapshot, without rebuilding anything.
    func snapshot() -> WaitingSnapshot
    /// Rebuilds the rows for today, keeping a still-visible selection
    /// (`WaitingViewModel::refresh`). Called when the screen is entered
    /// (`TallyApp::show_waiting`, which also clears the error first).
    func refresh() -> WaitingSnapshot
    /// Handles one key (`TallyApp::handle_waiting`). Resume and push dispatch
    /// through the controller; a refusal leaves the rows and sets
    /// `snapshot.error`. Escape clears the error and returns `.leave`.
    func handle(_ key: WaitingKey) -> (action: WaitingAction, snapshot: WaitingSnapshot)
    /// Drops the last refusal (`clear_error`), used whenever the screen is
    /// left or re-entered.
    func clearError() -> WaitingSnapshot
}

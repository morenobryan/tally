// The Waiting screen's contract: snapshot types, keys, and the backend protocol.
//
// Mirrors tally-viewmodel's `WaitingViewModel` (view_model.rs): `rows`,
// `selected`, `person_count`, `error`, `clear_error`, `refresh`, and
// `handle(WaitingKey)`. The real app adapts this over the bridge;
// `MockWaitingBackend` implements it for the gallery and tests.

import Foundation

// MARK: - Snapshot

/// How a row's chase date compares with today (the `cmp` in waiting.rs's
/// `waiting_row`), resolved by Rust so the view does no date logic.
public enum WaitingChase: Hashable, Sendable {
    /// A legacy row without a chase date.
    case none
    /// Chase date before today, drawn in danger.
    case overdue
    /// Chase date is today.
    case today
    /// Chase date after today, drawn muted.
    case upcoming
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
    /// How long it has waited: "10 days" (`i18n::waited_label`).
    public var waitedLabel: String
    /// How the chase date compares with today (the tone).
    public var chase: WaitingChase
    /// The chase relative to today: "chase Fri", "to chase since Tue".
    public var chaseLabel: String
    /// Whether the chase is today or earlier.
    public var due: Bool
    /// Priority 1 (P1) through 4 (P4): the ring's colour.
    public var priority: Int
    /// Active and started: the ring's half-fill.
    public var started: Bool
    /// The delegating task's project, shown muted; empty for Inbox work.
    public var projectName: String
    /// The repeat rule's label ("every 3 days"); empty when it does not repeat.
    public var repeatLabel: String

    public init(id: String, title: String, titleSpans: [InlineSpanModel]? = nil, person: String, daysWaiting: UInt32, waitedLabel: String? = nil, chase: WaitingChase, chaseLabel: String? = nil, due: Bool, priority: Int = 4, started: Bool = false, projectName: String = "", repeatLabel: String = "") {
        self.id = id
        self.title = title
        self.titleSpans = titleSpans ?? [InlineSpanModel(text: title)]
        self.person = person
        self.daysWaiting = daysWaiting
        self.waitedLabel = waitedLabel ?? LN(Int(daysWaiting), "waiting {} day", "waiting {} days")
        self.chase = chase
        self.chaseLabel = chaseLabel ?? (chase == .none ? L("no chase date") : "")
        self.due = due
        self.priority = priority
        self.started = started
        self.projectName = projectName
        self.repeatLabel = repeatLabel
    }
}

/// Everything the Waiting screen draws.
public struct WaitingSnapshot: Hashable, Sendable {
    /// Waiting tasks in person-group display order.
    public var rows: [WaitingRowModel]
    /// The row the keyboard cursor is on.
    public var selected: String?
    /// The most recent refusal (`WaitingViewModel::error`).
    public var error: String?
    /// Started tasks and the cap: resuming started work takes a slot (read-only here).
    public var wip: TaskList.Wip

    public init(rows: [WaitingRowModel] = [], selected: String? = nil, error: String? = nil, wip: TaskList.Wip = TaskList.Wip(started: 0, cap: 3)) {
        self.rows = rows
        self.selected = selected
        self.error = error
        self.wip = wip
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
    case next, prev, resume, push, pushWeek, escape

    /// Only selection moves auto-repeat.
    public var acceptsRepeat: Bool { self == .next || self == .prev }
}

/// What the app must do after a key (Rust `WaitingAction`).
public enum WaitingAction: Hashable, Sendable {
    case changed
    /// Return to the task list.
    case leave
}

/// Maps a keystroke exactly like Rust `waiting_key_for` (`shift` is its
/// `shift-p` name: ⇧p chases in one week).
public func waitingKey(for key: String, control: Bool, alt: Bool, shift: Bool = false) -> WaitingKey? {
    if control || alt { return nil }
    switch key {
    case "j", "down": return .next
    case "k", "up": return .prev
    case "r": return .resume
    case "p": return shift ? .pushWeek : .push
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

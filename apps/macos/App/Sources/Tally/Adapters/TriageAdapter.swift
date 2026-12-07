// The triage screen's side of the bridge: TallyUI's `TriageBackend` over the
// `triage_*` exports in crates/tally-ffi/src/screens/triage.rs.
//
// Every decision is Rust's (`Shell::apply_triage`): a key's snooze, the
// Waiting refresh after a delegation, and leaving on Escape all happen in
// `triage_handle`; this adapter maps records and tells TallyCore that data
// changed, so the sidebar and the list re-read their snapshots.

import Foundation
import TallyFFI
import TallyUI

@MainActor
final class TriageAdapter: TriageBackend {
    private let core: TallyCore

    init(core: TallyCore) {
        self.core = core
    }

    private var session: TallySession { core.session }

    func snapshot() -> TriageSnapshot { Self.map(session.triageSnapshot()) }

    /// Entering triage starts from a fresh queue. The window normally enters
    /// through the shell already (`shell_show(Triage)` / Tab); a screen shown
    /// on its own (TALLY_DEV_SCREEN) enters here, the same way.
    func refresh() -> TriageSnapshot {
        if core.mode != .triage { core.show(.triage) }
        return Self.map(session.triageRefresh())
    }

    func handle(_ key: TriageKey) -> (action: TriageAction?, snapshot: TriageSnapshot) {
        let step = session.triageHandle(key: Self.bridgeKey(key))
        let snapshot = Self.map(step.snapshot)
        // Accept, drop, priority, assignment, delegation and snooze all write;
        // leaving rebuilds the list. Re-read the shell and the list.
        core.refresh()
        return (step.left ? .exit : .changed, snapshot)
    }

    func typeText(_ text: String) -> TriageSnapshot { Self.map(session.triageTypeText(text: text)) }

    func backspace() -> TriageSnapshot { Self.map(session.triageBackspace()) }

    func snoozeTomorrow(id: String) throws -> TriageSnapshot {
        defer { core.refresh() }
        do {
            return Self.map(try session.triageSnooze(id: id))
        } catch let BridgeError.Refused(message) {
            throw BackendError(message: message)
        }
    }

    func setDate(id: String, deadline: Bool, date: String?) -> (snapshot: TriageSnapshot, refusal: String?) {
        let refusal = session.listSetDate(task: id, deadline: deadline, date: date)
        let next = Self.map(session.triageRefresh())
        core.refresh()
        return (next, refusal)
    }

    /// `leave_triage` (a no-op once `triage_handle(Escape)` already left).
    func leave() {
        _ = session.triageLeave()
        core.refresh()
    }

    // MARK: - Mapping

    static func bridgeKey(_ key: TriageKey) -> TriageBridgeKey {
        switch key {
        case .accept: .accept
        case .drop: .drop
        case .snooze: .snooze
        case .dueToday: .dueToday
        case .priority(let level): .priority(level: UInt8(clamping: level))
        case .project: .project
        case .section: .section
        case .delegate: .delegate
        case .pickerDown: .pickerDown
        case .pickerUp: .pickerUp
        case .escape: .escape
        }
    }

    static func pickerKind(_ kind: TriageBridgePickerKind) -> TriagePickerKind {
        switch kind {
        case .project: .project
        case .section: .section
        case .person: .person
        }
    }

    static func map(_ snapshot: TriageBridgeSnapshot) -> TriageSnapshot {
        TriageSnapshot(
            current: snapshot.current.map { task in
                TriageTaskModel(
                    id: task.id,
                    title: task.title,
                    titleSpans: triageWaitingSpans(task.titleSpans),
                    priority: Int(task.priority),
                    project: task.project,
                    section: task.section,
                    dueLabel: task.dueLabel,
                    deadlineLabel: task.deadlineLabel,
                    hardDeadline: task.hardDeadline,
                    notesLine: task.notesLine
                )
            },
            remaining: snapshot.remaining,
            picker: snapshot.picker.map { picker in
                TriagePickerModel(
                    kind: pickerKind(picker.kind),
                    query: picker.query,
                    selected: Int(picker.selected),
                    matches: picker.matches.map { TriagePickerMatch(id: $0.id, name: $0.name) },
                    defaultChaseOn: picker.defaultChaseOn
                )
            },
            error: snapshot.error,
            wip: TaskList.Wip(started: snapshot.wipStarted, cap: snapshot.wipCap)
        )
    }
}

/// Bridged markdown runs as TallyUI spans. (Kept as a free function local to
/// the Triage and Waiting adapters so it cannot clash with other screens'
/// helpers.)
func triageWaitingSpans(_ spans: [BridgeSpan]) -> [InlineSpanModel] {
    spans.map { span in
        InlineSpanModel(
            text: span.text, bold: span.bold, italic: span.italic,
            code: span.code, strike: span.strike, link: span.link
        )
    }
}
